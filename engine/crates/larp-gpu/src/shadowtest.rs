//! Diagnostics: the shadow test. `LARP_SHADOW_TEST=<hash>=<dxil file>[,<hash>=<file>..]`
//! runs a second compilation of a compute program (`vodka translate --list` with
//! `LARP_EMIT_DUMP` and the translator switches under test) on the inputs of the title's own
//! dispatch, and compares what both write, byte for byte.
//!
//! One dispatch in `LARP_SHADOW_EVERY` (200) of a listed program is a sample. On the title's
//! list, before its dispatch: every texture and buffer its tables name for unordered access is
//! saved; the candidate runs; its outputs are kept and the saved bytes put back; the pipeline
//! itself runs (the control, which tells a pass that is not deterministic), and the same again.
//! Then the title's own dispatch runs, whose outputs stay. Candidate and control swap places
//! every other sample, so that neither always runs first. Both are timed.
//!
//! Several files for one program, parted by `|`, take turns; a sample names its file.
//!
//! Not seen: views a program reaches by a heap index it computes, and root views. A program
//! whose outputs all go there says `written 0`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::host::HostList;
use crate::pipeline::host::HostPipeline;

/// The most bytes of one output, and of one sample's outputs.
const ONE_MOST: u64 = 96 << 20;
const ALL_MOST: u64 = 256 << 20;
/// Presents between the last stamp seen and the read: the copies before it are long done.
const SETTLE: u64 = 8;

pub(crate) enum Output {
    Texture(Arc<crate::resource::HostTexture>),
    Buffer { buffer: ID3D12Resource, offset: u64, len: u64 },
}

struct Part {
    output: Output,
    name: String,
    /// Where it lies in each arm's range.
    at: u64,
    len: u64,
    /// Of a texture: its subresources' footprints, from `at`.
    prints: Vec<D3D12_PLACED_SUBRESOURCE_FOOTPRINT>,
    format: u32,
}

struct Sample {
    hash: String,
    file: String,
    number: u64,
    parts: Vec<Part>,
    total: u64,
    saved: ID3D12Resource,
    /// Four ranges of `total`: before, candidate, control, the title's own; then the stamps.
    back: ID3D12Resource,
    stamps: ID3D12QueryHeap,
    candidate_first: bool,
    frequency: u64,
    seen: Option<u64>,
    began: u64,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Sample {}

pub(crate) struct Token(Sample);

struct Program {
    files: Vec<(String, Option<Option<ID3D12PipelineState>>)>,
    asked: bool,
    count: u64,
    samples: u64,
}
// SAFETY: as above.
unsafe impl Send for Program {}

static PROGRAMS: OnceLock<Mutex<HashMap<String, Program>>> = OnceLock::new();
static WAITING: Mutex<Vec<Sample>> = Mutex::new(Vec::new());
static BUSY: AtomicBool = AtomicBool::new(false);

fn programs() -> &'static Mutex<HashMap<String, Program>> {
    PROGRAMS.get_or_init(|| {
        let list = std::env::var("LARP_SHADOW_TEST").unwrap_or_default();
        Mutex::new(
            list.split(',')
                .filter_map(|e| e.split_once('='))
                .map(|(h, f)| {
                    let program = Program {
                        files: f.split('|').map(|f| (f.trim().to_owned(), None)).collect(),
                        asked: false,
                        count: 0,
                        samples: 0,
                    };
                    (h.trim().to_ascii_lowercase(), program)
                })
                .collect(),
        )
    })
}

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_SHADOW_TEST").is_some_and(|v| !v.is_empty()))
}

fn every() -> u64 {
    static EVERY: OnceLock<u64> = OnceLock::new();
    *EVERY.get_or_init(|| {
        std::env::var("LARP_SHADOW_EVERY").ok().and_then(|v| v.trim().parse().ok()).filter(|&n| n > 0).unwrap_or(200)
    })
}

/// Whether this dispatch of `p` is a sample: the candidate's pipeline and the sample's number.
pub(crate) fn due(p: &HostPipeline) -> Option<(ID3D12PipelineState, String, u64)> {
    if !on() {
        return None;
    }
    let hash = &p.stages.first()?.shader.hash;
    let mut programs = programs().lock().unwrap_or_else(|e| e.into_inner());
    let program = programs.get_mut(hash.as_str())?;
    if !program.asked {
        // The driver takes seconds over each: on a thread of their own, or the title stands.
        program.asked = true;
        let files: Vec<String> = program.files.iter().map(|f| f.0.clone()).collect();
        let (root, hash, name) = (Root(p.root.clone()), hash.to_string(), p.name.clone());
        let own = p.stages.first()?.shader.dxil_bytes_for(false, false, false)?;
        std::thread::spawn(move || {
            let root = root;
            for (i, file) in files.iter().enumerate() {
                let made = make(&root, &name, &own, file);
                let mut programs = self::programs().lock().unwrap_or_else(|e| e.into_inner());
                if let Some(program) = programs.get_mut(&hash) {
                    program.files[i].1 = Some(made);
                }
            }
        });
    }
    if program.files.iter().any(|f| f.1.is_none()) {
        return None;
    }
    program.count += 1;
    if program.count % every() != 0 || BUSY.load(Relaxed) {
        return None;
    }
    program.samples += 1;
    let turn = (program.samples as usize - 1) % program.files.len();
    let (file, pso) = &program.files[turn];
    let pso = pso.clone().flatten()?;
    Some((pso, file.clone(), program.samples))
}

struct Root(ID3D12RootSignature);
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Root {}

fn make(root: &Root, name: &str, own: &[u8], file: &str) -> Option<ID3D12PipelineState> {
    let host = crate::host::host()?;
    let code = std::fs::read(file).inspect_err(|e| tracing::warn!(file, %e, "shadow test: no candidate")).ok()?;
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        // SAFETY: a borrowed pointer the description never releases.
        pRootSignature: unsafe { std::mem::transmute_copy(&root.0) },
        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
        ..Default::default()
    };
    // SAFETY: live data for the call.
    let made = unsafe { host.device.CreateComputePipelineState::<ID3D12PipelineState>(&desc) };
    tracing::info!(program = name, file, bytes = code.len(), own = own.len(),
        same_code = code[..] == own[..], error = ?made.as_ref().err(), "shadow test: candidate pipeline");
    made.ok()
}

fn buffer(kind: D3D12_HEAP_TYPE, size: u64) -> Option<ID3D12Resource> {
    let host = crate::host::host()?;
    let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let state = if kind == D3D12_HEAP_TYPE_READBACK { D3D12_RESOURCE_STATE_COPY_DEST } else { D3D12_RESOURCE_STATE_COMMON };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation.
    unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }.ok()?;
    made
}

fn lay_out(outputs: Vec<(Output, String)>) -> Option<(Vec<Part>, u64)> {
    let host = crate::host::host()?;
    let mut parts = Vec::new();
    let mut total = 0u64;
    for (output, name) in outputs {
        let at = total.next_multiple_of(512);
        let (len, prints, format) = match &output {
            Output::Buffer { len, .. } => (*len, Vec::new(), 0),
            Output::Texture(tex) => {
                // SAFETY: a live texture.
                let d = unsafe { tex.texture.GetDesc() };
                let slices = if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { 1 } else { u32::from(d.DepthOrArraySize) };
                let n = u32::from(d.MipLevels) * slices;
                let mut prints = vec![D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); n as usize];
                let mut len = 0u64;
                // SAFETY: `n` outputs for `n` subresources.
                unsafe { host.device.GetCopyableFootprints(&d, 0, n, 0, Some(prints.as_mut_ptr()), None, None, Some(&mut len)) };
                if d.SampleDesc.Count > 1 || len == u64::MAX {
                    tracing::warn!(name, "shadow test: an output that cannot be copied");
                    return None;
                }
                (len, prints, d.Format.0 as u32)
            }
        };
        if len > ONE_MOST || at + len > ALL_MOST {
            tracing::warn!(name, len, "shadow test: an output too large");
            return None;
        }
        total = at + len;
        parts.push(Part { output, name, at, len, prints, format });
    }
    (total > 0).then(|| (parts, total.next_multiple_of(512)))
}

impl Sample {
    /// Copies every output to `into` at `base`, or from it (`restore`).
    fn copy(&self, list: &HostList, into: &ID3D12Resource, base: u64, restore: bool) {
        let l = &list.list;
        let access = if restore { crate::barriers::ACCESS_COPY_DEST } else { crate::barriers::ACCESS_COPY_SOURCE };
        crate::barriers::wait(list, crate::barriers::Wait::CopyBefore);
        for part in &self.parts {
            match &part.output {
                Output::Buffer { buffer, offset, len } => unsafe {
                    // SAFETY: live buffers, ranges inside them.
                    if restore {
                        l.CopyBufferRegion(buffer, *offset, into, base + part.at, *len);
                    } else {
                        l.CopyBufferRegion(into, base + part.at, buffer, *offset, *len);
                    }
                },
                Output::Texture(tex) => {
                    let [there, back] = crate::barriers::around(
                        &tex.texture,
                        [u32::MAX, 0, 0, 0, 0, 0],
                        crate::barriers::LAYOUT_UNORDERED_ACCESS,
                        access,
                    );
                    crate::barriers::record_textures(l, &[there]);
                    for (i, print) in part.prints.iter().enumerate() {
                        let mut print = *print;
                        print.Offset += base + part.at;
                        // SAFETY: borrowed pointers the descriptions never release.
                        let (placed, image) = unsafe {
                            (
                                D3D12_TEXTURE_COPY_LOCATION {
                                    pResource: std::mem::transmute_copy(into),
                                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: print },
                                },
                                D3D12_TEXTURE_COPY_LOCATION {
                                    pResource: std::mem::transmute_copy(&tex.texture),
                                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: i as u32 },
                                },
                            )
                        };
                        let (to, from) = if restore { (image, placed) } else { (placed, image) };
                        // SAFETY: an open list; live resources in copy layouts.
                        unsafe { l.CopyTextureRegion(&to, 0, 0, 0, &from, None) };
                    }
                    crate::barriers::record_textures(l, &[back]);
                }
            }
        }
        crate::barriers::wait(list, crate::barriers::Wait::CopyAfter);
    }

    fn stamp(&self, list: &HostList, at: u32) {
        // SAFETY: an open list; `at` inside the heap.
        unsafe { list.list.EndQuery(&self.stamps, D3D12_QUERY_TYPE_TIMESTAMP, at) };
    }
}

/// Before the title's dispatch, everything bound: runs candidate and control by `run` and
/// leaves `p` set and the outputs as they were.
pub(crate) fn before(
    list: &HostList,
    p: &HostPipeline,
    (candidate, file, number): (ID3D12PipelineState, String, u64),
    outputs: Vec<(Output, String)>,
    run: &dyn Fn(),
) -> Option<Token> {
    let host = crate::host::host()?;
    let (parts, total) = lay_out(outputs)?;
    let mut stamps: Option<ID3D12QueryHeap> = None;
    let desc = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 6, NodeMask: 0 };
    // SAFETY: plain creation.
    unsafe { host.device.CreateQueryHeap(&desc, &mut stamps) }.ok()?;
    let sample = Sample {
        hash: p.stages.first()?.shader.hash.to_string(),
        file,
        number,
        parts,
        total,
        saved: buffer(D3D12_HEAP_TYPE_DEFAULT, total)?,
        back: buffer(D3D12_HEAP_TYPE_READBACK, total * 4 + 64)?,
        stamps: stamps?,
        candidate_first: crate::queue::presented() % 2 == 0,

        frequency: host.graphics_timestamp_frequency().unwrap_or(1),
        seen: None,
        began: crate::queue::presented(),
    };
    sample.copy(list, &sample.saved, 0, false);
    sample.copy(list, &sample.back, 0, false);
    for turn in 0..2u32 {
        let is_candidate = (turn == 0) == sample.candidate_first;
        // SAFETY: an open list, live pipelines of one root signature.
        unsafe { list.list.SetPipelineState(if is_candidate { &candidate } else { &p.pso }) };
        let arm = u32::from(!is_candidate);
        sample.stamp(list, arm * 2);
        run();
        crate::barriers::wait(list, crate::barriers::Wait::CopyBefore);
        sample.stamp(list, arm * 2 + 1);
        sample.copy(list, &sample.back, total * u64::from(1 + arm), false);
        sample.copy(list, &sample.saved, 0, true);
    }
    // SAFETY: as above.
    unsafe { list.list.SetPipelineState(&p.pso) };
    sample.stamp(list, 4);
    Some(Token(sample))
}

/// After the title's dispatch.
pub(crate) fn after(list: &HostList, token: Option<Token>) {
    let Some(Token(sample)) = token else { return };
    crate::barriers::wait(list, crate::barriers::Wait::CopyBefore);
    sample.stamp(list, 5);
    sample.copy(list, &sample.back, sample.total * 3, false);
    // SAFETY: an open list; room for six stamps behind the four ranges.
    unsafe { list.list.ResolveQueryData(&sample.stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 6, &sample.back, sample.total * 4) };
    WAITING.lock().unwrap_or_else(|e| e.into_inner()).push(sample);
}

/// At each present: samples the card has finished go to a thread that compares them.
pub(crate) fn presented(frame: u64) {
    if !on() {
        return;
    }
    let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut i = 0;
    while i < waiting.len() {
        let s = &mut waiting[i];
        if s.seen.is_none() {
            let last = s.total * 4 + 40;
            let mut data = std::ptr::null_mut();
            let range = D3D12_RANGE { Begin: last as usize, End: last as usize + 8 };
            // SAFETY: a read-back buffer; the stamp lies inside it.
            if unsafe { s.back.Map(0, Some(&range), Some(&mut data)) }.is_ok() {
                let stamp = unsafe { data.cast::<u8>().add(last as usize).cast::<u64>().read_volatile() };
                unsafe { s.back.Unmap(0, Some(&D3D12_RANGE::default())) };
                if stamp != 0 {
                    s.seen = Some(frame);
                }
            }
        }
        if s.seen.is_some_and(|seen| frame > seen + SETTLE) && !BUSY.swap(true, Relaxed) {
            let sample = waiting.swap_remove(i);
            std::thread::spawn(move || {
                compare(&sample);
                BUSY.store(false, Relaxed);
            });
            continue;
        }
        if s.seen.is_none() && frame > s.began + 600 {
            // Kept alive for good: the card may still reach its list.
            std::mem::forget(waiting.swap_remove(i));
            tracing::warn!("shadow test: a sample whose list never ran");
            continue;
        }
        i += 1;
    }
}

fn compare(s: &Sample) {
    let mut data = std::ptr::null_mut();
    // SAFETY: a read-back buffer the card is done with.
    if unsafe { s.back.Map(0, None, Some(&mut data)) }.is_err() {
        return;
    }
    // SAFETY: the whole mapping.
    let all = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), (s.total * 4 + 48) as usize) };
    let total = s.total as usize;
    let arm = |i: usize, p: &Part| &all[total * i + p.at as usize..][..p.len as usize];
    let stamp = |i: usize| u64::from_le_bytes(all[total * 4 + i * 8..][..8].try_into().unwrap_or_default());
    let ms = |i: usize| (stamp(i * 2 + 1).wrapping_sub(stamp(i * 2))) as f64 * 1000.0 / s.frequency as f64;
    let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
    let (mut candidate, mut control, mut written) = (0, 0, 0);
    let mut lines = Vec::new();
    for p in &s.parts {
        let (before, cand, ctrl, own) = (arm(0, p), arm(1, p), arm(2, p), arm(3, p));
        let d = [differ(cand, own), differ(ctrl, own), differ(before, own)];
        candidate += d[0];
        control += d[1];
        written += d[2];
        lines.push(format!("{} f{} {} bytes: candidate {} control {} written {}", p.name, p.format, p.len, d[0], d[1], d[2]));
        if let Some(dir) = std::env::var_os("LARP_SHADOW_DIR").filter(|_| d[0] > 0 && s.number <= 48) {
            let dir = std::path::PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&dir);
            for (what, bytes) in [("before", before), ("candidate", cand), ("control", ctrl), ("own", own)] {
                let name = format!("{}-{}-{}-{what}.bin", &s.hash[..8], s.number, p.name.replace(' ', "_"));
                let _ = std::fs::write(dir.join(name), bytes);
            }
        }
    }
    tracing::info!(
        "shadow test: {} #{} [{}] {} differing dwords: candidate {candidate} control {control} written {written}; ms: candidate {:.3} control {:.3} own {:.3}{}; {}",
        s.hash,
        s.number,
        s.file,
        if candidate == 0 { "SAME" } else { "DIFFERENT" },
        ms(0), ms(1), ms(2),
        if s.candidate_first { " (candidate first)" } else { "" },
        lines.join("; "),
    );
    // SAFETY: mapped above.
    unsafe { s.back.Unmap(0, Some(&D3D12_RANGE::default())) };
}

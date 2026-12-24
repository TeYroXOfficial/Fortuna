//! The title's automatic white balance without ray tracing.
//!
//! A program of the title (`CS_76a3ce48_*`) works out the colour temperature (kelvin) and the
//! tint of two lights and writes them into a picture of a few texels, with the lights: at (0, 0)
//! and (1, 0) those of a small picture of the scene, at (0, 1) and (1, 1) those of the light
//! where the camera is, out of the title's irradiance cache. The program that bakes the colour
//! grading (`CS_LUT3DBakeColorGradingAdjustments_*`) takes the white balance of the whole picture
//! from there. Rays fill that cache: without them it holds the open sky's light alone, the same
//! everywhere (measured: about 15,800 K by day), and the picture is made far too yellow for it,
//! lamp-lit walls and the sky too.
//!
//! So without rays the light where the camera is comes from the stand-in for the indirect light
//! (`crate::ambient`): the slow mean of what the surfaces in view send out, as bright as the
//! title's picture of the scene, and half of the title's sky with it (what came nearest to four
//! places with rays); its temperature and tint worked out as the title does. `LARP_AMBIENT_BALANCE=0`: the title's own answer.
//!
//! `LARP_BALANCE_LOG=1` says the numbers about once a second (diagnostics), with rays too.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::s;

use crate::host::{HostList, host};

/// The program's name, in its container.
pub(crate) const NAME: &[u8] = b"CS_76a3ce48";

const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=3, b0), DescriptorTable(UAV(u0)), UAV(u1), UAV(u2)"
// The place in `out_`; whether to answer for the title; the cell with the slow mean.
cbuffer C : register(b0) { uint slot; uint answer; uint mean_at; };
RWTexture2D<float4> measured : register(u0);
RWStructuredBuffer<float4> out_ : register(u1);
RWStructuredBuffer<float4> cells : register(u2);

// The temperature and tint of a light, as the title's program has them (McCamy's formula; the
// distance from the black body's line after Ohno, on the title's own axes).
float2 kelvin_tint(float3 c) {
    c /= max(max(c.r, c.g), max(c.b, 1e-6));
    float3 xyz = float3(dot(c, float3(0.412390796, 0.357584339, 0.180480788)),
        dot(c, float3(0.212639006, 0.715168679, 0.0721923154)),
        dot(c, float3(0.0193308187, 0.119194780, 0.950532152)));
    float2 at = xyz.xy / max(xyz.x + xyz.y + xyz.z, 1e-6);
    float n = (at.x - 0.3320) / (0.1858 - at.y);
    float kelvin = ((437.0 * n + 3601.0) * n + 6861.0) * n + 5514.31;
    float under = -2.0 * at.x + 12.0 * at.y + 3.0;
    float2 off = float2(4.0 * at.x, 9.0 * at.y) / under - float2(0.292, 0.24);
    float far = max(length(off), 1e-6);
    float a = acos(clamp(off.x / far, -1.0, 1.0));
    float line_ = (((((-0.00616793 * a + 0.0893944) * a - 0.5179722) * a + 1.5317403) * a - 2.4243787) * a + 1.925865) * a - 0.471106;
    return float2(clamp(kelvin, 2500.0, 40000.0), clamp(far - line_, -1.0, 1.0));
}

static const float3 LUMA = float3(0.212639006, 0.715168679, 0.0721923154);

// The light around: the mean of the surfaces in view, brought to the scene's brightness, and a
// share of the open sky. Where the scene is far darker than the sky (a room by day), no sky.
float3 around(float3 mean, float3 scene, float3 sky) {
    float bright = dot(max(scene, 0.0), LUMA), open = dot(max(sky, 0.0), LUMA);
    if (!(bright > 0.0) || !(open > 0.0) || isinf(bright) || isinf(open)) return mean;
    float share = 0.5 * (1.0 - smoothstep(2.0, 6.0, open / bright));
    return mean * (bright / max(dot(mean, LUMA), 1e-6)) + share * max(sky, 0.0);
}

[RootSignature(RS)]
[numthreads(1, 1, 1)]
void main() {
    float4 t[4];
    for (uint i = 0; i < 4; i++) t[i] = measured[uint2(i & 1, i >> 1)];
    // The program also runs to add up parts of the picture; only its last run writes the
    // temperatures, whose logarithm is beside them.
    bool last = t[2].w == 0.0 && t[3].x >= 1000.0 && t[3].x <= 40000.0 && abs(t[3].y) <= 1.0 && t[3].z > 6.9 && t[3].z < 10.61
        && t[1].x >= 1000.0 && t[1].x <= 40000.0 && t[1].z > 6.9 && t[1].z < 10.61;
    if (!last) return;
    float4 now = 0, mean = 0;
    if (answer != 0) {
        mean = cells[mean_at];
        if (mean.a > 0.0 && !any(isnan(mean.rgb)) && !any(isinf(mean.rgb)) && max(mean.r, max(mean.g, mean.b)) > 1e-6) {
            float3 lit = around(max(mean.rgb, 0.0), t[0].rgb, t[2].rgb);
            float2 light = kelvin_tint(lit);
            float2 want = float2(log(light.x), light.y);
            // Eased, as the title eases its own.
            float4 was = out_[0];
            want = was.w == 1.0 ? lerp(was.xy, want, 0.05) : want;
            out_[0] = float4(want, 0.0, 1.0);
            now = float4(exp(want.x), want.y, want.x, want.y);
            measured[uint2(0, 1)] = float4(lit, 0.0);
            measured[uint2(1, 1)] = now;
        }
    }
    uint w, h;
    measured.GetDimensions(w, h);
    uint to = 8 + slot * 8;
    for (uint k = 0; k < 4; k++) out_[to + k] = t[k];
    out_[to + 4] = now;
    out_[to + 5] = mean;
    out_[to + 6] = float4(w, h, answer, 1.0);
}
"#;

/// Values said a run; as many before the first hold the eased answer.
const TEXELS: usize = 8;
/// Copies the buffer holds: one is read when the card is long past it.
const SLOTS: u64 = 64;

pub(crate) fn asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_BALANCE_LOG").is_some_and(|v| v == "1"))
}

/// Whether the stand-in answers without rays (`LARP_AMBIENT_BALANCE=0`: no).
pub(crate) fn answers() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var_os("LARP_AMBIENT_BALANCE").is_some_and(|v| v == "0"))
}

struct Pass {
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    /// In the PC's memory, written by the card and read here.
    buffer: ID3D12Resource,
    at: usize,
}
// SAFETY: free-threaded objects; the mapping is only read once made.
unsafe impl Send for Pass {}
unsafe impl Sync for Pass {}

fn make(device: &ID3D12Device) -> windows::core::Result<Pass> {
    let code = crate::host::compile(SOURCE, s!("main"), s!("cs_5_1"))?;
    // SAFETY: plain creations; the root signature is inside the shader.
    unsafe {
        let root: ID3D12RootSignature = device.CreateRootSignature(0, &code)?;
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        let pipeline = device.CreateComputePipelineState(&desc)?;
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_CUSTOM,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: (SLOTS + 1) * TEXELS as u64 * 16,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let mut buffer: Option<ID3D12Resource> = None;
        device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, None, &mut buffer)?;
        let buffer = buffer.ok_or(windows::Win32::Foundation::E_FAIL)?;
        let mut at = std::ptr::null_mut();
        buffer.Map(0, None, Some(&mut at))?;
        std::ptr::write_bytes(at.cast::<u8>(), 0, (SLOTS as usize + 1) * TEXELS * 16);
        Ok(Pass { root, pipeline, buffer, at: at as usize })
    }
}

fn uav_barrier(list: &ID3D12GraphicsCommandList) {
    let barrier = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
    // SAFETY: an open list; a barrier for every unordered access.
    unsafe { list.ResourceBarrier(&[barrier]) };
}

/// After the program, in `list` with its view heap set; `measured` is its output and `mean` the
/// stand-in's cells and the place of the slow mean in them, where it is to answer. Replaces the
/// list's compute root signature and pipeline; false if it recorded nothing.
pub(crate) fn after(list: &HostList, measured: D3D12_GPU_DESCRIPTOR_HANDLE, mean: Option<(&'static ID3D12Resource, u32)>) -> bool {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    static COUNT: AtomicU64 = AtomicU64::new(0);
    if mean.is_none() && !asked() {
        return false;
    }
    let Some(pass) = PASS.get_or_init(|| {
        make(&host()?.device).inspect_err(|error| tracing::warn!(%error, "white balance: the title's own answer stays")).ok()
    }) else { return false };
    if mean.is_some() {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::info!("white balance: without rays the light around comes from the stand-in for the indirect light"));
    }
    let n = COUNT.fetch_add(1, Relaxed);
    if asked() && n >= SLOTS && n % SLOTS == 0 {
        say(pass);
    }
    if let Some((cells, _)) = mean {
        list.ambient_used();
        list.keep(cells);
    }
    crate::cardzones::own(list, "layer: white balance");
    record(&list.list, pass, (n % SLOTS) as u32, measured, mean);
    true
}

/// The last run of the program among those copied.
fn say(pass: &Pass) {
    let mut runs = [[[0f32; 4]; TEXELS]; SLOTS as usize];
    // SAFETY: a mapped buffer of that size for the process; a torn value is only said.
    unsafe {
        std::ptr::copy_nonoverlapping((pass.at as *const [f32; 4]).add(TEXELS), runs.as_mut_ptr().cast(), SLOTS as usize * TEXELS);
    }
    let Some([scene, scene_kelvin, around, around_kelvin, answer, mean, size, _]) = runs.iter().rev().find(|r| r[6][3] == 1.0) else {
        return;
    };
    tracing::info!(?scene, ?scene_kelvin, ?around, ?around_kelvin, ?answer, ?mean, ?size, rays = crate::rt::on(), tried = crate::ambient::tried(), "white balance measured");
}

fn record(l: &ID3D12GraphicsCommandList, pass: &Pass, slot: u32, measured: D3D12_GPU_DESCRIPTOR_HANDLE, mean: Option<(&ID3D12Resource, u32)>) {
    let words = [slot, u32::from(mean.is_some()), mean.map_or(0, |m| m.1)];
    // SAFETY: the title just wrote this view, its heap is still set; the buffers live for the process.
    unsafe {
        uav_barrier(l);
        l.SetComputeRootSignature(&pass.root);
        l.SetComputeRoot32BitConstants(0, 3, words.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, measured);
        l.SetComputeRootUnorderedAccessView(2, pass.buffer.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(3, mean.map_or(&pass.buffer, |m| m.0).GetGPUVirtualAddress());
        l.SetPipelineState(&pass.pipeline);
        l.Dispatch(1, 1, 1);
        uav_barrier(l);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The four texels after `runs` runs with the slow mean `mean`, from `texels`.
    fn on_the_card(texels: [[f32; 4]; 4], mean: Option<[f32; 4]>, runs: usize) -> Option<[[f32; 4]; 4]> {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        use windows::Win32::Graphics::Dxgi::Common::*;
        use windows::core::Interface;
        let _ = host();
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: a plain creation; a machine without a card makes the test pass by itself.
        if unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device) }.is_err() {
            return None;
        }
        let device = device?;
        let pass = make(&device).expect("the pass");
        let one = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };
        let made = |heap, desc: D3D12_RESOURCE_DESC, state| {
            let mut r: Option<ID3D12Resource> = None;
            let heap = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
            // SAFETY: a plain creation on the test's device.
            unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r) }.expect("a resource");
            r.expect("a resource")
        };
        let bytes = |n, flags| D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: n,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: one,
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: flags,
            ..Default::default()
        };
        let (copy_to, unordered, from) = (D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE);
        let uav = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        let picture = made(D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 2,
            Height: 2,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            SampleDesc: one,
            Flags: uav,
            ..Default::default()
        }, copy_to);
        let cells = made(D3D12_HEAP_TYPE_DEFAULT, bytes(256, uav), D3D12_RESOURCE_STATE_COMMON);
        let up = made(D3D12_HEAP_TYPE_UPLOAD, bytes(1024, D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_GENERIC_READ);
        let back = made(D3D12_HEAP_TYPE_READBACK, bytes(512, D3D12_RESOURCE_FLAG_NONE), copy_to);
        let placed = |r: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer; the location never releases it.
            pResource: unsafe { std::mem::transmute_copy(r) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_R32G32B32A32_FLOAT, Width: 2, Height: 2, Depth: 1, RowPitch: 256 },
                },
            },
        };
        let whole = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: as above.
            pResource: unsafe { std::mem::transmute_copy(&picture) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        // SAFETY: one list, waited for before its results are read; every copy inside its buffer.
        unsafe {
            let mut to = std::ptr::null_mut();
            up.Map(0, None, Some(&mut to)).expect("mapped");
            for (i, t) in texels.iter().enumerate() {
                to.cast::<u8>().add(i / 2 * 256 + i % 2 * 16).cast::<[f32; 4]>().write_unaligned(*t);
            }
            to.cast::<u8>().add(512 + 48).cast::<[f32; 4]>().write_unaligned(mean.unwrap_or_default());
            up.Unmap(0, None);
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 1,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    ..Default::default()
                })
                .expect("a heap");
            device.CreateUnorderedAccessView(&picture, None, None, heap.GetCPUDescriptorHandleForHeapStart());
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).expect("a queue");
            let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("an allocator");
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).expect("a list");
            let turn = |r: &ID3D12Resource, from, to| list.ResourceBarrier(&[crate::host::transition(r, from, to)]);
            list.CopyTextureRegion(&whole, 0, 0, 0, &placed(&up), None);
            list.CopyBufferRegion(&cells, 0, &up, 512, 256);
            turn(&picture, copy_to, unordered);
            turn(&cells, copy_to, unordered);
            list.SetDescriptorHeaps(&[Some(heap.clone())]);
            for n in 0..runs {
                record(&list, &pass, n as u32 % SLOTS as u32, heap.GetGPUDescriptorHandleForHeapStart(), mean.map(|_| (&cells, 3)));
            }
            turn(&picture, unordered, from);
            list.CopyTextureRegion(&placed(&back), 0, 0, 0, &whole, None);
            list.Close().expect("closed");
            queue.ExecuteCommandLists(&[Some(list.cast().expect("a list"))]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("a fence");
            queue.Signal(&fence, 1).expect("signalled");
            fence.SetEventOnCompletion(1, windows::Win32::Foundation::HANDLE::default()).expect("done");
            assert!(device.GetDeviceRemovedReason().is_ok(), "the device was lost");
            let mut to = std::ptr::null_mut();
            back.Map(0, None, Some(&mut to)).expect("mapped");
            let got = std::array::from_fn(|i| to.cast::<u8>().add(i / 2 * 256 + i % 2 * 16).cast::<[f32; 4]>().read_unaligned());
            back.Unmap(0, None);
            Some(got)
        }
    }

    #[test]
    fn the_open_sky_has_its_share_outdoors_only() {
        // As measured downtown without rays; with them the title had 7,200 K.
        let downtown = [[4242.0, 3630.0, 2787.0, 236102.0], [5151.0, 0.145, 8.547, 0.145], [1926.0, 3056.0, 5191.0, 0.0], [15900.0, 0.099, 9.674, 0.099]];
        let mean = Some([6.93, 6.21, 4.92, 1.0]);
        let Some(got) = on_the_card(downtown, mean, 1) else { return };
        println!("downtown {got:?}");
        assert!((6700.0..7100.0).contains(&got[3][0]), "{got:?}");
        // A room by day: the same sky, a dim scene.
        let mut room = downtown;
        room[0] = [42.4, 36.3, 27.9, 2361.0];
        let got = on_the_card(room, mean, 1).unwrap();
        assert!((5200.0..5500.0).contains(&got[3][0]), "{got:?}");
    }

    /// The program's answer with no light around at all.
    const LEFT: [[f32; 4]; 4] = [[0.4, 0.3, 0.2, 9.0], [4800.0, 0.01, 8.476, 0.01], [0.0; 4], [6500.0, 0.0, 8.7796, 0.0]];

    #[test]
    fn the_light_around_gets_its_temperature() {
        let of = |c: [f32; 3]| on_the_card(LEFT, Some([c[0], c[1], c[2], 1.0]), 1);
        let Some(white) = of([0.3; 3]) else { return };
        println!("white {:?}", white[3]);
        assert!((6400.0..6600.0).contains(&white[3][0]) && white[3][1].abs() < 0.3, "{white:?}");
        let (lamp, sky) = (of([1.0, 0.62, 0.3]).unwrap()[3], of([0.45, 0.65, 1.0]).unwrap()[3]);
        println!("a lamp {lamp:?}, the sky {sky:?}");
        assert!((2500.0..4200.0).contains(&lamp[0]) && sky[0] > 9000.0, "{lamp:?} {sky:?}");
        assert!((lamp[2] - lamp[0].ln()).abs() < 0.01);
        // The scene's own light is the title's.
        assert_eq!(white[..2], LEFT[..2]);
    }

    #[test]
    fn a_run_that_adds_up_and_a_dark_mean_change_nothing() {
        // A sum of light, not temperatures; with a count beside the third.
        let sums = [[29038.0, 59577.0, 118531.0, 3817.9], [27130.0, 56289.0, 113486.0, 3714.0], [53673.0, 104054.0, 187042.0, 5025.8], [51864.0, 100905.0, 182588.0, 4951.4]];
        let Some(got) = on_the_card(sums, Some([1.0, 0.5, 0.2, 1.0]), 1) else { return };
        assert_eq!(got, sums);
        for mean in [None, Some([0.0; 4]), Some([0.0, 0.0, 0.0, 1.0]), Some([f32::NAN, 1.0, 1.0, 1.0])] {
            assert_eq!(on_the_card(LEFT, mean, 3).unwrap(), LEFT, "{mean:?}");
        }
    }
}

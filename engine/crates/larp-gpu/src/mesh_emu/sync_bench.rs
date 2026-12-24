//! What the waits between the phases of a batch of emulated mesh draws cost, on the host's own
//! card: batches of the shape the game's have, made here, under each way of ordering them.
//!
//! `cargo test --release -p larp-gpu --lib mesh_batch_sync_costs -- --ignored --nocapture`

use super::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, PCSTR};

const MESH: &str = r#"
cbuffer C : register(b0) { uint base; uint px; uint pad0; uint pad1; };
RWByteAddressBuffer o : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 g : SV_GroupID, uint l : SV_GroupIndex) {
    uint at = g.x * 2304u;
    o.Store(at + l * 4u, l | ((l + 1u) & 63u) << 10 | ((l + 2u) & 63u) << 20);
    uint n = base * 97u + g.x * 31u;
    float2 c = float2((n * 7u) % 1920u, (n * 13u) % 1200u) / float2(960, 600) - 1.0;
    float2 q = c + float2(l % 8u, l / 8u) * float(px) / float2(960, 600);
    float4 v = float4(q, 0.5, 1);
    [unroll] for (uint k = 0; k < 2u; ++k) o.Store4(at + 256u + l * 32u + k * 16u, asuint(k == 0u ? v : v.yxzw));
}
"#;
const PREP: &str = r#"
cbuffer C : register(b0) { uint first; uint count; uint pad0; uint pad1; };
ByteAddressBuffer a : register(t0);
RWByteAddressBuffer o : register(u0);
[numthreads(64, 1, 1)]
void main(uint l : SV_GroupIndex) {
    if (l >= count) return;
    uint n = min(a.Load((first + l) % 16u * 4u), 64u);
    o.Store3(l * 64u, uint3(n, 1, 1));
    o.Store4(l * 64u + 16u, uint4(n * 192u, 1, 0, 0));
}
"#;
/// Records of every draw at its own place, their outputs one behind another.
const PLACE: &str = r#"
cbuffer C : register(b0) { uint first; uint count; uint run; uint slice; uint2 out_va; };
ByteAddressBuffer a : register(t0);
RWByteAddressBuffer o : register(u0);
[numthreads(1, 1, 1)]
void main() {
    uint used = 0;
    for (uint i = 0; i < count; ++i) {
        uint n = min(a.Load((first + i) % 16u * 4u), 64u);
        uint lo = out_va.x + used;
        uint2 va = uint2(lo, out_va.y + (lo < out_va.x ? 1u : 0u));
        used += (n * 2304u + 255u) & ~255u;
        o.Store4(i * 24u, uint4(first + i, va, n));
        o.Store2(i * 24u + 16u, uint2(1, 1));
        o.Store4(4096u + i * 24u, uint4(va, n * 192u, 1));
        o.Store2(4096u + i * 24u + 16u, uint2(0, 0));
    }
}
"#;
/// Records of the draws with groups, packed in order; a run's count at 8192 + 8 * its first.
const PACK: &str = r#"
cbuffer C : register(b0) { uint first; uint count; uint run; uint slice; uint2 out_va; };
ByteAddressBuffer a : register(t0);
RWByteAddressBuffer o : register(u0);
[numthreads(1, 1, 1)]
void main(uint3 id : SV_GroupID) {
    uint from = id.x * run, k = 0;
    for (uint i = from; i < min(from + run, count); ++i) {
        uint n = min(a.Load((first + i) % 16u * 4u), 64u);
        if (n == 0u) continue;
        uint lo = out_va.x + i * slice;
        uint2 va = uint2(lo, out_va.y + (lo < out_va.x ? 1u : 0u));
        uint at = (from + k) * 24u;
        o.Store4(at, uint4(first + i, va, n));
        o.Store2(at + 16u, uint2(1, 1));
        o.Store4(4096u + at, uint4(va, n * 192u, 1));
        o.Store2(4096u + at + 16u, uint2(0, 0));
        ++k;
    }
    o.Store(8192u + from * 8u, k);
}
"#;
const DRAW: &str = r#"
ByteAddressBuffer m : register(t0);
struct V { float4 p : SV_Position; float4 a : A; };
V vs(uint id : SV_VertexID) {
    uint t = id / 3u, g = t / 64u, k = t & 63u;
    uint i = (m.Load(g * 2304u + k * 4u) >> ((id - t * 3u) * 10u)) & 511u;
    uint at = g * 2304u + 256u + i * 32u;
    V v; v.p = asfloat(m.Load4(at)); v.a = asfloat(m.Load4(at + 16u)); return v;
}
float4 ps(V v) : SV_Target { float4 a = v.a; [loop] for (uint i = 0; i < 40u; ++i) a = sin(a * 1.7 + a.yzwx); return a; }
"#;

fn compiled(source: &str, entry: PCSTR, target: PCSTR) -> ID3DBlob {
    let (mut code, mut errors) = (None, None);
    // SAFETY: a source of ours.
    let done = unsafe {
        D3DCompile(source.as_ptr().cast(), source.len(), None, None, None, entry, target, 0, 0, &mut code, Some(&mut errors))
    };
    done.unwrap_or_else(|e| {
        // SAFETY: the compiler's text.
        let text = errors.map(|b| unsafe { std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()) }.to_vec());
        panic!("{e}: {}", String::from_utf8_lossy(&text.unwrap_or_default()))
    });
    code.unwrap()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    /// As max37: a wait for all unordered writes, then three rounds of legacy transitions.
    Legacy,
    /// The same without the first wait.
    LegacyNoWait,
    /// Waits that name the stages.
    Staged,
    /// `Staged`, a batch's draws beside the next batch's mesh programs.
    Piped,
    /// `Piped` with legacy transitions, all of a batch's in one call.
    LegacyPiped,
    /// `LegacyNoWait`, the arguments of a whole batch from one dispatch.
    OnePrep,
    /// `LegacyPiped` and `OnePrep`.
    PipedOnePrep,
    /// `OnePrep`, and nothing recorded for draws without groups (what is left if they cost nothing).
    NoEmpty,
    /// The mesh programs run on the title's own counts, beside the pass that makes the draws'.
    TitleArgs,
    /// `TitleArgs`, a batch's draws beside the next batch's.
    PipedTitleArgs,
    /// Runs of eight draws of one pipeline in one indirect call each, those without groups left out.
    Merged8,
    /// The whole batch in one.
    MergedAll,
    /// One indirect call a draw, the address of its output in the record: the card places the
    /// outputs of a batch one behind another.
    CardPlaced,
    /// `CardPlaced`, a batch's draws beside the next one's mesh programs and the setup of the one after.
    PipedCardPlaced,
}

fn staged(list: &ID3D12GraphicsCommandList7, sync: [u32; 2], access: [u32; 2]) {
    let b = [D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC(sync[0] as i32),
        SyncAfter: D3D12_BARRIER_SYNC(sync[1] as i32),
        AccessBefore: D3D12_BARRIER_ACCESS(access[0] as i32),
        AccessAfter: D3D12_BARRIER_ACCESS(access[1] as i32),
    }];
    let group = D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE_GLOBAL,
        NumBarriers: 1,
        Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: b.as_ptr() },
    };
    // SAFETY: an open list; the barrier lives through the call.
    unsafe { list.Barrier(&[group]) };
}

#[test]
#[ignore = "a measurement on the host's card"]
fn mesh_batch_sync_costs() {
    const CS: u32 = 0x80;
    const VS: u32 = 0x8;
    const IND: u32 = 0x800;
    const UAV: u32 = 0x10;
    const SRV: u32 = 0x80;
    const ARG: u32 = 0x200;
    let Some(h) = host() else { return };
    let bufs = buffers().unwrap();
    let (cs_root, cs_pso) = create_compact_pipeline(&h.device, MESH, 4).unwrap();
    let (one_root, one_pso) = create_compact_pipeline(&h.device, PREP, 4).unwrap();
    let (place_root, place_pso) = create_compact_pipeline(&h.device, PLACE, 6).unwrap();
    let (pack_root, pack_pso) = create_compact_pipeline(&h.device, PACK, 6).unwrap();
    let (vs, ps) = (compiled(DRAW, s!("vs"), s!("vs_5_1")), compiled(DRAW, s!("ps"), s!("ps_5_1")));
    let param = [D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
        Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 } },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_VERTEX,
    }];
    // SAFETY (the whole test): objects of the host's device, alive until the card is done with them.
    unsafe {
        let mut blob = None;
        D3D12SerializeRootSignature(
            &D3D12_ROOT_SIGNATURE_DESC { NumParameters: 1, pParameters: param.as_ptr(), ..Default::default() },
            D3D_ROOT_SIGNATURE_VERSION_1_0, &mut blob, None,
        ).unwrap();
        let blob: ID3DBlob = blob.unwrap();
        let bytes = |b: &ID3DBlob| std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize());
        let gfx_root: ID3D12RootSignature = h.device.CreateRootSignature(0, bytes(&blob)).unwrap();
        let code = |b: &ID3DBlob| D3D12_SHADER_BYTECODE { pShaderBytecode: b.GetBufferPointer(), BytecodeLength: b.GetBufferSize() };
        let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::ManuallyDrop::new(Some(gfx_root.clone())),
            VS: code(&vs),
            PS: code(&ps),
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        desc.RTVFormats[0] = DXGI_FORMAT_R8G8B8A8_UNORM;
        desc.BlendState.RenderTarget[0].RenderTargetWriteMask = 15;
        let gfx_pso: ID3D12PipelineState = h.device.CreateGraphicsPipelineState(&desc).unwrap();
        let mut target: Option<ID3D12Resource> = None;
        h.device.CreateCommittedResource(
            &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() }, D3D12_HEAP_FLAG_NONE,
            &D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D, Width: 1920, Height: 1200, DepthOrArraySize: 1, MipLevels: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, ..Default::default()
            },
            D3D12_RESOURCE_STATE_RENDER_TARGET, None, &mut target,
        ).unwrap();
        let target = target.unwrap();
        let rtvs: ID3D12DescriptorHeap = h.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default()
        }).unwrap();
        let rtv = rtvs.GetCPUDescriptorHandleForHeapStart();
        h.device.CreateRenderTargetView(&target, None, rtv);
        let (args, data) = h.upload_buffer(crate::hostmem::Pool::Upload, 256).unwrap();
        // One draw in three has groups.
        for i in 0..16usize { data.cast::<u32>().add(i).write(if i % 3 == 0 { 6 } else { 0 }); }
        for i in 0..16usize { data.cast::<[u32; 3]>().add(i + 5).write([if i % 3 == 0 { 6 } else { 0 }, 1, 1]); }
        let args_va = args.GetGPUVirtualAddress();

        let signature = |root: &ID3D12RootSignature, args: &[D3D12_INDIRECT_ARGUMENT_DESC]| {
            let mut made: Option<ID3D12CommandSignature> = None;
            h.device.CreateCommandSignature(&D3D12_COMMAND_SIGNATURE_DESC {
                ByteStride: 24, NumArgumentDescs: args.len() as u32, pArgumentDescs: args.as_ptr(), NodeMask: 0,
            }, root, &mut made).unwrap();
            made.unwrap()
        };
        let plain = |kind| D3D12_INDIRECT_ARGUMENT_DESC { Type: kind, ..Default::default() };
        let mesh_sig = signature(&cs_root, &[
            D3D12_INDIRECT_ARGUMENT_DESC {
                Type: D3D12_INDIRECT_ARGUMENT_TYPE_CONSTANT,
                Anonymous: D3D12_INDIRECT_ARGUMENT_DESC_0 { Constant: D3D12_INDIRECT_ARGUMENT_DESC_0_1 { RootParameterIndex: 0, DestOffsetIn32BitValues: 0, Num32BitValuesToSet: 1 } },
            },
            D3D12_INDIRECT_ARGUMENT_DESC {
                Type: D3D12_INDIRECT_ARGUMENT_TYPE_UNORDERED_ACCESS_VIEW,
                Anonymous: D3D12_INDIRECT_ARGUMENT_DESC_0 { UnorderedAccessView: D3D12_INDIRECT_ARGUMENT_DESC_0_4 { RootParameterIndex: 2 } },
            },
            plain(D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH),
        ]);
        let draw_sig = signature(&gfx_root, &[
            D3D12_INDIRECT_ARGUMENT_DESC {
                Type: D3D12_INDIRECT_ARGUMENT_TYPE_SHADER_RESOURCE_VIEW,
                Anonymous: D3D12_INDIRECT_ARGUMENT_DESC_0 { ShaderResourceView: D3D12_INDIRECT_ARGUMENT_DESC_0_3 { RootParameterIndex: 0 } },
            },
            plain(D3D12_INDIRECT_ARGUMENT_TYPE_DRAW),
        ]);
        let packed: Vec<ID3D12Resource> = (0..bufs.arena_count()).map(|_| h.uav_buffer_now(16384).unwrap()).collect();

        let queue: ID3D12CommandQueue = h.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
        let fence: ID3D12Fence = h.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let mut stamps: Option<ID3D12QueryHeap> = None;
        h.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut stamps).unwrap();
        let stamps = stamps.unwrap();
        let back = h.read_back_buffer(crate::hostmem::Pool::ReadBack, 16).unwrap();
        let mut sent = 0;
        let mut run = |way: Way, size: usize, draws: usize, px: u32| -> f64 {
            let alloc: ID3D12CommandAllocator = h.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let l: ID3D12GraphicsCommandList = h.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).unwrap();
            let l7: ID3D12GraphicsCommandList7 = l.cast().unwrap();
            l.RSSetViewports(&[D3D12_VIEWPORT { Width: 1920.0, Height: 1200.0, MaxDepth: 1.0, ..Default::default() }]);
            l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { right: 1920, bottom: 1200, ..Default::default() }]);
            l.OMSetRenderTargets(1, Some(&rtv), false, None);
            l.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0);
            let batches = draws / size;
            let slice = bufs.arena_bytes / 64 / 256 * 256;
            let legacy = !matches!(way, Way::Staged | Way::Piped);
            let one = matches!(way, Way::OnePrep | Way::PipedOnePrep | Way::NoEmpty);
            let there = |b: usize, i: usize| way != Way::NoEmpty || (b * size + i) % 16 % 3 == 0;
            if legacy { transition(&l, &bufs.hwm_gpu, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_UNORDERED_ACCESS); }
            let prep = |b: usize| {
                let a = bufs.arena(b % bufs.arena_count());
                if one {
                    l.SetComputeRootSignature(&one_root);
                    l.SetPipelineState(&one_pso);
                    let c = [(b * size) as u32, size as u32, 0, 0];
                    l.SetComputeRoot32BitConstants(0, 4, c.as_ptr().cast(), 0);
                    l.SetComputeRootShaderResourceView(1, args_va);
                    l.SetComputeRootUnorderedAccessView(2, a.indirect_va);
                    l.Dispatch(1, 1, 1);
                    return;
                }
                l.SetComputeRootSignature(&bufs.prep_fast_root);
                l.SetPipelineState(&bufs.prep_fast_pso);
                l.SetComputeRootUnorderedAccessView(3, bufs.hwm_gpu_va);
                l.SetComputeRootShaderResourceView(1, args_va);
                for i in 0..size {
                    let c = [64u32, 64, ((b * size + i) % 16 * 4) as u32, 0, 1];
                    l.SetComputeRoot32BitConstants(0, 5, c.as_ptr().cast(), 0);
                    l.SetComputeRootUnorderedAccessView(2, a.indirect_va + i as u64 * ARENA_INDIRECT_STRIDE);
                    l.Dispatch(1, 1, 1);
                }
            };
            let titled = matches!(way, Way::TitleArgs | Way::PipedTitleArgs);
            let mesh = |b: usize| {
                let a = bufs.arena(b % bufs.arena_count());
                l.SetComputeRootSignature(&cs_root);
                l.SetPipelineState(&cs_pso);
                l.SetComputeRootShaderResourceView(1, args_va);
                for i in (0..size).filter(|&i| there(b, i)) {
                    let c = [(b * size + i) as u32, px, 0, 0];
                    l.SetComputeRoot32BitConstants(0, 4, c.as_ptr().cast(), 0);
                    l.SetComputeRootUnorderedAccessView(2, a.output_va + i as u64 * slice);
                    if titled {
                        l.ExecuteIndirect(&bufs.dispatch_sig, 1, &args, ((b * size + i) % 16 + 5) as u64 * 12, None, 0);
                    } else {
                        l.ExecuteIndirect(&bufs.dispatch_sig, 1, &a.indirect, i as u64 * ARENA_INDIRECT_STRIDE, None, 0);
                    }
                }
            };
            let draw = |b: usize| {
                let a = bufs.arena(b % bufs.arena_count());
                l.SetGraphicsRootSignature(&gfx_root);
                l.SetPipelineState(&gfx_pso);
                for i in (0..size).filter(|&i| there(b, i)) {
                    l.SetGraphicsRootShaderResourceView(0, a.output_va + i as u64 * slice);
                    l.ExecuteIndirect(&bufs.draw_sig, 1, &a.indirect, i as u64 * ARENA_INDIRECT_STRIDE + INDIRECT_DRAW_OFFSET, None, 0);
                }
            };
            let written = || staged(&l7, [CS, VS | IND], [UAV, SRV | ARG]);
            let reuse = || staged(&l7, [VS | IND, CS], [SRV | ARG, UAV]);
            if way == Way::Piped { prep(0); staged(&l7, [CS, IND], [UAV, ARG]); mesh(0); }
            for b in 0..batches {
                let a = bufs.arena(b % bufs.arena_count());
                let first = b < bufs.arena_count();
                match way {
                    Way::Legacy | Way::LegacyNoWait | Way::OnePrep | Way::NoEmpty => {
                        let (ind, out) = if first { (D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COMMON) }
                            else { (D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE) };
                        transition(&l, &a.indirect, ind, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                        if way == Way::Legacy { uav_barrier_all(&l); }
                        prep(b);
                        transitions(&l, &[
                            (&a.indirect, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT),
                            (&a.output, out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
                        ]);
                        mesh(b);
                        transition(&l, &a.output, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
                        draw(b);
                    }
                    Way::Staged => {
                        reuse();
                        prep(b);
                        staged(&l7, [CS, IND], [UAV, ARG]);
                        mesh(b);
                        written();
                        draw(b);
                    }
                    Way::CardPlaced | Way::PipedCardPlaced => {
                        let (uav, ind, srv) = (D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
                        let n = bufs.arena_count();
                        let was = |b: usize, used| if b < n { D3D12_RESOURCE_STATE_COMMON } else { used };
                        let place = |b: usize| {
                            let va = bufs.arena(b % n).output_va;
                            l.SetComputeRootSignature(&place_root);
                            l.SetPipelineState(&place_pso);
                            let c = [(b * size) as u32, size as u32, 0, 0, va as u32, (va >> 32) as u32];
                            l.SetComputeRoot32BitConstants(0, 6, c.as_ptr().cast(), 0);
                            l.SetComputeRootShaderResourceView(1, args_va);
                            l.SetComputeRootUnorderedAccessView(2, packed[b % n].GetGPUVirtualAddress());
                            l.Dispatch(1, 1, 1);
                        };
                        let mesh = |b: usize| {
                            l.SetComputeRootSignature(&cs_root);
                            l.SetPipelineState(&cs_pso);
                            l.SetComputeRootShaderResourceView(1, args_va);
                            l.SetComputeRoot32BitConstants(0, 4, [0, px, 0, 0].as_ptr().cast(), 0);
                            for i in 0..size { l.ExecuteIndirect(&mesh_sig, 1, &packed[b % n], i as u64 * 24, None, 0); }
                        };
                        let draw = |b: usize| {
                            l.SetGraphicsRootSignature(&gfx_root);
                            l.SetPipelineState(&gfx_pso);
                            for i in 0..size { l.ExecuteIndirect(&draw_sig, 1, &packed[b % n], 4096 + i as u64 * 24, None, 0); }
                        };
                        let out = |b: usize| &bufs.arena(b % n).output;
                        if way == Way::CardPlaced {
                            transitions(&l, &[(&packed[b % n], was(b, ind), uav)]);
                            place(b);
                            transitions(&l, &[(&packed[b % n], uav, ind), (out(b), was(b, srv), uav)]);
                            mesh(b);
                            transition(&l, out(b), uav, srv);
                            draw(b);
                        } else {
                            if b == 0 {
                                transitions(&l, &[(&packed[0], was(0, ind), uav), (&packed[1], was(1, ind), uav)]);
                                place(0);
                                transitions(&l, &[(&packed[0], uav, ind), (out(0), was(0, srv), uav)]);
                                mesh(0);
                                place(1);
                            }
                            let mut all = vec![(out(b), uav, srv)];
                            if b + 1 < batches { all.extend([(&packed[(b + 1) % n], uav, ind), (out(b + 1), was(b + 1, srv), uav)]); }
                            if b + 2 < batches { all.push((&packed[(b + 2) % n], was(b + 2, ind), uav)); }
                            transitions(&l, &all);
                            draw(b);
                            if b + 1 < batches { mesh(b + 1); }
                            if b + 2 < batches { place(b + 2); }
                        }
                    }
                    Way::Merged8 | Way::MergedAll => {
                        let run = if way == Way::Merged8 { 8 } else { size };
                        let k = b % bufs.arena_count();
                        let (pack, out) = (&packed[k], &bufs.arena(k).output);
                        let (uav, ind, srv) = (D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
                        let first = b < bufs.arena_count();
                        let was = |used| if first { D3D12_RESOURCE_STATE_COMMON } else { used };
                        transitions(&l, &[(pack, was(ind), uav)]);
                        let va = bufs.arena(k).output_va;
                        l.SetComputeRootSignature(&pack_root);
                        l.SetPipelineState(&pack_pso);
                        let c = [(b * size) as u32, size as u32, run as u32, slice as u32, va as u32, (va >> 32) as u32];
                        l.SetComputeRoot32BitConstants(0, 6, c.as_ptr().cast(), 0);
                        l.SetComputeRootShaderResourceView(1, args_va);
                        l.SetComputeRootUnorderedAccessView(2, pack.GetGPUVirtualAddress());
                        l.Dispatch(size.div_ceil(run) as u32, 1, 1);
                        transitions(&l, &[(pack, uav, ind), (out, was(srv), uav)]);
                        l.SetComputeRootSignature(&cs_root);
                        l.SetPipelineState(&cs_pso);
                        l.SetComputeRootShaderResourceView(1, args_va);
                        l.SetComputeRoot32BitConstants(0, 4, [0, px, 0, 0].as_ptr().cast(), 0);
                        for i in (0..size).step_by(run) {
                            l.ExecuteIndirect(&mesh_sig, run.min(size - i) as u32, pack, i as u64 * 24, pack, 8192 + i as u64 * 8);
                        }
                        transition(&l, out, uav, srv);
                        l.SetGraphicsRootSignature(&gfx_root);
                        l.SetPipelineState(&gfx_pso);
                        for i in (0..size).step_by(run) {
                            l.ExecuteIndirect(&draw_sig, run.min(size - i) as u32, pack, 4096 + i as u64 * 24, pack, 8192 + i as u64 * 8);
                        }
                    }
                    Way::TitleArgs | Way::PipedTitleArgs => {
                        let arena = |b: usize| bufs.arena(b % bufs.arena_count());
                        let was = |b: usize, used| if b < bufs.arena_count() { D3D12_RESOURCE_STATE_COMMON } else { used };
                        let (uav, ind, srv) = (D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
                        let piped = way == Way::PipedTitleArgs;
                        if !piped || b == 0 {
                            transitions(&l, &[(&arena(b).indirect, was(b, ind), uav), (&arena(b).output, was(b, srv), uav)]);
                            prep(b);
                            mesh(b);
                        }
                        let mut all = vec![(&arena(b).indirect, uav, ind), (&arena(b).output, uav, srv)];
                        let next = piped && b + 1 < batches;
                        if next { all.extend([(&arena(b + 1).indirect, was(b + 1, ind), uav), (&arena(b + 1).output, was(b + 1, srv), uav)]); }
                        transitions(&l, &all);
                        draw(b);
                        if next { prep(b + 1); mesh(b + 1); }
                    }
                    Way::LegacyPiped | Way::PipedOnePrep => {
                        let arena = |b: usize| bufs.arena(b % bufs.arena_count());
                        let was = |b: usize, used| if b < bufs.arena_count() { D3D12_RESOURCE_STATE_COMMON } else { used };
                        let (uav, ind, srv) = (D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
                        if b == 0 {
                            transitions(&l, &[(&arena(0).indirect, was(0, ind), uav), (&arena(1).indirect, was(1, ind), uav)]);
                            prep(0);
                            transitions(&l, &[(&arena(0).indirect, uav, ind), (&arena(0).output, was(0, srv), uav)]);
                            mesh(0);
                            prep(1);
                        }
                        // One wait a batch: `b` is drawn while `b + 1` is worked out and `b + 2` prepared.
                        let mut all = vec![(&arena(b).output, uav, srv)];
                        if b + 1 < batches { all.extend([(&arena(b + 1).indirect, uav, ind), (&arena(b + 1).output, was(b + 1, srv), uav)]); }
                        if b + 2 < batches { all.push((&arena(b + 2).indirect, was(b + 2, ind), uav)); }
                        transitions(&l, &all);
                        draw(b);
                        if b + 1 < batches { mesh(b + 1); }
                        if b + 2 < batches { prep(b + 2); }
                    }
                    Way::Piped => {
                        // Behind it: the mesh programs of `b` and the arguments of `b + 1`.
                        if b + 1 < batches { reuse(); prep(b + 1); }
                        written();
                        draw(b);
                        if b + 1 < batches { mesh(b + 1); }
                    }
                }
            }
            if matches!(way, Way::Merged8 | Way::MergedAll | Way::CardPlaced | Way::PipedCardPlaced) {
                for i in 0..bufs.arena_count().min(batches) {
                    transition(&l, &packed[i], D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT, D3D12_RESOURCE_STATE_COMMON);
                    transition(&l, &bufs.arena(i).output, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COMMON);
                }
            } else if legacy {
                for i in 0..bufs.arena_count().min(batches) {
                    let a = bufs.arena(i);
                    transitions(&l, &[
                        (&a.indirect, D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT, D3D12_RESOURCE_STATE_COMMON),
                        (&a.output, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COMMON),
                    ]);
                }
                transition(&l, &bufs.hwm_gpu, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON);
            }
            l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 1);
            l.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &back, 0);
            l.Close().unwrap();
            queue.ExecuteCommandLists(&[Some(l.cast().unwrap())]);
            sent += 1;
            queue.Signal(&fence, sent).unwrap();
            while fence.GetCompletedValue() < sent {
                h.device.GetDeviceRemovedReason().unwrap();
                std::thread::yield_now();
            }
            let mut p = std::ptr::null_mut();
            back.Map(0, None, Some(&mut p)).unwrap();
            let t = std::slice::from_raw_parts(p.cast::<u64>(), 2);
            let ms = (t[1] - t[0]) as f64 * 1e3 / queue.GetTimestampFrequency().unwrap() as f64;
            back.Unmap(0, None);
            ms
        };
        let ways = [Way::Legacy, Way::LegacyNoWait, Way::Staged, Way::Piped, Way::LegacyPiped, Way::OnePrep, Way::PipedOnePrep, Way::NoEmpty, Way::TitleArgs, Way::PipedTitleArgs, Way::Merged8, Way::MergedAll, Way::CardPlaced, Way::PipedCardPlaced];
        for px in [1u32, 6] {
            for size in [4usize, 14, 28, 64, 128] {
                let mut all = vec![Vec::new(); ways.len()];
                // In turns, so that the card's clock moves all alike; the first round warms up.
                for round in 0..13 {
                    for (w, way) in ways.iter().enumerate() {
                        // The arenas have 64 places for arguments.
                        if size > RING && !matches!(way, Way::CardPlaced | Way::PipedCardPlaced) { continue; }
                        let ms = run(*way, size, 5376, px);
                        if round > 0 { all[w].push(ms); }
                    }
                }
                for (w, t) in all.iter_mut().enumerate().filter(|(_, t)| !t.is_empty()) {
                    t.sort_by(f64::total_cmp);
                    let per = t[t.len() / 2] * 1e3 / (5376 / size) as f64;
                    eprintln!("px {px} batch {size:2} {:14} median {:6.2} ms ({per:5.2} us a batch), {:.2}..{:.2}", format!("{:?}", ways[w]), t[t.len() / 2], t[0], t[t.len() - 1]);
                }
            }
        }
        assert!(h.log_messages().is_none(), "D3D12 debug messages");
    }
}

const POINT_MESH: &str = r#"
cbuffer C : register(b0) { uint draw; uint pad0; uint pad1; uint pad2; };
RWByteAddressBuffer o : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 g : SV_GroupID, uint l : SV_GroupIndex) {
    uint at = g.x * 2304u;
    o.Store(at + l * 4u, l == 0u ? (1u << 10 | 2u << 20) : 0u);
    float2 texel = float2(draw % 64u, draw / 64u + g.x * 16u);
    float2 q = texel + (l == 1u ? float2(2, 0) : l == 2u ? float2(0, 2) : 0.0);
    o.Store4(at + 256u + l * 32u, asuint(float4(q.x / 32.0 - 1.0, 1.0 - q.y / 48.0, 0.5, 1)));
    o.Store4(at + 272u + l * 32u, asuint(float4(draw * 8u + g.x + 1u, 0, 0, 0)));
}
"#;
const POINT_DRAW: &str = r#"
ByteAddressBuffer m : register(t0);
struct V { float4 p : SV_Position; nointerpolation float4 a : A; float2 cut : SV_ClipDistance; };
V vs(uint id : SV_VertexID) {
    uint t = id / 3u, g = t / 64u, k = t & 63u;
    uint i = (m.Load(g * 2304u + k * 4u) >> ((id - t * 3u) * 10u)) & 511u;
    uint at = g * 2304u + 256u + i * 32u;
    V v; v.p = asfloat(m.Load4(at)); v.a = asfloat(m.Load4(at + 16u));
    // The triangle is two texels wide; only its first is drawn.
    float4 o = asfloat(m.Load4(g * 2304u + 256u));
    v.cut = float2(o.x + 1.0 / 32.0 - v.p.x, v.p.y - (o.y - 1.0 / 48.0));
    return v;
}
float4 ps(V v) : SV_Target { return v.a; }
RWTexture2D<uint> stored : register(u0);
float4 ps_stores(V v) : SV_Target { InterlockedAdd(stored[uint2(v.p.xy)], uint(v.a.x)); return v.a; }
"#;

/// Draws through the lists' own queue ([`crate::host::HostList::mesh_emu_push`]): a texel and a
/// value of its own for every group of every draw, so one lost, doubled over or mixed with another
/// shows. The sizes asked make batches go on over several arenas. Two draws of three also store from
/// their pixel program, through a table: each texel's value once.
#[test]
fn batches_over_several_arenas_draw_every_group() {
    const DRAWS: u32 = 1024;
    let Some(h) = host() else { return };
    let bufs = buffers().unwrap();
    let (cs_root, cs_pso) = create_compact_pipeline(&h.device, POINT_MESH, 4).unwrap();
    let (vs, ps) = (compiled(POINT_DRAW, s!("vs"), s!("vs_5_1")), compiled(POINT_DRAW, s!("ps"), s!("ps_5_1")));
    let ps_stores = compiled(POINT_DRAW, s!("ps_stores"), s!("ps_5_1"));
    let range = D3D12_DESCRIPTOR_RANGE { RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV, NumDescriptors: 1, ..Default::default() };
    let param = [D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
        Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 } },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_VERTEX,
    }, D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        Anonymous: D3D12_ROOT_PARAMETER_0 { DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range } },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
    }];
    // SAFETY (the whole test): objects of the host's device, alive until `execute` has waited.
    unsafe {
        let mut blob = None;
        D3D12SerializeRootSignature(
            &D3D12_ROOT_SIGNATURE_DESC { NumParameters: param.len() as u32, pParameters: param.as_ptr(), ..Default::default() },
            D3D_ROOT_SIGNATURE_VERSION_1_0, &mut blob, None,
        ).unwrap();
        let blob: ID3DBlob = blob.unwrap();
        let gfx_root: ID3D12RootSignature = h.device.CreateRootSignature(0,
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())).unwrap();
        let code = |b: &ID3DBlob| D3D12_SHADER_BYTECODE { pShaderBytecode: b.GetBufferPointer(), BytecodeLength: b.GetBufferSize() };
        let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::ManuallyDrop::new(Some(gfx_root.clone())),
            VS: code(&vs),
            PS: code(&ps),
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        desc.RTVFormats[0] = DXGI_FORMAT_R32_FLOAT;
        desc.BlendState.RenderTarget[0].RenderTargetWriteMask = 15;
        let gfx_pso: ID3D12PipelineState = h.device.CreateGraphicsPipelineState(&desc).unwrap();
        desc.PS = code(&ps_stores);
        let gfx_stores: ID3D12PipelineState = h.device.CreateGraphicsPipelineState(&desc).unwrap();
        let mut stored: Option<ID3D12Resource> = None;
        h.device.CreateCommittedResource(
            &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() }, D3D12_HEAP_FLAG_NONE,
            &D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D, Width: 64, Height: 96, DepthOrArraySize: 1, MipLevels: 1,
                Format: DXGI_FORMAT_R32_UINT, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, ..Default::default()
            },
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS, None, &mut stored,
        ).unwrap();
        let stored = stored.unwrap();
        // One the lists bind, and one a clear reads.
        let [table, plain] = [D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, D3D12_DESCRIPTOR_HEAP_FLAG_NONE].map(|flags| {
            let heap: ID3D12DescriptorHeap = h.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 1, Flags: flags, ..Default::default()
            }).unwrap();
            h.device.CreateUnorderedAccessView(&stored, None, None, heap.GetCPUDescriptorHandleForHeapStart());
            heap
        });
        let stores = |i: u32| i % 3 != 0;
        let mut target: Option<ID3D12Resource> = None;
        h.device.CreateCommittedResource(
            &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() }, D3D12_HEAP_FLAG_NONE,
            &D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D, Width: 64, Height: 96, DepthOrArraySize: 1, MipLevels: 1,
                Format: DXGI_FORMAT_R32_FLOAT, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, ..Default::default()
            },
            D3D12_RESOURCE_STATE_RENDER_TARGET, None, &mut target,
        ).unwrap();
        let target = target.unwrap();
        let rtvs: ID3D12DescriptorHeap = h.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default()
        }).unwrap();
        let rtv = rtvs.GetCPUDescriptorHandleForHeapStart();
        h.device.CreateRenderTargetView(&target, None, rtv);
        let (args, data) = h.upload_buffer(crate::hostmem::Pool::Upload, u64::from(DRAWS) * 12).unwrap();
        let groups = |i: u32| i * 7 % 11 % 7;
        let hidden = |i: u32| i % 21 == 20;
        for i in 0..DRAWS { data.cast::<[u32; 3]>().add(i as usize).write([groups(i), 1, 1]); }
        let args_va = args.GetGPUVirtualAddress();
        let mut stamps: Option<ID3D12QueryHeap> = None;
        h.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut stamps).unwrap();
        let stamps = stamps.unwrap();
        let back = h.read_back_buffer(crate::hostmem::Pool::ReadBack, 2 * 96 * 256 + 16).unwrap();
        let mut times = Vec::new();
        // More of them for the times alone (`LARP_TEST_ROUNDS`).
        let rounds = std::env::var("LARP_TEST_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(12u32);
        for round in (0..12u32).cycle().take(rounds as usize) {
            let list = h.new_list().unwrap();
            let l = &list.list;
            l.ClearRenderTargetView(rtv, &[0.0; 4], None);
            l.SetDescriptorHeaps(&[Some(table.clone())]);
            l.ClearUnorderedAccessViewUint(table.GetGPUDescriptorHandleForHeapStart(), plain.GetCPUDescriptorHandleForHeapStart(), &stored, &[0; 4], &[]);
            l.ResourceBarrier(&[crate::host::uav_barrier_for(&stored)]);
            l.RSSetViewports(&[D3D12_VIEWPORT { Width: 64.0, Height: 96.0, MaxDepth: 1.0, ..Default::default() }]);
            l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { right: 64, bottom: 96, ..Default::default() }]);
            l.OMSetRenderTargets(1, Some(&rtv), false, None);
            l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0);
            for i in 0..DRAWS {
                // Now and then something else is recorded in between.
                if i % 200 == 199 {
                    list.flush_mesh_emu();
                    assert!(list.mesh_emu_args_wait());
                    assert_eq!(list.mesh_emu_args_wait(), args_wait_always());
                    list.flush_mesh_emu();
                }
                // Now and then a draw behind an empty scissor, set and taken back between the draws.
                if i % 21 == 20 || i % 21 == 0 && i != 0 {
                    let edge = if hidden(i) { 0 } else { 64 };
                    let rects = vec![windows::Win32::Foundation::RECT { right: edge, bottom: 96, ..Default::default() }];
                    if !list.mesh_emu_defer_om(OmChange::Scissors(rects.clone())) {
                        l.RSSetScissorRects(&rects);
                    }
                }
                let direct = i % 5 == 0 && groups(i) != 0;
                let mut data = InlineList::<u32, 16>::with_zeros(4);
                data.as_mut_slice()[0] = i;
                let mut views = InlineList::<(u32, u8, u64), 8>::new();
                views.push((1, 1, args_va));
                // About 25 draws an arena, and every so often one that takes most of it.
                let share = if i % 97 == 96 { bufs.arena_bytes / 5 * 4 } else { bufs.arena_bytes / 32 + u64::from(i % 9) * (bufs.arena_bytes / 512) };
                let mut pixel = GfxBindings::Zero;
                if stores(i) {
                    let mut views = InlineList::<(u32, u8, u64), 8>::new();
                    views.push((1, 2, table.GetGPUDescriptorHandleForHeapStart().ptr));
                    pixel.push(ResolvedStage { user_data: None, views });
                }
                list.mesh_emu_push(PendingMeshDraw {
                    slot_index: bufs.slot_for(&list).index,
                    arena_index: 0,
                    output_va: 0,
                    output_bytes: (share + round as u64 * 4096).next_multiple_of(ARENA_ALIGN),
                    emu_id: 1,
                    direct_groups: if direct { groups(i) } else { 0 },
                    direct_base: 0,
                    args_base: args_va,
                    args_resource: Some(args.clone()),
                    args_off: i * 12,
                    cap: 64,
                    max_primitives: 64,
                    group_bytes: 2304,
                    cs_pso: cs_pso.clone(),
                    pruned_outputs: false,
                    cs_root: cs_root.clone(),
                    cs_uav_param: 2,
                    cs_base_param: None,
                    cs_map_param: None,
                    cs_binding: ResolvedStage { user_data: Some((0, data)), views },
                    gfx_pso: if stores(i) { &gfx_stores } else { &gfx_pso }.clone(),
                    indexed_pso: None,
                    max_vertices: 64,
                    indexed_guard: None,
                    fused_index_param: None,
                    gfx_root: gfx_root.clone(),
                    gfx_srv_param: 0,
                    gfx_bindings: pixel,
                    pre_om: Vec::new(),
                    dred_label: None,
                    profile_label: None,
                });
            }
            list.flush_mesh_emu();
            l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 1);
            l.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &back, 2 * 96 * 256);
            for (n, (texture, state, format)) in [
                (&target, D3D12_RESOURCE_STATE_RENDER_TARGET, DXGI_FORMAT_R32_FLOAT),
                (&stored, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, DXGI_FORMAT_R32_UINT),
            ].into_iter().enumerate() {
                transition(l, texture, state, D3D12_RESOURCE_STATE_COPY_SOURCE);
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::ManuallyDrop::new(Some(texture.clone())),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    ..Default::default()
                };
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::ManuallyDrop::new(Some(back.clone())),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: n as u64 * 96 * 256,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: 64, Height: 96, Depth: 1, RowPitch: 256 },
                    } },
                };
                l.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                let _ = (std::mem::ManuallyDrop::into_inner(from.pResource), std::mem::ManuallyDrop::into_inner(to.pResource));
                transition(l, texture, D3D12_RESOURCE_STATE_COPY_SOURCE, state);
            }
            list.note_gpu_work();
            list.close();
            h.execute(&[&list]);
            let mut p = std::ptr::null_mut();
            back.Map(0, None, Some(&mut p)).unwrap();
            let seen = std::slice::from_raw_parts(p.cast::<f32>(), 64 * 96);
            let kept = std::slice::from_raw_parts(p.cast::<u8>().add(96 * 256).cast::<u32>(), 64 * 96);
            for i in 0..DRAWS {
                for g in 0..6 {
                    let want = if g < groups(i) && !hidden(i) { i * 8 + g + 1 } else { 0 };
                    assert_eq!(seen[((i / 64 + g * 16) * 64 + i % 64) as usize], want as f32, "round {round}, draw {i}, group {g}");
                    let want = if stores(i) { want } else { 0 };
                    assert_eq!(kept[((i / 64 + g * 16) * 64 + i % 64) as usize], want, "round {round}, draw {i}, group {g}: stored");
                }
            }
            let ticks = std::slice::from_raw_parts(p.cast::<u8>().add(2 * 96 * 256).cast::<u64>(), 2);
            times.push(ticks[1] - ticks[0]);
            back.Unmap(0, None);
            list.release();
        }
        times.sort_unstable();
        let flushes = (STAT_FLUSHES.load(Ordering::Relaxed), STAT_ARENA_OVERFLOW.load(Ordering::Relaxed), STAT_ARENA_SPANS.load(Ordering::Relaxed), STAT_GLOBAL_BARRIERS.load(Ordering::Relaxed));
        eprintln!("1024 draws: median {} ticks, fastest tenth {}; (batches, cut by a full arena, gone on, waits) in all {flushes:?}", times[times.len() / 2], times[times.len() / 10]);
        if arena_span_enabled() && bufs.arena_count() > 1 { assert!(flushes.2 > 0); }
        assert!(h.log_messages().is_none(), "D3D12 debug messages");
    }
}

/// Groups of 128 places for vertices and triangles, `fill` of the triangles there: a strip grid of
/// small ones. `u1`: the same as an index buffer (vertex 0 for a place left empty).
const FILL_MESH: &str = r#"
cbuffer C : register(b0) { uint fill; uint px; uint stride; uint pad; };
RWByteAddressBuffer o : register(u0);
[numthreads(128, 1, 1)]
void main(uint3 g : SV_GroupID, uint l : SV_GroupIndex) {
    uint at = g.x * stride;
    uint q = l / 2u, r = q / 8u, c = q % 7u;
    uint a = r * 8u + c;
    uint3 t = (l & 1u) ? uint3(a + 1u, a + 9u, a + 8u) : uint3(a, a + 1u, a + 8u);
    bool there = l < fill && r < 15u;
    o.Store(at + l * 4u, there ? (t.x | t.y << 10 | t.z << 20) : 0x80000000u);
    uint ib = 33554432u + (g.x * 128u + l) * 12u;
    uint b = g.x * 128u + 1u;
    o.Store3(ib, there ? b + t : uint3(0, 0, 0));
    uint n = g.x * 97u;
    float2 p = float2((n * 7u) % 1900u, (n * 13u) % 1100u) + float2(l % 8u, l / 8u) * float(px);
    o.Store4(at + 512u + l * (stride - 512u) / 128u, asuint(float4(p.x / 960.0 - 1.0, 1.0 - p.y / 540.0, 0.5 + float(g.x & 1023u) * 1e-5, 1)));
}
"#;

/// What the draws of the emulation cost by how the vertices are fetched (a depth pass, as the
/// shadows' and the first one).
#[test]
#[ignore = "a measurement on the host's card"]
fn mesh_raster_costs() {
    let Some(h) = host() else { return };
    let _ = buffers().unwrap();
    const GROUPS: u32 = 4096;
    let layout = |vertex_dwords| larp_shader::emit::MeshEmu {
        threads: 128, max_vertices: 128, max_primitives: 128, vertex_dwords, prim_dwords: 0, reads_group_id: false,
        vertex_outputs: vec![larp_shader::emit::MeshOutput {
            name: "SV_Position".into(), index: 0, kind: 3, comp: 9, interp: 4, row: Some(0), col: 0, cols: 4, dword_offset: 0,
        }],
        prim_outputs: vec![],
    };
    let emu = layout(8);
    let (cs_root, cs_pso) = create_compact_pipeline(&h.device, FILL_MESH, 4).unwrap();
    // SAFETY (the whole test): objects of the host's device, alive until `execute` has waited; no
    // other test runs beside a measurement.
    unsafe {
        std::env::set_var("LARP_MESH_EMU_GUARD_POS", "1");
        let guarded = larp_shader::emit::unpack_vertex_shader(&emu, None).unwrap();
        let indexed = larp_shader::emit::unpack_vertex_shader_indexed(&emu, None).unwrap();
        std::env::set_var("LARP_MESH_EMU_GUARD_POS", "0");
        let plain = larp_shader::emit::unpack_vertex_shader(&emu, None).unwrap();
        std::env::remove_var("LARP_MESH_EMU_GUARD_POS");
        let param = [D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
            Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: larp_shader::emit::MESH_EMU_SPACE } },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_VERTEX,
        }];
        let mut blob = None;
        D3D12SerializeRootSignature(
            &D3D12_ROOT_SIGNATURE_DESC { NumParameters: 1, pParameters: param.as_ptr(), ..Default::default() },
            D3D_ROOT_SIGNATURE_VERSION_1_0, &mut blob, None,
        ).unwrap();
        let blob: ID3DBlob = blob.unwrap();
        let root: ID3D12RootSignature = h.device.CreateRootSignature(0,
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())).unwrap();
        let pso = |vs: &[u8]| -> ID3D12PipelineState {
            h.device.CreateGraphicsPipelineState(&D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
                VS: D3D12_SHADER_BYTECODE { pShaderBytecode: vs.as_ptr().cast(), BytecodeLength: vs.len() },
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, DepthClipEnable: true.into(), ..Default::default() },
                DepthStencilState: D3D12_DEPTH_STENCIL_DESC { DepthEnable: true.into(), DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL, DepthFunc: D3D12_COMPARISON_FUNC_LESS_EQUAL, ..Default::default() },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                DSVFormat: DXGI_FORMAT_D32_FLOAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            }).unwrap()
        };
        let psos = [("guarded (as now)", pso(&guarded), false), ("no guard", pso(&plain), false), ("indices", pso(&indexed), true)];
        let mut depth: Option<ID3D12Resource> = None;
        h.device.CreateCommittedResource(
            &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() }, D3D12_HEAP_FLAG_NONE,
            &D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D, Width: 1920, Height: 1080, DepthOrArraySize: 1, MipLevels: 1,
                Format: DXGI_FORMAT_D32_FLOAT, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, ..Default::default()
            },
            D3D12_RESOURCE_STATE_DEPTH_WRITE, None, &mut depth,
        ).unwrap();
        let depth = depth.unwrap();
        let heap: ID3D12DescriptorHeap = h.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_DSV, NumDescriptors: 1, ..Default::default() }).unwrap();
        let dsv = heap.GetCPUDescriptorHandleForHeapStart();
        h.device.CreateDepthStencilView(&depth, None, dsv);
        let data = h.uav_buffer_now(48 << 20).unwrap();
        assert!(u64::from(GROUPS * emu.group_bytes()) <= 32 << 20);
        let mut stamps: Option<ID3D12QueryHeap> = None;
        h.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 4, NodeMask: 0 }, &mut stamps).unwrap();
        let stamps = stamps.unwrap();
        let back = h.read_back_buffer(crate::hostmem::Pool::ReadBack, 32).unwrap();
        for px in [0.5f32, 2.0] {
            for fill in [32u32, 80, 120] {
                let mut times = vec![Vec::new(); psos.len()];
                for round in 0..15 {
                    let list = h.new_list().unwrap();
                    let l = &list.list;
                    transition(l, &data, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                    l.SetComputeRootSignature(&cs_root);
                    l.SetPipelineState(&cs_pso);
                    let c = [fill, px.max(1.0) as u32, emu.group_bytes(), 0];
                    l.SetComputeRoot32BitConstants(0, 4, c.as_ptr().cast(), 0);
                    l.SetComputeRootUnorderedAccessView(2, data.GetGPUVirtualAddress());
                    l.Dispatch(GROUPS, 1, 1);
                    transition(l, &data, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_INDEX_BUFFER);
                    l.RSSetViewports(&[D3D12_VIEWPORT { Width: 1920.0 * px.min(1.0), Height: 1080.0 * px.min(1.0), MaxDepth: 1.0, ..Default::default() }]);
                    l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { right: 1920, bottom: 1080, ..Default::default() }]);
                    l.OMSetRenderTargets(0, None, false, Some(&dsv));
                    l.SetGraphicsRootSignature(&root);
                    l.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                    l.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW { BufferLocation: data.GetGPUVirtualAddress() + (32 << 20), SizeInBytes: GROUPS * 128 * 12, Format: DXGI_FORMAT_R32_UINT }));
                    for (i, (_, pso, indexed)) in psos.iter().enumerate() {
                        l.ClearDepthStencilView(dsv, D3D12_CLEAR_FLAG_DEPTH, 1.0, 0, None);
                        l.SetPipelineState(pso);
                        l.SetGraphicsRootShaderResourceView(0, data.GetGPUVirtualAddress());
                        uav_barrier_all(l);
                        l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, i as u32);
                        for _ in 0..8 {
                            if *indexed { l.DrawIndexedInstanced(GROUPS * 128 * 3, 1, 0, 0, 0) } else { l.DrawInstanced(GROUPS * 128 * 3, 1, 0, 0) }
                        }
                    }
                    l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 3);
                    l.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 4, &back, 0);
                    transition(l, &data, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_INDEX_BUFFER, D3D12_RESOURCE_STATE_COMMON);
                    list.note_gpu_work();
                    list.close();
                    h.execute(&[&list]);
                    let mut p = std::ptr::null_mut();
                    back.Map(0, None, Some(&mut p)).unwrap();
                    let t = std::slice::from_raw_parts(p.cast::<u64>(), 4);
                    if round > 2 { for i in 0..3 { times[i].push((t[i + 1] - t[i]) as f64 / 1e5); } }
                    back.Unmap(0, None);
                    list.release();
                }
                for (i, t) in times.iter_mut().enumerate() {
                    t.sort_by(f64::total_cmp);
                    eprintln!("px {px} of 128 triangles {fill:3} there, {:16} {:.3} ms for 32768 groups", psos[i].0, t[t.len() / 2]);
                }
            }
        }
        assert!(h.log_messages().is_none(), "D3D12 debug messages");
    }
}

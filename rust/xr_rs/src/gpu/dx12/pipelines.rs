//! Pipelines: shaders together with all that Direct3D 12 wants to know before it draws with them. The engine sets these one by one, so
//! a pipeline is looked for right before a draw, and made if there is none like it.

use super::code::Code;
use super::fitting;
use super::gpu::gpu;
use super::objects::Object;
use super::thing;
use crate::graphics::states::{Blend, DepthStencil, Rasterizer};
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::sync::{Mutex, PoisonError};
use windows::core::{Result, PCSTR};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

/// Shaders by kind, as in `binding`: pixel, vertex, geometry, hull, domain. Compute shaders have a signature of their own.
pub const DRAWS: usize = 5;
const VISIBLE: [D3D12_SHADER_VISIBILITY; DRAWS] =
    [D3D12_SHADER_VISIBILITY_PIXEL, D3D12_SHADER_VISIBILITY_VERTEX, D3D12_SHADER_VISIBILITY_GEOMETRY, D3D12_SHADER_VISIBILITY_HULL, D3D12_SHADER_VISIBILITY_DOMAIN];
/// What each kind has in a signature: three tables, and then the addresses of its first buffers of numbers
pub const VIEWS: u32 = 0;
pub const SAMPLERS: u32 = 1;
/// The numbers behind the first ones
pub const NUMBERS: u32 = 2;
/// Only of compute shaders, behind those
pub const WRITTEN: u32 = 3;
/// How many buffers of numbers go by address. A signature has room for 64 words, of which a table takes one and an address two.
pub const BY_ADDRESS: [u32; DRAWS + 1] = [7, 7, 3, 3, 3, 8];
/// Where a kind begins in its signature
pub const FIRST: [u32; DRAWS + 1] = [0, 10, 20, 26, 32, 0];
/// And where its addresses begin behind that
pub const fn first_address(kind: usize) -> u32 {
    if kind == DRAWS { 4 } else { 3 }
}

/// What makes a pipeline another one. Things by their number, which no other ever gets
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    pub shaders: [u64; DRAWS],
    pub layout: u64,
    pub sides: u64,
    pub depth: u64,
    pub blend: u64,
    pub sample_mask: u32,
    /// `D3D_PRIMITIVE_TOPOLOGY`, as far as it counts
    pub topology: u32,
    pub formats: [u32; 8],
    pub target_count: u32,
    pub depth_format: u32,
    pub samples: u32,
}
/// The things of a [`Key`]
pub struct Parts {
    pub shaders: [Object; DRAWS],
    pub layout: Object,
    pub sides: Object,
    pub depth: Object,
    pub blend: Object,
}

pub struct Pipelines {
    pub draws: ID3D12RootSignature,
    pub compute: ID3D12RootSignature,
    /// None: Direct3D refuses it, and the log says so once
    made: Mutex<HashMap<Key, Option<ID3D12PipelineState>>>,
    computes: Mutex<HashMap<u64, Option<ID3D12PipelineState>>>,
    /// By format
    smaller: Mutex<HashMap<u32, Option<ID3D12PipelineState>>>,
}

unsafe fn signature(device: &ID3D12Device, kinds: &[D3D12_SHADER_VISIBILITY], is_compute: bool) -> Result<ID3D12RootSignature> {
    let range = |kind, first, count| D3D12_DESCRIPTOR_RANGE { RangeType: kind, NumDescriptors: count, BaseShaderRegister: first, RegisterSpace: 0, OffsetInDescriptorsFromTableStart: 0 };
    let by_address = |i: usize| BY_ADDRESS[if is_compute { DRAWS } else { i }];
    let ranges: Vec<_> = (0..kinds.len())
        .map(|i| {
            [
                range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 0, 128),
                range(D3D12_DESCRIPTOR_RANGE_TYPE_SAMPLER, 0, 16),
                range(D3D12_DESCRIPTOR_RANGE_TYPE_CBV, by_address(i), 14 - by_address(i)),
                range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 0, 8),
            ]
        })
        .collect();
    let mut parameters = Vec::new();
    for (i, &visible) in kinds.iter().enumerate() {
        parameters.extend(ranges[i][..if is_compute { 4 } else { 3 }].iter().map(|range| D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 { DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: range } },
            ShaderVisibility: visible,
        }));
        parameters.extend((0..by_address(i)).map(|place| D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_CBV,
            Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: place, RegisterSpace: 0 } },
            ShaderVisibility: visible,
        }));
    }
    let flags = if is_compute { D3D12_ROOT_SIGNATURE_FLAG_NONE } else { D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT };
    let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: parameters.len() as u32, pParameters: parameters.as_ptr(), Flags: flags, ..Default::default() };
    let mut blob = None;
    D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
    device.CreateRootSignature(0, in_blob(&blob.unwrap()))
}
unsafe fn in_blob(blob: &ID3DBlob) -> &[u8] {
    core::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())
}
fn code_of(bytes: &[u8]) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() }
}
/// A signature lent to a description
fn lent(signature: &ID3D12RootSignature) -> ManuallyDrop<Option<ID3D12RootSignature>> {
    // SAFETY: nobody drops it.
    unsafe { core::mem::transmute_copy(signature) }
}

fn rasterizer(d: &Rasterizer) -> D3D12_RASTERIZER_DESC {
    D3D12_RASTERIZER_DESC {
        FillMode: D3D12_FILL_MODE(d.fill as i32),
        CullMode: D3D12_CULL_MODE(d.cull as i32),
        FrontCounterClockwise: (d.front_counter_clockwise != 0).into(),
        DepthBias: d.depth_bias,
        DepthBiasClamp: d.depth_bias_clamp,
        SlopeScaledDepthBias: d.slope_scaled_depth_bias,
        DepthClipEnable: (d.depth_clip != 0).into(),
        MultisampleEnable: (d.multisample != 0).into(),
        AntialiasedLineEnable: (d.antialiased_lines != 0).into(),
        ..Default::default()
    }
}
fn depth_stencil(d: &DepthStencil) -> D3D12_DEPTH_STENCIL_DESC {
    let face = |f: &crate::graphics::states::Face| D3D12_DEPTH_STENCILOP_DESC {
        StencilFailOp: D3D12_STENCIL_OP(f.fail as i32),
        StencilDepthFailOp: D3D12_STENCIL_OP(f.depth_fail as i32),
        StencilPassOp: D3D12_STENCIL_OP(f.pass as i32),
        StencilFunc: D3D12_COMPARISON_FUNC(f.func as i32),
    };
    D3D12_DEPTH_STENCIL_DESC {
        DepthEnable: (d.depth != 0).into(),
        DepthWriteMask: D3D12_DEPTH_WRITE_MASK(d.depth_write as i32),
        DepthFunc: D3D12_COMPARISON_FUNC(d.depth_func as i32),
        StencilEnable: (d.stencil != 0).into(),
        StencilReadMask: d.read_mask,
        StencilWriteMask: d.write_mask,
        FrontFace: face(&d.front),
        BackFace: face(&d.back),
    }
}
fn blending(d: &Blend) -> D3D12_BLEND_DESC {
    D3D12_BLEND_DESC {
        AlphaToCoverageEnable: (d.alpha_to_coverage != 0).into(),
        IndependentBlendEnable: (d.independent != 0).into(),
        RenderTarget: d.targets.map(|t| D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: (t.enable != 0).into(),
            SrcBlend: D3D12_BLEND(t.src as i32),
            DestBlend: D3D12_BLEND(t.dest as i32),
            BlendOp: D3D12_BLEND_OP(t.op as i32),
            SrcBlendAlpha: D3D12_BLEND(t.src_alpha as i32),
            DestBlendAlpha: D3D12_BLEND(t.dest_alpha as i32),
            BlendOpAlpha: D3D12_BLEND_OP(t.op_alpha as i32),
            LogicOp: D3D12_LOGIC_OP_NOOP,
            RenderTargetWriteMask: t.write_mask,
            ..Default::default()
        }),
    }
}
/// Where the engine has set nothing: as Direct3D 11 begins
fn usual_sides() -> Rasterizer {
    Rasterizer::usual(false)
}
fn usual_depth() -> DepthStencil {
    let mut d = DepthStencil::usual(false);
    d.stencil = 0;
    d
}

/// Points, lines, triangles or patches: a pipeline only wants to know that, and which of them a cut ends
pub fn kind_of(topology: u32) -> u32 {
    match topology {
        1 => 1,
        2 | 10 => 2,
        3 | 11 => 3,
        5 | 13 => 5,
        33.. => 33,
        _ => 4,
    }
}

impl Pipelines {
    pub unsafe fn new(device: &ID3D12Device) -> Result<Self> {
        Ok(Self {
            draws: signature(device, &VISIBLE, false)?,
            compute: signature(device, &[D3D12_SHADER_VISIBILITY_ALL], true)?,
            made: Default::default(),
            computes: Default::default(),
            smaller: Default::default(),
        })
    }
    /// None if Direct3D refuses. Then nothing is drawn.
    pub unsafe fn draw(&self, key: &Key, parts: &Parts) -> Option<ID3D12PipelineState> {
        if let Some(made) = self.made.lock().unwrap_or_else(PoisonError::into_inner).get(key) {
            return made.clone();
        }
        // This takes long, and other threads draw meanwhile. If two make the same one, the first stays.
        let new = self.make(key, parts);
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        made.entry(*key).or_insert_with(|| new.inspect_err(|e| refused(&format!("{e}, {key:?}"))).ok()).clone()
    }
    unsafe fn make(&self, key: &Key, parts: &Parts) -> Result<ID3D12PipelineState> {
        const PIXEL: usize = 0;
        const BEFORE_IT: [usize; 3] = [2, 4, 1];
        let codes = parts.shaders.map(|s| thing::code(s).map(|c: &Code| &c.bytes[..]));
        let before = BEFORE_IT.into_iter().find(|i| codes[*i].is_some());
        let fitting = before.and_then(|i| fitting::fit(codes[i]?, codes[PIXEL]?));
        let mut shaders = codes.map(|c| c.map_or(D3D12_SHADER_BYTECODE::default(), code_of));
        if let (Some(i), Some(code)) = (before, &fitting) {
            shaders[i] = code_of(code);
        }
        let [pixel, vertex, geometry, hull, domain] = shaders;
        let elements: Vec<_> = (thing::layout(parts.layout).into_iter().flatten())
            .map(|e| D3D12_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR(e.name.as_ptr().cast()),
                SemanticIndex: e.number,
                Format: DXGI_FORMAT(e.format as i32),
                InputSlot: e.slot,
                AlignedByteOffset: e.offset,
                InputSlotClass: if e.per_instance { D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA } else { D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA },
                InstanceDataStepRate: e.step,
            })
            .collect();
        let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: lent(&self.draws),
            VS: vertex,
            PS: pixel,
            GS: geometry,
            HS: hull,
            DS: domain,
            BlendState: blending(thing::blend(parts.blend).unwrap_or(&Blend::usual())),
            SampleMask: key.sample_mask,
            RasterizerState: rasterizer(thing::sides(parts.sides).unwrap_or(&usual_sides())),
            DepthStencilState: depth_stencil(thing::depth(parts.depth).unwrap_or(&usual_depth())),
            InputLayout: D3D12_INPUT_LAYOUT_DESC { pInputElementDescs: elements.as_ptr(), NumElements: elements.len() as u32 },
            // Direct3D 11 always does that.
            IBStripCutValue: if matches!(key.topology, 3 | 5) { D3D12_INDEX_BUFFER_STRIP_CUT_VALUE_0xFFFF } else { D3D12_INDEX_BUFFER_STRIP_CUT_VALUE_DISABLED },
            PrimitiveTopologyType: match key.topology {
                1 => D3D12_PRIMITIVE_TOPOLOGY_TYPE_POINT,
                2 | 3 => D3D12_PRIMITIVE_TOPOLOGY_TYPE_LINE,
                33 => D3D12_PRIMITIVE_TOPOLOGY_TYPE_PATCH,
                _ => D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            },
            NumRenderTargets: key.target_count,
            RTVFormats: key.formats.map(|f| DXGI_FORMAT(f as i32)),
            DSVFormat: DXGI_FORMAT(key.depth_format as i32),
            SampleDesc: DXGI_SAMPLE_DESC { Count: key.samples, Quality: 0 },
            ..Default::default()
        };
        if key.depth_format == 0 {
            desc.DepthStencilState.DepthEnable = false.into();
            desc.DepthStencilState.StencilEnable = false.into();
        }
        gpu().device.CreateGraphicsPipelineState(&desc)
    }
    pub unsafe fn compute(&self, id: u64, code: &Code) -> Option<ID3D12PipelineState> {
        let mut made = self.computes.lock().unwrap_or_else(PoisonError::into_inner);
        let make = || {
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC { pRootSignature: lent(&self.compute), CS: code_of(&code.bytes), ..Default::default() };
            gpu().device.CreateComputePipelineState(&desc).inspect_err(|e| refused(&format!("{e}, a compute shader"))).ok()
        };
        made.entry(id).or_insert_with(make).clone()
    }
    /// Draws a picture half as large as the one it reads. Direct3D 12 has nothing for that.
    pub unsafe fn smaller(&self, format: u32) -> Option<ID3D12PipelineState> {
        const TEXT: &str = "Texture2D from : register(t0); SamplerState linear_clamp : register(s0);
void corners(uint i : SV_VertexID, out float2 uv : TEXCOORD0, out float4 at : SV_Position) { uv = float2(i << 1 & 2, i & 2); at = float4(uv * float2(2, -2) + float2(-1, 1), 0, 1); }
float4 pixels(float2 uv : TEXCOORD0) : SV_Target { return from.SampleLevel(linear_clamp, uv, 0); }";
        let mut made = self.smaller.lock().unwrap_or_else(PoisonError::into_inner);
        let make = || -> Result<ID3D12PipelineState> {
            let (vertex, pixel) = (compile(TEXT, PCSTR(c"corners".as_ptr().cast()), PCSTR(c"vs_5_0".as_ptr().cast()))?, compile(TEXT, PCSTR(c"pixels".as_ptr().cast()), PCSTR(c"ps_5_0".as_ptr().cast()))?);
            let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: lent(&self.draws),
                VS: code_of(in_blob(&vertex)),
                PS: code_of(in_blob(&pixel)),
                BlendState: blending(&Blend::usual()),
                SampleMask: u32::MAX,
                RasterizerState: rasterizer(&Rasterizer { cull: 1, ..usual_sides() }),
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            desc.RTVFormats[0] = DXGI_FORMAT(format as i32);
            gpu().device.CreateGraphicsPipelineState(&desc)
        };
        made.entry(format).or_insert_with(|| make().inspect_err(|e| refused(&format!("{e}, smaller sizes of format {format}"))).ok()).clone()
    }
}
pub unsafe fn compile(text: &str, entry: PCSTR, target: PCSTR) -> Result<ID3DBlob> {
    let (mut code, mut errors) = (None, None);
    let answer = Fxc::D3DCompile(text.as_ptr().cast(), text.len(), None, None, None::<&ID3DInclude>, entry, target, 0, 0, &mut code, Some(&mut errors));
    #[cfg(test)]
    if let (Err(_), Some(why)) = (&answer, &errors) {
        eprintln!("{}", String::from_utf8_lossy(in_blob(why)));
    }
    answer?;
    Ok(code.unwrap())
}
/// To the log of the game, or of a test
pub fn refused(what: &str) {
    super::events::say(&format!("! DirectX 12 refuses: {what}"));
}

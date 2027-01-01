//! Pipelines: shaders together with what Vulkan wants to know before it draws with them. The engine sets these one by one, so a
//! pipeline is looked for right before a draw, and made if there is none like it. What can be changed without another pipeline is not in
//! here but in [`line`](super::line): depth, stencil, sides, and where it is drawn to.

use super::code::{Code, Made};
use super::formats;
use super::gpu::{gpu, Result};
use super::objects::Object;
use super::thing;
use super::translate::{With, NUMBERS};
use crate::graphics::states::Blend;
use ash::{vk, Device};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// Shaders by kind, as in `binding`: pixel, vertex, geometry, hull, domain
pub const DRAWS: usize = 5;
const STAGES: [vk::ShaderStageFlags; DRAWS] = [
    vk::ShaderStageFlags::FRAGMENT,
    vk::ShaderStageFlags::VERTEX,
    vk::ShaderStageFlags::GEOMETRY,
    vk::ShaderStageFlags::TESSELLATION_CONTROL,
    vk::ShaderStageFlags::TESSELLATION_EVALUATION,
];
const PIXEL: usize = 0;
const VERTEX: usize = 1;
const GEOMETRY: usize = 2;
pub const WORDS: usize = 64;

/// What makes a pipeline another one. Things by their number, which no other ever gets
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    pub shaders: [u64; DRAWS],
    pub layout: u64,
    pub blend: u64,
    pub sample_mask: u32,
    /// Points, lines, triangles or patches
    pub class: vk::PrimitiveTopology,
    pub is_wired: bool,
    /// Whether what is too near or too far is cut off
    pub cuts_depth: bool,
    pub formats: [vk::Format; 8],
    pub target_count: u32,
    pub depth_format: vk::Format,
    pub samples: u32,
}
impl Key {
    /// Nothing is bound.
    pub const NONE: Self = Self {
        shaders: [0; DRAWS],
        layout: 0,
        blend: 0,
        sample_mask: u32::MAX,
        class: vk::PrimitiveTopology::TRIANGLE_LIST,
        is_wired: false,
        cuts_depth: true,
        formats: [vk::Format::UNDEFINED; 8],
        target_count: 0,
        depth_format: vk::Format::UNDEFINED,
        samples: 1,
    };
}
/// The things of a [`Key`]
pub struct Parts {
    pub shaders: [Object; DRAWS],
    pub layout: Object,
    pub blend: Object,
}
/// Of one that somebody makes, and others may wait for. They stay as long as the program runs.
type Waiting = OnceLock<Option<&'static Pipeline>>;
/// A pipeline, and what its shaders read
pub struct Pipeline {
    pub pipeline: vk::Pipeline,
    pub shaders: [Option<Arc<Made>>; DRAWS],
}

pub struct Pipelines {
    /// The same for all: places of pictures and samplers, numbers, and the words that say which places a shader has
    pub layout: vk::PipelineLayout,
    cache: vk::PipelineCache,
    /// None: Vulkan refuses it, and the log says so once
    made: Mutex<HashMap<Key, Arc<Waiting>>>,
    computes: Mutex<HashMap<u64, Option<(vk::Pipeline, Arc<Made>)>>>,
}

fn compare(d3d: u32) -> vk::CompareOp {
    vk::CompareOp::from_raw(d3d.clamp(1, 8) as i32 - 1)
}
pub fn comparison(d3d: u32) -> vk::CompareOp {
    compare(d3d)
}
fn factor(d3d: u32) -> vk::BlendFactor {
    use vk::BlendFactor as B;
    match d3d {
        1 => B::ZERO,
        3 => B::SRC_COLOR,
        4 => B::ONE_MINUS_SRC_COLOR,
        5 => B::SRC_ALPHA,
        6 => B::ONE_MINUS_SRC_ALPHA,
        7 => B::DST_ALPHA,
        8 => B::ONE_MINUS_DST_ALPHA,
        9 => B::DST_COLOR,
        10 => B::ONE_MINUS_DST_COLOR,
        11 => B::SRC_ALPHA_SATURATE,
        14 => B::CONSTANT_COLOR,
        15 => B::ONE_MINUS_CONSTANT_COLOR,
        16 => B::SRC1_COLOR,
        17 => B::ONE_MINUS_SRC1_COLOR,
        18 => B::SRC1_ALPHA,
        19 => B::ONE_MINUS_SRC1_ALPHA,
        _ => B::ONE,
    }
}
/// `written`: the targets that the pixel shader writes, a bit each. The others stay as they are.
fn blending(d: &Blend, written: u32) -> [vk::PipelineColorBlendAttachmentState; 8] {
    core::array::from_fn(|i| {
        let t = &d.targets[if d.independent != 0 { i } else { 0 }];
        let op = |op: u32| vk::BlendOp::from_raw(op.clamp(1, 5) as i32 - 1);
        vk::PipelineColorBlendAttachmentState {
            blend_enable: (t.enable != 0) as u32,
            src_color_blend_factor: factor(t.src),
            dst_color_blend_factor: factor(t.dest),
            color_blend_op: op(t.op),
            src_alpha_blend_factor: factor(t.src_alpha),
            dst_alpha_blend_factor: factor(t.dest_alpha),
            alpha_blend_op: op(t.op_alpha),
            color_write_mask: vk::ColorComponentFlags::from_raw(if written >> i & 1 != 0 { u32::from(t.write_mask) & 15 } else { 0 }),
        }
    })
}
/// `D3D_PRIMITIVE_TOPOLOGY`
pub fn topology(d3d: u32) -> vk::PrimitiveTopology {
    use vk::PrimitiveTopology as T;
    match d3d {
        1 => T::POINT_LIST,
        2 => T::LINE_LIST,
        3 => T::LINE_STRIP,
        5 => T::TRIANGLE_STRIP,
        10 => T::LINE_LIST_WITH_ADJACENCY,
        11 => T::LINE_STRIP_WITH_ADJACENCY,
        12 => T::TRIANGLE_LIST_WITH_ADJACENCY,
        13 => T::TRIANGLE_STRIP_WITH_ADJACENCY,
        33.. => T::PATCH_LIST,
        _ => T::TRIANGLE_LIST,
    }
}
/// A pipeline only wants to know this much of it.
pub fn class(of: vk::PrimitiveTopology) -> vk::PrimitiveTopology {
    use vk::PrimitiveTopology as T;
    match of {
        T::LINE_LIST | T::LINE_STRIP | T::LINE_LIST_WITH_ADJACENCY | T::LINE_STRIP_WITH_ADJACENCY => T::LINE_LIST,
        T::POINT_LIST | T::PATCH_LIST => of,
        _ => T::TRIANGLE_LIST,
    }
}
/// The number 0xFFFF ends these, as Direct3D 11 always does it.
pub fn is_strip(of: vk::PrimitiveTopology) -> bool {
    use vk::PrimitiveTopology as T;
    matches!(of, T::LINE_STRIP | T::TRIANGLE_STRIP | T::LINE_STRIP_WITH_ADJACENCY | T::TRIANGLE_STRIP_WITH_ADJACENCY)
}

/// What the orders say instead of the pipeline
const LATER: [vk::DynamicState; 19] = [
    vk::DynamicState::VIEWPORT,
    vk::DynamicState::SCISSOR,
    vk::DynamicState::BLEND_CONSTANTS,
    vk::DynamicState::DEPTH_BIAS,
    vk::DynamicState::DEPTH_BIAS_ENABLE,
    vk::DynamicState::CULL_MODE,
    vk::DynamicState::FRONT_FACE,
    vk::DynamicState::PRIMITIVE_TOPOLOGY,
    vk::DynamicState::PRIMITIVE_RESTART_ENABLE,
    vk::DynamicState::DEPTH_TEST_ENABLE,
    vk::DynamicState::DEPTH_WRITE_ENABLE,
    vk::DynamicState::DEPTH_COMPARE_OP,
    vk::DynamicState::STENCIL_TEST_ENABLE,
    vk::DynamicState::STENCIL_OP,
    vk::DynamicState::STENCIL_COMPARE_MASK,
    vk::DynamicState::STENCIL_WRITE_MASK,
    vk::DynamicState::STENCIL_REFERENCE,
    vk::DynamicState::VERTEX_INPUT_BINDING_STRIDE,
    vk::DynamicState::RASTERIZER_DISCARD_ENABLE,
];

impl Pipelines {
    pub unsafe fn new(device: &Device, pictures: vk::DescriptorSetLayout) -> Result<Self> {
        let count = NUMBERS.iter().map(|(first, count)| first + count).max().unwrap();
        let places: Vec<_> = (0..count)
            .map(|i| vk::DescriptorSetLayoutBinding::default().binding(i).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::ALL))
            .collect();
        let info = vk::DescriptorSetLayoutCreateInfo::default().flags(vk::DescriptorSetLayoutCreateFlags::PUSH_DESCRIPTOR_KHR).bindings(&places);
        let sets = [pictures, device.create_descriptor_set_layout(&info, None)?];
        let words = [vk::PushConstantRange { stage_flags: vk::ShaderStageFlags::ALL, offset: 0, size: WORDS as u32 * 4 }];
        let layout = device.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&sets).push_constant_ranges(&words), None)?;
        let cache = device.create_pipeline_cache(&vk::PipelineCacheCreateInfo::default(), None)?;
        Ok(Self { layout, cache, made: Default::default(), computes: Default::default() })
    }
    /// None if Vulkan refuses. Then nothing is drawn.
    pub unsafe fn draw(&self, key: &Key, parts: &Parts) -> Option<&'static Pipeline> {
        // Others can look for theirs while this one is made.
        let place = self.made.lock().unwrap_or_else(PoisonError::into_inner).entry(*key).or_default().clone();
        *place.get_or_init(|| {
            let made = self.make(key, parts).inspect_err(|e| refused(&format!("{e}, {key:?}"))).unwrap_or(None);
            made.map(|made| &*Box::leak(Box::new(made)))
        })
    }
    /// None: a shader can't be translated.
    unsafe fn make(&self, key: &Key, parts: &Parts) -> Result<Option<Pipeline>> {
        let codes = parts.shaders.map(|s| thing::code(s));
        let Some(vertex) = codes[VERTEX] else { return Ok(None) };
        let strict = gpu().has.strict;

        // ---- vertices ----
        let layout = thing::layout(parts.layout).map_or(&[][..], |l| &l[..]);
        let (mut elements, mut whole, mut per_instance) = (vec![], 0u64, false);
        for input in vertex.inputs() {
            let of = layout.iter().find(|e| e.number == input.number && e.name.to_bytes().eq_ignore_ascii_case(input.name.as_bytes()));
            let to = vk::VertexInputAttributeDescription { location: input.register, binding: 1, format: vk::Format::R32G32B32A32_SFLOAT, offset: 0 };
            elements.push(match of {
                Some(e) => {
                    whole |= formats::whole(e.format) << ((input.register & 31) * 2);
                    per_instance |= e.per_instance;
                    vk::VertexInputAttributeDescription { binding: 0, format: formats::of(e.format, true), offset: e.offset, ..to }
                }
                None => to, // zeros
            });
        }
        let rate = if per_instance { vk::VertexInputRate::INSTANCE } else { vk::VertexInputRate::VERTEX };
        let mut buffers = vec![vk::VertexInputBindingDescription { binding: 0, stride: 0, input_rate: rate }];
        if elements.iter().any(|e| e.binding == 1) {
            buffers.push(vk::VertexInputBindingDescription { binding: 1, stride: 0, input_rate: vk::VertexInputRate::INSTANCE });
        }
        let vertices = vk::PipelineVertexInputStateCreateInfo::default().vertex_attribute_descriptions(&elements).vertex_binding_descriptions(&buffers);

        // ---- shaders ----
        let mut shaders = [const { None }; DRAWS];
        let mut given = 0;
        for kind in [VERTEX, GEOMETRY, PIXEL, 3, 4] {
            let Some(code) = codes[kind] else { continue };
            let code: &Code = code;
            let with = With { given: if kind == VERTEX { 0 } else { given & code.wants }, whole: if kind == VERTEX { whole } else { 0 }, strict };
            let Some(made) = code.make(with) else { return Ok(None) };
            shaders[kind] = Some(made);
            given = code.puts_out;
        }
        let stages: Vec<_> = (0..DRAWS).filter_map(|kind| Some(vk::PipelineShaderStageCreateInfo::default().stage(STAGES[kind]).module(shaders[kind].as_ref()?.module).name(c"main"))).collect();

        // ---- the rest ----
        let usual = Blend::usual();
        let blend = thing::blend(parts.blend).unwrap_or(&usual);
        let targets = blending(blend, codes[PIXEL].map_or(0, |c| c.puts_out));
        let colours = vk::PipelineColorBlendStateCreateInfo::default().attachments(&targets[..key.target_count as usize]);
        let mask = [key.sample_mask];
        let samples = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::from_raw(key.samples))
            .sample_mask(&mask)
            .alpha_to_coverage_enable(blend.alpha_to_coverage != 0);
        let sides = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(if key.is_wired { vk::PolygonMode::LINE } else { vk::PolygonMode::FILL })
            .depth_clamp_enable(!key.cuts_depth)
            .line_width(1.0);
        let form = vk::PipelineInputAssemblyStateCreateInfo::default().topology(key.class);
        let (patches, depth) = (vk::PipelineTessellationStateCreateInfo::default().patch_control_points(3), vk::PipelineDepthStencilStateCreateInfo::default().max_depth_bounds(1.0));
        let parts = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let later = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&LATER);
        let mut to = vk::PipelineRenderingCreateInfo::default()
            .color_attachment_formats(&key.formats[..key.target_count as usize])
            .depth_attachment_format(key.depth_format)
            .stencil_attachment_format(if formats::has_stencil(key.depth_format) { key.depth_format } else { vk::Format::UNDEFINED });
        let info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertices)
            .input_assembly_state(&form)
            .tessellation_state(&patches)
            .viewport_state(&parts)
            .rasterization_state(&sides)
            .multisample_state(&samples)
            .depth_stencil_state(&depth)
            .color_blend_state(&colours)
            .dynamic_state(&later)
            .layout(self.layout)
            .push_next(&mut to);
        let pipeline = gpu().device.create_graphics_pipelines(self.cache, &[info], None).map_err(|(_, e)| e)?[0];
        Ok(Some(Pipeline { pipeline, shaders }))
    }
    pub unsafe fn compute(&self, id: u64, code: &Code) -> Option<(vk::Pipeline, Arc<Made>)> {
        let mut made = self.computes.lock().unwrap_or_else(PoisonError::into_inner);
        let make = || {
            let shader = code.make(With { given: 0, whole: 0, strict: gpu().has.strict })?;
            let stage = vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::COMPUTE).module(shader.module).name(c"main");
            let all = gpu().device.create_compute_pipelines(self.cache, &[vk::ComputePipelineCreateInfo::default().stage(stage).layout(self.layout)], None);
            match all {
                Ok(all) => Some((all[0], shader)),
                Err((_, e)) => {
                    refused(&format!("{e:?}, a compute shader"));
                    None
                }
            }
        };
        made.entry(id).or_insert_with(make).clone()
    }
}
/// With Microsoft's compiler, for tests
#[cfg(test)]
pub unsafe fn compile(text: &str, entry: windows::core::PCSTR, target: windows::core::PCSTR) -> windows::core::Result<windows::Win32::Graphics::Direct3D::ID3DBlob> {
    use windows::Win32::Graphics::Direct3D::{Fxc::D3DCompile, ID3DInclude};
    let (mut code, mut errors) = (None, None);
    let answer = D3DCompile(text.as_ptr().cast(), text.len(), None, None, None::<&ID3DInclude>, entry, target, 0, 0, &mut code, Some(&mut errors));
    if let (Err(_), Some(why)) = (&answer, &errors) {
        eprintln!("{}", String::from_utf8_lossy(core::slice::from_raw_parts(why.GetBufferPointer().cast(), why.GetBufferSize())));
    }
    answer?;
    Ok(code.unwrap())
}
/// To the log of the game, or of a test
pub fn refused(what: &str) {
    super::events::say(&format!("! Vulkan refuses: {what}"));
}

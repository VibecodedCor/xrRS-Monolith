//! Draws with every shader of a game, each with the same made-up pictures and numbers, and writes the pixels to a file. Another back end
//! that does the same has to give the same pixels. Only if asked: `SHADERS` is a folder with machine code, `PIXELS` the file.

use super::buffers::{map_anew, unmap, xr_rs_buffers_make, Kind};
use super::card::Owned;
use super::card_orders::Orders;
use super::card_pictures::{make, of_view, xr_rs_card_target, Ask, Target};
use super::making::sampler;
use super::objects::{Any, Device1, Object};
use super::picture::{self, Form, Pixels};
use super::rows::Things;
use super::thing::{self, Body, Element};
use super::{dxbc, libraries, line, pipelines, read_back, shaders};
use crate::graphics::states::{Blend, DepthStencil, Rasterizer, Sampler};
use core::ptr::null_mut;
use dxbc::{kind, op, Shader, Stage};
use std::fmt::Write;

const NO_CONTEXT: Object = null_mut();
const SIDE: u32 = 16;

/// Always the same row of numbers from a beginning
struct Chance(u32);
impl Chance {
    fn whole(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn next(&mut self) -> f32 {
        (self.whole() >> 8) as f32 / (1 << 24) as f32
    }
    fn many(&mut self, count: usize, low: f32, high: f32) -> Vec<f32> {
        (0..count).map(|_| low + self.next() * (high - low)).collect()
    }
}
unsafe fn shader(text: &str, entry: &core::ffi::CStr, target: &core::ffi::CStr) -> Owned {
    let code = pipelines::compile(text, windows::core::PCSTR(entry.as_ptr().cast()), windows::core::PCSTR(target.as_ptr().cast())).unwrap();
    of_code(core::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize()))
}
unsafe fn of_code(code: &[u8]) -> Owned {
    Owned::make(|to| shaders::make(Device1::NONE, 0, code, &mut *to)).unwrap()
}
unsafe fn buffer(kind: Kind, data: &[f32]) -> Owned {
    Owned::make(|to| xr_rs_buffers_make(Device1::NONE, kind, size_of_val(data) as u32, data.as_ptr().cast(), &mut *to)).unwrap()
}
unsafe fn target(format: u32, samples: u32) -> Target {
    let ask = Ask { width: SIDE, height: SIDE, format, samples, is_unordered: false, has_mips: false, is_standard_pattern: false, is_level_11: true };
    let mut to = Target { surface: null_mut(), colours: null_mut(), depth: null_mut(), unordered: null_mut() };
    assert!(xr_rs_card_target(Device1::NONE, &ask, &mut to) >= 0);
    to
}
/// How shaders see a picture of this kind, as machine code names it, and what has to stay
unsafe fn picture(dimension: u32, is_whole: bool, is_depth: bool, chance: &mut Chance) -> Option<Owned> {
    if is_depth {
        let to = target(75, 1);
        Orders::new(NO_CONTEXT).clear_depth_to(to.depth, 0.5);
        return Some(Owned(of_view(picture::seen(to.surface))));
    }
    if dimension == 4 {
        let to = target(116, 4);
        Orders::new(NO_CONTEXT).clear_colours(to.colours, [0.25, 0.5, 0.75, 1.0]);
        return Some(Owned(of_view(picture::seen(to.surface))));
    }
    let usual = Form { format: if is_whole { 3 } else { 2 }, mips: 2, ..Form::FLAT };
    let form = match dimension {
        2 => Form { size: [16, 1, 1], is_row: true, ..usual },
        3 => Form { size: [16, 16, 1], ..usual },
        5 => Form { size: [4, 4, 4], is_deep: true, ..usual },
        6 => Form { size: [8, 8, 1], slices: 6, is_cube: true, ..usual },
        8 => Form { size: [16, 16, 1], slices: 2, ..usual },
        _ => return None,
    };
    let data = chance.many(16 * 16 * 4 * 2 * 6, 0.0, 1.0);
    let data: Vec<u32> = data.into_iter().map(|x| if is_whole { (x * 8.0) as u32 } else { x.to_bits() }).collect();
    let parts: Vec<Pixels> = (0..form.slices * 2).map(|i| Pixels { data: data.as_ptr().add(i as usize * 128).cast(), row: form.size[0] as usize * 16, slice: 256 }).collect();
    let mut to = null_mut();
    assert!(make(form, &parts, &mut to) >= 0);
    let to = Owned(to);
    Some(Owned(of_view(picture::seen(to.0))))
}
/// What a shader reads is bound. None if it is something that is not made here.
unsafe fn bind(of: &Shader, stage: usize, chance: &mut Chance, low: f32) -> Option<Vec<Owned>> {
    let (mut all, to) = (vec![], line::now());
    let compares = |it: &&dxbc::Instruction| matches!(it.op, op::SAMPLE_C | op::SAMPLE_C_LZ | op::GATHER_C | op::GATHER_PO_C);
    let named = |kind: u32, register: u32| of.code.iter().filter(compares).any(|i| i.operands.iter().any(|o| o.kind == kind && o.register() == register));
    for it in &of.code {
        let Some(first) = it.operands.first() else { continue };
        let register = first.register();
        let place = register as usize;
        match it.op {
            op::DCL_CONSTANTS => {
                let new = buffer(Kind::Numbers, &chance.many(first.index[1].at as usize * 4, low, 1.5));
                to.numbers(stage, place, new.0);
                all.push(new);
            }
            op::DCL_RESOURCE => {
                let view = picture(it.word >> 11 & 31, it.rest[0] & 15 == 4, named(kind::RESOURCE, register), chance)?;
                to.view(stage, place, view.0);
                all.push(view);
            }
            op::DCL_RESOURCE_ROWS => {
                let new = Things::new(Device1::NONE, 64, it.rest[0])?;
                let numbers = chance.many(16 * it.rest[0] as usize, 0.0, 1.0);
                let at = map_anew(NO_CONTEXT, new.buffer.0).unwrap();
                core::ptr::copy_nonoverlapping(numbers.as_ptr().cast(), at, 64 * it.rest[0] as usize);
                unmap(NO_CONTEXT, new.buffer.0);
                to.view(stage, place, new.view.0);
                all.extend([new.view, new.buffer]);
            }
            op::DCL_SAMPLER => {
                let filter = if named(kind::SAMPLER, register) { 0x94 } else if register % 2 == 0 { 0x15 } else { 0 };
                let wish = Sampler { filter, address: [if register % 2 == 0 { 1 } else { 3 }; 3], mip_bias: 0.0, max_anisotropy: 1, comparison: 4, border: [0.0; 4], min_lod: 0.0, max_lod: 100.0 };
                let new = Owned(thing::new(Body::Sampler(sampler(&wish))));
                to.sampler(stage, place, new.0);
                all.push(new);
            }
            op::DCL_RESOURCE_RAW => return None,
            _ => {}
        }
    }
    Some(all)
}
/// Names, numbers, and formats
unsafe fn layout(all: impl Iterator<Item = (String, u32, u32)>) -> Owned {
    let all = all.enumerate().map(|(i, (name, number, format))| Element { name: std::ffi::CString::new(name).unwrap(), number, format, slot: 0, offset: 16 * i as u32, per_instance: false, step: 0 });
    Owned(thing::new(Body::Layout(all.collect())))
}
/// The place of vertices, and what the next shader gets of them
const MOST: u32 = 9;

unsafe fn all_shaders(folder: &str, low: f32) -> String {
    let mut names: Vec<_> = std::fs::read_dir(folder).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "dxbc")).collect();
    names.sort();
    let (ins, outs): (String, String) = (0..MOST).map(|i| (format!("float4 a{i} : TEXCOORD{i},"), format!("out float4 b{i} : TEXCOORD{i},"))).unzip();
    let copies: String = (0..MOST).map(|i| format!("b{i} = a{i};")).collect();
    let before = shader(&format!("void main({ins} float4 at : POSITION, {outs} out float4 to : SV_Position) {{ {copies} to = at; }}"), c"main", c"vs_5_0");
    let before_layout = layout((0..MOST).map(|i| ("TEXCOORD".into(), i, 2)).chain([("POSITION".into(), 0, 2)]));
    let after_ins: String = (0..8).map(|i| format!("float4 b{i} : TEXCOORD{i},")).collect();
    let after = shader(&format!("struct To {{ float4 a : SV_Target0, b : SV_Target1, c : SV_Target2, d : SV_Target3; }}; cbuffer which : register(b13) {{ float4 second; }}
        To main({after_ins} float4 at : SV_Position) {{ To t; t.a = second.x > 0 ? b4 : b0; t.b = second.x > 0 ? b5 : b1; t.c = second.x > 0 ? b6 : b2; t.d = second.x > 0 ? b7 : b3; return t; }}"), c"main", c"ps_5_0");
    let sides = Owned(thing::new(Body::Sides(Rasterizer { cull: 1, ..Rasterizer::usual(false) })));
    let depth = Owned(thing::new(Body::Depth(DepthStencil { depth: 0, stencil: 0, ..DepthStencil::usual(false) })));
    let blend = Owned(thing::new(Body::Blend(Blend::usual())));
    let (mut targets, mut text) = (vec![], String::new());
    (0..4).for_each(|_| targets.push(target(116, 1)));
    for path in names {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let code = std::fs::read(&path).unwrap();
        let Some(it) = Shader::read(&code) else { continue };
        let rounds = match it.stage {
            Stage::Pixel => 1,
            Stage::Vertex => 2,
            _ => continue,
        };
        for round in 0..rounds {
            let mut chance = Chance(0x1234_5678);
            let to = line::now();
            to.clear_state();
            for t in &targets {
                Orders::new(NO_CONTEXT).clear_colours(t.colours, [0.0; 4]);
            }
            let stage = (it.stage == Stage::Vertex) as usize;
            let Some(_held) = bind(&it, stage, &mut chance, low) else {
                let _ = writeln!(text, "{name} skipped");
                continue;
            };
            let new = of_code(&code);
            let (mut vertices, own_layout, which);
            let (stride, count);
            if stage == 0 {
                vertices = chance.many(4 * 4 * 10, 0.0, 1.0);
                for (i, [x, y]) in [[-1.0, 1.0], [1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]].into_iter().enumerate() {
                    vertices[i * 40 + 36..i * 40 + 40].copy_from_slice(&[x, y, 0.5, 1.0]);
                }
                to.shader(1, before.0);
                to.shader(0, new.0);
                to.layout(before_layout.0);
                to.topology(5);
                (stride, count) = (160, 4);
            } else {
                let inputs: Vec<_> = it.inputs.iter().filter(|v| v.system == 0).map(|v| (v.name.clone(), v.number, [2, 3, 4, 2][v.kind as usize])).collect();
                (stride, count) = (16 * inputs.len().max(1) as u32, 48);
                vertices = chance.many(4 * inputs.len().max(1) * 48, -1.0, 1.0);
                // Small whole numbers where it wants such
                for (i, x) in vertices.iter_mut().enumerate() {
                    match inputs.get(i / 4 % inputs.len().max(1)).map_or(2, |v| v.2) {
                        3 => *x = f32::from_bits((x.abs() * 255.0) as u32),
                        4 => *x = f32::from_bits((*x * 255.0) as i32 as u32),
                        _ => {}
                    }
                }
                own_layout = layout(inputs.into_iter());
                which = buffer(Kind::Numbers, &[round as f32; 4]);
                to.shader(1, new.0);
                to.shader(0, after.0);
                to.numbers(0, 13, which.0);
                to.layout(own_layout.0);
                to.topology(4);
            }
            let vertices = buffer(Kind::FrameVertices, &vertices);
            to.vertices(vertices.0, stride);
            to.sides(sides.0);
            to.depth_state(depth.0, 0);
            to.blending(blend.0, &[1.0; 4], u32::MAX);
            to.viewport(Some([0.0, 0.0, SIDE as f32, SIDE as f32, 0.0, 1.0]));
            to.targets(&[0, 1, 2, 3].map(|i| targets[i].colours), null_mut());
            to.draw(count, 0);
            for (i, t) in targets.iter().enumerate() {
                let copy = read_back::for_picture(Device1::NONE, t.surface).ok().unwrap();
                Orders::new(NO_CONTEXT).copy_first(copy.0, t.surface);
                let there = read_back::wait(NO_CONTEXT, copy.0).unwrap();
                let _ = write!(text, "{name} {round} {i}");
                for y in 0..SIDE as usize {
                    for x in core::slice::from_raw_parts(there.data.add(y * there.row as usize).cast::<f32>(), SIDE as usize * 4) {
                        let _ = write!(text, " {x}");
                    }
                }
                text.push('\n');
            }
        }
    }
    text
}

// ---- settings ----

const SQUARES: &str = "cbuffer some : register(b0) { float4 colour; float4 how; }; Texture2D picture : register(t0); SamplerState s : register(s0); SamplerComparisonState c : register(s1);
Texture2DMS<float4> many : register(t1); TextureCube cube : register(t2); Texture2D shade : register(t3);
struct Out { float2 uv : TEXCOORD0; float4 to : SV_Position; };
Out corners(float4 at : POSITION, float2 uv : TEXCOORD0) { Out o; o.uv = uv; o.to = at; return o; }
Out moved(float4 at : POSITION, float2 uv : TEXCOORD0, uint v : SV_VertexID, uint i : SV_InstanceID) { Out o; o.uv = uv + v * 0.125; o.to = at + float4(i * 0.5, v * 0.01, 0, 0); return o; }
float4 pixels(Out i) : SV_Target { return picture.Sample(s, i.uv * how.x) * colour; }
float4 levels(Out i) : SV_Target { return picture.SampleLevel(s, i.uv * how.x, i.uv.y * how.y) * colour; }
float4 plain(Out i) : SV_Target { return colour + float4(i.uv, 0, 0) * how.w; }
float4 sides(Out i, bool front : SV_IsFrontFace) : SV_Target { return front ? colour : float4(i.uv, 1, 1); }
float4 sample_of(Out i) : SV_Target { return many.Load(int2(i.to.xy), (int)how.x); }
float4 around(Out i) : SV_Target { return cube.SampleLevel(s, float3(i.uv * 2 - 1, how.x), 0); }
float4 shadow(Out i) : SV_Target { return float4(shade.SampleCmpLevelZero(c, i.uv, how.x), shade.Load(int3(i.to.xy, 0)).x, shade.GatherRed(s, i.uv).xw); }
struct Slice { float2 uv : TEXCOORD0; float4 to : SV_Position; uint slice : SV_RenderTargetArrayIndex; };
[maxvertexcount(12)] void several(triangle Out i[3], inout TriangleStream<Slice> to) { for (uint n = 0; n < 4; n++) { for (uint k = 0; k < 3; k++) { Slice o; o.uv = i[k].uv * n; o.to = i[k].to; o.slice = n; to.Append(o); } to.RestartStrip(); } }
float4 of_slice(float2 uv : TEXCOORD0, float4 to : SV_Position, uint slice : SV_RenderTargetArrayIndex) : SV_Target { return float4(uv, slice, 1) * colour; }
Texture3D deep : register(t4);
float4 inside(Out i) : SV_Target { return deep.SampleLevel(s, float3(i.uv, how.x), 0); }";

struct Scene {
    text: String,
    colours: Target,
    depth: Target,
    vertices: Owned,
    indices: Owned,
    numbers: Owned,
    shaders: std::collections::HashMap<&'static str, Owned>,
    held: Vec<Owned>,
}
impl Scene {
    unsafe fn new() -> Self {
        let mut shaders = std::collections::HashMap::new();
        for name in ["corners", "moved"] {
            shaders.insert(name, shader(SQUARES, &std::ffi::CString::new(name).unwrap(), c"vs_5_0"));
        }
        for name in ["pixels", "levels", "plain", "sides", "sample_of", "around", "shadow", "of_slice", "inside"] {
            shaders.insert(name, shader(SQUARES, &std::ffi::CString::new(name).unwrap(), c"ps_5_0"));
        }
        shaders.insert("several", shader(SQUARES, c"several", c"gs_5_0"));
        // Two squares that cross in depth, and turn different ways
        let square = |x: f32, y: f32, side: f32, z: [f32; 2]| [[x, y, z[0], 1.0, 0.0, 0.0], [x + side, y, z[1], 1.0, 1.0, 0.0], [x, y - side, z[0], 1.0, 0.0, 1.0], [x + side, y - side, z[1], 1.0, 1.0, 1.0]];
        let corners: Vec<f32> = [square(-0.9, 0.9, 1.5, [0.2, 0.8]), square(-0.4, 0.5, 1.2, [0.7, 0.3]), square(-1.0, 1.0, 2.0, [0.5; 2])].concat().concat();
        let indices: [u16; 24] = [0, 1, 2, 2, 1, 3, 4, 6, 5, 5, 6, 7, 8, 9, 10, 10, 9, 11, 0, 1, 2, 0xFFFF, 6, 7];
        let indices = Owned::make(|to| xr_rs_buffers_make(Device1::NONE, Kind::Indices, 48, indices.as_ptr().cast(), &mut *to)).unwrap();
        Self { text: String::new(), colours: target(116, 1), depth: target(75, 1), vertices: buffer(Kind::Vertices, &corners), indices, numbers: buffer(Kind::Numbers, &[0.0; 8]), shaders, held: vec![] }
    }
    unsafe fn begin(&mut self, pixel: &str) {
        let to = line::now();
        to.clear_state();
        self.held.clear();
        Orders::new(NO_CONTEXT).clear_colours(self.colours.colours, [0.1, 0.2, 0.3, 0.4]);
        Orders::new(NO_CONTEXT).clear_depth(self.depth.depth, true);
        self.hold(Body::Layout(vec![("POSITION", 2, 0), ("TEXCOORD", 16, 16)].into_iter().map(|(n, format, offset)| Element { name: std::ffi::CString::new(n).unwrap(), number: 0, format, slot: 0, offset, per_instance: false, step: 0 }).collect()));
        to.layout(self.held[0].0);
        to.shader(1, self.shaders["corners"].0);
        to.shader(0, self.shaders[pixel].0);
        to.vertices(self.vertices.0, 24);
        to.indices(self.indices.0);
        to.numbers(0, 0, self.numbers.0);
        to.topology(4);
        to.targets(&[self.colours.colours], self.depth.depth);
        to.viewport(Some([0.0, 0.0, SIDE as f32, SIDE as f32, 0.0, 1.0]));
        self.sides(Rasterizer { cull: 1, ..Rasterizer::usual(false) });
        self.depth(DepthStencil { depth: 0, stencil: 0, ..DepthStencil::usual(false) }, 0);
        self.blend(Blend::usual(), [1.0; 4], u32::MAX);
    }
    unsafe fn hold(&mut self, body: Body) -> Object {
        self.held.push(Owned(thing::new(body)));
        self.held.last().unwrap().0
    }
    unsafe fn sides(&mut self, d: Rasterizer) {
        line::now().sides(self.hold(Body::Sides(d)));
    }
    unsafe fn depth(&mut self, d: DepthStencil, reference: u32) {
        line::now().depth_state(self.hold(Body::Depth(d)), reference);
    }
    unsafe fn blend(&mut self, d: Blend, factor: [f32; 4], mask: u32) {
        line::now().blending(self.hold(Body::Blend(d)), &factor, mask);
    }
    unsafe fn sampler(&mut self, place: usize, d: Sampler) {
        line::now().sampler(0, place, self.hold(Body::Sampler(sampler(&d))));
    }
    unsafe fn square(&self, which: u32, colour: [f32; 4], how: [f32; 4]) {
        map_anew(NO_CONTEXT, self.numbers.0).unwrap().cast::<[[f32; 4]; 2]>().write([colour, how]);
        line::now().draw_indexed(6, 1, which * 6, 0, 0);
    }
    unsafe fn write(&mut self, name: &str) {
        let picture = self.colours.surface;
        self.write_of(name, picture, |at, x| at.cast::<f32>().add(x).read(), 4);
    }
    unsafe fn write_of(&mut self, name: &str, picture: Object, read: impl Fn(*const u8, usize) -> f32, parts: usize) {
        let copy = read_back::for_picture(Device1::NONE, picture).ok().unwrap();
        Orders::new(NO_CONTEXT).copy_first(copy.0, picture);
        let there = read_back::wait(NO_CONTEXT, copy.0).unwrap();
        let _ = write!(self.text, "{name} 0 0");
        for y in 0..SIDE as usize {
            for x in 0..SIDE as usize * parts {
                let _ = write!(self.text, " {}", read(there.data.add(y * there.row as usize), x));
            }
        }
        self.text.push('\n');
    }
}
const SAMPLER: Sampler = Sampler { filter: 0x15, address: [1; 3], mip_bias: 0.0, max_anisotropy: 1, comparison: 4, border: [0.0; 4], min_lod: 0.0, max_lod: 100.0 };

unsafe fn all_settings() -> String {
    let mut s = Scene::new();
    let mut chance = Chance(77);
    for (cull, front_counter_clockwise) in [(1, 0), (2, 0), (3, 0), (2, 1), (3, 1)] {
        s.begin("sides");
        s.sides(Rasterizer { cull, front_counter_clockwise, ..Rasterizer::usual(false) });
        s.square(0, [1.0, 0.0, 0.0, 1.0], [0.0; 4]);
        s.square(1, [0.0, 1.0, 0.0, 1.0], [0.0; 4]);
        s.write(&format!("cull_{cull}_{front_counter_clockwise}"));
    }
    for func in 1..=8 {
        for bias in [0, 100_000, -3_000_000] {
            s.begin("plain");
            let d = DepthStencil { stencil: 0, ..DepthStencil::usual(false) };
            s.depth(d, 0);
            s.square(0, [1.0, 0.0, 0.0, 1.0], [0.0; 4]);
            s.depth(DepthStencil { depth_func: func, depth_write: 0, ..d }, 0);
            s.sides(Rasterizer { cull: 1, depth_bias: bias, slope_scaled_depth_bias: if bias > 0 { 1.5 } else { 0.0 }, ..Rasterizer::usual(false) });
            s.square(1, [0.0, 1.0, 0.0, 1.0], [0.0; 4]);
            s.write(&format!("depth_{func}_{bias}"));
        }
    }
    // Each thing that a stencil can do, seen by who passes afterwards
    for op in 1..=8 {
        for func in 1..=8 {
            s.begin("plain");
            let face = |pass, func| crate::graphics::states::Face { fail: 1, depth_fail: 5, pass, func };
            let d = DepthStencil { depth: 1, stencil: 1, read_mask: 0xFF, write_mask: 0x3F, front: face(3, 8), back: face(7, 8), ..DepthStencil::usual(false) };
            s.depth(d, 5);
            s.square(0, [1.0, 0.0, 0.0, 1.0], [0.0; 4]);
            s.depth(DepthStencil { front: face(op, 8), back: face(op, 8), ..d }, 9);
            s.square(1, [0.0, 1.0, 0.0, 1.0], [0.0; 4]);
            s.depth(DepthStencil { depth: 0, front: face(1, func), back: face(1, func), read_mask: 0x0F, ..d }, 5);
            s.square(2, [0.0, 0.0, 1.0, 1.0], [0.0; 4]);
            s.write(&format!("stencil_{op}_{func}"));
        }
    }
    for src in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 14, 15] {
        for dest in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 14, 15] {
            s.begin("plain");
            let op = 1 + (src + dest) % 5;
            let alpha = |f: u32| match f { 3 => 5, 4 => 6, 9 => 7, 10 => 8, other => other };
            let mut b = Blend::usual();
            b.targets[0] = crate::graphics::states::Target { enable: 1, src, dest, op, src_alpha: alpha(src), dest_alpha: alpha(dest), op_alpha: 1 + src % 5, write_mask: if dest == 3 { 5 } else { 15 }, ..b.targets[0] };
            s.blend(b, [0.3, 0.5, 0.7, 0.9], u32::MAX);
            s.square(0, [0.4, 0.2, 0.0, 0.5], [0.0, 0.0, 0.0, 0.5]);
            s.square(1, [0.1, 0.6, 0.2, 0.25], [0.0, 0.0, 0.0, 0.5]);
            s.write(&format!("blend_{src}_{dest}"));
        }
    }
    for (i, part) in [Some([3, 4, 9, 12]), Some([-5, -5, 7, 40]), None].into_iter().enumerate() {
        s.begin("plain");
        s.sides(Rasterizer { cull: 1, scissor: 1, ..Rasterizer::usual(false) });
        line::now().rectangle(part);
        s.square(2, [1.0; 4], [0.0; 4]);
        s.write(&format!("rectangle_{i}"));
    }
    for (i, v) in [[2.0, 3.0, 9.0, 7.0, 0.0, 1.0], [-4.0, -4.0, 30.0, 20.0, 0.25, 0.5], [0.0, 0.0, 16.0, 16.0, 0.0, 0.02]].into_iter().enumerate() {
        s.begin("plain");
        s.depth(DepthStencil { stencil: 0, ..DepthStencil::usual(false) }, 0);
        line::now().viewport(Some(v));
        s.square(0, [1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0]);
        s.square(1, [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0]);
        s.write(&format!("viewport_{i}"));
    }
    // Strips that are cut, numbers of vertices and of copies
    for (name, topology, count, copies, first, base) in [("strip", 5, 6, 1, 18, 0), ("lines", 2, 6, 1, 0, 0), ("line_strip", 3, 6, 1, 18, 0), ("copies", 4, 6, 3, 0, 0), ("base", 4, 6, 2, 0, 4)] {
        s.begin("plain");
        line::now().shader(1, s.shaders["moved"].0);
        line::now().topology(topology);
        map_anew(NO_CONTEXT, s.numbers.0).unwrap().cast::<[[f32; 4]; 2]>().write([[0.5; 4], [0.0, 0.0, 0.0, 1.0]]);
        line::now().draw_indexed(count, copies, first, base, 0);
        s.write(&format!("moved_{name}"));
    }
    s.begin("plain");
    s.sides(Rasterizer { cull: 1, fill: 2, ..Rasterizer::usual(false) });
    s.square(0, [1.0; 4], [0.0; 4]);
    s.write("wires");

    // ---- pictures ----
    for format in [28, 61, 49, 24, 26, 85, 65, 115, 10, 54, 41, 87, 88, 31, 35, 11, 71, 74, 77, 80, 83, 98, 56, 51, 2] {
        for mips in [1, 5] {
            s.begin("levels");
            let form = Form { size: [16, 16, 1], mips, format, ..Form::FLAT };
            let data: Vec<u32> = (0..1024).map(|_| match format {
                2 | 41 => chance.next().to_bits(),
                10 => (chance.whole() & 0x3BFF_3BFF) % 0x3C00_3C00,
                26 => chance.whole() & 0x7FDF_FBFF & !0x4002_0040,
                54 => chance.whole() & 0x3BFF_3BFF,
                _ => chance.whole(),
            }).collect();
            let parts: Vec<Pixels> = (0..mips).map(|m| Pixels { data: data.as_ptr().cast(), row: 256 >> m, slice: 0 }).collect();
            let mut to = null_mut();
            if make(form, &parts, &mut to) < 0 {
                let _ = writeln!(s.text, "format_{format}_{mips} skipped");
                continue;
            }
            s.held.push(Owned(to));
            let view = Owned(of_view(picture::seen(to)));
            line::now().view(0, 0, view.0);
            s.held.push(view);
            s.sampler(0, Sampler { filter: if mips == 1 { 0 } else { 0x15 }, ..SAMPLER });
            s.square(2, [1.0; 4], [1.0, 4.0, 0.0, 0.0]);
            s.write(&format!("format_{format}_{mips}"));
        }
    }
    let data: Vec<u32> = (0..1024).map(|_| chance.whole()).collect();
    for (i, d) in [
        Sampler { address: [2; 3], ..SAMPLER },
        Sampler { address: [3; 3], filter: 0x14, ..SAMPLER },
        Sampler { address: [4; 3], border: [1.0; 4], ..SAMPLER },
        Sampler { address: [4; 3], border: [0.0, 0.0, 0.0, 1.0], ..SAMPLER },
        Sampler { address: [5; 3], filter: 1, ..SAMPLER },
        Sampler { mip_bias: 1.5, ..SAMPLER },
        Sampler { min_lod: 2.0, ..SAMPLER },
        Sampler { max_lod: 0.5, filter: 0x10, ..SAMPLER },
        Sampler { filter: 4, mip_bias: -1.0, ..SAMPLER },
    ]
    .into_iter()
    .enumerate()
    {
        for pixel in ["pixels", "levels"] {
            s.begin(pixel);
            let parts: Vec<Pixels> = (0..5).map(|m| Pixels { data: data[m * 100..].as_ptr().cast(), row: 64 >> m, slice: 0 }).collect();
            let mut to = null_mut();
            assert!(make(Form { size: [16, 16, 1], mips: 5, ..Form::FLAT }, &parts, &mut to) >= 0);
            s.held.push(Owned(to));
            let view = Owned(of_view(picture::seen(to)));
            line::now().view(0, 0, view.0);
            s.held.push(view);
            s.sampler(0, d);
            s.square(0, [1.0; 4], [2.7, 4.0, 0.0, 0.0]);
            s.write(&format!("sampler_{i}_{pixel}"));
        }
    }
    // A cube, each side its own pixels
    s.begin("around");
    let parts: Vec<Pixels> = (0..6).map(|m| Pixels { data: data[m * 100..].as_ptr().cast(), row: 32, slice: 0 }).collect();
    let mut to = null_mut();
    assert!(make(Form { size: [8, 8, 1], slices: 6, is_cube: true, ..Form::FLAT }, &parts, &mut to) >= 0);
    s.held.push(Owned(to));
    let view = Owned(of_view(picture::seen(to)));
    line::now().view(0, 2, view.0);
    s.sampler(0, Sampler { filter: 0, ..SAMPLER });
    for way in [0.3, -0.3, 2.0, -2.0] {
        s.square(2, [1.0; 4], [way, 0.0, 0.0, 0.0]);
        s.write(&format!("cube_{way}"));
    }
    drop(view);

    // ---- targets ----
    for samples in [1, 4] {
        for mask in [u32::MAX, 5] {
            let (many, depth, flat) = (target(21, samples), target(75, samples), target(21, 1));
            s.begin("plain");
            Orders::new(NO_CONTEXT).clear_colours(many.colours, [0.0, 0.25, 0.5, 1.0]);
            Orders::new(NO_CONTEXT).clear_depth(depth.depth, true);
            s.depth(DepthStencil { stencil: 0, ..DepthStencil::usual(false) }, 0);
            s.blend(Blend::usual(), [1.0; 4], mask);
            line::now().targets(&[many.colours], depth.depth);
            s.square(0, [1.0, 0.0, 0.0, 1.0], [0.0; 4]);
            s.square(1, [0.0, 1.0, 0.0, 1.0], [0.0; 4]);
            if samples == 4 {
                Orders::new(NO_CONTEXT).resolve(flat.surface, many.surface);
                s.write_of(&format!("resolved_{mask}"), flat.surface, |at, x| at.add(x).read().into(), 4);
                let view = Owned(of_view(picture::seen(many.surface)));
                line::now().shader(0, s.shaders["sample_of"].0);
                line::now().targets(&[s.colours.colours], null_mut());
                line::now().view(0, 1, view.0);
                s.blend(Blend::usual(), [1.0; 4], u32::MAX);
                for i in 0..4 {
                    s.square(2, [1.0; 4], [i as f32, 0.0, 0.0, 0.0]);
                    s.write(&format!("sample_{i}_{mask}"));
                }
            } else {
                Orders::new(NO_CONTEXT).copy_part(flat.surface, many.surface, &[3, 2, 0, 11, 9, 1]);
                s.write_of(&format!("part_{mask}"), flat.surface, |at, x| at.add(x).read().into(), 4);
            }
        }
    }
    // Depth is drawn, compared with, and read
    for format in [75, 82, 77] {
        let depth = target(format, 1);
        s.begin("plain");
        Orders::new(NO_CONTEXT).clear_depth(depth.depth, false);
        s.depth(DepthStencil { stencil: 0, ..DepthStencil::usual(false) }, 0);
        line::now().targets(&[], depth.depth);
        line::now().shader(0, null_mut());
        s.square(0, [0.0; 4], [0.0; 4]);
        s.square(1, [0.0; 4], [0.0; 4]);
        line::now().targets(&[s.colours.colours], null_mut());
        line::now().shader(0, s.shaders["shadow"].0);
        let view = Owned(of_view(picture::seen(depth.surface)));
        line::now().view(0, 3, view.0);
        s.sampler(0, Sampler { filter: 0, address: [3; 3], ..SAMPLER });
        s.sampler(1, Sampler { filter: 0x95, address: [3; 3], ..SAMPLER });
        s.square(2, [0.0; 4], [0.55, 0.0, 0.0, 0.0]);
        s.write(&format!("shadow_{format}"));
    }
    // All slices of a deep picture at once
    s.begin("of_slice");
    let deep = super::making::Deep::new(&super::card::Card { device: Device1::NONE, context: NO_CONTEXT }, [16, 16, 4], 2).unwrap();
    line::now().targets(&[deep.target.0], null_mut());
    line::now().shader(2, s.shaders["several"].0);
    s.square(0, [1.0; 4], [0.0; 4]);
    line::now().shader(2, null_mut());
    line::now().shader(0, s.shaders["inside"].0);
    line::now().targets(&[s.colours.colours], null_mut());
    line::now().view(0, 4, deep.view.0);
    s.sampler(0, SAMPLER);
    for z in [0.1, 0.4, 0.5, 0.9] {
        s.square(2, [0.0; 4], [z, 0.0, 0.0, 0.0]);
        s.write(&format!("slices_{z}"));
    }
    core::mem::take(&mut s.text)
}

#[test]
fn every_setting() {
    let Ok(file) = std::env::var("SETTINGS") else { return };
    unsafe {
        let mut card = Any::NONE;
        assert!(libraries::create_device(null_mut(), std::env::var_os("DX12_CHECKS").is_some(), &mut card) >= 0);
        std::fs::write(file, all_settings()).unwrap();
    }
}
#[test]
fn every_shader() {
    let (Ok(folder), Ok(file)) = (std::env::var("SHADERS"), std::env::var("PIXELS")) else { return };
    let low = std::env::var("LOW").ok().and_then(|l| l.parse().ok()).unwrap_or(0.0);
    unsafe {
        let mut card = Any::NONE;
        assert!(libraries::create_device(null_mut(), std::env::var_os("DX12_CHECKS").is_some(), &mut card) >= 0);
        std::fs::write(file, all_shaders(&folder, low)).unwrap();
    }
}

/// How long the processor needs for a draw, as one of a level: every one has other numbers, and some have other pictures and shaders.
/// `SPEED=<number of draws>`, and only with a build for speed
#[test]
fn speed() {
    let Some(draws) = std::env::var("SPEED").ok().and_then(|n| n.parse::<usize>().ok()) else { return };
    unsafe {
        let mut card = Any::NONE;
        assert!(libraries::create_device(null_mut(), false, &mut card) >= 0);
        let mut s = Scene::new();
        let pixels = ["pixels", "levels"];
        let views: Vec<Owned> = (0..400u32)
            .map(|i| {
                let data = [i; 16];
                let mut to = null_mut();
                assert!(make(Form { size: [4, 4, 1], ..Form::FLAT }, &[Pixels { data: data.as_ptr().cast(), row: 16, slice: 0 }], &mut to) >= 0);
                let _picture = Owned(to);
                Owned(of_view(picture::seen(to)))
            })
            .collect();
        let numbers: Vec<Owned> = (0..3).map(|_| buffer(Kind::Numbers, &[0.0; 64])).collect();
        s.begin("pixels");
        s.sampler(0, SAMPLER);
        let (mut best, mut best_sent) = (f64::MAX, f64::MAX);
        for frame in 0..30 {
            let start = std::time::Instant::now();
            let to = line::now();
            for i in 0..draws {
                if i % 8 == 0 {
                    to.shader(0, s.shaders[pixels[i / 8 % 2]].0);
                }
                if i % 4 == 0 {
                    for place in 0..6 {
                        to.view(0, place, views[(i + place * 7) % views.len()].0);
                    }
                }
                for (place, n) in numbers.iter().enumerate() {
                    if place == 0 || i % 4 == 0 {
                        map_anew(NO_CONTEXT, n.0).unwrap().cast::<[f32; 64]>().write([(i + frame) as f32; 64]);
                        to.numbers(place % 2, place, n.0);
                    }
                }
                to.draw_indexed(6, 1, 12, 0, 0);
            }
            let drawn = start.elapsed().as_secs_f64();
            to.finish();
            best = best.min(drawn);
            best_sent = best_sent.min(start.elapsed().as_secs_f64());
        }
        println!("speed: {:.0} ns for a draw, {:.0} with the graphics card", best / draws as f64 * 1e9, best_sent / draws as f64 * 1e9);
    }
}

/// What other threads write down has to look as if this one had drawn it, also in what comes before and after it.
pub unsafe fn several_threads() {
    use super::lists;
    struct Share(Object, Object);
    struct Lent<'a>(&'a dyn Fn(Object, Object, usize, usize));
    // SAFETY: what is lent is only read, and stays until the threads are done.
    unsafe impl Send for Share {}
    unsafe impl Send for Lent<'_> {}
    let mut s = Scene::new();
    let mut chance = Chance(5);
    let views: Vec<Owned> = (0..8)
        .map(|_| {
            let data: Vec<u32> = (0..16).map(|_| chance.whole()).collect();
            let mut to = null_mut();
            assert!(make(Form { size: [4, 4, 1], ..Form::FLAT }, &[Pixels { data: data.as_ptr().cast(), row: 16, slice: 0 }], &mut to) >= 0);
            let _picture = Owned(to);
            Owned(of_view(picture::seen(to)))
        })
        .collect();
    const THREADS: usize = 3;
    let shown = target(116, 1);
    let shown_view = Owned(of_view(picture::seen(shown.surface)));
    s.begin("pixels");
    s.hold(Body::Sampler(sampler(&SAMPLER)));
    let [layout, sides, blending, sampler] = [0, 1, s.held.len() - 2, s.held.len() - 1].map(|i| s.held[i].0);
    let depth = s.hold(Body::Depth(DepthStencil { stencil: 0, ..DepthStencil::usual(false) }));
    let contexts: Vec<Owned> = (0..THREADS).map(|_| Owned(lists::new(Device1::NONE).expect("a list for another thread"))).collect();
    let numbers: Vec<Owned> = (0..=THREADS).map(|_| buffer(Kind::Numbers, &[0.0; 8])).collect();
    // One part of the scene, on any thread
    let (shaders, colours, depths, vertices, indices) = ([s.shaders["corners"].0, s.shaders["pixels"].0], s.colours.colours, s.depth.depth, s.vertices.0, s.indices.0);
    let part = |context: Object, numbers: Object, share: usize, frame: usize| {
        let to = line::line(context);
        to.layout(layout);
        to.shader(1, shaders[0]);
        to.shader(0, shaders[1]);
        to.sides(sides);
        to.depth_state(depth, 0);
        to.blending(blending, &[1.0; 4], u32::MAX);
        to.sampler(0, 0, sampler);
        to.vertices(vertices, 24);
        to.indices(indices);
        to.topology(4);
        to.numbers(0, 0, numbers);
        to.targets(&[colours], depths);
        to.viewport(Some([0.0, 0.0, SIDE as f32, SIDE as f32, 0.0, 1.0]));
        for i in 0..40 {
            let n = share * 40 + i + frame;
            to.view(0, 0, if i % 9 == 8 { shown_view.0 } else { views[n % views.len()].0 });
            map_anew(context, numbers).unwrap().cast::<[[f32; 4]; 2]>().write([[1.0 / (1 + n % 5) as f32, 0.7, 1.0 / (1 + n % 3) as f32, 1.0], [1.0 + (n % 4) as f32, 0.0, 0.0, 0.0]]);
            to.viewport(Some([(n * 7 % 16) as f32, (n * 5 % 16) as f32, 12.0, 9.0, 0.0, 1.0]));
            to.draw_indexed(6, 1, (n as u32 % 2) * 6, 0, 0);
        }
    };
    let mut seen = vec![];
    for with_threads in [false, true, true] {
        for frame in 0..12 {
            let main = NO_CONTEXT;
            Orders::new(main).clear_colours(shown.colours, [0.2, 0.9, frame as f32 * 0.05, 1.0]);
            Orders::new(main).clear_colours(s.colours.colours, [0.1, 0.2, 0.3, 0.4]);
            Orders::new(main).clear_depth(s.depth.depth, true);
            part(main, numbers[THREADS].0, 7, frame);
            // Only the first list can be seen in every other picture: nothing is drawn over it.
            let shown_lists = if frame % 2 == 0 { THREADS } else { 1 };
            // A batch with hardly anything in it, so that the next one begins with what the threads wrote
            let little = || {
                line::now().send();
                Orders::new(main).clear_depth(s.depth.depth, true); // what follows is in front
                map_anew(main, numbers[THREADS].0).unwrap().cast::<[[f32; 4]; 2]>().write([[0.5; 4], [1.0, 0.0, 0.0, 0.0]]);
                line::now().draw_indexed(6, 1, 0, 0, 0);
                line::now().send();
            };
            if with_threads {
                let given: Vec<Share> = std::thread::scope(|all| {
                    let jobs: Vec<_> = (0..THREADS)
                        .map(|i| {
                            let (own, part) = (Share(contexts[i].0, numbers[i].0), Lent(&part));
                            all.spawn(move || {
                                let (own, part) = (&own, &part);
                                part.0(own.0, own.1, i, frame);
                                Share(lists::finish(own.0).expect("a list"), null_mut())
                            })
                        })
                        .collect();
                    // The one that draws goes on meanwhile, and may even send.
                    part(main, numbers[THREADS].0, 8, frame);
                    if frame % 3 == 0 {
                        line::now().send();
                    }
                    jobs.into_iter().map(|j| j.join().unwrap()).collect()
                });
                little();
                for list in &given[..shown_lists] {
                    lists::replay(main, list.0);
                }
                given.into_iter().for_each(|list| drop(Owned(list.0)));
            } else {
                part(main, numbers[THREADS].0, 8, frame);
                little();
                for i in 0..shown_lists {
                    part(main, numbers[i].0, i, frame);
                }
            }
            if frame % 2 == 0 {
                part(main, numbers[THREADS].0, 9, frame);
            } else {
                // Many numbers, but only one corner of the picture
                line::now().viewport(Some([0.0, 0.0, 1.0, 1.0, 0.0, 1.0]));
                line::now().view(0, 0, views[0].0);
                line::now().numbers(0, 0, numbers[THREADS].0);
                for _ in 0..50 {
                    map_anew(main, numbers[THREADS].0).unwrap().cast::<[[f32; 4]; 2]>().write([[0.0; 4], [1.0, 0.0, 0.0, 0.0]]);
                    line::now().draw_indexed(6, 1, 0, 0, 0);
                }
            }
            s.write("threads");
        }
        seen.push(core::mem::take(&mut s.text));
    }
    line::now().clear_state();
    assert!(seen[0] == seen[1] && seen[1] == seen[2], "other threads draw something else");
}
#[test]
fn threads() {
    unsafe {
        let mut card = Any::NONE;
        assert!(libraries::create_device(null_mut(), std::env::var_os("DX12_CHECKS").is_some(), &mut card) >= 0);
        several_threads();
    }
}

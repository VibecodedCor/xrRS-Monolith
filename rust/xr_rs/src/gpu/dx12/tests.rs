//! Draws with a real graphics card, or Windows' or Wine's own, without the engine, and looks at the pixels. There is one line of orders,
//! so all of it is one test. Only on Windows, with the feature `dx12`: `cargo test --features dx12 gpu::dx12`. A window opens for a moment.

use super::buffers::{map_anew, map_picture, unmap, xr_rs_buffers_make, xr_rs_buffers_send, Kind};
use super::card::{Card, Owned};
use super::card_orders::Orders;
use super::card_pictures::{xr_rs_card_picture, xr_rs_card_target, Ask, Kind as Pictures, Target};
use super::making::{flat, seen, Deep};
use super::objects::{Answer, Any, Device1, Object, Window};
use super::rows::{Form as RowForm, Rows, Things};
use super::screen::{calls, Host, Screen};
use super::thing::{self, Body, Element};
use super::{libraries, line, pipelines, questions, read_back, shaders};
use crate::graphics::states::{Blend, DepthStencil, Rasterizer};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use windows::core::PCSTR;

const NO_CONTEXT: Object = null_mut();
const RGBA8: u32 = 28;
const PIXEL: usize = 0;
const VERTEX: usize = 1;
const COMPUTE: usize = 5;

unsafe fn shader(text: &str, entry: &CStr, target: &CStr) -> Owned {
    let code = pipelines::compile(text, PCSTR(entry.as_ptr().cast()), PCSTR(target.as_ptr().cast())).expect("the test's shader compiles");
    let bytes = core::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize());
    Owned::make(|to| shaders::make(Device1::NONE, 0, bytes, &mut *to)).unwrap()
}
unsafe fn target(ask: Ask) -> Target {
    let mut to = Target { surface: null_mut(), colours: null_mut(), depth: null_mut(), unordered: null_mut() };
    assert!(xr_rs_card_target(Device1::NONE, &ask, &mut to) >= 0);
    to
}
const ASK: Ask = Ask { width: 64, height: 64, format: 21, samples: 1, is_unordered: false, has_mips: false, is_standard_pattern: false, is_level_11: true };

/// The pixels of a picture with 4 bytes each
unsafe fn pixels(picture: Object) -> Vec<Vec<[u8; 4]>> {
    let [width, height] = read_back::look(picture).size;
    let copy = read_back::for_picture(Device1::NONE, picture).ok().unwrap();
    Orders::new(NO_CONTEXT).copy_first(copy.0, picture);
    let there = read_back::wait(NO_CONTEXT, copy.0).unwrap();
    (0..height as usize).map(|y| (0..width as usize).map(|x| there.data.add(y * there.row as usize + x * 4).cast::<[u8; 4]>().read()).collect()).collect()
}
fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
}

/// A corner: where it is, and where in the picture
type Corner = [f32; 5];
/// Two triangles over a part of the target
fn square(left: f32, top: f32, right: f32, bottom: f32, z: f32) -> [Corner; 4] {
    [[left, top, z, 0.0, 0.0], [right, top, z, 1.0, 0.0], [left, bottom, z, 0.0, 1.0], [right, bottom, z, 1.0, 1.0]]
}
const SQUARES: &str = "cbuffer some : register(b0) { float4 colour; }; cbuffer more : register(b2) { float4 add; };
Texture2D picture : register(t3); SamplerState s : register(s1);
void corners(float3 at : POSITION, float2 uv : TEXCOORD0, out float2 to : TEXCOORD0, out float4 place : SV_Position) { to = uv; place = float4(at, 1); }
float4 pixels(float2 uv : TEXCOORD0) : SV_Target { return picture.Sample(s, uv) * colour + add; }";

struct Drawing {
    vertices: Owned,
    indices: Owned,
    numbers: [Owned; 2],
    _all: Vec<Owned>,
    context: Object,
}
unsafe fn buffer(kind: Kind, size: usize, data: *const u8) -> Owned {
    Owned::make(|to| xr_rs_buffers_make(Device1::NONE, kind, size as u32, data, &mut *to)).unwrap()
}
unsafe fn numbers_in(context: Object, to: &Owned, colour: [f32; 4]) {
    let mut twice = [colour, [f32::NAN; 4]];
    assert!(xr_rs_buffers_send(context, to.0, twice.as_mut_ptr().cast(), 16, &mut false) >= 0);
}
impl Drawing {
    unsafe fn new() -> Self {
        Self::of(NO_CONTEXT)
    }
    /// With the line of a context
    unsafe fn of(context: Object) -> Self {
        let element = |name: &CStr, format, offset| Element { name: name.into(), number: 0, format, slot: 0, offset, per_instance: false, step: 0 };
        let layout = Owned(thing::new(Body::Layout(vec![element(c"POSITION", 6, 0), element(c"TEXCOORD", 16, 12)])));
        let (vertex, pixel) = (shader(SQUARES, c"corners", c"vs_5_0"), shader(SQUARES, c"pixels", c"ps_5_0"));
        let sides = Owned(thing::new(Body::Sides(Rasterizer { cull: 1, ..Rasterizer::usual(false) })));
        let depth = Owned(thing::new(Body::Depth(DepthStencil { stencil: 0, ..DepthStencil::usual(false) })));
        let blend = Owned(thing::new(Body::Blend(Blend::usual())));
        let new = Self {
            vertices: buffer(Kind::FrameVertices, 100_000, null()),
            indices: buffer(Kind::Indices, 12, [0u16, 1, 2, 2, 1, 3].as_ptr().cast()),
            numbers: [buffer(Kind::Numbers, 16, null()), buffer(Kind::Numbers, 16, null())],
            _all: vec![layout, vertex, pixel, sides, depth, blend],
            context,
        };
        new.bind();
        new
    }
    unsafe fn bind(&self) {
        let new = self;
        let [layout, vertex, pixel, sides, depth, blend] = &new._all[..] else { unreachable!() };
        let to = line::line(self.context);
        to.clear_state();
        to.layout(layout.0);
        to.shader(VERTEX, vertex.0);
        to.shader(PIXEL, pixel.0);
        to.sides(sides.0);
        to.depth_state(depth.0, 0);
        to.blending(blend.0, &[1.0; 4], u32::MAX);
        to.topology(4);
        to.vertices(new.vertices.0, 20);
        to.indices(new.indices.0);
        to.numbers(PIXEL, 0, new.numbers[0].0);
        to.numbers(PIXEL, 2, new.numbers[1].0);
        to.viewport(Some([0.0, 0.0, 64.0, 64.0, 0.0, 1.0]));
    }
    unsafe fn square(&self, at: [Corner; 4], colour: [f32; 4], add: [f32; 4]) {
        map_anew(self.context, self.vertices.0).unwrap().cast::<[Corner; 4]>().write(at);
        self.same_square(colour, add);
    }
    unsafe fn same_square(&self, colour: [f32; 4], add: [f32; 4]) {
        numbers_in(self.context, &self.numbers[0], colour);
        numbers_in(self.context, &self.numbers[1], add);
        line::line(self.context).draw_indexed(6, 1, 0, 0, 0);
    }
}

/// Clears, draws with buffers that change between draws, reads what was drawn to, hides by depth, sees nothing where nothing is bound
unsafe fn squares() {
    let to = target(ASK);
    let depth = target(Ask { format: 75, ..ASK });
    let d = Drawing::new();
    let orders = Orders::new(NO_CONTEXT);
    let picture = flat(Device1::NONE, [2, 1], 1, RGBA8, Some(&[0xFF00_00FF, 0xFF00_FF00])).ok().unwrap(); // red, green
    let view = seen(Device1::NONE, picture.0).unwrap();
    orders.clear_colours(to.colours, [0.0, 0.0, 1.0, 1.0]);
    orders.clear_depth(depth.depth, true);
    line::now().targets(&[to.colours], depth.depth);
    line::now().view(PIXEL, 3, view.0);
    d.square(square(-1.0, 1.0, 0.0, 0.0, 0.5), [1.0; 4], [0.0; 4]); // left above: red to green
    d.square(square(-1.0, 1.0, 1.0, 0.0, 0.8), [0.0; 4], [1.0, 1.0, 1.0, 1.0]); // behind it, white
    line::now().view(PIXEL, 3, null_mut());
    d.square(square(-1.0, 0.0, 0.0, -1.0, 0.5), [1.0; 4], [0.0, 0.0, 0.0, 0.5]); // left below: nothing but what is added
    let seen_now = pixels(to.surface);
    for (at, expected) in [([2, 2], [255, 0, 0, 255]), ([29, 29], [0, 255, 0, 255]), ([40, 10], [255; 4]), ([10, 40], [0, 0, 0, 128]), ([40, 40], [0, 0, 255, 255])] {
        assert!(near(seen_now[at[1]][at[0]], expected), "{at:?}: {:?}, not {expected:?}", seen_now[at[1]][at[0]]);
    }

    // What was drawn to is read, and what is drawn to can't be.
    let second = target(ASK);
    let first_seen = seen(Device1::NONE, to.surface).unwrap();
    line::now().view(PIXEL, 3, first_seen.0);
    line::now().targets(&[second.colours], null_mut());
    d.square(square(-1.0, 1.0, 1.0, -1.0, 0.0), [1.0; 4], [0.0; 4]);
    let copied = pixels(second.surface);
    assert!(near(copied[10][40], [255; 4]) && near(copied[40][40], [0, 0, 255, 255]), "{:?}", copied[10][40]);
    line::now().targets(&[to.colours], null_mut());
    d.square(square(-1.0, 1.0, 1.0, -1.0, 0.0), [1.0; 4], [0.0, 1.0, 0.0, 1.0]);
    assert!(near(pixels(to.surface)[10][40], [0, 255, 0, 255]));

    // Many batches: memory and descriptors go round. Nothing is loaded meanwhile, as in the game's menu.
    let asked = || super::gpu::gpu().pieces.asked.load(std::sync::atomic::Ordering::Relaxed);
    let mut first = 0;
    for i in 0..40 {
        if i == 10 {
            first = asked();
        }
        for j in 0..50 {
            let part = ((i * 50 + j) % 255) as f32 / 255.0;
            d.square(square(-1.0, 1.0, 1.0, -1.0, 0.0), [0.0; 4], [part, 0.0, 0.0, 1.0]);
        }
        line::now().finish();
    }
    assert_eq!(asked(), first, "memory grows with every picture");
    assert!(near(pixels(to.surface)[5][5], [(1999 % 255) as u8, 0, 0, 255]));
}

/// Shaders whose values have other names and places than the next one wants them under, as some of the game's
unsafe fn shaders_that_do_not_fit() {
    let to = target(ASK);
    let d = Drawing::new();
    line::now().targets(&[to.colours], null_mut());
    let vertex = |outs: &str| format!("void corners(float3 at : POSITION, float2 uv : TEXCOORD0, {outs}) {{ place = float4(at, 1); a = float4(1, 0, 0.5, 0.25); b = float2(0, 1); }}");
    let last = vertex("out float4 a : COLOR0, out float2 b : COLOR1, out float4 place : SV_Position");
    let first = vertex("out float4 place : SV_Position, out float4 a : COLOR0, out float2 b : COLOR1");
    let pixel = |ins: &str, result: &str| format!("float4 pixels({ins}) : SV_Target {{ return {result}; }}");
    for (before, after, expected) in [
        // by place, not by name
        (&last, pixel("float4 c : COLOR1, float2 d : TEXCOORD3", "float4(c.xz, d)"), [255, 128, 0, 255]),
        // wants more than there is
        (&last, pixel("float4 c : COLOR0, float4 d : COLOR1", "float4(d.yzw, c.x)"), [255, 0, 0, 255]),
        // position somewhere else, and nothing at all for the last one
        (&last, pixel("float4 c : COLOR0, float4 place : SV_Position, float4 d : COLOR5", "float4(place.x < 32, d.x, c.x, 1)"), [255, 0, 255, 255]),
        // position stands in the way
        (&first, pixel("float4 c : COLOR4, float4 d : COLOR1", "float4(d.xzw, 1)"), [255, 128, 64, 255]),
    ] {
        let (before, after) = (shader(before, c"corners", c"vs_5_0"), shader(&after, c"pixels", c"ps_5_0"));
        line::now().shader(VERTEX, before.0);
        line::now().shader(PIXEL, after.0);
        d.square(square(-1.0, 1.0, 1.0, -1.0, 0.0), [1.0; 4], [0.0; 4]);
        let now = pixels(to.surface)[10][10];
        assert!(near(now, expected), "{now:?}, not {expected:?}");
    }
}

unsafe fn smaller_sizes() {
    let to = target(Ask { samples: u32::MAX, ..ASK });
    let d = Drawing::new();
    Orders::new(NO_CONTEXT).clear_colours(to.colours, [1.0, 0.0, 0.0, 1.0]);
    line::now().targets(&[to.colours], null_mut());
    d.square(square(0.0, 1.0, 1.0, -1.0, 0.0), [0.0; 4], [0.0, 1.0, 0.0, 1.0]);
    let view = seen(Device1::NONE, to.surface).unwrap();
    Orders::new(NO_CONTEXT).make_mips(view.0);
    // Drawn as a single pixel, the smallest size is read.
    let small = target(Ask { width: 1, height: 1, ..ASK });
    line::now().targets(&[small.colours], null_mut());
    line::now().viewport(Some([0.0, 0.0, 1.0, 1.0, 0.0, 1.0]));
    line::now().view(PIXEL, 3, view.0);
    let text = SQUARES.replace("picture.Sample(s, uv)", "picture.Load(int3(0, 0, 6))");
    let pixel = shader(&text, c"pixels", c"ps_5_0");
    line::now().shader(PIXEL, pixel.0);
    d.square(square(-1.0, 1.0, 1.0, -1.0, 0.0), [1.0; 4], [0.0; 4]);
    assert!(near(pixels(small.surface)[0][0], [128, 128, 0, 255]), "{:?}", pixels(small.surface)[0][0]);
}

const THINGS: &str = "struct Three { uint a, b, c; }; StructuredBuffer<Three> things : register(t1); RWBuffer<uint> each : register(u0);
[numthreads(1, 1, 1)] void main(uint3 i : SV_DispatchThreadID) { Three t = things[i.x % 5]; uint at = i.x * 4; each[at] = t.a; each[at + 1] = t.b; each[at + 2] = t.c; each[at + 3] = each[at + 3] + 1; }";
const ROWS_ONLY: &str = "RWBuffer<uint> each : register(u0);
[numthreads(1, 1, 1)] void main(uint3 i : SV_DispatchThreadID) { uint at = i.x * 4; each[at] = i.x; each[at + 1] = i.x * 10; each[at + 2] = i.x * 100; each[at + 3] = each[at + 3] + 1; }";
/// What a thread gets to draw with. Only one has it at a time.
struct Worker {
    context: Owned,
    d: Option<Drawing>,
}
unsafe impl Send for Worker {}
#[derive(Clone, Copy)]
struct Shared<T>(T);
unsafe impl<T> Send for Shared<T> {}
impl<T> Shared<T> {
    fn get(self) -> T {
        self.0
    }
}
/// Several threads write down what they draw at the same time, and it is there in the order in which it is asked for.
unsafe fn on_several_threads() {
    use super::lists;
    let (to, other) = (target(ASK), target(ASK));
    let orders = Orders::new(NO_CONTEXT);
    let main = Drawing::new();
    let picture = flat(Device1::NONE, [1, 1], 1, RGBA8, Some(&[u32::MAX])).ok().unwrap();
    let (white, drawn) = (seen(Device1::NONE, picture.0).unwrap(), seen(Device1::NONE, other.surface).unwrap());
    let mut workers: Vec<Worker> = (0..3).map(|_| Worker { context: Owned(lists::new(Device1::NONE).unwrap()), d: None }).collect();
    let asked = || super::gpu::gpu().pieces.asked.load(std::sync::atomic::Ordering::Relaxed);
    let mut first = 0;
    for round in 0..60 {
        if round == 20 {
            first = asked();
        }
        let part = (round % 50) as f32 / 50.0;
        orders.clear_colours(to.colours, [0.0, 0.0, 0.0, 1.0]);
        // This one is drawn to right before, and read by all of them.
        orders.clear_colours(other.colours, [1.0, 1.0, part, 1.0]);
        main.bind();
        line::now().targets(&[to.colours], null_mut());
        line::now().view(PIXEL, 3, white.0);
        main.square(square(-1.0, 1.0, 1.0, -1.0, 0.0), [1.0; 4], [0.0; 4]);
        let (colours, white, drawn) = (Shared(to.colours), Shared(white.0), Shared(drawn.0));
        let lists: Vec<_> = std::thread::scope(|s| {
            let threads: Vec<_> = (workers.iter_mut().enumerate())
                .map(|(i, w)| {
                    s.spawn(move || {
                        let w = w;
                        let d = w.d.get_or_insert_with(|| Drawing::of(w.context.0));
                        d.bind();
                        let line = line::line(w.context.0);
                        line.targets(&[colours.get()], null_mut());
                        line.view(PIXEL, 3, white.get());
                        // Each covers the right part of the one before.
                        let left = -0.5 + i as f32 * 0.5;
                        d.square(square(left, 1.0, 1.0, -1.0, 0.0), [0.0; 4], [1.0; 4]);
                        for j in 0..300 {
                            line.view(PIXEL, 3, if j % 2 == 0 { white.get() } else { drawn.get() });
                            d.same_square([0.0, 0.0, 1.0, 0.0], [i as f32 * 0.25, j as f32 / 299.0, 0.0, 1.0]);
                        }
                        Shared(lists::finish(w.context.0).unwrap())
                    })
                })
                .collect();
            // Meanwhile this one draws as well.
            for _ in 0..200 {
                main.same_square([0.0; 4], [0.5, 0.5, 0.5, 1.0]);
            }
            threads.into_iter().map(|t| Owned(t.join().unwrap().get())).collect()
        });
        for list in &lists {
            lists::replay(NO_CONTEXT, list.0);
        }
        drop(lists);
        // All is bound as before.
        map_anew(NO_CONTEXT, main.vertices.0).unwrap().cast::<[Corner; 4]>().write(square(-1.0, 1.0, 1.0, 0.75, 0.0));
        main.same_square([0.0; 4], [0.0, 0.0, 1.0, 1.0]);
        if round % 10 == 9 {
            let now = pixels(to.surface);
            let blue = (part * 255.0 + 0.5) as u8;
            for (x, expected) in [(5, [128, 128, 128, 255]), (20, [0, 255, blue, 255]), (40, [64, 255, blue, 255]), (60, [128, 255, blue, 255])] {
                assert!(near(now[40][x], expected), "{round}, {x}: {:?}, not {expected:?}", now[40][x]);
            }
            assert!(near(now[2][30], [0, 0, 255, 255]));
        } else {
            line::now().send();
        }
    }
    // Three pictures may be on their way.
    assert!(asked() - first < 8, "{} pages", asked() - first);
    // A list that nobody wants
    let w = &workers[0];
    w.d.as_ref().unwrap().bind();
    line::line(w.context.0).targets(&[to.colours], null_mut());
    w.d.as_ref().unwrap().same_square([0.0; 4], [1.0; 4]);
    drop(Owned(lists::finish(w.context.0).unwrap()));
    line::now().finish();
}
/// How long orders take, for `--nocapture`
unsafe fn speed() {
    let to = target(ASK);
    let d = Drawing::new();
    let pictures: Vec<_> = (0..16).map(|i| flat(Device1::NONE, [1, 1], 1, RGBA8, Some(&[i])).ok().unwrap()).collect();
    let views: Vec<_> = pictures.iter().map(|p| seen(Device1::NONE, p.0).unwrap()).collect();
    line::now().targets(&[to.colours], null_mut());
    line::now().viewport(Some([0.0, 0.0, 1.0, 1.0, 0.0, 1.0]));
    d.square(square(-1.0, 1.0, 1.0, -1.0, 0.0), [1.0; 4], [0.0; 4]);
    for (name, each) in [("numbers", usize::MAX), ("numbers and a picture", 1)] {
        let (mut best, mut number) = (f64::MAX, 0.0);
        for _ in 0..6 {
            line::now().finish();
            let begin = std::time::Instant::now();
            for i in 0..3000 {
                number += 1.0;
                if each == 1 {
                    line::now().view(PIXEL, 3, views[i % 16].0);
                }
                d.same_square([number; 4], [0.0; 4]);
            }
            best = best.min(begin.elapsed().as_nanos() as f64 / 3000.0);
        }
        eprintln!("SPEED {name}: {best:.0} ns a draw");
    }
}

/// A level is loaded, and no picture is drawn meanwhile. What was copied from has to be used again.
unsafe fn loading_much() {
    let asked = || super::gpu::gpu().pieces.asked.load(std::sync::atomic::Ordering::Relaxed);
    let (first, data) = (asked(), vec![7u8; 1 << 20]);
    let mut last = None;
    for _ in 0..600 {
        last = Some(buffer(Kind::Vertices, data.len(), data.as_ptr()));
    }
    // 600 MB, of which 4 batches of 64 MB may be on their way, in pages of 4 MB
    assert!(asked() - first <= 66, "{} pages", asked() - first);
    let copy = read_back::for_bytes(Device1::NONE, 1 << 20).unwrap();
    Orders::new(NO_CONTEXT).copy(copy.0, last.unwrap().0);
    let there = read_back::wait(NO_CONTEXT, copy.0).unwrap();
    assert!(core::slice::from_raw_parts(there.data.cast::<u8>(), 1 << 20) == &data[..]);
}

/// Files of pictures, as screenshots and saved games want them
unsafe fn files_of_pictures() {
    use super::d3dx::{remake, save};
    use crate::graphics::screenshot::Kind as File;
    use crate::graphics::shader_compile::Owned as Saved;
    windows::core::link!("ole32.dll" "system" fn CoInitializeEx(reserved: *mut c_void, how: u32) -> i32);
    CoInitializeEx(null_mut(), 0);
    let to = target(ASK);
    Orders::new(NO_CONTEXT).clear_colours(to.colours, [1.0, 0.5, 0.0, 0.25]);
    let file = |picture: Object, kind: File| {
        let mut saved = Saved::NONE;
        let answer = save(NO_CONTEXT, picture, kind, &mut saved.0, 0);
        assert!(answer >= 0, "{answer:#x}");
        saved.bytes().to_vec()
    };
    let (png, jpg, bmp) = (file(to.surface, File::Png), file(to.surface, File::Jpg), file(to.surface, File::Bmp));
    for (name, file) in [("png", &png), ("jpg", &jpg), ("bmp", &bmp)] {
        if let Some(folder) = std::env::var_os("DX12_FILES") {
            std::fs::write(std::path::Path::new(&folder).join(format!("test.{name}")), file).unwrap();
        }
    }
    assert!(png.starts_with(b"\x89PNG") && jpg.starts_with(&[0xFF, 0xD8]) && bmp.starts_with(b"BM"));
    assert_eq!(bmp[bmp.len() - 3..], [0, 128, 255]);
    for (format, mips, size) in [(71, 1, 128 + 32 * 32 / 2), (77, 1, 128 + 32 * 32), (RGBA8, 0, 128 + 4 * 1365)] {
        let new = flat(Device1::NONE, [32, 32], mips, format, None).ok().unwrap();
        assert!(remake(NO_CONTEXT, to.surface, null(), new.0) >= 0);
        assert_eq!(file(new.0, File::Dds).len(), size);
    }
}

/// Rows that compute shaders write and count, things that the processor writes, and a deep picture
unsafe fn computing() {
    let card = Card { device: Device1::NONE, context: NO_CONTEXT };
    let rows = Rows::new(&card, &RowForm { rows: 8, whole: true, written: true, counts: true }).unwrap();
    let things = Things::new(Device1::NONE, 5, 12).unwrap();
    let to = line::now();
    to.clear_state();
    // Wine's own compiler doesn't know structured buffers. There, only the rows are looked at.
    let has_things = pipelines::compile(THINGS, windows::core::s!("main"), windows::core::s!("cs_5_0")).is_ok();
    if !has_things {
        eprintln!("NOT TESTED: structured buffers, for the compiler doesn't know them");
    }
    let fill = shader(if has_things { THINGS } else { ROWS_ONLY }, c"main", c"cs_5_0");
    let orders = Orders::new(NO_CONTEXT);
    orders.clear_written(rows.written.as_ref().unwrap().0);
    to.shader(COMPUTE, fill.0);
    to.view(COMPUTE, 1, things.view.0);
    orders.set_written(0, rows.each.as_ref().unwrap().0);
    for round in 0..3u32 {
        let at = map_anew(NO_CONTEXT, things.buffer.0).unwrap().cast::<[u32; 3]>();
        (0..5).for_each(|i| at.add(i as usize).write([i + round, 10 * i, 100 * i]));
        unmap(NO_CONTEXT, things.buffer.0);
        to.compute([8, 1, 1]);
    }
    let copy = read_back::for_bytes(Device1::NONE, 128).unwrap();
    orders.copy(copy.0, rows.buffer.0);
    let there = core::slice::from_raw_parts(read_back::wait(NO_CONTEXT, copy.0).unwrap().data.cast::<[u32; 4]>(), 8);
    let expected = if has_things { ([5, 30, 300, 3], [4, 20, 200, 3]) } else { ([3, 30, 300, 3], [7, 70, 700, 3]) };
    assert_eq!((there[3], there[7]), expected);
    // As many groups as the third row says
    orders.write_first(rows.buffer.0, &[crate::math::Vec4::new(f32::from_bits(2), f32::from_bits(1), f32::from_bits(1), 0.0)]);
    let second = Rows::new(&card, &RowForm { rows: 8, whole: true, written: true, counts: false }).unwrap();
    orders.clear_written(second.written.as_ref().unwrap().0);
    orders.set_written(0, second.each.as_ref().unwrap().0);
    to.compute_from(rows.buffer.0, 0);
    orders.copy(copy.0, second.buffer.0);
    let there = core::slice::from_raw_parts(read_back::wait(NO_CONTEXT, copy.0).unwrap().data.cast::<[u32; 4]>(), 8);
    assert_eq!((there[1][3], there[2][3]), (1, 0));
    assert!(Deep::new(&card, [8, 8, 8], 10).is_some());
}

/// Films, and how many pixels were seen
unsafe fn films_and_questions() {
    let d = Drawing::new();
    let to = target(ASK);
    let (mut film, mut view) = (null_mut(), null_mut());
    assert!(xr_rs_card_picture(Device1::NONE, Pictures::Film, 4, 4, null(), &mut film, Some(&mut view)) >= 0);
    let (film, view) = (Owned(film), Owned(view));
    let mut question = null_mut();
    assert!(questions::make(Device1::NONE, questions::Question::Seen, &mut question));
    let question = Owned(question);
    line::now().targets(&[to.colours], null_mut());
    line::now().view(PIXEL, 3, view.0);
    for colour in [0xFF00_00FFu32, 0xFFFF_0000] {
        let (at, row) = map_picture(NO_CONTEXT, film.0).unwrap();
        (0..16).for_each(|i| at.add(i / 4 * row as usize + i % 4 * 4).cast::<u32>().write(colour));
        unmap(NO_CONTEXT, film.0);
        questions::begin(NO_CONTEXT, question.0);
        d.square(square(-1.0, 1.0, 0.0, 0.0, 0.0), [1.0; 4], [0.0; 4]);
        questions::end(NO_CONTEXT, question.0);
        assert!(near(pixels(to.surface)[10][10], colour.to_le_bytes()));
        let mut seen = 0u64;
        assert_eq!((questions::answer(NO_CONTEXT, question.0, &mut seen), seen), (Ok(true), 32 * 32));
    }
}

// ---- the window ----

#[link(name = "user32")]
extern "system" {
    fn CreateWindowExA(more: u32, class: *const c_char, name: *const c_char, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Window, menu: *mut c_void, of: *mut c_void, with: *mut c_void) -> Window;
    fn DestroyWindow(window: Window) -> i32;
}
static mut WINDOW: Window = null_mut();
static mut REFRESH: f32 = 0.0;
unsafe extern "C" fn log(text: *const c_char) {
    eprintln!("{}", CStr::from_ptr(text).to_string_lossy());
}
unsafe extern "C" fn failed(answer: Answer, what: *const c_char) {
    panic!("{}: {answer:#x}", CStr::from_ptr(what).to_string_lossy());
}
unsafe extern "C" fn monitor(to: *mut [i32; 4]) {
    *to = [0, 0, 1024, 768];
}
unsafe extern "C" fn have_sizes() -> i32 {
    1
}
unsafe extern "C" fn set_sizes(_: *const [u32; 2], _: u32) {}
unsafe extern "C" fn nothing() {}
unsafe extern "C" fn device_window() -> Window {
    WINDOW
}
/// Opens it, clears each picture, makes the window another size, and closes it
unsafe fn window() {
    WINDOW = CreateWindowExA(0, c"STATIC".as_ptr(), c"AnomalyDX12".as_ptr(), 0x10CF_0000, 50, 50, 640, 480, null_mut(), null_mut(), null_mut(), null_mut());
    assert!(!WINDOW.is_null());
    let host = Host {
        create_factory: libraries::create_factory,
        create_device: libraries::create_device,
        log,
        failed,
        monitor,
        have_sizes,
        set_sizes,
        known_size: nothing,
        made: nothing,
        device_window,
        refresh: &raw mut REFRESH,
    };
    crate::engine_settings::g_screenmode.set(0);
    let mut screen: Screen = core::mem::zeroed();
    screen.begin(WINDOW);
    for size in [[640, 480], [800, 600]] {
        crate::engine_settings::psCurrentVidMode.set(size);
        if screen.device.is_none() { calls::xr_rs_screen_open(&mut screen, &host) } else { calls::xr_rs_screen_reset(&mut screen, WINDOW, &host) }
        for i in 0..8u8 {
            let colour = [i as f32 / 8.0, 0.25, 0.5, 1.0];
            Orders::new(NO_CONTEXT).clear_colours(screen.base_rt.0, colour);
            Orders::new(NO_CONTEXT).clear_depth(screen.base_zb.0, true);
            let now = pixels(calls::window_picture());
            assert_eq!([now[0].len() as u32, now.len() as u32], screen.size());
            assert!(near(now[9][9], [i * 32, 64, 128, 255]), "{:?}", now[9][9]);
            assert!(calls::xr_rs_screen_present(&screen) >= 0);
        }
        assert_eq!(calls::xr_rs_screen_state(&screen), 0);
    }
    calls::xr_rs_screen_close(&mut screen, &host);
    DestroyWindow(WINDOW);
}

#[test]
fn draws() {
    unsafe {
        let mut card = Any::NONE;
        assert!(libraries::create_device(null_mut(), std::env::var_os("DX12_CHECKS").is_some(), &mut card) >= 0, "no graphics card with Direct3D 12");
        for (name, test) in [("squares", squares as unsafe fn()), ("shaders that do not fit", shaders_that_do_not_fit), ("smaller sizes", smaller_sizes), ("on several threads", on_several_threads), ("speed", speed), ("loading much", loading_much), ("files of pictures", files_of_pictures), ("computing", computing), ("films and questions", films_and_questions), ("window", window)] {
            eprintln!("{name}");
            test();
            assert_eq!(super::gpu::gpu().lost(), None, "{name}");
        }
        line::now().clear_state();
        line::now().finish();
        card.Release();
    }
}

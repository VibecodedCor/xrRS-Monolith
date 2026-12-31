//! The bus in the game: how it reaches [`crate::shader_bus_ffi`], where scripts say what they wish for, and the rest of the
//! renderer. Ported from the host of `rendertarget_phase_bus.cpp`.
//!
//! Only the thread that draws comes here.

use super::host::{Engine, Lane, LaneNow, Now, PassSpec, Picture, Request, Status, TargetSpec, Text, OUTPUTS};
use super::*;
use crate::file_system::game::files;
use crate::gpu::dx11::card::Card;
use crate::graphics::backend::{Renderer, State};
use crate::graphics::blenders::bus::Pass as Drawing;
use crate::graphics::engine::engine;
use crate::graphics::library::xr_rs_shader_bus;
use crate::graphics::made_pictures::Vertex;
use crate::graphics::passes::canvas::{Scope, Target as Kept};
use crate::graphics::renderer;
use crate::graphics::shaders::{xr_rs_shader_drop, Element, Pass, Shader};
use crate::graphics::target::{self, Target, Wish};
use crate::graphics::textures::{self, *};
use crate::gpu::dx11::objects::Any;
use crate::math::Vec4;
use crate::shader_bus_ffi::{game as shared, *};
use crate::shader_bus_lanes as lanes;
use crate::shader_bus_specs::StatusOf;
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering::Relaxed};

/// `ShaderBus::text`: one that is not there is empty.
fn there(text: Text) -> Text {
    if text.is_null() { c"".as_ptr() } else { text }
}

// ---- The bus. SAFETY: lanes are those of the bus, which stay, and change only between two frames.

unsafe fn known<'a>(lane: Lane) -> &'a lanes::Lane {
    &*lane.cast()
}
unsafe fn read_back<'a>(lane: Lane) -> &'a mut lanes::Readback {
    &mut *known(lane).readback
}
extern "C-unwind" fn lane(lane: Lane, to: &mut LaneNow) {
    let l = unsafe { known(lane) };
    *to = LaneNow {
        id: there(l.id.as_ptr()),
        owner: there(l.owner.as_ptr()),
        rows: l.rows_bound.as_ptr().cast(),
        row_count: l.rows_bound.len() as u32,
        kind: l.kind.into(),
        buffer_kind: l.buffer_kind.into(),
        buffer_rows: l.buffer_rows,
        buffer_bound: l.buffer_bound,
        buffer_gpu: l.buffer_gpu.into(),
        buffer_args: l.buffer_args.into(),
        changes: l.changes,
    };
}
extern "C-unwind" fn find_lane(id: Text) -> Lane {
    unsafe { xr_rs_sb_find(shared(), id).cast() }
}
extern "C-unwind" fn request(lane: Lane, to: &mut Request) {
    let (l, r) = unsafe { (known(lane), read_back(lane)) };
    let now = &r.now;
    *to = Request {
        id: there(l.id.as_ptr()),
        from: there(now.source_id.as_ptr()),
        source: now.source.into(),
        reduce: now.reduce.into(),
        size: [now.w.into(), now.h.into()],
        middle: [now.x, now.y],
        first: now.first,
        count: now.count.into(),
        generation: r.generation,
        unused: 0,
    };
}
extern "C-unwind" fn land(lane: Lane, state: u32, frame: u32, values: *const Vec4, count: u32) {
    unsafe { xr_rs_sb_land(read_back(lane), state as u8, frame, values.cast(), count) }
}
extern "C-unwind" fn in_flight(lane: Lane, count: u32) {
    unsafe { read_back(lane) }.landed_in_flight = count as u8;
}
extern "C-unwind" fn status(id: Text, s: &Status) {
    let has_reason = unsafe { *s.reason } != 0;
    let status = StatusOf { state: s.state, width: s.size[0], height: s.size[1], bytes: s.bytes, fails: 0, reason: if has_reason { s.reason } else { null_mut() } };
    unsafe { xr_rs_sb_set_status(shared(), id, &status) };
}
extern "C-unwind" fn time(id: Text, time: &Vec4, frame: u32) {
    unsafe { xr_rs_sb_pass_ran(shared(), id, (&raw const *time).cast(), frame) };
}
extern "C-unwind" fn say(text: Text) {
    engine().say(unsafe { CStr::from_ptr(text) }.to_bytes());
}
extern "C-unwind" fn lane_texture(number: u32, id: &mut Text, name: &mut Text) -> bool {
    let Some(lane) = (unsafe { xr_rs_sb_at(shared(), number).as_ref() }) else { return false };
    (*id, *name) = (lane.id.as_ptr(), there(lane.texture_bound.as_ptr()));
    true
}

// ---- Things by name

extern "C-unwind" fn shader_file(name: Text, compute: bool, file: &mut [u8; 520]) -> bool {
    let ending: &[u8] = if compute { b".cs" } else { b".ps" };
    let name = [b"r3\\", unsafe { CStr::from_ptr(name) }.to_bytes(), ending].concat();
    let length = name.len().min(file.len() - 1);
    file[..length].copy_from_slice(&name[..length]);
    file[length] = 0;
    files().exists(Some(c"$game_shaders$"), &name[..length])
}
fn picture(of: &Target, owner: *mut c_void) -> Picture {
    let texture = of.texture.cast::<Texture>();
    // Its texture lives as long as the target. There is none if the card refused the target.
    let view = unsafe { texture.as_ref() }.map_or(null_mut(), Texture::seen);
    Picture { owner, surface: of.is.surface, target: of.is.colours, written: of.is.unordered, view, texture: texture.cast(), size: of.size, format: of.format, unused: 0 }
}
extern "C-unwind" fn engine_picture(which: Engine, to: &mut Picture) {
    let which = match which {
        Engine::Albedo => Kept::Color,
        Engine::Light => Kept::Accumulator,
        Engine::Scene => Kept::Generic0,
        Engine::Generic => Kept::Generic,
        Engine::Heat => Kept::Heat,
    };
    if let Some(target) = unsafe { renderer::target_now(which) } {
        *to = picture(target, null_mut());
    }
}
extern "C-unwind" fn make_picture(name: Text, width: u32, height: u32, format: u32, written: bool, mips: bool, to: &mut Picture) {
    let wish = Wish { size: [width, height], format, samples: 1, unordered: written, mips };
    unsafe {
        let target = target::make(&renderer::target_host(), CStr::from_ptr(name), &wish);
        *to = picture(&*target, target.cast());
    }
}
extern "C-unwind" fn drop_picture(target: *mut c_void) {
    unsafe { target::drop_one(&renderer::target_host(), target.cast()) }
}
fn textures() -> &'static textures::Host {
    (engine().textures)()
}
extern "C-unwind" fn make_alias(name: Text, texture: &mut *mut c_void) -> *mut c_void {
    *texture = unsafe { xr_rs_texture_get(textures(), name) }.cast();
    *texture
}
extern "C-unwind" fn show(texture: *mut c_void, buffer: Object, view: Object) {
    let Some(texture) = (unsafe { texture.cast::<Texture>().as_mut() }) else { return };
    if buffer.is_null() {
        unsafe { xr_rs_texture_show(textures(), texture, buffer) }
    } else {
        unsafe { xr_rs_texture_show_view(texture, buffer, view) }
    }
}
extern "C-unwind" fn show_surface(texture: *mut c_void, surface: Object) {
    if let Some(texture) = unsafe { texture.cast::<Texture>().as_mut() } {
        unsafe { xr_rs_texture_show(textures(), texture, surface) }
    }
}
extern "C-unwind" fn drop_alias(texture: *mut c_void) {
    unsafe { xr_rs_texture_drop(texture.cast()) }
}
extern "C-unwind" fn find_texture(name: Text, texture: &mut *mut c_void) -> *mut c_void {
    let is_known = unsafe { !xr_rs_texture_known(name).is_null() };
    let owner = make_alias(name, texture);
    // Only a new one is loaded right away, so one that was thrown out waits for that from here.
    if is_known && !owner.is_null() {
        unsafe { xr_rs_texture_load_beside(textures(), owner.cast()) };
    }
    owner
}
extern "C-unwind" fn look(texture: *mut c_void, frame: u32) -> Object {
    let texture = unsafe { &mut *texture.cast::<Texture>() };
    texture.used_in(frame); // no shader asks for it, so this keeps it loaded
    let surface = unsafe { xr_rs_texture_picture(textures(), texture) };
    if !surface.is_null() {
        unsafe { Any(surface).Release() };
    }
    surface
}
extern "C-unwind" fn make_shader(pass: &mut Drawing, _: Text) -> *mut c_void {
    unsafe { xr_rs_shader_bus(pass).cast() }
}
unsafe fn element_of<'a>(shader: *mut c_void, number: u32) -> Option<&'a Element> {
    shader.cast::<Shader>().as_ref().and_then(|s| s.element(number).as_ref())
}
unsafe fn pass_of<'a>(shader: *mut c_void) -> Option<&'a Pass> {
    element_of(shader, 0).and_then(|e| e.pass(0).as_ref())
}
extern "C-unwind" fn computes(shader: *mut c_void) -> bool {
    unsafe { pass_of(shader).is_some_and(|p| p.computes()) }
}
extern "C-unwind" fn drop_shader(shader: *mut c_void) {
    unsafe { xr_rs_shader_drop(shader.cast()) }
}

// ---- Drawing

fn card() -> Renderer {
    Renderer::game()
}
extern "C-unwind" fn bound(to: &mut [Object; OUTPUTS + 1]) {
    let (targets, depth) = unsafe { card().targets_now() };
    to[..OUTPUTS].copy_from_slice(&targets);
    to[OUTPUTS] = depth;
}
extern "C-unwind" fn set_target(which: u32, view: Object) {
    unsafe { card().target(which, view) }
}
extern "C-unwind" fn set_depth(view: Object) {
    unsafe { card().depth(view) }
}
extern "C-unwind" fn unbind(texture: *mut c_void) {
    unsafe { card().unbind(texture.cast()) }
}
extern "C-unwind" fn no_compute_pictures() {
    unsafe { card().no_compute_textures() }
}
extern "C-unwind" fn compute_shader(shader: *mut c_void) {
    if let Some(pass) = unsafe { pass_of(shader) } {
        unsafe { card().compute_pass(pass) }
    }
}
extern "C-unwind" fn element(shader: *mut c_void, number: u32) {
    if let Some(element) = unsafe { element_of(shader, number) } {
        unsafe { card().element(element, 0) }
    }
    const BOTH_SIDES: u32 = 1;
    unsafe { card().state(State::Cull, BOTH_SIDES) }
}
extern "C-unwind" fn pass_time(t: &Vec4) {
    unsafe { card().row(card().named(c"pass_time"), &[t.x, t.y, t.z, t.w]) }
}
extern "C-unwind" fn compute(x: u32, y: u32) {
    unsafe { card().compute(x, y, 1) };
}
extern "C-unwind" fn compute_from(buffer: Object, at: u32) {
    unsafe { card().compute_from(at, 0, 0, buffer) };
}
/// Of the corners among all vertices of the frame
static FIRST: AtomicU32 = AtomicU32::new(0);
extern "C-unwind" fn corners(all: &[Vertex; 4]) {
    FIRST.store(unsafe { card().fill_with(all) }, Relaxed);
}
extern "C-unwind" fn draw() {
    unsafe { renderer::four_corners(FIRST.load(Relaxed)) }
}

static GAME: host::Host = host::Host {
    lane,
    find_lane,
    request,
    land,
    in_flight,
    status,
    time,
    say,
    shader_file,
    engine: engine_picture,
    make_picture,
    drop_picture,
    make_alias,
    show,
    show_surface,
    drop_alias,
    lane_texture,
    find_texture,
    look,
    make_shader,
    computes,
    drop_shader,
    bound,
    set_target,
    set_depth,
    unbind,
    no_compute_pictures,
    compute_shader,
    element,
    pass_time,
    compute,
    compute_from,
    corners,
    draw,
};

// ---- What the renderer calls

/// It stays, and is empty when the graphics card goes.
fn bus() -> &'static mut Bus {
    static BUS: AtomicPtr<Bus> = AtomicPtr::new(null_mut());
    if BUS.load(Relaxed).is_null() {
        BUS.store(xr_rs_bus_new(&GAME), Relaxed);
    }
    // SAFETY: nothing that the bus calls comes back here.
    unsafe { &mut *BUS.load(Relaxed) }
}
fn frame() -> &'static lanes::Frame {
    // SAFETY: it stays, and does not change while something is drawn.
    unsafe { &*xr_rs_sb_frame(shared()) }
}
fn now() -> Now {
    // SAFETY: the graphics card is there.
    let screen = unsafe { &*card().screen() };
    let m = renderer::moment();
    Now {
        card: Card { device: screen.device, context: screen.context.0 },
        chain: screen.swap_chain,
        frame: m.frame,
        epoch: frame().level_epoch,
        screen: m.screen,
        time: m.time,
        second: m.second.into(),
        second_ready: m.second_ready.into(),
        msaa: engine().options().dx10_msaa.into(),
        blends_light: 1,
        unused: 0,
    }
}

/// All that mods wish for, and the names in the shaders of passes and their pictures, which passes point to
#[derive(Default)]
struct Wishes {
    targets: Vec<TargetSpec>,
    passes: Vec<PassSpec>,
    inputs: Vec<Vec<[Text; 2]>>,
}
/// The bus is free again afterwards, as it is told what becomes of them. Texts of it stay.
fn wishes() -> Wishes {
    shared().with(|bus| {
        let (specs, words) = (&bus.specs, &mut bus.lanes.words);
        let mut all = Wishes::default();
        while let Some(t) = specs.target_at(all.targets.len(), words) {
            let [x, y, z, w] = t.clear;
            all.targets.push(TargetSpec {
                id: there(t.id),
                owner: there(t.owner),
                clear: Vec4::new(x, y, z, w),
                size: t.size,
                fixed: t.sides,
                format: t.format,
                history: t.history.into(),
                mips: t.mips.into(),
                released: t.released.into(),
                generation: t.generation,
            });
        }
        while let Some(p) = specs.pass_at(all.passes.len(), words) {
            let inputs: Vec<_> = specs.inputs_at(all.passes.len(), words).into_iter().map(|names| names.map(there)).collect();
            let (look, [x, y, w, h]) = (&p.look, p.look.rect);
            all.passes.push(PassSpec {
                id: there(p.id),
                owner: there(p.owner),
                pixel: there(look.ps),
                compute: there(look.cs),
                outputs: look.outputs.map(there),
                pingpong: there(look.pingpong),
                indirect: there(look.indirect),
                inputs: inputs.as_ptr(),
                rect: Vec4::new(x, y, w, h),
                input_count: inputs.len() as u32,
                stage: look.stage,
                order: p.order,
                output_count: look.output_count,
                blend: look.blend,
                group: look.group,
                grid: look.has_grid.into(),
                grid_size: look.grid_size,
                grid_fixed: look.grid,
                indirect_row: p.indirect_row,
                svp: p.svp.into(),
                runs: look.runs,
                enabled: p.enabled.into(),
                released: p.released.into(),
                enables: p.enables,
            });
            all.inputs.push(inputs); // its rows stay where they are
        }
        all
    })
}
/// The passes of a stage. What was bound is bound again afterwards.
pub(in crate::graphics) fn stage(stage: u32) {
    let now = now();
    if xr_rs_bus_has(bus(), &now, stage) {
        renderer::scope(Scope::phase_bus, &mut || xr_rs_bus_stage(bus(), &now, stage));
    }
}
/// Copies what lanes read from this source. Null is the picture that is shown.
pub(in crate::graphics) fn read_from(source: u32, picture: Object) {
    let lanes = &*frame().readbacks;
    if !lanes.is_empty() {
        unsafe { xr_rs_bus_capture(bus(), &now(), lanes.as_ptr().cast(), lanes.len() as u32, source, picture) };
    }
}

// ---- C interface, only for rigs: xr_rs_bus.h of oracle/common/last_layers.sh ----

/// At the start of a frame
#[no_mangle]
pub extern "C-unwind" fn xr_rs_bus_frame() {
    let (now, lanes) = (now(), &*frame().buffers);
    let serial = unsafe { xr_rs_sb_specs_serial(shared()) };
    unsafe {
        if xr_rs_bus_begin(bus(), &now, lanes.as_ptr().cast(), lanes.len() as u32, serial, frame().texture_serial) {
            let all = wishes();
            xr_rs_bus_wishes(bus(), &now, all.targets.as_ptr(), all.targets.len() as u32, all.passes.as_ptr(), all.passes.len() as u32, serial);
        }
    }
}
/// After the picture was shown: scripts get what the graphics card has finished.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_bus_frame_end() {
    xr_rs_bus_poll(bus(), &now());
}
/// The screen is set up anew, or the graphics card goes, and with it all that is remembered.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_bus_device_goes(for_good: bool) {
    xr_rs_bus_release(bus(), for_good);
}

//! What mods add to the renderer through the shader bus: pictures and buffers of their own, passes over the whole screen that
//! draw or compute into them or into the scene, and pixels and rows that come back to scripts. Ported from
//! `rendertarget_phase_bus.cpp`, `dxRenderDeviceRender_bus.cpp` and `dxRenderDeviceRender.cpp`.
//!
//! The bus itself, which scripts talk to, is [`crate::shader_bus_ffi`]. It says what is wished for. How this reaches it and the rest
//! of the renderer is in [`game`].

mod buffers;
pub(super) mod game;
mod host;
mod passes;
mod read_back;
mod shown;
mod targets;

use crate::gpu::dx11::context::Object;
use buffers::Buffers;
pub use host::PassSpec;
use host::{Host, Lane, Now, TargetSpec};
use passes::Passes;
use read_back::ReadBacks;
use shown::Slots;
use targets::Targets;

/// `XrRsBus`: all of it, once in the game
pub struct Bus {
    host: &'static Host,
    shown: Slots,
    buffers: Buffers,
    read_backs: ReadBacks,
    targets: Targets,
    passes: Passes,
}

/// A list of the engine, which may be empty
unsafe fn list<'a, T>(data: *const T, count: u32) -> &'a [T] {
    if count == 0 { &[] } else { core::slice::from_raw_parts(data, count as usize) }
}

#[no_mangle]
pub extern "C" fn xr_rs_bus_new(host: &'static Host) -> *mut Bus {
    Box::into_raw(Box::new(Bus { host, shown: Slots::default(), buffers: Buffers::default(), read_backs: ReadBacks::default(), targets: Targets::default(), passes: Passes::default() }))
}
/// At the start of a frame: textures and buffers that have changed. True if [`xr_rs_bus_wishes`] has to follow.
///
/// # Safety
/// `lanes` are those with buffers.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bus_begin(bus: &mut Bus, now: &Now, lanes: *const Lane, count: u32, serial: u32, texture_serial: u32) -> bool {
    bus.shown.update(bus.host, now, texture_serial);
    bus.buffers.update(bus.host, now, list(lanes, count));
    !bus.targets.is_current(serial, now) || !bus.passes.is_current(serial)
}
/// The targets and passes that mods want now
///
/// # Safety
/// As many as said, and their texts are strings.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bus_wishes(bus: &mut Bus, now: &Now, targets: *const TargetSpec, target_count: u32, passes: *const PassSpec, pass_count: u32, serial: u32) {
    let (targets, passes) = (list(targets, target_count), list(passes, pass_count));
    if !bus.targets.is_current(serial, now) {
        bus.targets.update(bus.host, now, targets, passes, serial);
    }
    if !bus.passes.is_current(serial) {
        bus.passes.update(bus.host, now, &bus.targets, targets, passes, serial);
    }
}
/// Before a stage. Whether there is something to do.
#[no_mangle]
pub extern "C" fn xr_rs_bus_has(bus: &mut Bus, now: &Now, stage: u32) -> bool {
    bus.passes.begin(now, stage)
}
/// The passes of one stage. What was bound is bound again afterwards.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_bus_stage(bus: &mut Bus, now: &Now, stage: u32) {
    bus.passes.run(bus.host, now, stage, &mut bus.targets, &bus.buffers);
}
/// Copies what lanes read from this source. Null is the picture that is shown.
///
/// # Safety
/// `lanes` are those that read something back.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bus_capture(bus: &mut Bus, now: &Now, lanes: *const Lane, count: u32, source: u32, picture: Object) {
    bus.read_backs.capture(bus.host, now, list(lanes, count), source, picture, &bus.targets, &bus.buffers);
}
/// Gives scripts what the graphics card has finished, without waiting for it
#[no_mangle]
pub extern "C-unwind" fn xr_rs_bus_poll(bus: &mut Bus, now: &Now) {
    bus.read_backs.poll(bus.host, now);
}
/// Lets go of everything on the graphics card. The next frame makes it again. With `forget` nothing is remembered either.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_bus_release(bus: &mut Bus, forget: bool) {
    bus.shown.release();
    bus.buffers.release(bus.host, forget);
    bus.read_backs.release(bus.host, forget);
    bus.targets.release();
    bus.passes.release();
    if forget {
        bus.shown = Slots::default();
    }
}

//! What C++ calls of the shader bus: `src/xrEngine/shader_bus.h`. The bus is
//! behind a lock, because the threads that load shaders use it too. What only scripts need is used by
//! `scripts/shader_bus.rs`, or by the rigs, whose C++ has it in `oracle/common/shader_bus_face.inc`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering::{Acquire, Relaxed, Release}};
use std::sync::{Mutex, Once, PoisonError};

use crate::shader_bus_lanes::{By, ConsoleValue, Frame, Host, How, Lane, Parts, Raw, Readback, Word};
use crate::shader_bus_specs::{PassSpec, StatusOf, TargetSpec};
use crate::shader_bus_state::{Bus, Object, Value, text};

type Text = *const c_char;

/// `XrRsSharedBus`
pub struct SharedBus {
    bus: Mutex<Bus>,
    pub(crate) host: Host,
    /// Did any object ever get something? Most games never do that, and every object asks as it goes.
    objects: AtomicBool,
}

impl SharedBus {
    /// The lines for the log come once the bus is free again, so that whoever writes them can use it.
    pub(crate) fn with<R>(&self, work: impl FnOnce(&mut Bus) -> R) -> R {
        let mut bus = self.bus.lock().unwrap_or_else(PoisonError::into_inner);
        let result = work(&mut bus);
        let lines = std::mem::take(&mut bus.lines);
        drop(bus);
        for line in lines {
            unsafe { (self.host.say)(line.as_ptr()) };
        }
        result
    }

    /// For something that an object may get
    fn give(&self, work: impl FnOnce(&mut Bus) -> bool) -> bool {
        self.with(|bus| {
            let given = work(bus);
            if given {
                self.objects.store(true, Relaxed);
            }
            given
        })
    }
}

/// # Safety
/// Null or a text that stays, such as one that is part of the program
unsafe fn fixed(given: Text) -> &'static CStr {
    unsafe { text(given) }
}

/// # Safety
/// Null or a text
unsafe fn maybe<'a>(given: Text) -> Option<&'a CStr> {
    (!given.is_null()).then(|| unsafe { text(given) })
}

/// Vectors of C++ can be anywhere in memory.
///
/// # Safety
/// `to` can be written.
unsafe fn put<T>(to: *mut T, value: Option<T>) -> bool {
    value.map(|v| unsafe { to.write_unaligned(v) }).is_some()
}

/// # Safety
/// Null or a value
unsafe fn got<T>(from: *const T) -> Option<T> {
    (!from.is_null()).then(|| unsafe { from.read_unaligned() })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_new(host: &Host, random: u32) -> *mut SharedBus {
    let mut bus = Bus::default();
    bus.lanes.random = random;
    let bus = Box::into_raw(Box::new(SharedBus { bus: Mutex::new(bus), host: *host, objects: AtomicBool::new(false) }));
    GAME.store(bus, Release);
    bus
}

static GAME: AtomicPtr<SharedBus> = AtomicPtr::new(null_mut());
/// The one of the game, made when somebody first asks for it
pub(crate) fn game() -> &'static SharedBus {
    static MADE: Once = Once::new();
    // SAFETY: nobody frees it, here and below.
    if let Some(bus) = unsafe { GAME.load(Acquire).as_ref() } {
        return bus;
    }
    MADE.call_once(|| {
        let host = Host::new(say, console, parts, holder);
        unsafe { xr_rs_sb_new(&host, crate::engine_cpp::time(crate::engine_cpp::Which::Real) | 1) };
    });
    unsafe { GAME.load(Acquire).as_ref() }.expect("it was just made")
}

unsafe extern "C" fn say(line: Text) {
    crate::engine_cpp::say(unsafe { CStr::from_ptr(line) }.to_bytes());
}
unsafe extern "C" fn console(name: Text, value: *mut ConsoleValue) -> u32 {
    unsafe { crate::text_and_console::console_ffi::xr_rs_console_find(name, &mut *value.cast()) }
}
unsafe extern "C" fn parts(object: Object, to: *mut Parts) {
    unsafe {
        let look = crate::object::form_of(object.cast_mut());
        to.write(Parts { mask: &raw mut (*look).bus_mask, values: (&raw mut (*look).bus_values).cast(), place: &raw const (*look).place.c });
    }
}
unsafe extern "C" fn holder(object: Object) -> Object {
    unsafe { crate::drawn::root(object.cast_mut()) }
}

/// `ShaderBus::hotness_lane` and `tint_lane`: as [`latch`] left them, for who draws
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
static xr_rs_sb_hotness: AtomicPtr<Lane> = AtomicPtr::new(null_mut());
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
static xr_rs_sb_tint: AtomicPtr<Lane> = AtomicPtr::new(null_mut());

/// Of the game's bus, to be read without its lock
static FRAME: AtomicPtr<Frame> = AtomicPtr::new(null_mut());

fn frame_number() -> u32 {
    // SAFETY: it stays where it is.
    unsafe { (&raw const (*crate::engine_device::data()).frame).read_volatile() }
}
/// `ShaderBus::frame_latch`: what was written becomes what is drawn with. For the main thread, as the next one
pub(crate) fn latch() {
    let bus = game();
    let frame = frame_number();
    let (hotness, tint) = bus.with(|b| {
        b.latch(&bus.host, frame);
        FRAME.store(&raw mut b.lanes.frame, Relaxed);
        (b.lanes.frame.hotness, b.lanes.frame.tint)
    });
    xr_rs_sb_hotness.store(hotness, Relaxed);
    xr_rs_sb_tint.store(tint, Relaxed);
}
/// `ShaderBus::frame_latch_late`: lanes that are filled by what happens in a frame, and the objects with masks
pub(crate) fn latch_late() {
    let bus = game();
    let frame = frame_number();
    bus.with(|b| b.latch_late(&bus.host, frame));
}
#[unsafe(no_mangle)]
extern "C" fn xr_rs_sb_game() -> *const SharedBus {
    game()
}

/// Stays where it is and changes only in `xr_rs_sb_latch` and `xr_rs_sb_latch_late`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_frame(bus: &SharedBus) -> *const Frame {
    bus.with(|bus| &raw const bus.lanes.frame)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_level_loaded(bus: &SharedBus) {
    bus.with(|bus| bus.lanes.level_epoch = bus.lanes.level_epoch.wrapping_add(1));
}

/// `XrRsBusCan`: what the renderer can do
const GPU: u32 = 0;
const SLOTS: u32 = 1;
const BUFFERS: u32 = 2;
const MASK: u32 = 3;
const MASK_MSAA: u32 = 4;
const TARGETS: u32 = 5;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_allow(bus: &SharedBus, what: u32, value: u32) {
    bus.with(|bus| {
        let on = value != 0;
        match what {
            GPU => bus.lanes.gpu_lanes = on,
            SLOTS => bus.lanes.pass_slots = value,
            BUFFERS => bus.lanes.buffer_lanes = on,
            MASK => bus.enable_mask(),
            MASK_MSAA => bus.lanes.mask_msaa = on,
            TARGETS => bus.lanes.targets_on = on,
            _ => {}
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_allowed(bus: &SharedBus, what: u32) -> u32 {
    bus.with(|bus| {
        let lanes = &bus.lanes;
        match what {
            GPU => lanes.gpu_lanes as u32,
            SLOTS => lanes.pass_slots,
            BUFFERS => lanes.buffer_lanes as u32,
            MASK => lanes.mask as u32,
            MASK_MSAA => lanes.mask_msaa as u32,
            TARGETS => lanes.targets_on as u32,
            _ => 0,
        }
    })
}

// ---- shaders ----

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_declare(bus: &SharedBus, name: Text, rows: u32, kind: u8) -> *mut Lane {
    let name = unsafe { text(name) };
    bus.with(|b| b.declare(&bus.host, name, rows, kind).map_or(null_mut(), |at| b.at(at)))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_refuse_name(bus: &SharedBus, name: Text, reason: Text) {
    let (name, reason) = unsafe { (text(name), text(reason)) };
    bus.with(|bus| bus.refuse_name(name, reason));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_reads(bus: &SharedBus, picture: Text, comes: bool) {
    let picture = unsafe { text(picture) };
    bus.with(|bus| bus.reads(picture, comes));
}

/// `XrRsBusRead`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_read(bus: &SharedBus) -> u32 {
    bus.with(|bus| bus.read())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_particle_lane(bus: &SharedBus) -> u32 {
    bus.with(|bus| bus.lanes.particle_lane)
}

// ---- who has a lane ----

/// `XrRsBusBy`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Texts {
    pub(crate) id: Text,
    pub(crate) owner: Text,
    pub(crate) description: Text,
    pub(crate) source: Text,
}

impl Texts {
    unsafe fn read(&self) -> (&CStr, By<'_>) {
        let [id, owner, description, source] = [self.id, self.owner, self.description, self.source].map(|t| unsafe { text(t) });
        (id, By { owner, description, source })
    }
}

/// `XrRsBusHow`: the engine and `register_lane` say nothing if somebody else has the lane.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_register(bus: &SharedBus, texts: &Texts, how: u32) -> u32 {
    let (id, by) = unsafe { texts.read() };
    bus.with(|bus| match how {
        0 => bus.take(id, by, How::Quiet),
        1 => bus.take_for_script(id, by, How::Quiet),
        2 => bus.take_for_script(id, by, How::Alone),
        _ => bus.take_for_script(id, by, How::Share),
    })
}

/// What the game ends with after `register_lane` was refused, null if nobody else has the lane
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_taken(bus: &SharedBus, texts: &Texts) -> Text {
    let (id, by) = unsafe { texts.read() };
    bus.with(|bus| bus.taken_by_other(id, by).map_or(null(), Word::as_ptr))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_register_target(bus: &SharedBus, texts: &Texts, target: &TargetSpec, width: u32, height: u32) -> u32 {
    bus.with(|bus| unsafe { bus.register_target(texts.read().1, target, [width, height]) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_register_pass(bus: &SharedBus, texts: &Texts, pass: &mut PassSpec) -> u32 {
    bus.with(|bus| unsafe { bus.register_pass(texts.read().1, pass) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_register_mask(bus: &SharedBus, texts: &Texts) -> u32 {
    let (id, by) = unsafe { texts.read() };
    bus.with(|bus| bus.register_mask(id, by))
}

// ---- writing, each with the token of who writes ----

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_set(bus: &SharedBus, token: u32, value: *const Value) -> bool {
    let value = unsafe { value.read_unaligned() };
    bus.with(|bus| bus.set(token, value))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_set_uint(bus: &SharedBus, token: u32, value: &Raw) -> bool {
    bus.with(|bus| bus.set_uint(token, *value))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_set_rows(bus: &SharedBus, token: u32, first: u32, rows: *const Raw, count: u32, kind: u8) -> bool {
    let rows = if count == 0 { &[] } else { unsafe { std::slice::from_raw_parts(rows, count as usize) } };
    bus.with(|bus| bus.set_rows(token, first, rows, kind))
}

/// Null takes the value back.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_set_object(bus: &SharedBus, token: u32, object: Object, value: *const Value) -> bool {
    let value = unsafe { got(value) };
    bus.give(|bus| bus.set_object(token, object, value))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_set_mask(bus: &SharedBus, token: u32, object: Object, on: bool) -> bool {
    bus.give(|bus| bus.set_mask(token, object, on))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_copy_mask(bus: &SharedBus, object: Object, have: u32, want: u32) {
    bus.give(|bus| bus.copy_mask(object, have, want));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_release_mask(bus: &SharedBus, token: u32) -> bool {
    bus.with(|bus| bus.give_mask_back(token))
}

/// `XrRsBusWay`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_mask_way(bus: &SharedBus, token: u32, way: u32, on: bool) -> bool {
    bus.with(|bus| bus.set_mask_way(token, way, on))
}

/// An object goes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_forget(bus: &SharedBus, object: Object) {
    if bus.objects.load(Relaxed) {
        bus.with(|b| b.forget(&bus.host, object));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_set_texture(bus: &SharedBus, token: u32, name: Text) -> bool {
    let name = unsafe { maybe(name) };
    bus.with(|bus| bus.set_texture(token, name))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_set_readback(bus: &SharedBus, token: u32, source: Text, x: f32, y: f32, w: u32, h: u32, reduce: Text) -> bool {
    let (source, reduce) = unsafe { (maybe(source), maybe(reduce)) };
    bus.with(|bus| bus.set_readback(token, source, [x, y], [w, h], reduce))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_set_readback_rows(bus: &SharedBus, token: u32, source: Text, first: u32, count: u32, reduce: Text) -> bool {
    let (source, reduce) = unsafe { (maybe(source), maybe(reduce)) };
    bus.with(|bus| bus.set_readback_rows(token, source, first, count, reduce))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_set_buffer(bus: &SharedBus, token: u32, rows: u32) -> bool {
    bus.with(|bus| bus.set_buffer(token, rows))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_set_late(bus: &SharedBus, token: u32, on: bool) -> bool {
    bus.with(|bus| bus.set_late(token, on))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_enable_pass(bus: &SharedBus, token: u32, on: bool) -> bool {
    bus.with(|bus| bus.enable_pass(token, on))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_release_pass(bus: &SharedBus, token: u32) -> bool {
    bus.with(|bus| bus.release_pass(token))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_release_target(bus: &SharedBus, token: u32) -> bool {
    bus.with(|bus| bus.release_target(token))
}

/// The reason has to stay.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_refuse_write(bus: &SharedBus, token: u32, reason: Text) -> bool {
    let reason = unsafe { fixed(reason) };
    bus.with(|bus| bus.writable(token).is_some_and(|at| bus.refuse(at, reason)))
}

/// The reason has to stay.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_note_refusal(bus: &SharedBus, id: Text, reason: Text) {
    let id = unsafe { text(id) };
    bus.with(|bus| bus.refused(id, reason));
}

/// Null for none
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_last_refusal(bus: &SharedBus, id: Text) -> Text {
    let id = unsafe { text(id) };
    bus.with(|bus| bus.refusal(id))
}

// ---- reading ----

/// Null behind the last
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_at(bus: &SharedBus, at: u32) -> *const Lane {
    bus.with(|bus| bus.at(at as usize))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_find(bus: &SharedBus, id: Text) -> *const Lane {
    let id = unsafe { text(id) };
    bus.with(|bus| bus.find(id).map_or(null_mut(), |at| bus.at(at)))
}

/// Does a shader read the lane?
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_declared(bus: &SharedBus, token: u32) -> bool {
    bus.with(|bus| bus.declared(token))
}

/// `ShaderBus::writer_value`
#[repr(C)]
pub struct WriterValue {
    owner: Word,
    value: Raw,
}

/// `ShaderBus::lane_value`
#[repr(C)]
pub struct LaneValue {
    id: Word,
    value: Raw,
    kind: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_dump(bus: &SharedBus, all: bool) {
    bus.with(|bus| bus.dump(all));
}

// ---- masks ----

/// # Safety
/// `ways` is null or has room for as many as there are in `XrRsBusWay`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_masks_live(bus: &SharedBus, ways: *mut [u32; 3]) -> u32 {
    bus.with(|bus| {
        if let Some(ways) = unsafe { ways.as_mut() } {
            *ways = bus.masks.live_ways;
        }
        bus.masks.live
    })
}

/// Everything that has a bit
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_mask_holders(bus: &SharedBus, to: *mut c_void, add: unsafe extern "C" fn(*mut c_void, Object)) {
    bus.with(|bus| bus.lanes.holders.iter().for_each(|&holder| unsafe { add(to, holder) }));
}

// ---- targets and passes ----

/// Goes up with every change
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_specs_serial(bus: &SharedBus) -> u32 {
    bus.with(|bus| bus.specs.serial)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_set_status(bus: &SharedBus, id: Text, status: &StatusOf) {
    bus.with(|bus| unsafe { bus.specs.set_status(text(id), status) });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_pass_ran(bus: &SharedBus, id: Text, time: *const Value, frame: u32) {
    let (id, time) = unsafe { (text(id), time.read_unaligned()) };
    bus.with(|bus| bus.pass_ran(id, time, frame));
}

// ---- old commands that a lane should be used for ----

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_old_command(bus: &SharedBus, command: Text, writer: Text, ready: bool) {
    let (command, writer) = unsafe { (text(command), text(writer)) };
    if !command.is_empty() {
        bus.with(|bus| bus.note_old_command(command, writer, ready));
    }
}

// ---- without the bus ----

/// The renderer read something for a lane. It does so on the thread that updates the frame.
///
/// # Safety
/// There are as many values as it says.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_sb_land(readback: &mut Readback, state: u8, frame: u32, values: *const Raw, count: u32) {
    let values = if count == 0 { &[] } else { unsafe { std::slice::from_raw_parts(values, count as usize) } };
    readback.land(state, frame, values);
}

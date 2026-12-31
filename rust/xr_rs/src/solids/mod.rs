//! Things with a shell of the physics: how they get it when somebody drops them or a game is loaded (`CPhysicsShellHolder`, here), how
//! they break into parts that vanish ([`skeleton`]), what is left of them when they are destroyed ([`pieces`]), and which of their bones feel
//! what they run into ([`receiver`]). Cars, helicopters and characters have these as a part of them.
//!
//! Things of [`crate::whole`]: what lies about, hangs on chains and plays animations ([`loose`]), the same if it can be destroyed
//! ([`destroyable`]), what broke off ([`debris`]), panes and boxes that break ([`breakable`]), and ladders ([`ladder`]).
//!
//! The game's classes inherit from the structs here and read their named fields. The C interface is `src/xrGame/xr_rs_solids.h`. What
//! is asked of the game may come back here or throw, so nothing keeps a reference to a thing while it asks.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on objects of the game, and the game keeps them as long as they are used.

pub mod breakable;
pub mod debris;
pub mod destroyable;
pub mod ladder;
pub mod loose;
pub mod pieces;
pub mod receiver;
pub mod rules;
pub mod skeleton;
pub mod world;

use crate::configs::{Sect, SharedStr};
use crate::engine_core::configs;
use crate::entities::fields::NetState;
use crate::anomalies::artefact::Artefact;
use crate::entities::packets::{body_read, body_write};
use crate::graphics::hands::{self as models, Bones, Instance};
use crate::items::gun::{Arm, Gun};
use crate::items::rocket::{self, Rocket};
use crate::net_packet::NetPacket;
use crate::object::Kind;
use crate::physics::making;
use crate::physics::owned::Synced;
use crate::ragdoll::body;
use crate::ragdoll::support::{self, Support};
use crate::math::{Matrix, Vec3};
use crate::scheduler::Planned;
use crate::object::Object;
use crate::scripts::readers::{left, read, skip, Reader};
use crate::physics::hands::{self, Part, Shell};
use crate::physics::made;
use crate::weather_config::{Config, Section};
use crate::whole;
use core::ffi::{c_void, CStr};
use core::mem::size_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU8, Ordering::Relaxed};
use crate::reactions::bone_effects::Player as Effects;

use crate::hit::{kind, Blow, PackedPlace, NO_BONE};

/// Things of C++: a config, and what the server knows of an object
type Ini = *const c_void;
type Record = *mut c_void;

const _: () = assert!(size_of::<Solid>() == 40);

/// `CPhysicsShellHolder`: `XrRsSolid`, of which the game reads all fields
#[repr(C)]
pub struct Solid {
    pub(crate) shell: Shell,
    /// How it walks, dies and falls. Null for things
    pub(crate) support: *mut Support,
    pub(crate) effects: *mut Effects,
    /// 0: as large as the model says
    scale: f32,
    /// [`rules::ignores`]
    pub(crate) ignores: u32,
    pub(crate) is_scheduled: bool,
}

impl Solid {
    /// Null if it has none
    pub fn shell(&self) -> Shell {
        self.shell
    }

    /// The one before is gone, or somebody else has it.
    pub(crate) fn set_shell(&mut self, shell: Shell) {
        self.shell = shell;
    }

    /// `m_ignore_collision_flag`
    pub fn ignores_some(&self) -> bool {
        self.ignores != 0
    }
}

/// `ApplySpawnIniToPhysicShell`: what a config says of its shell. `is_fixed`: some of its bones do not move.
pub unsafe fn apply(s: *mut Solid, ini: *const c_void, is_fixed: bool) {
    made::apply((*s).shell, ini, is_fixed);
}

/// The lines of a section of a config, if there are any
pub unsafe fn lines<'a>(ini: *const c_void, section: &core::ffi::CStr) -> &'a [crate::configs::Item] {
    sect(ini, section).map_or(&[], |lines| lines.lines())
}

/// Its shell falls asleep as its model says.
pub unsafe fn rest_as_told(s: *mut Solid) {
    made::rest_as_told((*s).shell, Object::of_solid(s));
}

/// `st_enable_state`: whether the thing that is being loaded was awake. It is read before there is a shell.
static LOADED: AtomicU8 = AtomicU8::new(sleep::UNKNOWN);

/// `EEnableState`
mod sleep {
    pub const AWAKE: u8 = 0;
    pub const ASLEEP: u8 = 1;
    pub const UNKNOWN: u8 = 2;
}

/// A shell if there is one
fn some<T>(p: *mut T) -> Option<*mut T> {
    (!p.is_null()).then_some(p)
}

impl Solid {
    /// # Safety
    /// It is there. The engine packs its classes to 4 bytes, so it may lie at any of these.
    pub(crate) unsafe fn shell_of(s: *mut Solid) -> Shell {
        (&raw const (*s).shell).read_unaligned()
    }
}

/// All lines of a section, if there is one
unsafe fn sect<'a>(ini: Ini, section: &CStr) -> Option<&'a Sect> {
    if ini.is_null() { None } else { (*configs::config_of(ini.cast())).section(section.to_bytes()) }
}

unsafe fn config_of(ini: Ini) -> Config {
    whole::config_of(ini.cast_mut())
}

/// Tells everybody that something hit it: from where, at which point, how hard, on which bone, and the number of who did it
unsafe fn strike(s: *mut Solid, dir: Vec3, at: Vec3, power: f32, bone: u16, source: u16) {
    let me = Object::of_solid(s).id();
    whole::send_hit(me, &Blow { who_id: me, weapon_id: source, dir, power, bone, place: PackedPlace(at), impulse: 0.0, kind: kind::STRIKE, ..Blow::NONE });
}

/// The milliseconds
unsafe fn now() -> u32 {
    (*crate::engine_device::data()).time.global_ms
}

/// The bones of its model. Null if it has none
unsafe fn bones_of(object: Object) -> Bones {
    let look = object.visual();
    if look.is_null() { null_mut() } else { models::bones(look.cast()) }
}

unsafe fn bones(s: *mut Solid) -> Bones {
    bones_of(Object::of_solid(s))
}

/// What its model brings. Null for none
unsafe fn of_model(s: *mut Solid) -> Ini {
    let bones = bones(s);
    if bones.is_null() { core::ptr::null() } else { models::settings(bones) }
}

/// Moves the object to where the shell is or is drawn, as `ask` says.
unsafe fn follow(s: *mut Solid, shell: Shell, ask: unsafe fn(Shell, *mut Matrix)) {
    let object = Object::of_solid(s);
    let mut place = object.place();
    ask(shell, &mut place);
    object.set_place(place);
}

/// All parts of a shell, one after the other
unsafe fn parts(shell: Shell) -> impl Iterator<Item = Part> {
    (0..hands::part_count(shell)).map(move |i| hands::part(shell, i))
}

unsafe fn show(s: *mut Solid, on: bool) {
    let object = Object::of_solid(s);
    object.show(on);
    object.enable(on);
}

/// Moves the object to where the shell is, if all of that is there.
unsafe fn go_to_shell(s: *mut Solid) {
    if let Some(shell) = some((*s).shell).filter(|&shell| hands::is_full_active(shell)) {
        follow(s, shell, hands::place);
    }
}

unsafe fn vanish(s: *mut Solid) {
    if Object::of_solid(s).is_local() {
        crate::game_object::wants_to_go(Object::of_solid(s));
    }
}

/// `net_Spawn`, once the classes before have done theirs
unsafe fn appear(s: *mut Solid) {
    let config = whole::config();
    let name = Object::of_solid(s).section();
    let section = Section::new(&config, name.c_str().unwrap_or_default());
    (*s).scale = section.float_if(c"shell_scale").unwrap_or(0.0);
    if let Some(shell) = some((*s).shell).filter(|&shell| hands::is_full_active(shell)) {
        scale(s, shell);
        follow(s, shell, hands::place);
        *hands::frame(shell) = Object::of_solid(s).place();
        match LOADED.load(Relaxed) {
            sleep::AWAKE => hands::wake(shell, true),
            sleep::ASLEEP => hands::wake(shell, false),
            _ => {}
        }
        made::apply(shell, configs::SETTINGS.cast(), false);
    }
    let text = section.ask_text(c"ignore_collision", false).map_or(&b""[..], CStr::to_bytes);
    let passes = |name: &[u8], flag| if text.windows(name.len()).any(|part| part == name) { flag } else { 0 };
    (*s).ignores = passes(b"map", rules::ignores::MAP) | passes(b"obj", rules::ignores::OBJECTS) | passes(b"npc", rules::ignores::PEOPLE);
}

/// `has_shell_scale`: how large its section wants it, if not as its model is
unsafe fn own_scale(s: *mut Solid) -> Option<f32> {
    let scale = (*s).scale;
    (scale != 0.0 && scale != 1.0).then_some(scale)
}

/// `scale_physic_shell`: each part of a fresh shell grows from its own frame, so that the shapes lie where the scaled model is drawn.
pub(crate) unsafe fn scale(s: *mut Solid, shell: Shell) {
    let Some(scale) = own_scale(s) else { return };
    let places: Vec<Matrix> = parts(shell).map(|part| hands::part_place(part)).collect();
    hands::set_scale(shell, scale);
    parts(shell).zip(&places).for_each(|(part, place)| hands::put_part(part, place));
    // Their anchors have to match where the bodies are again.
    for joint in hands::joints(shell) {
        hands::stop_joint(joint);
        hands::start_joint(joint);
    }
}

/// What is held has no shell, so its root bone is scaled and the others follow. SAFETY: the item takes this off when it is let go.
unsafe extern "C-unwind" fn scale_root(bone: *mut Instance) {
    let s = (*bone).callback_param().cast::<Solid>();
    let model = bones(s);
    // A hidden root keeps its last matrix, which would grow each time.
    if model.is_null() || !models::is_seen(model, models::root(model)) {
        return;
    }
    if let Some(scale) = own_scale(s) {
        let place = Instance::matrices(bone).0;
        *place = (*place).mul_43(&Matrix::scale(Vec3::new(scale, scale, scale)));
    }
}

/// `add_shell_scale_callback`, unless something else is called for its root, and `remove_shell_scale_callback`
pub(crate) unsafe fn scale_held(s: *mut Solid, on: bool) {
    let model = bones(s);
    if model.is_null() || own_scale(s).is_none() {
        return;
    }
    let root = models::root(model);
    let mut tie = models::Tie { kind: 0, call: None, whom: null_mut(), overwrites: false };
    models::tie_of(model, root, &mut tie);
    let is_ours = tie.call.is_some() && tie.whom == s.cast() && tie.kind == models::CUSTOM;
    if on && tie.call.is_none() {
        models::tie(model, root, models::CUSTOM, scale_root, s.cast(), false);
        models::calculate_anew(model);
    } else if !on && is_ours {
        models::untie(model, root);
    }
}

/// `shell_scale_point`: a point of the model, where the scaled one is drawn. It grows from the root of the shell when it lies on the
/// ground, and from the root bone when it is held.
pub(crate) unsafe fn scaled_point(object: Object, point: Vec3) -> Vec3 {
    let s = object.solid();
    let (Some(scale), model) = (own_scale(s), bones(s)) else { return point };
    if model.is_null() {
        return point;
    }
    let pivot = match some((*s).shell).filter(|&shell| hands::is_active(shell)) {
        Some(shell) => hands::bone_of(hands::part(shell, 0)),
        None => models::root(model),
    };
    grown((*models::bone(model, pivot)).c, point, scale)
}

/// `Fvector::lerp`, also beyond its ends
fn grown(from: Vec3, point: Vec3, scale: f32) -> Vec3 {
    from.mul(1.0 - scale).add(point.mul(scale))
}

/// `activate_physic_shell`: somebody lets go of it, and it flies ahead.
unsafe fn throw(s: *mut Solid) {
    let object = Object::of_solid(s);
    make_shell(s);
    let from = object.place();
    let (mut speed, ahead) = rules::thrown(&from);
    hands::activate((*s).shell, &from, &ahead);
    let pose_owner = || {
        if let Some(bones) = object.parent().map(|owner| bones_of(owner)).filter(|bones| !bones.is_null()) {
            models::calculate_anew(bones);
        }
    };
    pose_owner();
    models::calculate_anew(bones(s));
    scale(s, (*s).shell);
    find_place(s);
    if let Some(gun) = object.whole::<Gun>() {
        if let Some(told) = Arm(gun).gun().throw_speed.take() {
            speed = told;
        }
    }
    hands::set_speed((*s).shell, &speed);
    follow(s, (*s).shell, hands::place);
    pose_owner();
    if let Some(owner) = support_of_owner(object).as_mut() {
        body::drops(core::ptr::from_mut(owner).cast(), object.address());
    }
    object.tell_attachments(true);
}

/// `create_physic_shell`, as its class does it
pub(crate) unsafe fn make_shell(s: *mut Solid) -> Shell {
    let object = Object::of_solid(s);
    if let Some(gun) = object.whole::<Gun>() {
        Arm(gun).show_addons();
        made::makes_shell(object);
    } else if object.whole::<Artefact>().is_some() {
        // Built awake and taken out of the world again
        let shell = making::build(object.holder().cast(), false, true);
        (*shell).leave();
        (*s).shell = shell.cast();
    } else if let Some(it) = object.whole::<Rocket>() {
        rocket::makes_body(it);
    } else if object.is(Kind::InventoryItem) && !object.is(Kind::CustomMonster) {
        // Not a rat, which gets its body when it dies
        made::makes_shell(object);
    }
    (*s).shell
}

/// The body of whoever has it, or null
unsafe fn support_of_owner(object: Object) -> *mut Support {
    object.parent().filter(|owner| owner.is(Kind::PhysicsShellHolder)).map_or(null_mut(), |owner| support::of(owner))
}

/// `PHGetSyncItem`: what a saved game has the places of
pub(crate) unsafe fn places(s: *mut Solid) -> Vec<Synced> {
    let body = support::of(Object::of_solid(s));
    if let Some(walks) = body.as_ref().and_then(|body| Synced::of_mover(body.mover)) {
        return vec![walks];
    }
    some((*s).shell).map_or(Vec::new(), |shell| parts(shell).map(|part| Synced::of_part(part)).collect())
}

/// `PHSaveState`
pub(crate) unsafe fn save_places(s: *mut Solid, packet: &mut NetPacket) {
    let object = Object::of_solid(s);
    let places: Vec<NetState> = places(s).iter().map(|place| place.now()).collect();
    let look = object.visual();
    let model = if look.is_null() { null_mut() } else { models::bones(look.cast()) };
    let (mask, root) = if model.is_null() { (u64::MAX, 0) } else { (models::seen(model), models::root(model)) };
    let is_written = body_write(packet, mask, root, &places).is_ok();
    assert!(is_written, "NET_Packet overflow: an object exceeds the 16 KB of a packet: {}", said(object.name()));
}

/// What `CInventoryItem` does with the places of its body
pub(crate) unsafe fn count_places(object: Object) -> usize {
    places(object.solid()).len()
}
pub(crate) unsafe fn save_body(object: Object, packet: &mut NetPacket) {
    save_places(object.solid(), packet);
}
/// `PHLoadState`
pub(crate) unsafe fn load_body(object: Object, from: *mut Reader) {
    let look = object.visual();
    let model = if look.is_null() { null_mut() } else { models::bones(look.cast()) };
    if !model.is_null() {
        models::show_only(model, u64::from_le_bytes(read(from)));
        models::set_root(model, u16::from_le_bytes(read(from)));
    }
    let places = places(object.solid());
    let Some((saved, length)) = body_read(left(from), places.len()) else {
        panic!("The saved game has other parts of this body than its model: {}", said(object.name()));
    };
    skip(from, length);
    for (place, state) in places.iter().zip(&saved) {
        place.go_to(state);
    }
}
/// Its body, or the first part of it, goes there at once.
pub(crate) unsafe fn move_body(object: Object, to: Vec3) {
    if let Some(first) = places(object.solid()).first() {
        let mut state = first.now();
        (state.position, state.previous_position) = (to, to);
        first.go_to(&state);
    }
}

/// `setup_physic_shell`: it lies where it is.
unsafe fn lay(s: *mut Solid) {
    let object = Object::of_solid(s);
    make_shell(s);
    let place = object.place();
    hands::activate((*s).shell, &place, &place);
    models::calculate_anew(bones(s));
    scale(s, (*s).shell);
    made::apply((*s).shell, (*object.life()).ini, false);
    find_place(s);
    follow(s, (*s).shell, hands::place);
    object.tell_attachments(true);
}

/// `correct_spawn_pos`: moves it out of what is in the way.
unsafe fn find_place(s: *mut Solid) {
    let object = Object::of_solid(s);
    // Whoever holds it has it in the hand and sees to its place.
    if support_of_owner(object).as_ref().is_some_and(|owner| owner.holds(object)) {
        return;
    }
    let shell = (*s).shell;
    let place = object.place();
    let (mut size, mut center) = (Vec3::ZERO, Vec3::ZERO);
    hands::bounds(shell, &place, &mut size, &mut center);
    assert!(center.is_valid() && size.is_valid() && place.is_valid(), "object: {} model: {}", said(object.name()), said(object.visual_name()));
    hands::collide(shell, false);
    let found = made::room_for_thing(object, &size, center);
    hands::collide(shell, true);
    hands::move_by(shell, &Matrix::translate(found.sub(center)));
    follow(s, shell, hands::place);
}

pub(crate) fn said(name: SharedStr) -> String {
    String::from_utf8_lossy(name.text()).into_owned()
}

/// `SheduleRegister`, `SheduleUnregister`: whether it thinks
unsafe fn think(s: *mut Solid, on: bool) {
    if (*s).is_scheduled != on {
        Planned::plan(Object::of_solid(s).planned(), on, false);
        (*s).is_scheduled = on;
    }
}

pub(crate) unsafe fn drop_shell(s: *mut Solid) {
    if let Some(shell) = some(core::mem::replace(&mut (*s).shell, null_mut())) {
        made::free(shell);
    }
}

// ---- for C++ ----

pub(crate) unsafe fn make(s: *mut Solid, effects: *mut Effects) {
    s.write(Solid { shell: null_mut(), support: null_mut(), effects, scale: 0.0, ignores: 0, is_scheduled: false });
}

/// Before anything of it is loaded
pub(crate) fn xr_rs_solid_begin() {
    LOADED.store(sleep::UNKNOWN, Relaxed);
}

pub(crate) unsafe fn xr_rs_solid_appear(s: *mut Solid) {
    appear(s);
}

/// What `load` found
#[no_mangle]
pub extern "C" fn xr_rs_solid_loaded(state: u8) {
    LOADED.store(state, Relaxed);
}

/// What `save` writes
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_solid_state(s: *mut Solid) -> u8 {
    match some((*s).shell).filter(|&shell| hands::is_active(shell)) {
        Some(shell) if hands::is_awake(shell) => sleep::AWAKE,
        Some(_) => sleep::ASLEEP,
        None => sleep::UNKNOWN,
    }
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_solid_throw(s: *mut Solid) {
    throw(s);
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_solid_lay(s: *mut Solid) {
    lay(s);
}

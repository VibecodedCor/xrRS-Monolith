//! Boxes that lie about, chains that hang and models with a skeleton that scripts animate, doors among them: `CPhysicObject`
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::{bones, skeleton, some, Part, Solid, NO_BONE};
use super::destroyable::Destroyable;
use crate::solids::skeleton::Skeleton;
use crate::configs::log;
use crate::entities::fields::{ALifeObjectPhysicFields, Entity, PHSkeletonFields, VisualFields};
use crate::graphics::animation::END_EPS;
use crate::graphics::hands as models;
use crate::handles::{self, Sound};
use crate::materials::is_true;
use crate::math::{Matrix, Vec2, Vec3, PI_DIV_2};
use crate::object::{self, Object};
use crate::physics::hands::{self, Contact, Shell, Toucher};
use crate::physics::made;
use crate::physics::movement::speed_between;
use crate::scripts::bind::offer::offer;
use crate::scripts::calls::Function;
use crate::scripts::game_class::{done, functions, game_class, GameClass};
use crate::scripts::lua::State;
use crate::weather_config::Section;
use crate::whole::{self, is, Deed, Me, What, Whole};
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;
use std::sync::Mutex;

/// `EPOType`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Box,
    FixedChain,
    /// The first part hangs on nothing.
    FreeChain,
    Skeleton,
}

impl Kind {
    /// The game stops at another number.
    fn of(number: u32) -> Kind {
        match number {
            0 => Kind::Box,
            1 => Kind::FixedChain,
            2 => Kind::FreeChain,
            3 => Kind::Skeleton,
            _ => panic!("an object of the physics is of kind {number}"),
        }
    }
}

/// `CPhysicObject`
pub struct Loose {
    pub(super) me: Me,
    pub(super) skeleton: Skeleton,
    kind: Kind,
    mass: f32,
    /// The one that it started with, which scripts move on
    animation: *mut models::Blend,
    creak: Option<Creak>,
    end: End,
    /// What says whether something may touch it
    script: Option<Function>,
}

impl Loose {
    /// `cast_physics_object`. One that can be destroyed is one of these, too.
    fn of(object: Object) -> Option<*mut Loose> {
        // SAFETY: whoever has an object knows that it exists.
        object.whole::<Loose>().or_else(|| object.whole::<Destroyable>().map(|it| unsafe { &raw mut (*it).loose }))
    }
}

/// Which end the animation has come to, until scripts have heard of it
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum End {
    None,
    Start,
    End,
}

/// `[moving_bones_snd_player]`: a sound that is as fast as a bone turns
pub struct Creak {
    sound: Sound,
    bone: u16,
    least: f32,
    most: f32,
    usual_speed: f32,
    /// How fast the bone turns, taken over some time
    speed: f32,
    /// Where the bone was
    before: Matrix,
}

/// The mass of a part of a chain before the mass of the whole is shared out
const PART_MASS: f32 = 10.0;
/// What is smaller than that grows by it.
const LEAST_SIZE: f32 = 0.05;

/// The addresses of the things whose scripts say what may touch them, and of what they have here
static ASKED: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

fn asked() -> std::sync::MutexGuard<'static, Vec<(usize, usize)>> {
    ASKED.lock().unwrap_or_else(|e| e.into_inner())
}

fn asked_of(object: Object) -> Option<*mut Loose> {
    let address = object.address() as usize;
    asked().iter().find(|one| one.0 == address).map(|one| one.1 as *mut Loose)
}

/// `CreateBody`
unsafe fn give_body(l: *mut Loose, record: Entity) {
    let Loose { me, kind, mass, .. } = *(&raw const *l);
    let s = me.solid;
    if !(*s).shell.is_null() {
        return;
    }
    let is_asleep = record.of::<PHSkeletonFields>().flags & skeleton::flags::ACTIVE == 0;
    let shell = match kind {
        Kind::Box => made::simple(me.object, mass, is_asleep),
        Kind::Skeleton => give_skeleton(me, record, is_asleep),
        Kind::FixedChain | Kind::FreeChain => {
            (*s).shell = made::chain(me.object);
            add_part(s, kind, models::root(bones(s)), null_mut());
            hands::share_mass((*s).shell, mass);
            (*s).shell
        }
    };
    (*s).shell = shell;
    if shell.is_null() {
        return;
    }
    *hands::frame(shell) = me.object.place();
    hands::resist_air(shell, 0.001, 0.02);
    if !me.model().is_null() {
        made::rest_as_told(shell, me.object);
    }
}

/// All bones that have a shape, some of them fixed. Null if it has no model
unsafe fn give_skeleton(me: Me, record: Entity, is_asleep: bool) -> Shell {
    let model = me.model();
    if model.is_null() {
        return null_mut();
    }
    let names = record.of::<ALifeObjectPhysicFields>().fixed_bones.c_str().unwrap_or_default();
    let fixed: Vec<u16> = crate::cars::names(Some(names))
        .map(|name| {
            let bone = models::find(model, name.as_ptr());
            assert!(bone != NO_BONE, "wrong fixed bone {name:?} for object {}", super::said(me.object.name()));
            bone
        })
        .collect();
    let shell = me.make_shell(is_asleep);
    if !fixed.is_empty() {
        hands::be_exact(shell);
    }
    for part in fixed.into_iter().map(|bone| hands::built_part(shell, bone)).filter(|part| !part.is_null()) {
        hands::fix(part, true);
    }
    let is_fixed = !names.is_empty();
    super::apply(me.solid, (*me.object.life()).ini, is_fixed);
    super::apply(me.solid, models::settings(model), is_fixed);
    shell
}

/// `AddElement`: a bone and all that hang on it
unsafe fn add_part(s: *mut Solid, kind: Kind, bone: u16, on: Part) {
    let bones = bones(s);
    let mut size = *models::cube(bones, bone);
    if size.halfsize.magnitude() < LEAST_SIZE {
        size.halfsize = size.halfsize.add(Vec3::splat(LEAST_SIZE));
    }
    let part = made::add_bone((*s).shell, Object::of_solid(s), bone, &size, PART_MASS, on);
    if !(kind == Kind::FreeChain && on.is_null()) {
        made::add_joint((*s).shell, on, part, PI_DIV_2);
    }
    for child in 0..models::bone_count(bones) {
        if models::parent(bones, child) == bone {
            add_part(s, kind, child, part);
        }
    }
}

impl Creak {
    /// It does not creak if it turns slower.
    const QUIET: f32 = 0.2;

    /// What the spawn of the object says, or else its model. An error if the model does not have the bone
    unsafe fn of(me: Me) -> Result<Option<Creak>, ()> {
        const NAME: &CStr = c"moving_bones_snd_player";
        let model = me.model();
        let inis = [(*me.object.life()).ini, models::settings(model)];
        let has = |ini: &*mut c_void| !ini.is_null() && me.has_section(*ini, NAME);
        let Some(ini) = inis.into_iter().find(has) else { return Ok(None) };
        let config = me.config_at(ini);
        let from = Section::new(&config, NAME);
        let name = |key| from.ask_text(key, true).unwrap_or_default();
        let bone = models::find(model, name(c"bone").as_ptr());
        if bone == NO_BONE {
            return Err(());
        }
        let sound = Sound::new(name(c"sound"));
        let usual_speed = from.float(c"base_velocity");
        let (least, most) = (from.float(c"min_factor"), from.float(c"max_factor"));
        Ok(Some(Creak { sound, bone, least, most, usual_speed, speed: usual_speed, before: me.object.place() }))
    }

    /// Whether it is heard at such a speed
    fn turns(&mut self, speed: f32) -> bool {
        const KEEPS: f32 = 0.99;
        self.speed = self.speed * KEEPS + speed * (1.0 - KEEPS);
        self.speed > Self::QUIET
    }

    /// How fast the sound plays: only at its limits other than 1
    fn pitch(&self) -> f32 {
        let factor = self.speed / self.usual_speed;
        if factor < self.least {
            self.least
        } else if factor > self.most {
            self.most
        } else {
            1.0
        }
    }
}

/// One frame of a thing that may creak
unsafe fn creak(l: *mut Loose, seconds: f32) {
    let me = (*l).me;
    let model = me.model();
    let Some(c) = &mut (*l).creak else { return };
    if model.is_null() || c.bone >= models::bone_count(model) {
        return; // it looks like something else now
    }
    let place = me.object.place();
    let now = place.mul_43(&*models::bone(model, c.bone));
    let turns = c.turns(speed_between(&c.before, &now, seconds).angular.magnitude());
    if !c.sound.plays() {
        if !turns {
            return;
        }
        c.sound.play_from(me.object.address(), &place.c, handles::LOOPED);
    }
    c.sound.set_pitch(c.pitch());
    c.sound.move_to(&now.c);
    if c.speed < Creak::QUIET {
        c.sound.fade();
    }
    c.before = now;
}

/// `RunStartupAnim`
pub(super) unsafe fn start_animation(l: *mut Loose, record: Entity) {
    let me = (*l).me;
    let model = me.model();
    if model.is_null() {
        return;
    }
    let moves = models::moves(model);
    if !moves.is_null() {
        let name = record.of::<VisualFields>().startup_animation;
        let name = name.c_str().unwrap_or_else(|| panic!("no startup animation of {}", super::said(me.object.name())));
        let motion = models::any_motion(moves, name.as_ptr());
        (*l).animation = null_mut();
        if motion != u32::MAX {
            let stops = models::stops(moves, motion);
            (*l).end = End::None;
            (*l).animation = models::play_whole(moves, motion, false, stops.then_some(ends as _), if stops { l.cast() } else { null_mut() });
        }
    }
    models::calculate_anew(model);
}

/// An animation that stops at its end has come to one of them. If parts of the model have come to different ones, its end counts.
unsafe extern "C-unwind" fn ends(blend: *mut models::Blend) {
    let l = (*blend).callback_param.cast::<Loose>();
    let (total, time) = ((*blend).time_total, (*blend).time_current);
    let end = if total - time - END_EPS < time { End::End } else { End::Start };
    if (*l).end < end {
        (*l).end = end;
    }
}

unsafe fn appear(l: *mut Loose, deed: Deed) -> bool {
    let me = (*l).me;
    let record = me.record(deed);
    let physic = record.of::<ALifeObjectPhysicFields>();
    ((*l).kind, (*l).mass, (*l).animation) = (Kind::of(physic.joint_type), physic.mass, null_mut());
    if !me.usual(deed) || me.object.visual().is_null() {
        return false;
    }
    let ini = models::settings(me.model());
    let says_mesh = |ini| {
        let config = me.config_at(ini);
        Section::new(&config, c"collide").ask_text(c"mesh", false).is_some_and(|text| is_true(text.to_bytes()))
    };
    if !ini.is_null() && me.has_section(ini, c"collide") && says_mesh(ini) {
        me.be_hit_by_mesh();
    } else {
        me.be_hit_by_bones();
    }

    me.skeleton_comes(deed);
    me.show(true, true);
    let shell = me.shell();
    let is_vanishing = (*me.skeleton()).vanishes;
    if (shell.is_null() || !hands::is_breakable(shell)) && !me.has_script() && !is_vanishing {
        super::think(me.solid, false);
    }
    (*l).creak = Creak::of(me).unwrap_or_else(|()| {
        let (name, look) = (me.object.name(), me.object.visual_name());
        log(&[b"! ", name.text(), b": the bone in [moving_bones_snd_player] is not in the model ", look.text(), b", so it makes no sound"].concat());
        None
    });
    me.ignore_some();
    if (*l).script.is_some() {
        assert!(!shell.is_null(), "{} has no body", super::said(me.object.name()));
        hands::hear_touch(shell, true, asks_script);
    }
    true
}

/// Its script says whether something may touch it: `on_physic_contact` of its section.
unsafe fn read_script(l: *mut Loose) {
    let me = (*l).me;
    forget_script(l);
    (*l).script = me.with_section(|from| from.ask_name(c"on_physic_contact", false).and_then(|name| Function::find_for::<bool>(name.to_bytes())));
    if (*l).script.is_some() {
        asked().push((me.object.address() as usize, l as usize));
    }
}

unsafe fn forget_script(l: *mut Loose) {
    if (*l).script.take().is_some() {
        asked().retain(|one| one.1 != l as usize);
    }
}

unsafe fn who_touches(touch: *const Contact, second: bool) -> Option<Object> {
    let mut side = Toucher { holder: null_mut(), was_at: Vec3::ZERO, is_pushed: false };
    if hands::toucher(touch, second, &mut side) { Object::of_holder(side.holder) } else { None }
}

/// `PhysicContactCallback`
unsafe extern "C-unwind" fn asks_script(collides: *mut bool, is_first: bool, touch: *mut Contact, _: *mut c_void, _: *mut c_void) {
    if !*collides {
        return;
    }
    let (Some(own), Some(other)) = (who_touches(touch, !is_first), who_touches(touch, is_first)) else { return };
    // Nothing is locked while the script runs.
    let Some(l) = asked_of(own) else { return };
    // It may let go of its function while that runs.
    let script = (*l).script.clone();
    if script.is_some_and(|function| !function.ask::<bool>((own.for_scripts(), other.for_scripts()))) {
        *collides = false;
    }
}

/// `door_ignore`: things pass through the door, but the player and creatures do not.
unsafe extern "C-unwind" fn lets_through(collides: *mut bool, is_first: bool, touch: *mut Contact, _: *mut c_void, _: *mut c_void) {
    let Some(other) = who_touches(touch, is_first).filter(|other| !other.is(object::Kind::Actor)) else { return };
    // It must be a creature if it has shapes that are.
    if !other.body().is_some_and(|shell| hands::is_traced(shell)) {
        *collides = false;
    }
}

/// `PHObjectPositionUpdate`
unsafe fn follow(l: *mut Loose) {
    let me = (*l).me;
    let Some(shell) = some(me.shell()) else { return };
    if (*l).kind == Kind::Box {
        hands::update(shell);
        me.object.set_place(*hands::frame(shell));
    } else {
        super::follow(me.solid, shell, hands::shown);
    }
}

unsafe fn frame(l: *mut Loose) {
    let me = (*l).me;
    if let Some(shell) = some(me.shell()) {
        made::animate(shell, || me.may_be_seen());
    }
    let end = core::mem::replace(&mut (*l).end, End::None);
    if end != End::None {
        me.tell_animation_end(end == End::End);
    }
    follow(l);
    creak(l, me.now().1);
}

impl Whole for Loose {
    const IS: u32 = is::SAVED | is::WITHOUT_CELLS;
    const WANTS: u32 = What::Reads.bit();

    unsafe fn new(me: Me) -> Loose {
        Loose { me, skeleton: Skeleton::default(), kind: Kind::Box, mass: 10.0, animation: null_mut(), creak: None, end: End::None, script: None }
    }

    unsafe fn does(l: *mut Loose, deed: Deed) -> bool {
        let me = (*l).me;
        match deed.what {
            What::Reads => {
                me.usual(deed);
                skeleton::read(&Section::new(&whole::config(), deed.text()));
                read_script(l);
            }
            What::Comes => return appear(l, deed),
            What::Body => {
                let record = me.record(deed);
                give_body(l, record);
                start_animation(l, record);
            }
            What::Frame => {
                me.usual(deed);
                frame(l);
            }
            What::Think => {
                me.usual(deed);
                me.skeleton_thinks();
            }
            What::SaveState => {
                me.usual(deed);
                me.skeleton_saves(deed);
            }
            What::Goes => {
                if let Some(shell) = some(me.shell()) {
                    hands::hear_touch(shell, false, asks_script);
                }
                me.usual(deed);
                me.skeleton_goes();
                (*l).creak = None;
            }
            // Where things are is not sent: whoever plays has them all.
            What::Export => deed.packet().w_u8(0).expect("the packet of an object is full"),
            _ => return me.usual(deed),
        }
        true
    }

    unsafe fn skeleton(it: *mut Loose) -> Option<*mut Skeleton> {
        Some(&raw mut (*it).skeleton)
    }
}

impl Drop for Loose {
    fn drop(&mut self) {
        // SAFETY: the game is there as long as its things.
        unsafe { forget_script(self) };
    }
}

/// `get_door_vectors`: which way it points when closed and when open. None if it is no door
unsafe fn door(me: Me) -> Option<(Vec3, Vec3)> {
    const BOX: u16 = 1;
    const TURNS: u32 = 2; // jtJoint
    let model = me.model();
    let bone = models::find(model, c"door".as_ptr());
    if bone == NO_BONE {
        return None;
    }
    let shape = &*models::shape(model, bone);
    if shape.kind != BOX || shape.is_no_physics() || models::joint_kind(model, bone) != TURNS {
        return None;
    }
    let (mut place, mut limits) = (Matrix::IDENTITY, [Vec2::ZERO; 3]);
    models::alone(model, bone, u8::MAX, true, &mut place);
    models::limits(model, bone, &mut limits);
    crate::doors::directions(&me.object.place(), &place, shape.obb.rotate.i, shape.obb.translate, limits[1])
}

/// The same of any object
pub(crate) unsafe fn door_of(object: Object) -> Option<(Vec3, Vec3)> {
    door((*Loose::of(object)?).me)
}

// ---- for C++ ----

// ---- for scripts ----

/// `set_door_ignore_dynamics`, `unset_door_ignore_dynamics`
unsafe fn let_through(l: *const Loose, on: bool) {
    let me = (*l).me;
    let shell = me.shell();
    assert!(!shell.is_null(), "{} has no body", super::said(me.object.name()));
    hands::hear_touch(shell, false, lets_through);
    if on {
        hands::hear_touch(shell, true, lets_through);
    }
}

/// `play_bones_sound`: whoever has a sound makes it by itself.
unsafe fn creaks(l: *const Loose) {
    let object = (*l).me.object;
    if (*l).creak.is_none() {
        log(&[b"! no sound loaded for obj: ", object.name().text(), b", model :", object.visual_name().text(), b" - can not play"].concat());
    }
}

/// `stop_bones_sound`: until the bone turns again
unsafe fn creak_ends(l: *const Loose) {
    if let Some(creak) = &(*l).creak {
        creak.sound.stop();
    }
}

/// `run_anim_forward`, `run_anim_back`
unsafe fn play(l: *const Loose, forward: bool) {
    let Some(animation) = some((*l).animation) else { return };
    let speed = (*animation).speed;
    let turns = if forward { speed < 0.0 } else { speed > 0.0 };
    ((*animation).playing, (*animation).stop_at_end_callback) = (1, 1);
    (*animation).speed = if turns { -speed } else { speed };
}

/// `stop_anim`
unsafe fn halt(l: *const Loose) {
    if let Some(animation) = some((*l).animation) {
        (*animation).playing = 0;
    }
}

/// `anim_time_get`
unsafe fn time(l: *const Loose) -> f32 {
    some((*l).animation).map_or(0.0, |animation| (*animation).time_current)
}

/// `anim_time_set`: nothing happens for a time that the animation does not have.
unsafe fn set_time(l: *const Loose, time: f32) {
    let Some(animation) = some((*l).animation) else { return };
    if time < 0.0 || time > (*animation).time_total {
        return;
    }
    (*animation).time_current = time;
    models::calculate_anew((*l).me.model());
}

game_class! {
    /// `CPhysicObject`
    ForLoose = "CPhysicObject@";
}

/// One that can be destroyed is one of these, too.
unsafe fn loose(it: *mut ForLoose) -> Result<*mut Loose, &'static str> {
    ForLoose::object(it).and_then(|object| Loose::of(object)).ok_or("there is no such thing")
}

/// # Safety
/// `l` is a state in which the class is registered.
pub unsafe fn offer_loose_things(l: *mut State) {
    ForLoose::begin(l);
    offer::<ForLoose>(l, functions! { ForLoose, loose;
        c"run_anim_forward" => |it| done!(play(it, true));
        c"run_anim_back" => |it| done!(play(it, false));
        c"stop_anim" => |it| done!(halt(it));
        c"anim_time_get" => |it| time(it);
        c"anim_time_set" => |it, to: f32| done!(set_time(it, to));
        c"play_bones_sound" => |it| done!(creaks(it));
        c"stop_bones_sound" => |it| done!(creak_ends(it));
        c"set_door_ignore_dynamics" => |it| done!(let_through(it, true));
        c"unset_door_ignore_dynamics" => |it| done!(let_through(it, false));
    });
}

impl Loose {
    /// `is_ai_obstacle`
    pub(crate) unsafe fn is_in_the_way(&self) -> bool {
        self.me.with_section(|from| from.ask_text(c"is_ai_obstacle", false).is_none_or(|text| is_true(text.to_bytes())))
    }
}

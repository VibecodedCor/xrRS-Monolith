//! What scripts order characters to do (`entity_action`), with its parts: where to go (`move`), what to look at (`look`), a motion (`anim`),
//! a sound (`sound`), particles (`particle`), what to do with a thing (`object`) or, for a monster, in general (`act`), and when it is over
//! (`cond`). Scripts make them, the characters follow them (`rules/orders.rs`). Before: `script_entity_action.cpp`,
//! `script_movement_action.cpp` and the others of that kind.

use super::bind::offer::{cut_u64, known, overload, ByValue, Choice, Nothing, Out, Pointer, Read, Text, There};
use super::bind::whole::Whole;
use super::engine::engine;
use super::errors::Kind;
use super::lua::State;
use super::names::Name;
use super::patrols::Patrol;
use super::records::GameObject;
use super::sounds::Sound;
use crate::file_system::game::files;
use crate::handles::{Particles as Seen};
use crate::math::Vec3;
use crate::rules::orders::{goal_of, is_over, Condition, Made};
use core::cell::UnsafeCell;
use core::ffi::{c_int, c_void, CStr};
use core::ptr::{null, null_mut};
use std::rc::Rc;

known!(Move = "CScriptMovementAction@", Look = "CScriptWatchAction@", Motion = "CScriptAnimationAction@", Noise = "CScriptSoundAction@", ParticlePlace = "CParticleParams@", Particles = "CScriptParticleAction@", Handling = "CScriptObjectAction@", Until = "CScriptActionCondition@", Act = "CScriptMonsterAction@", Order = "CScriptEntityAction@");

/// `CObject`
pub(crate) type Object = c_void;

/// The particles of an order, which copies of it share
#[derive(Clone)]
#[repr(transparent)]
pub struct Shown(Option<Rc<Shared>>);

/// Nothing once somebody has ended them
struct Shared(UnsafeCell<Option<Seen>>);

impl Drop for Shared {
    fn drop(&mut self) {
        // They may go on alone.
        if let Some(seen) = self.0.get_mut().take() {
            seen.leave();
        }
    }
}

impl Shown {
    const NOTHING: Self = Shown(None);

    fn new(name: &Name, goes_at_end: bool) -> Self {
        // SAFETY: a name is a text or null.
        let name = if name.text().0.is_null() { c"" } else { unsafe { CStr::from_ptr(name.text().0) } };
        Shown(Some(Rc::new(Shared(UnsafeCell::new(Some(Seen::new(name, goes_at_end)))))))
    }

    pub(crate) fn is_some(&self) -> bool {
        self.0.is_some()
    }

    /// While nobody ends them
    pub(crate) unsafe fn seen(&self) -> Option<&Seen> {
        (*self.0.as_ref()?.0.get()).as_ref()
    }

    /// They are gone at once, for all who share them.
    ///
    /// # Safety
    /// Nobody looks at them.
    pub(crate) unsafe fn end(&mut self) {
        if let Some(shared) = self.0.take() {
            drop((*shared.0.get()).take());
        }
    }
}

unsafe fn object_of(g: Pointer<GameObject>) -> *mut Object {
    if g.0.is_null() { null_mut() } else { super::listeners::there(g.0).map_or(null_mut(), |o| o.address()) }
}

/// Where to go. `CScriptMovementAction`
#[repr(C)]
#[derive(Clone)]
pub struct Move {
    pub(crate) is_done: bool,
    /// Of the way. The way itself follows.
    pub(crate) way_name: Name,
    pub(crate) body: i32,
    pub(crate) gait: i32,
    pub(crate) path: i32,
    pub(crate) object: *mut Object,
    pub(crate) way: *const c_void,
    pub(crate) way_start: i32,
    pub(crate) way_end: i32,
    pub(crate) place: Vec3,
    pub(crate) cell: u32,
    /// `EGoalType`, see [`goal_of`]. None: `u32::MAX`
    pub(crate) goal: u32,
    pub(crate) speed: f32,
    pub(crate) is_random: bool,
    /// For cars
    pub(crate) keys: i32,
    /// What a monster does, `EScriptMonsterMoveAction`
    pub(crate) action: i32,
    pub(crate) is_fast: i32,
    pub(crate) previous_point: u32,
    /// How near is near enough
    pub(crate) to_end: f32,
}

const NO_KEYS: i32 = 1;
const STANDING: i32 = 1;
const STAND: i32 = 2;

impl Default for Move {
    fn default() -> Self {
        Self {
            is_done: true,
            way_name: Name::NONE,
            body: STANDING,
            gait: STAND,
            path: 0,
            object: null_mut(),
            way: null(),
            way_start: 2,
            way_end: 1,
            place: Vec3::ZERO,
            cell: u32::MAX,
            goal: u32::MAX,
            speed: 0.0,
            is_random: true,
            keys: NO_KEYS,
            action: 0,
            is_fast: 0,
            previous_point: u32::MAX,
            to_end: -1.0,
        }
    }
}

/// Where somebody is to go
trait Goal {
    unsafe fn put(self, to: &mut Move);
}

impl Goal for Pointer<GameObject> {
    unsafe fn put(self, to: &mut Move) {
        to.object = object_of(self);
        to.aim(Made::Object);
    }
}

impl Goal for There<Pointer<Patrol>> {
    unsafe fn put(self, to: &mut Move) {
        let way = &*self.0 .0;
        to.way = way.path.cast();
        to.way_name = way.name.clone();
        to.way_start = way.start;
        to.way_end = way.end;
        to.is_random = way.is_random;
        to.previous_point = way.previous_point;
        to.aim(Made::Patrol);
    }
}

impl Goal for There<Pointer<Vec3>> {
    unsafe fn put(self, to: &mut Move) {
        to.place = *self.0 .0;
        to.aim(Made::Place);
    }
}

impl Move {
    unsafe fn new() -> Self {
        Self { way_name: Name::no_letters(), ..Self::default() }
    }

    fn aim(&mut self, made: Made) {
        self.goal = goal_of(made, self.action as u32);
        self.is_done = false;
    }

    unsafe fn walk(body: Choice, gait: Choice, path: Choice, goal: impl Goal, speed: f32) -> Self {
        let mut to = Self { body: body.0, gait: gait.0, path: path.0, speed, ..Self::default() };
        goal.put(&mut to);
        to
    }

    unsafe fn send(action: Choice, goal: impl Goal, to_end: f32, is_fast: i32) -> Self {
        let mut to = Self { action: action.0, to_end, is_fast, ..Self::default() };
        goal.put(&mut to);
        to
    }

    /// Only then it counts what the monster does there.
    unsafe fn send_to(action: Choice, place: There<Pointer<Vec3>>, to_end: f32) -> Self {
        let mut to = Self::send(action, place, to_end, 0);
        to.aim(Made::MonsterPlace);
        to
    }

    unsafe fn send_to_cell(action: Choice, cell: u32, place: There<Pointer<Vec3>>, to_end: f32) -> Self {
        let mut to = Self { cell, ..Self::send(action, place, to_end, 0) };
        to.aim(Made::Cell);
        to
    }

    fn drive(keys: Choice, speed: f32) -> Self {
        let mut to = Self { speed, ..Self::default() };
        to.press(keys);
        to
    }

    fn press(&mut self, keys: Choice) {
        self.keys = keys.0;
        self.aim(Made::Keys);
    }
}

/// What to look at. `CScriptWatchAction`
#[repr(C)]
#[derive(Clone)]
pub struct Look {
    pub(crate) is_done: bool,
    pub(crate) object: *mut Object,
    /// `ESightType`
    pub(crate) kind: i32,
    goal: LookAt,
    /// A place or a way to look
    pub(crate) at: Vec3,
    pub(crate) bone: Name,
}

/// `CScriptWatchAction::EGoalType`
#[repr(u32)]
#[derive(Clone, Copy)]
enum LookAt {
    Object,
    Kind,
    Direction,
    Current,
}

impl Look {
    pub(crate) fn goal(&self) -> u32 {
        self.goal as u32
    }
}

impl Default for Look {
    fn default() -> Self {
        Self { is_done: true, object: null_mut(), kind: 0, goal: LookAt::Current, at: Vec3::ZERO, bone: Name::NONE }
    }
}

impl Look {
    fn like(kind: Choice) -> Self {
        Self { is_done: false, kind: kind.0, goal: LookAt::Kind, ..Self::default() }
    }

    fn along(kind: Choice, at: Vec3) -> Self {
        let mut look = Self::like(kind);
        look.turn(at);
        look
    }

    unsafe fn at(kind: Choice, object: There<Pointer<GameObject>>, bone: Name) -> Self {
        let mut look = Self { bone, ..Self::like(kind) };
        look.watch(object);
        look
    }

    fn turn(&mut self, at: Vec3) {
        self.at = at;
        self.goal = LookAt::Direction;
        self.is_done = false;
    }

    unsafe fn watch(&mut self, object: There<Pointer<GameObject>>) {
        self.object = object_of(object.0);
        self.goal = LookAt::Object;
        self.is_done = false;
    }
}

/// A motion, or how somebody feels. `CScriptAnimationAction`
#[repr(C)]
#[derive(Clone)]
pub struct Motion {
    pub(crate) is_done: bool,
    pub(crate) name: Name,
    /// `EMentalState`
    pub(crate) mood: i32,
    goal: Play,
    /// The motion moves him.
    pub(crate) moves: bool,
    /// What a monster does, `EScriptMonsterAnimAction`
    pub(crate) action: i32,
    /// Which one of these motions
    pub(crate) index: i32,
}

/// `CScriptAnimationAction::EGoalType`
#[repr(u32)]
#[derive(Clone, Copy)]
enum Play {
    Motion,
    Mood,
}

impl Default for Motion {
    fn default() -> Self {
        Self { is_done: true, name: Name::NONE, mood: DANGER, goal: Play::Mood, moves: false, action: -1, index: 0 }
    }
}

const DANGER: i32 = 0;

impl Motion {
    unsafe fn named(name: Text, moves: bool) -> Self {
        let mut motion = Self::default();
        motion.play(name);
        motion.moves = moves;
        motion
    }

    fn felt(mood: Choice) -> Self {
        Self { mood: mood.0, ..Self::default() }
    }

    fn of_monster(action: Choice, index: i32) -> Self {
        Self { is_done: false, action: action.0, index, ..Self::default() }
    }

    unsafe fn play(&mut self, name: Text) {
        self.name = Name::of(name);
        self.mood = DANGER;
        self.goal = Play::Motion;
        self.is_done = false;
        self.moves = false;
    }

    /// Nobody waits for that.
    fn feel(&mut self, mood: Choice) {
        self.mood = mood.0;
        self.goal = Play::Mood;
        self.is_done = true;
        self.moves = false;
    }
}

/// `EGoalType` of sounds and of particles
#[repr(i32)]
#[derive(Clone, Copy)]
enum Where {
    AtBone,
    AtPlace,
    Nowhere = -1,
}

/// A sound that somebody makes. `CScriptSoundAction`
#[repr(C)]
#[derive(Clone)]
pub struct Noise {
    pub(crate) is_done: bool,
    pub(crate) is_looped: bool,
    pub(crate) has_started: bool,
    pub(crate) name: Name,
    pub(crate) bone: Name,
    goal: Where,
    /// Next to the bone, or anywhere
    pub(crate) place: Vec3,
    pub(crate) angles: Vec3,
    /// `ESoundTypes`: what characters take it for
    pub(crate) kind: i32,
    /// `MonsterSound::EType`
    pub(crate) of_monster: i32,
    /// Milliseconds between two of them. -1: as is usual for the monster
    pub(crate) delay: i32,
}

const NO_MONSTER: i32 = -1;

impl Default for Noise {
    fn default() -> Self {
        Self {
            is_done: true,
            is_looped: false,
            has_started: false,
            name: Name::NONE,
            bone: Name::NONE,
            goal: Where::Nowhere,
            place: Vec3::ZERO,
            angles: Vec3::ZERO,
            kind: 0,
            of_monster: NO_MONSTER,
            delay: 0,
        }
    }
}

/// Which sound: the name of a file, or a sound that a script has
trait Source {
    unsafe fn put(self, to: &mut Noise);
}

/// Is there such a file? If not, that is in the log.
unsafe fn has_sound(name: &Name) -> bool {
    let name = name.text().0;
    let file = [if name.is_null() { &b""[..] } else { CStr::from_ptr(name).to_bytes() }, b".ogg"].concat();
    let is_there = files().exists(Some(c"$game_sounds$"), &file);
    if !is_there {
        engine().script_log(Kind::Error, &[b"File not found \"", &file[..], b"\"!"].concat());
    }
    is_there
}

impl Source for Text {
    unsafe fn put(self, to: &mut Noise) {
        to.name = Name::of(self);
        to.goal = Where::AtBone;
        // A sound that does not exist is over already.
        to.is_done = !has_sound(&to.name);
        to.has_started = to.is_done;
    }
}

unsafe fn take_sound(to: &mut Noise, sound: *const Sound) {
    to.name = (*sound).name.clone();
    to.goal = Where::AtBone;
    to.has_started = false;
    to.is_done = false;
}

impl Source for There<Pointer<Sound>> {
    unsafe fn put(self, to: &mut Noise) {
        take_sound(to, self.0 .0);
    }
}

impl Noise {
    unsafe fn new() -> Self {
        Self { name: Name::no_letters(), bone: Name::no_letters(), ..Self::default() }
    }

    unsafe fn at_bone(source: impl Source, bone: Text, place: Vec3, angles: Vec3, is_looped: bool) -> Self {
        let mut noise = Self { is_looped, bone: Name::of(bone), place, angles, ..Self::default() };
        source.put(&mut noise);
        noise.has_started = false;
        noise
    }

    unsafe fn at_place(source: impl Source, place: There<Pointer<Vec3>>, angles: Vec3, is_looped: bool) -> Self {
        let mut noise = Self { is_looped, angles, ..Self::default() };
        source.put(&mut noise);
        noise.put(*place.0 .0);
        noise
    }

    fn of_monster(kind: Choice, delay: i32) -> Self {
        Self { is_done: false, of_monster: kind.0, delay, ..Self::default() }
    }

    /// With a face that nobody makes any more
    unsafe fn of_trader(source: Text, bone: Text, _face: Choice) -> Self {
        let mut noise = Self { bone: Name::of(bone), ..Self::default() };
        source.put(&mut noise);
        noise.is_done = false;
        noise
    }

    fn put(&mut self, place: Vec3) {
        self.place = place;
        self.goal = Where::AtPlace;
        self.has_started = false;
    }
}

/// Where particles are, next to a bone or anywhere, and how fast. `CParticleParams`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ParticlePlace {
    pub(crate) place: Vec3,
    pub(crate) angles: Vec3,
    pub(crate) velocity: Vec3,
}

/// Particles that somebody gives off. `CScriptParticleAction`
#[repr(C)]
#[derive(Clone)]
pub struct Particles {
    pub(crate) is_done: bool,
    pub(crate) has_started: bool,
    /// Once they have ended
    pub(crate) goes_at_end: bool,
    pub(crate) name: Name,
    pub(crate) bone: Name,
    goal: Where,
    pub(crate) shown: Shown,
    pub(crate) at: ParticlePlace,
}

const HERE: ParticlePlace = ParticlePlace { place: Vec3::ZERO, angles: Vec3::ZERO, velocity: Vec3::ZERO };

impl Default for Particles {
    fn default() -> Self {
        Self {
            is_done: false,
            has_started: false,
            goes_at_end: true,
            name: Name::NONE,
            bone: Name::NONE,
            goal: Where::Nowhere,
            shown: Shown::NOTHING,
            at: HERE,
        }
    }
}

impl Particles {
    unsafe fn new() -> Self {
        Self { name: Name::no_letters(), bone: Name::no_letters(), ..Self::default() }
    }

    unsafe fn at_bone(name: Text, bone: Text, at: ParticlePlace, goes_at_end: bool) -> Self {
        let mut particles = Self { bone: Name::of(bone), at, ..Self::default() };
        particles.take(name, goes_at_end);
        particles
    }

    unsafe fn at_place(name: Text, at: ParticlePlace, goes_at_end: bool) -> Self {
        let mut particles = Self { at, ..Self::default() };
        particles.take(name, goes_at_end);
        particles.goal = Where::AtPlace;
        particles
    }

    unsafe fn take(&mut self, name: Text, goes_at_end: bool) {
        self.name = Name::of(name);
        self.goal = Where::AtBone;
        self.goes_at_end = goes_at_end;
        self.shown = Shown::new(&self.name, goes_at_end);
        self.anew();
    }

    /// Something about them is different now.
    fn anew(&mut self) {
        self.has_started = false;
        self.is_done = false;
    }
}

/// What to do with a thing. `CScriptObjectAction`
#[repr(C)]
#[derive(Clone)]
pub struct Handling {
    pub(crate) is_done: bool,
    pub(crate) object: *mut Object,
    /// `EObjectAction`
    pub(crate) action: i32,
    /// How many shots in a row
    pub(crate) shots: u32,
    pub(crate) bone: Name,
}

const IDLE: i32 = 9;

impl Default for Handling {
    fn default() -> Self {
        Self { is_done: true, object: null_mut(), action: IDLE, shots: 0, bone: Name::NONE }
    }
}

impl Handling {
    fn doing(action: Choice) -> Self {
        Self { is_done: false, action: action.0, ..Self::default() }
    }

    unsafe fn with(object: There<Pointer<GameObject>>, action: Choice, shots: u32) -> Self {
        Self { object: object_of(object.0), shots, ..Self::doing(action) }
    }

    unsafe fn at_bone(bone: Text, action: Choice) -> Self {
        Self { bone: Name::of(bone), ..Self::doing(action) }
    }
}

/// When an order is over. `CScriptActionCondition`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Until {
    /// What has to be done
    flags: u32,
    /// How many milliseconds it may take, at most
    life: u64,
    pub(crate) start: u64,
}

const MOVE_END: u32 = 1;
const LOOK_END: u32 = 2;
const MOTION_END: u32 = 4;
const SOUND_END: u32 = 8;
const PARTICLES_END: u32 = 16;
const OBJECT_END: u32 = 32;
const TIME_END: u32 = 64;
const ACT_END: u32 = 128;

impl Until {
    const NONE: Self = Self { flags: 0, life: u64::MAX, start: u64::MAX };

    fn new(flags: u32, time: f64) -> Self {
        Self { flags, life: cut_u64(time), start: u64::MAX }
    }
}

/// What a monster does in general. `CScriptMonsterAction`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Act {
    pub(crate) is_done: bool,
    /// `EScriptMonsterGlobalAction`
    pub(crate) action: i32,
    pub(crate) object: *mut Object,
}

impl Default for Act {
    fn default() -> Self {
        Self { is_done: true, action: -1, object: null_mut() }
    }
}

/// `CScriptEntityAction`
#[repr(C)]
#[derive(Clone)]
pub struct Order {
    pub(crate) go: Move,
    pub(crate) look: Look,
    pub(crate) motion: Motion,
    pub(crate) sound: Noise,
    pub(crate) particles: Particles,
    pub(crate) object: Handling,
    pub(crate) until: Until,
    pub(crate) act: Act,
    /// Somebody has asked already whether it is over.
    pub(crate) has_started: bool,
}

impl Order {
    unsafe fn new() -> Self {
        Self {
            go: Move::new(),
            look: Look::default(),
            motion: Motion::default(),
            sound: Noise::new(),
            particles: Particles::new(),
            object: Handling::default(),
            until: Until::NONE,
            act: Act::default(),
            has_started: false,
        }
    }

    pub(crate) fn start(&mut self) {
        self.has_started = false;
        self.sound.has_started = false;
        self.until.start = now().into();
    }

    fn is_late(&self) -> bool {
        self.until.start.wrapping_add(self.until.life) < now().into()
    }

    /// Never when asked for the first time
    pub(crate) fn is_over(&mut self) -> bool {
        if !core::mem::replace(&mut self.has_started, true) {
            return false;
        }
        let parts = [
            (self.go.is_done, MOVE_END),
            (self.look.is_done, LOOK_END),
            (self.motion.is_done, MOTION_END),
            (self.sound.is_done, SOUND_END),
            (self.particles.is_done, PARTICLES_END),
            (self.object.is_done, OBJECT_END),
            (self.act.is_done, ACT_END),
        ];
        let done = parts.iter().filter(|part| part.0).map(|part| part.1).sum();
        is_over(&Condition { flags: self.until.flags, done, life: self.until.life, start: self.until.start }, now())
    }
}

fn now() -> u32 {
    unsafe { (*crate::engine_device::data()).time.global_ms }
}

macro_rules! nothing {
    ($what:expr) => {{
        $what;
        Nothing
    }};
}

/// # Safety
/// `host` has what C++ calls the types.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_orders(l: *mut State) {
    type Place = There<Pointer<Vec3>>;
    type Way = There<Pointer<Patrol>>;
    type G = Pointer<GameObject>;
    type Thing = There<G>;
    type Heard = There<Pointer<Sound>>;
    const NONE: Vec3 = Vec3::ZERO;

    Whole::<Move>::new(c"move")
        .constants(&[
            (c"crouch", 0),
            (c"standing", STANDING),
            (c"walk", 0),
            (c"run", 1),
            (c"stand", STAND),
            (c"line", 0),
            (c"dodge", 1),
            (c"criteria", 2),
            (c"curve", 0),
            (c"curve_criteria", 2),
            (c"none", NO_KEYS),
            (c"fwd", 2),
            (c"back", 4),
            (c"left", 8),
            (c"right", 16),
            (c"up", 32),
            (c"down", 64),
            (c"handbrake", 128),
            (c"on", 256),
            (c"off", 512),
            (c"walk_fwd", 0),
            (c"walk_bkwd", 1),
            (c"run_fwd", 2),
            (c"drag", 3),
            (c"jump", 4),
            (c"steal", 5),
            (c"walk_with_leader", 6),
            (c"run_with_leader", 7),
            (c"default", 0),
            (c"force", 1),
        ])
        .made_by(|| Move::new())
        .made_by(|keys: Choice| Move::drive(keys, 0.0))
        .made_by(Move::drive)
        .made_by(|body: Choice, gait: Choice, path: Choice, to: G| Move::walk(body, gait, path, to, 0.0))
        .made_by(|body: Choice, gait: Choice, path: Choice, to: G, speed: f32| Move::walk(body, gait, path, to, speed))
        .made_by(|body: Choice, gait: Choice, path: Choice, way: Way| Move::walk(body, gait, path, way, 0.0))
        .made_by(|body: Choice, gait: Choice, path: Choice, way: Way, speed: f32| Move::walk(body, gait, path, way, speed))
        .made_by(|body: Choice, gait: Choice, path: Choice, to: Place| Move::walk(body, gait, path, to, 0.0))
        .made_by(|body: Choice, gait: Choice, path: Choice, to: Place, speed: f32| Move::walk(body, gait, path, to, speed))
        .made_by(|to: Place, speed: f32| {
            let mut to = Move::walk(Choice(STANDING), Choice(STAND), Choice(0), to, speed);
            to.aim(Made::Straight);
            to
        })
        // Monsters
        .made_by(|action: Choice, to: Place| Move::send_to(action, to, -1.0))
        .made_by(|action: Choice, way: Way| Move::send(action, way, -1.0, 0))
        .made_by(|action: Choice, to: G| Move::send(action, to, -1.0, 0))
        .made_by(|action: Choice, to: Place, to_end: f32| Move::send_to(action, to, to_end))
        .made_by(|action: Choice, cell: u32, to: Place| Move::send_to_cell(action, cell, to, -1.0))
        .made_by(|action: Choice, cell: u32, to: Place, to_end: f32| Move::send_to_cell(action, cell, to, to_end))
        .made_by(|action: Choice, way: Way, to_end: f32| Move::send(action, way, to_end, 0))
        .made_by(|action: Choice, to: G, to_end: f32| Move::send(action, to, to_end, 0))
        .made_by(|action: Choice, to: Place, to_end: f32, is_fast: Choice| Move::send(action, to, to_end, is_fast.0))
        .made_by(|action: Choice, way: Way, to_end: f32, is_fast: Choice| Move::send(action, way, to_end, is_fast.0))
        .made_by(|action: Choice, to: G, to_end: f32, is_fast: Choice| Move::send(action, to, to_end, is_fast.0))
        .functions(vec![
            (c"body", vec![overload(|m: *mut Move, body: Choice| nothing!({ (*m).body = body.0; (*m).is_done = false }))]),
            (c"move", vec![overload(|m: *mut Move, gait: Choice| nothing!({ (*m).gait = gait.0; (*m).is_done = false }))]),
            (c"path", vec![overload(|m: *mut Move, path: Choice| nothing!({ (*m).path = path.0; (*m).is_done = false }))]),
            (c"object", vec![overload(|m: *mut Move, to: G| nothing!(to.put(&mut *m)))]),
            // It wanted a text of the engine, which scripts cannot have.
            (c"patrol", vec![overload(|_: *mut Move, _way: Way| Err::<Nothing, _>("give the way when you make the order"))]),
            (c"position", vec![overload(|m: *mut Move, to: Vec3| nothing!({ (*m).place = to; (*m).aim(Made::Place) }))]),
            (c"input", vec![overload(|m: *mut Move, keys: Choice| nothing!((*m).press(keys)))]),
            (c"completed", vec![overload(|m: *mut Move| (*m).is_done)]),
        ])
        .register(l, None);

    Whole::<Look>::new(c"look")
        .constants(&[
            (c"path_dir", 1),
            (c"search", 6),
            (c"danger", 5),
            (c"point", 3),
            (c"fire_point", 10),
            (c"cur_dir", 0),
            (c"direction", 2),
        ])
        .made_by(Look::default)
        .made_by(Look::like)
        .made_by(|kind: Choice, at: Out<Vec3>| Look::along(kind, *at.0))
        .made_by(|kind: Choice, object: Thing| Look::at(kind, object, Name::no_letters()))
        .made_by(|kind: Choice, object: Thing, bone: Text| Look::at(kind, object, Name::of(bone)))
        // For searchlights, which never read the numbers
        .made_by(|_at: ByValue<Vec3>, _: f32, _: f32| Look { is_done: false, goal: LookAt::Object, ..Look::default() })
        .made_by(|object: Thing, _: f32, _: f32| Look::at(Choice(0), object, Name::NONE))
        .functions(vec![
            (c"object", vec![overload(|w: *mut Look, object: Thing| nothing!((*w).watch(object)))]),
            (c"direct", vec![overload(|w: *mut Look, at: Vec3| nothing!((*w).turn(at)))]),
            (c"type", vec![overload(|w: *mut Look, kind: Choice| nothing!({ (*w).kind = kind.0; (*w).is_done = false }))]),
            (c"bone", vec![overload(|w: *mut Look, bone: Text| nothing!({ (*w).bone = Name::of(bone); (*w).is_done = false }))]),
            (c"completed", vec![overload(|w: *mut Look| (*w).is_done)]),
        ])
        .register(l, None);

    Whole::<Motion>::new(c"anim")
        .constants(&[
            (c"free", 1),
            (c"danger", DANGER),
            (c"panic", 2),
            (c"stand_idle", 0),
            (c"capture_prepare", 1),
            (c"sit_idle", 2),
            (c"lie_idle", 3),
            (c"eat", 4),
            (c"sleep", 5),
            (c"rest", 6),
            (c"attack", 7),
            (c"look_around", 8),
            (c"turn", 9),
        ])
        .made_by(Motion::default)
        .made_by(|name: Text| Motion::named(name, false))
        .made_by(|name: Text, moves: bool| Motion::named(name, moves))
        .made_by(Motion::felt)
        .made_by(Motion::of_monster)
        .functions(vec![
            (c"anim", vec![overload(|m: *mut Motion, name: Text| nothing!((*m).play(name)))]),
            (c"type", vec![overload(|m: *mut Motion, mood: Choice| nothing!((*m).feel(mood)))]),
            (c"completed", vec![overload(|m: *mut Motion| (*m).is_done)]),
        ])
        .register(l, None);

    Whole::<Noise>::new(c"sound")
        .constants(&[
            (c"idle", 1),
            (c"eat", 2),
            (c"attack", 3),
            (c"attack_hit", 4),
            (c"take_damage", 5),
            (c"die", 7),
            (c"threaten", 9),
            (c"steal", 10),
            (c"panic", 11),
        ])
        .made_by(|| Noise::new())
        .made_by(|from: Text, bone: Text| Noise::at_bone(from, bone, NONE, NONE, false))
        .made_by(|from: Text, bone: Text, place: Vec3| Noise::at_bone(from, bone, place, NONE, false))
        .made_by(|from: Text, bone: Text, place: Vec3, angles: Vec3| Noise::at_bone(from, bone, place, angles, false))
        .made_by(|from: Text, bone: Text, place: Vec3, angles: Vec3, loops: bool| Noise::at_bone(from, bone, place, angles, loops))
        .made_by(|from: Text, place: Place| Noise::at_place(from, place, NONE, false))
        .made_by(|from: Text, place: Place, angles: Vec3| Noise::at_place(from, place, angles, false))
        .made_by(|from: Text, place: Place, angles: Vec3, loops: bool| Noise::at_place(from, place, angles, loops))
        .made_by(|from: Heard, bone: Text, place: Vec3| Noise::at_bone(from, bone, place, NONE, false))
        .made_by(|from: Heard, bone: Text, place: Vec3, angles: Vec3| Noise::at_bone(from, bone, place, angles, false))
        .made_by(|from: Heard, bone: Text, place: Vec3, angles: Vec3, loops: bool| Noise::at_bone(from, bone, place, angles, loops))
        .made_by(|from: Heard, place: Place| Noise::at_place(from, place, NONE, false))
        .made_by(|from: Heard, place: Place, angles: Vec3| Noise::at_place(from, place, angles, false))
        .made_by(|from: Heard, place: Place, angles: Vec3, loops: bool| Noise::at_place(from, place, angles, loops))
        .made_by(|kind: Choice| Noise::of_monster(kind, -1))
        .made_by(Noise::of_monster)
        .made_by(|from: Text, bone: Text, face: Choice| Noise::of_trader(from, bone, face))
        .functions(vec![
            (
                c"set_sound",
                vec![
                    overload(|s: *mut Noise, from: Text| nothing!(from.put(&mut *s))),
                    overload(|s: *mut Noise, from: Read<Sound>| nothing!(take_sound(&mut *s, from.0))),
                ],
            ),
            (c"set_sound_type", vec![overload(|s: *mut Noise, kind: Choice| nothing!({ (*s).kind = kind.0; (*s).has_started = false }))]),
            (c"set_bone", vec![overload(|s: *mut Noise, bone: Text| nothing!({ (*s).bone = Name::of(bone); (*s).has_started = false }))]),
            (c"set_position", vec![overload(|s: *mut Noise, place: Vec3| nothing!((*s).put(place)))]),
            (c"set_angles", vec![overload(|s: *mut Noise, angles: Vec3| nothing!({ (*s).angles = angles; (*s).has_started = false }))]),
            (c"completed", vec![overload(|s: *mut Noise| (*s).is_done)]),
        ])
        .register(l, None);

    Whole::<ParticlePlace>::new(c"particle_params")
        .made_by(|| HERE)
        .made_by(|place: Vec3| ParticlePlace { place, ..HERE })
        .made_by(|place: Vec3, angles: Vec3| ParticlePlace { place, angles, ..HERE })
        .made_by(|place: Vec3, angles: Vec3, velocity: Vec3| ParticlePlace { place, angles, velocity })
        .register(l, None);

    type At = ByValue<ParticlePlace>;
    Whole::<Particles>::new(c"particle")
        .made_by(|| Particles::new())
        .made_by(|name: Text, bone: Text| Particles::at_bone(name, bone, HERE, false))
        .made_by(|name: Text, bone: Text, at: At| Particles::at_bone(name, bone, at.0, false))
        .made_by(|name: Text, bone: Text, at: At, goes_at_end: bool| Particles::at_bone(name, bone, at.0, goes_at_end))
        .made_by(|name: Text, at: At| Particles::at_place(name, at.0, false))
        .made_by(|name: Text, at: At, goes_at_end: bool| Particles::at_place(name, at.0, goes_at_end))
        .functions(vec![
            (c"set_particle", vec![overload(|p: *mut Particles, name: Text, goes_at_end: bool| nothing!((*p).take(name, goes_at_end)))]),
            (c"set_bone", vec![overload(|p: *mut Particles, bone: Text| nothing!({ (*p).bone = Name::of(bone); (*p).anew() }))]),
            (
                c"set_position",
                vec![overload(|p: *mut Particles, place: Vec3| nothing!({ (*p).at.place = place; (*p).goal = Where::AtPlace; (*p).anew() }))],
            ),
            (c"set_angles", vec![overload(|p: *mut Particles, angles: Vec3| nothing!({ (*p).at.angles = angles; (*p).anew() }))]),
            (c"set_velocity", vec![overload(|p: *mut Particles, velocity: Vec3| nothing!({ (*p).at.velocity = velocity; (*p).anew() }))]),
            (c"completed", vec![overload(|p: *mut Particles| (*p).is_done)]),
        ])
        .register(l, None);

    Whole::<Handling>::new(c"object")
        .constants(&[
            (c"idle", IDLE),
            (c"show", 21),
            (c"hide", 22),
            (c"take", 23),
            (c"drop", 11),
            (c"strap", 10),
            (c"aim1", 4),
            (c"aim2", 5),
            (c"reload", 2),
            (c"reload1", 2),
            (c"reload2", 3),
            (c"fire1", 6),
            (c"fire2", 8),
            (c"switch1", 0),
            (c"switch2", 1),
            (c"activate", 16),
            (c"deactivate", 17),
            (c"use", 18),
            (c"turn_on", 19),
            (c"turn_off", 20),
            (c"dummy", -1),
        ])
        .made_by(Handling::default)
        .made_by(|object: Thing, action: Choice| Handling::with(object, action, u32::MAX))
        .made_by(|object: Thing, action: Choice, shots: u32| Handling::with(object, action, shots))
        .made_by(Handling::doing)
        .made_by(|bone: Text, action: Choice| Handling::at_bone(bone, action))
        .functions(vec![
            (c"action", vec![overload(|h: *mut Handling, action: Choice| nothing!({ (*h).action = action.0; (*h).is_done = false }))]),
            (
                c"object",
                vec![
                    overload(|h: *mut Handling, bone: Text| nothing!({ (*h).bone = Name::of(bone); (*h).is_done = false })),
                    overload(|h: *mut Handling, object: Thing| nothing!({ (*h).object = object_of(object.0); (*h).is_done = false })),
                ],
            ),
            (c"completed", vec![overload(|h: *mut Handling| (*h).is_done)]),
        ])
        .register(l, None);

    Whole::<Until>::new(c"cond")
        .constants(&[
            (c"move_end", MOVE_END as c_int),
            (c"look_end", LOOK_END as c_int),
            (c"anim_end", MOTION_END as c_int),
            (c"sound_end", SOUND_END as c_int),
            (c"object_end", OBJECT_END as c_int),
            (c"time_end", TIME_END as c_int),
            (c"act_end", ACT_END as c_int),
        ])
        .made_by(|| Until::NONE)
        .made_by(|flags: u32| Until::new(flags, -1.0))
        .made_by(Until::new)
        .register(l, None);

    Whole::<Act>::new(c"act")
        .constants(&[(c"rest", 0), (c"eat", 1), (c"attack", 2), (c"panic", 3)])
        .made_by(Act::default)
        .made_by(|action: Choice| Act { is_done: false, action: action.0, object: null_mut() })
        .made_by(|action: Choice, object: Thing| Act { is_done: false, action: action.0, object: object_of(object.0) })
        .register(l, None);

    macro_rules! part {
        ($t:ty, $field:ident) => {
            overload(|o: *mut Order, part: Out<$t>| nothing!((*o).$field = (*part.0).clone()))
        };
    }
    Whole::<Order>::new(c"entity_action")
        .made_by(|| Order::new())
        .made_by(|other: There<Pointer<Order>>| (*other.0 .0).clone())
        .functions(vec![
            (
                c"set_action",
                vec![
                    part!(Move, go),
                    part!(Look, look),
                    part!(Motion, motion),
                    part!(Noise, sound),
                    part!(Particles, particles),
                    part!(Handling, object),
                    part!(Until, until),
                    part!(Act, act),
                ],
            ),
            (c"move", vec![overload(|o: *const Order| (*o).go.is_done)]),
            (c"look", vec![overload(|o: *const Order| (*o).look.is_done)]),
            (c"anim", vec![overload(|o: *const Order| (*o).motion.is_done)]),
            (c"sound", vec![overload(|o: *const Order| (*o).sound.is_done)]),
            (c"particle", vec![overload(|o: *const Order| (*o).particles.is_done)]),
            (c"object", vec![overload(|o: *const Order| (*o).object.is_done)]),
            (c"time", vec![overload(|o: *mut Order| (*o).is_late())]),
            (c"all", vec![overload(|o: *mut Order| (*o).is_over())]),
            (c"completed", vec![overload(|o: *mut Order| (*o).is_over())]),
        ])
        .register(l, None);
}

const _: () = assert!(size_of::<Move>() == 112 && size_of::<Look>() == 56 && size_of::<Motion>() == 48 && size_of::<Noise>() == 80);
const _: () = assert!(size_of::<Particles>() == 96 && size_of::<Handling>() == 40 && size_of::<Until>() == 24 && size_of::<Act>() == 16);
const _: () = assert!(size_of::<Order>() == 480);


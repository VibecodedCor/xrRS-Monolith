//! What only one kind of mutant has and does: what it can do besides walking, with which animations, what it does when it
//! is hit, when it begins something and while time goes by.
//!
//! Port of the classes `CAI_Bloodsucker`, `CAI_Boar`, `CBurer`, `CCat`, `CChimera`, `CController`, `CAI_Dog`, `CAI_Flesh`, `CFracture`, `CAI_PseudoDog`,
//! `CPoltergeist`, `CPseudoGigant`, `CPsyDog`, `CPsyDogPhantom`, `CSnork`, `CTushkano` and `CZombie` with their state managers. [`super::beast`] says what happens and
//! does what the game has to do.
//!
//! Everything can come back here while C++ is asked, so nothing is borrowed meanwhile.

use super::controls::host::{Ask, Host, Place, Somebody};
use super::controls::{part, velocity, Animations, Controls, Game, Leap, Motions, Way};
use super::control::VelocityParam;
use super::powers::bloodsucker::Bloodsucker;
use super::powers::burer::{Burer, BurerAsk};
use super::powers::controller::Controller;
use super::powers::ghost::Haunt;
use super::powers::giant::{self, Giant, GiantAsk};
use super::powers::psy_dog::{Phantom, PsyDog};
use super::powers::snork::Snork;
use super::powers::zombie::{self, Zombie};
use super::powers::dog;
use super::settings::{self, read_velocity, Settings};
use super::states::kinds::Whole;
use super::states::{Ask as Wish, Chimera};
use super::tables::{self, xr_rs_mutant_animations, HitFx};
use crate::game_settings::{pseudogiantCanDamageObjects, pseudogiantDodgeWhileFalling};
use crate::handles::{Particles, Sound};
use crate::math::{Matrix, Vec3, PI, PI_DIV_2, PI_DIV_6};
use crate::weather_config::Section;
use core::cell::{Cell, OnceCell};
use core::ffi::{c_void, CStr};
use core::ptr::null;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// `EKindAsk`: what the game does or knows for a mutant of its kind
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Deed {
    /// `MonsterSound::EType`
    Say,
    /// Name of the line, `EMovementParameters`: how fast it goes then
    LearnSpeed,
    /// Does the simulation know it?
    IsKnown,
    /// Lets its states go on.
    Think,
    /// Of the day
    Hour,
    /// Is it in a squad that another one leads?
    IsFollower,
    /// Whether that is the player, and in a jump
    IsPlayerLeaping,
    IsPlayer,
    /// Name of a motion. [`Event::MotionEnds`] comes when it is over.
    Play,
    /// How far it goes at home: least, most
    StayWithin,
    /// Its states begin anew.
    Forget,
    /// Somebody dead, whom others may eat after so many ms
    LeaveFood,
    /// Place, somebody: is something else in the way of a jump there?
    IsWayBlocked,
    /// How many things are so near (float) to a place?
    Look,
    /// What is it like, the thing with that number? `burer::thing`
    Thing,
    /// The thing with that number, to a place (float)
    ThingDistance,
    /// The thing with that number, impulse for each kilogram (float). Away from a place, and so much higher (float)
    PushThing,
    /// How far it is from a place in that direction to somebody, if it is less than that (float), or NaN (float)
    RayTo,
    IsGone,
    IsSeen,
    /// Somebody, power, impulse (floats)
    Strike,

    /// To the one whom the player is (float), or a negative number if there is none
    PlayerDistance,
    /// Shakes the camera, by so much (float).
    Shake,
    TellThing,
    HitThing,
    ShowStomp,
    Enemy,
    EnemyDistance,
    HitEnemy,

    // ---- those that lift things
    /// They go on.
    MoveThings,
    /// All of them. Also what they do to somebody whom they hit?
    DropThings,
    LiftedCount,
    /// One of them, or null
    FirstLifted,
    /// The thing with that number, or somebody: [`Liftable`]
    WhatIs,
    /// The same, in kilograms (float)
    MassOf,
    /// The thing with that number
    WhichThing,
    /// The thing with that number: is the player in sight of it, at that place?
    Sees,
    /// Somebody: [`Raising`]
    Raise,
    /// Somebody, to a place, in so many seconds (float): [`Hits`], damage (float)
    Throw,
    /// [`Player`]. Is there one?
    TellPlayer,

    // ---- a burer
    /// Name of the particles, on somebody, and in which direction. Only if that is the player?
    ShowOn,
    /// Name of the particles, on somebody or the player
    HideOn,
    /// At a place: for scripts and the grass
    WaveBegins,
    /// So near (float) to a place: its states get them.
    FindThings,
    /// No grenade is told any more to leave the air when it is gone.
    ReadyThrowAll,
    FaceEnemy,
    /// May they take it over?
    LetScripts,
    MayHideFromAim,
    IsHiddenFromAim,
    HideFromAim,

    // ---- a poltergeist
    /// [`ghost::Senses`]
    Senses,
    /// How much the player sees of it (float)
    TellSeen,
    /// Which one is that?
    StartEffect,
    EndEffect,
    /// From the beginning
    Vanish,
    /// Whether, or it shows itself at that place
    Hide,
    /// Where it is hit
    TellWound,
    /// May it go to that place?
    MayGoTo,
    /// From the node of the player straight on to a place: the node there. Is there one?
    FindNode,
    /// Where the cover of the player is worst (float)
    OpenSide,
    /// The player, with that power (float) and from that direction
    Burn,
    /// From, below (floats)
    Draw,

    // ---- a bloodsucker
    IsAlive,
    /// Of the C runtime
    Rand,
    /// What belongs to its body begins anew.
    ReadyBody,
    /// The predator's (1) or the usual one
    PutOnBody,
    /// To the engine, which may not draw it
    Appear,
    /// Is the enemy a player whom it can hold?
    MayGrab,
    PlayerTurns,
    DarkenScreen,
    /// It is so much healthier (float).
    Drink,
    /// From now on? The player looks at its head.
    HoldPlayer,
    LetGoOfPlayer,
    /// And all that is on the screen
    ShowHands,
    LetInventory,
    /// Somebody, by the bone of that name. Has it a hold on them?
    DragVictim,

    // ---- a controller
    /// Its animations, as with every mutant
    ReadyMotions,
    /// The bones with which it turns its head
    ReadyHead,
    /// So far they have turned it (float).
    HeadTurned,
    /// `controller::HeadTurn`
    TurnHead,
    /// `EMovementParameters`, [`VelocityParam`]: how fast it goes on its way then
    LearnWaySpeed,
    /// Is that a mutant that obeys nobody yet but would?
    MayObey,
    Obey,
    BeFree,
    /// Whom that one sees
    LearnEnemy,
    /// For how long, in ms
    SeenFor,
    /// [`Someone`]
    TellActor,
    /// Does it see the player? They need not be its enemy.
    SeesPlayer,
    /// Does a controller do that already?
    IsPlayerPulled,
    /// Both are alive, and enemies.
    MayPullPlayer,
    /// `controller::Glimpse`: from where to where the player looks at it. They can do nothing now.
    SeizePlayer,
    /// `controller::Glimpse`: their camera flies there.
    PullPlayer,
    /// Their body, in that direction
    PushPlayer,
    /// Whether, or they get it back
    HideWeapon,
    /// So much (float), in the head
    HurtPlayer,
    /// Takes so much (float) of their strength.
    TirePlayer,
    /// (float)
    PlayerPower,
    DropWeapon,
    LoseWeapon,

    // ---- a psy dog and its phantoms
    /// Name of the section: how the screen looks to those who feel it
    LoadAura,
    /// Whether, or it fades
    ShowAura,
    /// Name of its section: somewhere near. Did it work?
    MakePhantom,
    /// It has to go.
    DropPhantom,
    /// Does the player see one, no matter whose?
    IsPhantomSeen,
    /// When has that phantom seen the player last?
    SawPlayer,
    /// By its number: `psy_dog::Parent`. Is it there already? The phantom may go where that one may from then on.
    FindParent,
    /// Whether it can be seen and hit
    BeThere,
    /// Straight on
    MayJumpTo,
    /// Name of particles, on itself
    StartParticles,
    /// `settings::Effect`: if the player is its enemy
    ScarePlayer,
    /// For ever
    GoAway,
}

/// `SRaising`
#[repr(C)]
pub struct Raising {
    pub speed: f32,
    pub height: f32,
    /// How long it stays in the air
    pub time: u32,
    pub rotates: bool,
    /// It leaves the air when it explodes.
    pub is_grenade: bool,
    pub hold_sound: settings::Name,
    pub throw_sound: settings::Name,
}

/// What a thing does to the one whom it hits. `EThrownHits`
pub enum Hits {
    /// As usual
    Usually,
    /// As if the mutant had hit it
    ForMe,
    Hurts(f32),
}

/// `SKindPlayer`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Player {
    pub who: Somebody,
    pub place: Vec3,
    pub center: Vec3,
    pub head: Vec3,
    /// Of its node
    pub node_place: Vec3,
    /// How steeply it looks
    pub pitch: f32,
}

/// `SKindActor`
#[repr(C)]
pub(super) struct Someone {
    pub(super) who: Somebody,
    pub(super) place: Vec3,
}

/// `EThing`: what a thing is like for those that lift it
#[derive(Clone, Copy)]
pub struct Liftable(u32);

impl Liftable {
    pub(super) const IS_SOLID: u32 = 1;
    pub(super) const IS_MUTANT: u32 = 1 << 1;
    pub(super) const IS_ALIVE: u32 = 1 << 2;
    pub(super) const IS_HEAVY: u32 = 1 << 3;
    /// By this mutant, or it is the mutant
    pub(super) const IS_TAKEN: u32 = 1 << 4;
    pub(super) const FALLS: u32 = 1 << 5;
    pub(super) const IS_FOR_QUEST: u32 = 1 << 6;
    /// The game allows it.
    pub(super) const LIFTS_CORPSES: u32 = 1 << 7;
    pub(super) const IS_GRENADE: u32 = 1 << 8;

    pub fn of(what: u32) -> Liftable {
        Liftable(what)
    }
    fn is(self, what: u32) -> bool {
        self.0 & what != 0
    }
    /// Nobody can lift it.
    pub fn is_too_much(self) -> bool {
        !self.is(Self::IS_SOLID) || self.is(Self::IS_MUTANT) && (!self.is(Self::LIFTS_CORPSES) || self.is(Self::IS_ALIVE)) || self.is(Self::IS_HEAVY)
    }
    pub fn is_free(self) -> bool {
        !self.is(Self::IS_TAKEN) && self.is(Self::FALLS) && !self.is(Self::IS_FOR_QUEST)
    }
    /// `is_free_grenade`
    pub fn is_free_grenade(self) -> bool {
        self.is(Self::IS_GRENADE) && self.is(Self::IS_SOLID) && !self.is(Self::IS_TAKEN) && self.is(Self::FALLS)
    }
    /// `may_raise`: grenades are another thing.
    pub fn is_for_burers(self) -> bool {
        !self.is(Self::IS_GRENADE) && !self.is_too_much() && self.is_free()
    }
}

/// How long particles stay and what places them
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// `UpdateParent`
    OnceThere,
    /// `SetXFORM`
    Once,
    /// The same, until they are dropped
    Stays,
}

/// A sound that is not somebody's voice
pub fn sound(name: settings::Name, kind: u32) -> Sound {
    // SAFETY: it is a text of the config.
    Sound::of_kind(unsafe { CStr::from_ptr(name) }, kind)
}

/// `SKindCall`: a mutant while something happens to it
#[repr(C)]
pub struct Call<'a> {
    controls: &'a Controls,
    pub(super) host: &'a Host,
    ctx: *mut c_void,
    ask: unsafe extern "C-unwind" fn(ctx: *mut c_void, what: Deed, a: u32, b: u32, who: Somebody, data: *const c_void, place: &Vec3) -> u32,
    pub(super) me: *mut c_void,
    pub(super) frame: u32,
}

/// `KindAsk`: the game, for its kind
pub(super) type Answer = unsafe extern "C-unwind" fn(ctx: *mut c_void, what: Deed, a: u32, b: u32, who: Somebody, data: *const c_void, place: &Vec3) -> u32;

impl<'a> Call<'a> {
    pub(super) fn new(controls: &'a Controls, host: &'a Host, ctx: *mut c_void, ask: Answer, me: *mut c_void, frame: u32) -> Self {
        Call { controls, host, ctx, ask, me, frame }
    }
}

impl Call<'_> {
    pub(super) fn game(&self) -> Game<'_> {
        Game { own: self.controls, host: self.host }
    }
    fn ask_with(&self, what: Deed, a: u32, b: u32, who: Somebody, data: *const c_void, place: Vec3) -> u32 {
        // SAFETY: who made the call promises it.
        unsafe { (self.ask)(self.ctx, what, a, b, who, data, &place) }
    }
    pub(super) fn ask(&self, what: Deed, a: u32, b: u32) -> u32 {
        self.at(what, a, b, Vec3::ZERO)
    }
    pub(super) fn is(&self, what: Deed) -> bool {
        self.ask(what, 0, 0) != 0
    }
    pub(super) fn at(&self, what: Deed, a: u32, b: u32, place: Vec3) -> u32 {
        self.ask_with(what, a, b, null(), null(), place)
    }
    pub(super) fn about(&self, what: Deed, a: u32, b: u32, who: Somebody) -> u32 {
        self.ask_with(what, a, b, who, null(), Vec3::ZERO)
    }
    pub(super) fn is_about(&self, what: Deed, who: Somebody) -> bool {
        self.about(what, 0, 0, who) != 0
    }
    pub(super) fn named(&self, what: Deed, a: u32, who: Somebody, name: settings::Name) -> bool {
        self.ask_with(what, a, 0, who, name.cast(), Vec3::ZERO) != 0
    }
    /// It plays that once, if nobody else moves it otherwise anyway.
    pub(super) fn play(&self, name: &'static CStr) {
        let game = self.game();
        if game.may_start(part::ANIMATION) {
            game.capture(part::ABILITIES, part::ANIMATION);
        }
        self.named(Deed::Play, 0, null(), name.as_ptr());
    }
    /// C++ writes `to`, which is what the deed says.
    pub(super) fn tells<T>(&self, what: Deed, to: &mut T) -> bool {
        self.tells_of(what, 0, to)
    }
    pub(super) fn tells_of<T>(&self, what: Deed, a: u32, to: &mut T) -> bool {
        self.ask_with(what, a, 0, null(), (&raw mut *to).cast_const().cast(), Vec3::ZERO) != 0
    }

    pub(super) fn player(&self) -> Option<Player> {
        let mut player = Player { who: null(), place: Vec3::ZERO, center: Vec3::ZERO, head: Vec3::ZERO, node_place: Vec3::ZERO, pitch: 0.0 };
        self.tells(Deed::TellPlayer, &mut player).then_some(player)
    }
    /// The player, who has to be there, and where
    pub(super) fn actor(&self) -> (Somebody, Vec3) {
        let mut actor = Someone { who: null(), place: Vec3::ZERO };
        self.tells(Deed::TellActor, &mut actor);
        (actor.who, actor.place)
    }
    pub(super) fn ray_to(&self, who: Somebody, from: Vec3, way: Vec3, range: f32) -> f32 {
        f32::from_bits(self.ask_with(Deed::RayTo, range.to_bits(), 0, who, (&raw const way).cast(), from))
    }
    /// Away from that place, and so much higher
    pub(super) fn push(&self, i: u32, from: Vec3, higher: f32, impulse: f32) {
        self.ask_with(Deed::PushThing, i, impulse.to_bits(), null(), (&raw const higher).cast(), from);
    }
    pub(super) fn raise(&self, how: &Raising, thing: Somebody) {
        self.ask_with(Deed::Raise, 0, 0, thing, (&raw const *how).cast(), Vec3::ZERO);
    }
    pub(super) fn throw(&self, thing: Somebody, to: Vec3, time: f32, hits: Hits) {
        let (hits, damage) = match hits {
            Hits::Usually => (0, 0.0),
            Hits::ForMe => (1, 0.0),
            Hits::Hurts(damage) => (2, damage),
        };
        self.ask_with(Deed::Throw, time.to_bits(), hits, thing, (&raw const damage).cast(), to);
    }
    /// From the node of the player straight on
    pub(super) fn node_towards(&self, place: Vec3) -> Option<Vec3> {
        let mut found = place;
        self.tells(Deed::FindNode, &mut found).then_some(found)
    }
    /// `Random.randF(least, most)`
    pub(super) fn draw(&self, least: f32, most: f32) -> f32 {
        f32::from_bits(self.ask(Deed::Draw, least.to_bits(), most.to_bits()))
    }
    /// `PlayParticles`
    pub(super) fn shows(&self, name: settings::Name, place: Vec3, dir: Vec3, shown: Shown) -> Particles {
        // SAFETY: it is a text of the config.
        let particles = Particles::new(unsafe { CStr::from_ptr(name) }, shown != Shown::Stays);
        let (k, j, i) = dir.orthonormal_basis_normalized();
        let form = Matrix::from_axes(i, j, k, place);
        if shown == Shown::OnceThere {
            particles.move_to(&form, &Vec3::ZERO);
        } else {
            particles.place(&form);
        }
        particles.play();
        particles
    }

    pub(super) fn say(&self, sound: u32) {
        self.ask(Deed::Say, sound, 0);
    }
    fn learn_speed(&self, line: &'static CStr, id: u32) {
        self.named(Deed::LearnSpeed, id, null(), line.as_ptr());
    }
    fn roll(&self, below: i32) -> u32 {
        self.host.number(Ask::Roll, below as u32, 0)
    }

    fn motion(&self, name: Option<&CStr>) -> super::controls::Motion {
        name.map_or(super::controls::NO_MOTION, |name| self.host.motion_named(name.as_ptr(), true))
    }
    /// `load_jump_data`: to prepare, to prepare while it runs, in the air, and on the ground
    fn set_jump(&self, names: [Option<&CStr>; 4], before: u32, after: u32) {
        self.controls.set_jump(&Animations::new(names.map(|name| self.motion(name)), names.map(|name| name.is_some()), before, after));
    }
    /// `add_rotation_jump_data`: to stop and to run on, to the left and then to the right
    fn add_turn(&self, names: [Option<&CStr>; 4], angle: f32, is_whole: bool) {
        let [stop_left, run_left, stop_right, run_right] = names.map(|name| self.motion(name));
        self.controls.add_turn(Way::new([[stop_left, run_left], [stop_right, run_right]], angle, is_whole));
    }
}

/// `MonsterSound::EType`
pub(super) mod sound {
    pub const AGGRESSIVE: u32 = 3;
    pub const THREATEN: u32 = 9;
    /// `eMonsterSoundCustom`: of single kinds from here on
    pub const CUSTOM: u32 = 1 << 14;
    /// Of a burer
    pub const GRAVI_ATTACK: u32 = CUSTOM;
    pub const TELE_ATTACK: u32 = CUSTOM | 1;
}

/// Speeds of single kinds: `eVelocityParameterCustom` and further
const JUMP_PREPARE: u32 = velocity::CUSTOM << 1;
const JUMP_GROUND: u32 = velocity::CUSTOM << 2;

/// `CAI_Dog`
#[repr(C)]
pub struct Dog {
    settings: Cell<settings::Dog>,
    /// [`dog::motion`]
    motion: Cell<u32>,
    is_playing: Cell<bool>,
    /// It is over, and its states have to go on at once.
    is_over: Cell<bool>,
    has_begun: Cell<bool>,
}

impl Dog {
    /// `start_animation`
    fn begin(&self, call: &Call) {
        let game = call.game();
        if game.is_taken(part::ANIMATION) {
            return;
        }
        self.is_playing.set(true);
        call.play(dog::motion(self.motion.get()));
        self.has_begun.set(true);
    }

    /// `anim_end_reinit`
    fn end(&self, call: &Call) {
        self.is_playing.set(false);
        self.is_over.set(true);
        let game = call.game();
        if call.controls.is_scripts(part::ANIMATION) {
            game.release(part::ABILITIES, part::ANIMATION);
        }
    }

    /// `can_use_agressive_jump`
    fn jumps_up(&self, call: &Call, enemy: Somebody) -> bool {
        let is_leaping = call.is_about(Deed::IsPlayerLeaping, enemy);
        dog::jumps_up(call.host.place().y, call.host.place_of(Place::Feet, enemy).y, is_leaping)
    }
}

/// `CChimera`
struct Leaper {
    own: Chimera,
    /// How fast it turns and begins to jump
    speeds: [Cell<VelocityParam>; 2],
}

/// `CPseudoGigant`
struct Stomper {
    own: Giant,
    /// Its threat, and its stomp
    sounds: OnceCell<[Sound; 2]>,
}

/// `CBurer`
struct Lifter {
    own: Burer,
    /// The first one is that of its wave. The others are in memory before they are needed.
    sounds: OnceCell<[Sound; 3]>,
}

enum Has {
    Nothing,
    Sucker(Bloodsucker),
    Burer(Lifter),
    Ghost(Haunt),
    Chimera(Leaper),
    Controller(Controller),
    Dog(Dog),
    Giant(Stomper),
    Phantom(Box<Phantom>),
    PsyDog(Box<PsyDog>),
    Snork(Snork),
    Zombie(Zombie, Cell<[Motions; zombie::WAYS]>),
}

/// As C++ makes a struct of settings before it reads them.
///
/// # Safety
/// `T` may be all zeros.
unsafe fn blank<T>() -> T {
    unsafe { core::mem::zeroed() }
}

/// `SKind`
pub struct Kind {
    which: Whole,
    has: Has,
    /// A motion of [`Deed::Play`] has ended since the last [`Event::Frame`]. Bones are worked out beside the game's thread.
    motion_ended: AtomicBool,
}

/// `EKindEvent`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // C++ makes them
pub enum Event {
    /// `reinit`
    Begins,
    /// `reload`: has it animations?
    Loads,
    /// `shedule_Update`
    Goes,
    /// `UpdateCL`
    Frame,
    /// `EControlType`: may that begin, for all that is known before the usual reasons are?
    MayTry,
    /// `EControlType`: may it if nothing else is against it?
    MayStart,
    /// `EControlType` has begun.
    Starts,
    /// How much health is left (float), was that a shot?
    IsHit,
    /// Has it threatened long enough to do it?
    Threatens,
    /// It has put a foot down.
    Steps,
    /// What it was told to play is over.
    MotionEnds,
    /// A script has it fall as if it were dead. Does it?
    Falls,
    /// It gets up from that.
    Rises,
    /// `net_Spawn`: the number of its parent
    Appears,
    /// `Die`
    Dies,
    /// `net_Destroy`
    Leaves,
    /// Before everything else in a frame
    Senses,
    /// There is nobody any more whom it could show something.
    LosesPlayer,
    /// By the player? By a bullet, where that can be seen?
    IsAboutToBeHit,
    /// A script has it seen that well (i32).
    IsShown,
    /// A script has it be a predator, or not.
    IsChanged,
    /// Before its states go on
    Thinks,
    /// It hits the player.
    Hits,
    /// A script has it pull the player. Does it?
    Pulls,
    /// `net_Destroy`, before anything of it is gone. The player is still there.
    IsLeaving,
    /// Does it go on at all?
    MayThink,
    /// Its states have gone on.
    HasThought,
    /// Somebody hits it. Is that its enemy?
    IsStruck,
    /// Its dog lets it go.
    IsDropped,
}

impl Kind {
    /// A motion of `Deed::Play` is over: for any thread, and for every end of one. What follows comes with the next [`Event::Frame`].
    pub(super) fn notes_end(&self) {
        self.motion_ended.store(true, Relaxed);
    }

    /// Does it do without effects when it is hit? And the speeds that only its animations need, or null
    pub(super) fn reads_speeds(&self, from: &Section) -> (bool, [*const VelocityParam; 2]) {
        let has_no_fx = self.read_speeds(from);
        let speeds = match &self.has {
            Has::Chimera(chimera) => chimera.speeds.each_ref().map(|speed| speed.as_ptr().cast_const()),
            _ => [null(); 2],
        };
        (has_no_fx, speeds)
    }

    pub(super) fn animations(&self, has_no_fx: bool) -> tables::Animations {
        let mut animations = xr_rs_mutant_animations(self.which);
        if has_no_fx {
            animations.fx = HitFx::None;
        }
        animations
    }

    /// Something happens to a part of its controls that it may have. None if it leaves that to them
    ///
    /// # Safety
    /// `data` must be what goes with the event if it hears one.
    pub(super) unsafe fn steers(&self, call: &Call, part: u32, what: super::controls::host::Part, a: u32, data: *const c_void) -> Option<u32> {
        let Has::Controller(controller) = &self.has else { return None };
        let answer = controller.steers(call, part, what, a, data);
        (answer != u32::MAX).then_some(answer)
    }

    /// `CBurer::StaminaHit`: only a burer does that when it shakes the camera.
    pub(super) fn tires_player(&self, game: crate::rules::Game<BurerAsk>) {
        if let Has::Burer(burer) = &self.has {
            burer.own.tire(game);
        }
    }

    /// `can_use_agressive_jump`: may it jump at somebody although it is near?
    pub(super) fn jumps_up(&self, call: &Call, enemy: Somebody) -> bool {
        matches!(&self.has, Has::Dog(dog) if !enemy.is_null() && dog.jumps_up(call, enemy))
    }

    pub(super) fn new(which: Whole, is_phantom: bool, controls: &Controls) -> Kind {
        let can: &[u32] = match which {
            Whole::Cat | Whole::Chimera => &[part::JUMP],
            Whole::Snork => &[part::JUMP, part::THREAT],
            Whole::Dog | Whole::Pseudodog | Whole::PsyDog => &[part::JUMP, part::TURN],
            Whole::Gigant => &[part::RUN_ATTACK, part::THREAT, part::TURN],
            Whole::Controller => &[part::CUSTOM],
            _ => &[],
        };
        can.iter().for_each(|&part| controls.add(part, true, true));
        if which == Whole::Controller {
            controls.add_more(part::DIRECTION_BASE);
        }
        // SAFETY of `blank`: these are numbers, flags and texts that are not there.
        let has = unsafe {
            match which {
                Whole::Bloodsucker => Has::Sucker(Bloodsucker::new(blank())),
                Whole::Burer => Has::Burer(Lifter { own: blank(), sounds: OnceCell::new() }),
                Whole::Poltergeist => Has::Ghost(Haunt::new(blank(), blank())),
                Whole::Chimera => Has::Chimera(Leaper { own: blank(), speeds: [const { Cell::new(VelocityParam::NONE) }; 2] }),
                Whole::Controller => Has::Controller(Controller::new(blank())),
                Whole::Dog => Has::Dog(blank()),
                Whole::Gigant => Has::Giant(Stomper { own: blank(), sounds: OnceCell::new() }),
                Whole::Pseudodog if is_phantom => Has::Phantom(Box::new(Phantom::new(blank()))),
                Whole::PsyDog => Has::PsyDog(Box::new(PsyDog::new(blank()))),
                Whole::Snork => Has::Snork(blank()),
                Whole::Zombie => Has::Zombie(blank(), Cell::new([Motions::NONE; zombie::WAYS])),
                _ => Has::Nothing,
            }
        };
        Kind { which, has, motion_ended: AtomicBool::new(false) }
    }

    /// What its states and scripts look at, and the C++ class of a giant
    pub(super) fn own(&self) -> *const c_void {
        match &self.has {
            Has::Nothing | Has::Phantom(_) => null(),
            Has::PsyDog(dog) => (&raw const **dog).cast(),
            Has::Sucker(sucker) => (&raw const *sucker).cast(),
            Has::Burer(burer) => (&raw const burer.own).cast(),
            Has::Ghost(haunt) => (&raw const haunt.ghost).cast(),
            Has::Chimera(chimera) => (&raw const chimera.own).cast(),
            Has::Controller(controller) => (&raw const *controller).cast(),
            Has::Dog(dog) => (&raw const *dog).cast(),
            Has::Giant(giant) => (&raw const giant.own).cast(),
            Has::Snork(snork) => (&raw const *snork).cast(),
            Has::Zombie(zombie, _) => (&raw const *zombie).cast(),
        }
    }

    pub(crate) fn chimera(&self) -> Option<&Chimera> {
        if let Has::Chimera(it) = &self.has { Some(&it.own) } else { None }
    }

    pub(crate) fn snork(&self) -> Option<&Snork> {
        if let Has::Snork(it) = &self.has { Some(it) } else { None }
    }

    pub(crate) fn sucker(&self) -> Option<&Bloodsucker> {
        if let Has::Sucker(it) = &self.has { Some(it) } else { None }
    }

    pub(crate) fn burer(&self) -> Option<&Burer> {
        if let Has::Burer(it) = &self.has { Some(&it.own) } else { None }
    }

    pub(crate) fn ghost(&self) -> Option<&super::powers::ghost::Ghost> {
        if let Has::Ghost(it) = &self.has { Some(&it.ghost) } else { None }
    }

    pub(crate) fn controller(&self) -> Option<&Controller> {
        if let Has::Controller(it) = &self.has { Some(it) } else { None }
    }

    pub(super) fn giant(&self) -> Option<&Giant> {
        if let Has::Giant(it) = &self.has { Some(&it.own) } else { None }
    }

    pub(super) fn psy_dog(&self) -> Option<&PsyDog> {
        if let Has::PsyDog(it) = &self.has { Some(it) } else { None }
    }

    /// `load_motions`: what is needed for its animations
    fn read_speeds(&self, from: &Section) -> bool {
        if let Has::Chimera(chimera) = &self.has {
            for (speed, line) in chimera.speeds.iter().zip([c"Velocity_Rotate", c"Velocity_JumpStart"]) {
                speed.set(read_velocity(from, line, true).unwrap_or(VelocityParam::NONE));
            }
        }
        matches!(self.has, Has::Sucker(_)) && settings::Bloodsucker::read(from).has_no_fx
    }

    /// `Load`
    pub(super) fn read(&self, from: &Section, call: &Call) {
        match &self.has {
            Has::Sucker(sucker) => {
                let settings = settings::Bloodsucker::read(from);
                if !settings.is_friendly {
                    call.controls.add(part::RUN_ATTACK, true, true);
                }
                [part::TURN, part::JUMP].into_iter().for_each(|part| call.controls.add(part, true, true));
                sucker.load(settings, call);
            }
            Has::Burer(burer) => {
                let settings = settings::Burer::read(from);
                burer.sounds.get_or_init(|| [settings.wave_sound, settings.hold_sound, settings.throw_sound].map(|name| sound(name, noise::WORLD)));
                burer.own.load(settings);
            }
            Has::Ghost(haunt) => haunt.load(from),
            Has::Chimera(chimera) => chimera.own.settings.set(Settings::read(from)),
            Has::Controller(controller) => controller.load(from),
            Has::PsyDog(dog) => dog.load(from, call),
            Has::Phantom(phantom) => phantom.load(from),
            Has::Dog(dog) => dog.settings.set(Settings::read(from)),
            Has::Giant(giant) => {
                let settings = settings::Gigant::read(from);
                giant.sounds.get_or_init(|| {
                    let stomp = sound(settings.hit_sound, noise::WORLD);
                    [sound(settings.start_sound, noise::ATTACKING), stomp]
                });
                giant.own.settings.set(settings);
            }
            Has::Zombie(zombie, _) => zombie.load(Settings::read(from), |most| call.roll(most)),
            Has::Nothing if self.which == Whole::Boar => {
                // Too late for what the config says of that: it keeps what all have that say nothing.
                if !settings::Boar::read(from).is_friendly {
                    call.controls.add(part::RUN_ATTACK, true, true);
                }
                call.controls.add(part::TURN, true, true);
            }
            _ => {}
        }
    }

    fn begins(&self, call: &Call) {
        let quarter = [Some(c"1"), Some(c"2"), Some(c"3"), Some(c"4")];
        match &self.has {
            Has::Sucker(sucker) => {
                call.ask(Deed::ReadyBody, 0, 0);
                call.add_turn([Some(c"run_turn_l_0"), Some(c"run_turn_l_1"), Some(c"run_turn_r_0"), Some(c"run_turn_r_1")], PI_DIV_2, false);
                call.set_jump([Some(c"boloto_jump_prepare"), None, Some(c"boloto_jump_fly"), Some(c"boloto_jump_end")], u32::MAX, JUMP_GROUND);
                sucker.begins(Motions::looped([c"vampire_0", c"vampire_1", c"vampire_2"].map(|name| call.motion(Some(name)))), call);
            }
            Has::Burer(burer) => burer.own.begins(),
            Has::Ghost(haunt) => haunt.begins(call),
            Has::Chimera(chimera) => {
                chimera.own.phase.set(0);
                call.learn_speed(c"Velocity_JumpGround", JUMP_GROUND);
                call.set_jump([None, None, Some(c"jump_attack_1"), Some(c"jump_attack_2")], u32::MAX, JUMP_GROUND);
            }
            Has::Controller(controller) => controller.begins(call),
            Has::Dog(dog) => {
                call.add_turn(quarter, PI_DIV_2, false);
                call.add_turn([Some(c"5"), Some(c"6"), Some(c"7"), Some(c"8")], degrees(179.0), false);
                [&dog.is_over, &dog.is_playing, &dog.has_begun].into_iter().for_each(|is| is.set(false));
                call.ask(Deed::Forget, 0, 0);
                let settings = dog.settings.get();
                call.ask(Deed::StayWithin, settings.min_move_dist, settings.max_move_dist);
            }
            Has::Giant(giant) => {
                giant.own.next_stomp.set(0);
                call.learn_speed(c"Velocity_JumpPrepare", JUMP_PREPARE);
                call.learn_speed(c"Velocity_JumpGround", JUMP_GROUND);
                call.add_turn(quarter, PI_DIV_2, false);
                call.controls.set_threat(c"stand_kick_0", 0.43);
            }
            Has::Snork(snork) => {
                call.learn_speed(c"Velocity_JumpGround", JUMP_GROUND);
                call.set_jump([Some(c"stand_attack_2_0"), None, Some(c"stand_attack_2_1"), Some(c"stand_somersault_0")], u32::MAX, JUMP_GROUND);
                snork.attacks.set(false);
                call.controls.set_threat(c"stand_threaten_0", 0.63);
            }
            Has::Zombie(zombie, _) => zombie.starts(),
            Has::Nothing | Has::PsyDog(_) | Has::Phantom(_) => match self.which {
                Whole::Boar => call.add_turn([Some(c"stand_jump_left_0"), None, Some(c"stand_jump_right_0"), None], PI - PI_DIV_6, true),
                Whole::Cat => self.set_run_jump(call, [c"run_jamp_0", c"run_jamp_1", c"run_jamp_2"]),
                Whole::Pseudodog | Whole::PsyDog => call.add_turn(quarter, degrees(90.0), false),
                _ => {}
            },
        }
        if let Has::PsyDog(dog) = &self.has {
            dog.begins();
        }
    }

    /// Without preparing, unless it runs
    fn set_run_jump(&self, call: &Call, [prepare, glide, ground]: [&CStr; 3]) {
        call.set_jump([None, Some(prepare), Some(glide), Some(ground)], velocity::RUN, velocity::RUN);
    }

    fn loads(&self, call: &Call, has_animations: bool) {
        match (&self.has, self.which) {
            (Has::Zombie(_, ways), _) => {
                let motions = |names: [&CStr; 3]| Motions::whole(names.map(|name| call.motion(Some(name))));
                ways.set(zombie::MOTIONS.map(motions));
            }
            (Has::Dog(_), _) if has_animations => self.set_run_jump(call, [c"jump_ataka_01", c"jump_ataka_02", c"jump_ataka_03"]),
            (_, Whole::Pseudodog | Whole::PsyDog) if has_animations => self.set_run_jump(call, [c"run_jamp_0", c"run_jamp_1", c"run_jamp_2"]),
            _ => {}
        }
    }

    fn falls(&self, call: &Call, ways: &Cell<[Motions; zombie::WAYS]>, way: u32) {
        if let Some(motions) = ways.get().get(way as usize) {
            call.game().plays_triple(motions);
            call.controls.stop();
        }
    }

    pub(super) fn happens(&self, call: &Call, event: Event, a: u32, b: u32) -> u32 {
        let game = call.game();
        let now = call.host.now;
        if event == Event::Frame && self.motion_ended.load(Relaxed) {
            self.motion_ended.store(false, Relaxed);
            self.happens(call, Event::MotionEnds, 0, 0);
        }
        match event {
            Event::Begins => self.begins(call),
            Event::Loads => self.loads(call, a != 0),
            Event::Goes => match &self.has {
                Has::Zombie(zombie, _) if zombie.rises(now) => game.end_triple(),
                Has::Sucker(sucker) => sucker.goes(call),
                Has::Controller(controller) => controller.goes(call),
                Has::Burer(_) => {
                    call.ask(Deed::MoveThings, 0, 0);
                }
                Has::Ghost(haunt) => {
                    call.ask(Deed::MoveThings, 0, 0);
                    haunt.goes(call);
                }
                _ => {}
            },
            Event::Frame => match &self.has {
                Has::Dog(dog) if call.is(Deed::IsKnown) && dog.is_over.replace(false) => {
                    call.ask(Deed::Think, 0, 0);
                }
                Has::Burer(burer) => {
                    if let Some([wave, ..]) = burer.sounds.get() {
                        burer.own.update_wave(call, wave);
                    }
                }
                Has::Ghost(haunt) => haunt.frame(call),
                Has::Sucker(sucker) => sucker.frame(call),
                _ => {}
            },
            Event::Senses => match &self.has {
                Has::Ghost(haunt) => haunt.ghost.sense(call),
                Has::Sucker(sucker) => sucker.look(call),
                _ => {}
            },
            Event::IsShown => {
                if let Has::Sucker(sucker) = &self.has {
                    sucker.forces_visibility(a as i32, call);
                }
            }
            Event::IsChanged => {
                if let Has::Sucker(sucker) = &self.has {
                    sucker.forces_body(a != 0, call);
                }
            }
            Event::LosesPlayer => {
                if let Has::Ghost(haunt) = &self.has {
                    haunt.ghost.end_effect(a != 0, call);
                }
            }
            Event::IsAboutToBeHit => {
                if let Has::Ghost(haunt) = &self.has {
                    haunt.is_hit(a != 0, b != 0, call);
                }
            }
            Event::Appears => match &self.has {
                Has::Ghost(haunt) => haunt.glimmers(call),
                Has::Phantom(phantom) => phantom.appears(a, call),
                _ => {}
            },
            Event::MayThink => return u32::from(!matches!(&self.has, Has::Phantom(phantom) if phantom.is_over())),
            Event::HasThought => match &self.has {
                Has::PsyDog(dog) => dog.thinks(call),
                Has::Phantom(phantom) => phantom.thinks(call),
                _ => {}
            },
            Event::IsStruck => {
                if let Has::Phantom(phantom) = &self.has {
                    phantom.is_struck(a != 0, call);
                }
            }
            Event::IsDropped => {
                if let Has::Phantom(phantom) = &self.has {
                    phantom.is_dropped(call);
                }
            }
            Event::IsLeaving => match &self.has {
                Has::Controller(controller) => controller.stops_pulling(call),
                Has::PsyDog(dog) => dog.ends(call),
                Has::Phantom(phantom) => phantom.is_leaving(call),
                _ => {}
            },
            Event::Dies => match &self.has {
                Has::Sucker(sucker) => sucker.hide(false, call),
                Has::Controller(controller) => {
                    controller.free_all(call);
                    controller.stops_pulling(call);
                }
                Has::PsyDog(dog) => dog.ends(call),
                Has::Phantom(phantom) => phantom.goes(call),
                Has::Burer(_) => {
                    if game.is_active(part::TRIPLE) {
                        game.end_triple();
                    }
                    call.ask(Deed::DropThings, 1, 0);
                }
                Has::Ghost(haunt) => {
                    call.ask(Deed::DropThings, 1, 0);
                    haunt.dies(call);
                }
                _ => {}
            },
            Event::Thinks | Event::Hits | Event::Pulls => {
                let Has::Controller(controller) = &self.has else { return 0 };
                match event {
                    Event::Thinks => controller.thinks(call),
                    Event::Hits => controller.tires(call),
                    _ => return controller.try_to_pull(call).into(),
                }
            }
            Event::Leaves => match &self.has {
                Has::Controller(controller) => controller.free_all(call),
                Has::Burer(_) => {
                    call.ask(Deed::DropThings, 1, 0);
                }
                Has::Ghost(haunt) => {
                    call.ask(Deed::DropThings, 1, 0);
                    haunt.leaves();
                }
                _ => {}
            },
            Event::MayTry => {
                // Only scripts have a bloodsucker jump.
                if let (Has::Sucker(_), part::JUMP) = (&self.has, a) {
                    return 0;
                }
                // One that follows another only jumps at somebody who is higher.
                if let (Has::Dog(dog), part::JUMP) = (&self.has, a) {
                    return u32::from(!call.is(Deed::IsFollower) || call.host.enemy().is_some_and(|enemy| dog.jumps_up(call, enemy)));
                }
                return 1;
            }
            Event::MayStart => {
                return match (&self.has, a) {
                    (Has::Sucker(sucker), _) => sucker.may_start(a, call).into(),
                    (Has::Snork(snork), part::THREAT) => snork.roars().into(),
                    (Has::Giant(giant), part::THREAT) => {
                        let distance = call.host.enemy().map(|enemy| call.host.place_of(Place::Feet, enemy).distance_to(call.host.place()));
                        giant.own.may_stomp(now, distance).into()
                    }
                    _ => 1,
                }
            }
            Event::Starts => match (&self.has, a) {
                (Has::Snork(snork), part::THREAT) => {
                    call.say(sound::THREATEN);
                    snork.may_roar.set(false);
                }
                (Has::Giant(giant), part::THREAT) => giant.with(call, |game| giant.own.begin(now, game)),
                _ => {}
            },
            Event::IsHit => {
                if let Has::Zombie(zombie, ways) = &self.has {
                    let hit = zombie::Hit { now, frame: call.frame, health: f32::from_bits(a), is_shot: b != 0, is_down: game.is_active(part::TRIPLE) };
                    if let Some(way) = zombie.is_hit(&hit, |below| call.roll(below)) {
                        self.falls(call, ways, way);
                    }
                }
            }
            Event::Threatens => {
                if let Has::Giant(giant) = &self.has {
                    giant.with(call, |game| giant.own.stomp(pseudogiantCanDamageObjects.get() != 0, pseudogiantDodgeWhileFalling.get() != 0, game));
                }
            }
            Event::Steps => {
                if let Has::Giant(_) = &self.has {
                    let distance = f32::from_bits(call.ask(Deed::PlayerDistance, 0, 0));
                    let power = giant::step(distance);
                    if distance >= 0.0 && power > 0.0 {
                        call.ask(Deed::Shake, power.to_bits(), 0);
                    }
                }
            }
            Event::MotionEnds => match &self.has {
                Has::Dog(dog) => {
                    dog.end(call);
                    dog.has_begun.set(false);
                }
                Has::Sucker(sucker) => {
                    let (place, force) = sucker.has_dragged(call);
                    self.jumps(call, place, force);
                }
                _ => {}
            },
            Event::Falls => {
                let Has::Zombie(_, ways) = &self.has else { return 0 };
                if game.is_active(part::TRIPLE) {
                    return 0;
                }
                self.falls(call, ways, call.roll(zombie::WAYS as i32));
                return 1;
            }
            Event::Rises => {
                if matches!(&self.has, Has::Zombie(_, ways) if ways.get().iter().any(|way| call.controls.plays(way))) {
                    game.end_triple();
                }
            }
        }
        0
    }

    /// `jump`, for scripts
    pub(super) fn jumps(&self, call: &Call, place: Vec3, force: f32) {
        if matches!(self.has, Has::Chimera(_) | Has::Snork(_) | Has::Sucker(_)) {
            call.game().jump_there(place, Some(force));
            call.say(sound::AGGRESSIVE);
        }
    }

    /// What its states have it do or ask, which only its kind knows
    pub(super) fn answers(&self, call: &Call, what: Wish, a: u32, b: u32, who: Somebody, place: Vec3) -> u32 {
        let game = call.game();
        match &self.has {
            Has::Sucker(sucker) => return sucker.answers(call, what, a),
            Has::Burer(burer) => return burer.answers(call, what, [a, b], who, place),
            Has::Controller(controller) => return controller.answers(call, what, a, place),
            Has::Dog(dog) => match what {
                Wish::Animation => return dog.motion.get(),
                Wish::DoAnimation => {
                    dog.has_begun.set(false);
                    dog.motion.set(a);
                }
                Wish::RandomAnimation => {
                    let hour = call.ask(Deed::Hour, 0, 0);
                    return dog::rests(dog.settings.get().anim_factor, hour, |below| call.roll(below));
                }
                Wish::IsAnimated => return dog.is_playing.get().into(),
                Wish::DoEndAnimation => dog.end(call),
                Wish::DoStartAnimation => dog.begin(call),
                Wish::HasAnimationEnded => return dog.has_begun.get().into(),
                Wish::DoFreeCorpse => {
                    call.about(Deed::LeaveFood, dog.settings.get().corpse_use_timeout, 0, who);
                }
                _ => {}
            },
            Has::Chimera(_) => match what {
                Wish::JumpDistance => return call.controls.jump_reach().to_bits(),
                Wish::MayJump => return game.may_jump(place, true).into(),
                Wish::JumpHits => return call.ask_with(Deed::IsWayBlocked, 0, 0, who, null(), place),
                Wish::DoJump => return game.jump_if_possible(&Leap::at(place, call.host.enemy(), a != 0)).into(),
                Wish::DoStandStill => {
                    game.capture(part::JUMP, part::PATH);
                    game.capture(part::JUMP, part::MOVEMENT);
                    game.go(part::JUMP, false);
                    game.stand(part::JUMP);
                }
                Wish::DoLetMove => {
                    game.release(part::JUMP, part::PATH);
                    game.release(part::JUMP, part::MOVEMENT);
                }
                Wish::DoLeaveJump => {
                    for moves in [part::PATH, part::MOVEMENT] {
                        if game.is_captor(part::JUMP, moves) {
                            game.release(part::JUMP, moves);
                        }
                    }
                    call.controls.play_what_it_wants();
                }
                _ => {}
            },
            _ => {}
        }
        0
    }
}

impl Lifter {
    /// `CStateManagerBurer`
    fn answers(&self, call: &Call, what: Wish, [a, b]: [u32; 2], who: Somebody, place: Vec3) -> u32 {
        let s = self.own.settings();
        let on_things = Vec3::new(0.0, 0.1, 0.0);
        let show_on = |who, name: settings::Name, dir, only_player: bool| {
            call.ask_with(Deed::ShowOn, only_player.into(), 0, who, name.cast(), dir);
        };
        let hide_on = |who, name: settings::Name| {
            call.ask_with(Deed::HideOn, 0, 0, who, name.cast(), Vec3::ZERO);
        };
        let raise = |speed, height, rotates, is_grenade| {
            call.raise(&Raising { speed, height, time: 10_000, rotates, is_grenade, hold_sound: s.hold_sound, throw_sound: s.throw_sound }, who);
            show_on(who, s.thing_particles, on_things, false);
        };
        match what {
            Wish::DoFaceEnemy => call.ask(Deed::FaceEnemy, 0, 0),
            Wish::DoLetScripts => call.ask(Deed::LetScripts, a, 0),
            Wish::MayHideFromAim => call.ask(Deed::MayHideFromAim, 0, 0),
            Wish::IsHiddenFromAim => call.ask(Deed::IsHiddenFromAim, 0, 0),
            Wish::DoHideFromAim => call.ask(Deed::HideFromAim, 0, 0),

            Wish::DoPrepareWave => {
                if let Some(enemy) = call.host.enemy() {
                    show_on(enemy, s.prepare_particles, on_things, true);
                }
                0
            }
            Wish::DoWave => {
                if let Some(enemy) = call.host.enemy() {
                    self.own.send_wave(enemy, call);
                }
                hide_on(null(), s.prepare_particles);
                call.say(sound::GRAVI_ATTACK);
                call.at(Deed::WaveBegins, 0, 0, self.own.wave_begins_at())
            }
            Wish::DoStopWave => {
                hide_on(null(), s.prepare_particles);
                0
            }
            Wish::DoShieldSparks => {
                show_on(call.me, s.shield_kept_particles, Vec3::new(0.0, 1.0, 0.0), false);
                0
            }

            Wish::DoLookForThings => call.at(Deed::FindThings, a, 0, place),
            Wish::MayRaise => Liftable::of(call.about(Deed::WhatIs, 0, 0, who)).is_for_burers().into(),
            Wish::IsFreeGrenade => Liftable::of(call.about(Deed::WhatIs, 0, 0, who)).is_free_grenade().into(),
            Wish::ThingMass => call.about(Deed::MassOf, 0, 0, who),
            Wish::DoRaise => {
                raise(s.raise_speed, f32::from_bits(a), !call.host.mutant().is_indoor.get(), false);
                0
            }
            Wish::DoRaiseGrenade => {
                raise(3.0, 2.5, false, true);
                0
            }
            Wish::DoThrow => {
                let is_player = call.host.enemy().is_some_and(|enemy| call.is_about(Deed::IsPlayer, enemy));
                call.throw(who, place, f32::from_bits(b), if is_player { Hits::ForMe } else { Hits::Usually });
                if a != 0 {
                    hide_on(who, s.thing_particles);
                }
                0
            }
            Wish::DoShout => {
                call.say(sound::TELE_ATTACK);
                0
            }
            Wish::DoReadyThrowAll => call.ask_with(Deed::ReadyThrowAll, 0, 0, null(), s.thing_particles.cast(), Vec3::ZERO),
            Wish::DoDropThings => call.ask(Deed::DropThings, 0, 0),
            _ => 0,
        }
    }
}

/// `ESoundTypes`
pub mod noise {
    pub const WORLD: u32 = 0x0800_0000;
    /// Of a mutant
    pub const ATTACKING: u32 = 0x2000_2000;
    pub const TALKING: u32 = 0x2000_4000;
}

/// `deg`
fn degrees(angle: f32) -> f32 {
    angle * PI / 180.0
}

impl Stomper {
    fn with(&self, call: &Call, play: impl FnOnce(giant::Host)) {
        let sound = |which: usize, at: Vec3| {
            if let Some(sounds) = self.sounds.get() {
                // SAFETY: that is the giant.
                unsafe { sounds[which].play_from(call.me, &at, 0) };
            }
        };
        play(giant::Host(&|what, a, b| match what {
            GiantAsk::ThreatSound => {
                sound(0, call.host.place_of(Place::Head, call.me));
                0
            }
            GiantAsk::Roll => call.host.number(Ask::RollBetween, a, b),
            GiantAsk::Look => call.at(Deed::Look, 15.0f32.to_bits(), 0, call.host.place()),
            GiantAsk::Thing => call.ask(Deed::Thing, a, 0),
            GiantAsk::Distance => call.at(Deed::ThingDistance, a, 0, call.host.place()),
            GiantAsk::TellThing => call.ask(Deed::TellThing, a, 0),
            GiantAsk::HitThing => call.ask(Deed::HitThing, a, b),
            GiantAsk::Push => {
                call.push(a, call.host.place(), 2.0, 20.0);
                0
            }
            GiantAsk::ShowStomp => {
                let mut at = call.host.place();
                at.y += 0.1;
                sound(1, at);
                call.at(Deed::ShowStomp, 0, 0, at)
            }
            GiantAsk::Actor => call.ask(Deed::Enemy, 0, 0),
            GiantAsk::ActorDistance => call.ask(Deed::EnemyDistance, 0, 0),
            GiantAsk::HitActor => call.ask(Deed::HitEnemy, a, 0),
        }));
    }
}

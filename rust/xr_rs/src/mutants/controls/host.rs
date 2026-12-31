//! What the controls of a mutant ask of the game and have it do: `src/xrGame/ai/monsters/control_host.cpp`

use super::motions::Blow;
use super::tracks::Blend;
use super::Motion;
use crate::math::{Matrix, Vec3};
use crate::mutants::common::Mutant;
use crate::mutants::settings::Mutant as Settings;
use crate::navigation::ffi::CLevel;
use crate::navigation::level_graph::LevelGraph;
use crate::navigation::steering::Spot;
use crate::navigation::steering_ffi::CNpc;
use crate::navigation;
use core::mem::MaybeUninit;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;

/// `EControlAsk`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    IsAlive,
    IsScripted,
    /// `EControlType`: does the kind of mutant want it now?
    Wants,
    /// `EControlType`: it is active now
    TellActive,
    /// `EEventType`
    CallScript,
    /// Below that
    Roll,
    /// From, below
    RollBetween,
    SeesEnemy,

    /// Motion: how long it takes (float)
    MotionTime,
    /// Motion: the same, as the model has it (float)
    MotionLength,
    /// Motion: how fast it plays (float)
    MotionSpeed,
    /// The model of the mutant is new.
    FindModel,
    HasModel,
    /// The animations that play go on.
    MoveTracks,

    /// Speed (float), which it has now
    GoWithSpeed,
    /// Is it moved by its animation? Then that turns it, too.
    IsMovedByMotion,
    /// How steep the ground is where it looks (float)
    PitchOfGround,
    /// Node
    IsNodeValid,
    /// Node
    IsNodeAccessible,

    /// Range (float)
    IsGroundNear,
    /// Whether
    IgnoreHits,
    /// Factor (float)
    SteerInAir,

    EndWound,
    Threaten,

    /// How fast it really is (float)
    RealSpeed,
    StrikeSound,
    /// Whether it hit
    NoteStrike,

    /// Is its enemy the actor, alive and with a weapon in the hands?
    FightsArmedActor,
    /// By which angle the actor aims past it (float)
    AimedPastBy,
    /// How long that takes, in seconds (float)
    ShakeAim,
    StopShaking,
}

/// `EControlTrouble`: with the animations. The game stops.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trouble {
    /// The model has none of these.
    NoAnimation,
    NoMotion,
    NoFittingSpeed,
}

/// `SControlGround`: where it is, for its search for a way
#[repr(C)]
pub struct Ground {
    pub(in crate::mutants) level: *const CLevel,
    /// Where it may go
    pub npc: CNpc,
    pub at: Spot,
}

impl Ground {
    pub fn with_level<R>(&self, f: impl FnOnce(&LevelGraph) -> R) -> R {
        // SAFETY: C++ has it as long as the level is there.
        unsafe { navigation::ffi::with(self.level, f) }
    }
}

/// `EControlPlaceAsk`: about a place
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum About {
    IsAccessible,
    /// The node there, as far as it can go straight on
    NodeAhead,
    /// `EMovementParameters`: a way there
    FindsWay,
    /// How long a jump there takes at least (float)
    JumpTime,
    /// Time (float)
    Jump,
}

/// `EControlObjectAsk`: about somebody
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Whom {
    /// May it jump at them although it is near?
    IsJumpedAtOnce,
    /// Range (float): are they right before it?
    IsHit,
}

/// `EControlPlaceOf`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Feet,
    Middle,
    /// Where it jumps to
    RootBone,
    Head,
}

/// `EControlPartAsk`: for the parts that are C++
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    BeginAgain,
    MayStart,
    Start,
    Stop,
    /// Every frame (1) or by the schedule (0)
    Update,
    /// It is controlled by somebody else now
    Taken,
    Left,
    /// `EControlType`: it controls that now
    Controls,
    /// `EControlType`
    ControlsNoMore,
    /// `EEventType`, with its data
    Hear,
}

/// `SControlHost`
#[repr(C)]
pub struct Host {
    pub(in crate::mutants) ctx: *mut c_void,
    pub(in crate::mutants) ask: unsafe extern "C-unwind" fn(ctx: *mut c_void, what: Ask, a: u32, b: u32) -> u32,
    pub(in crate::mutants) about: unsafe extern "C-unwind" fn(ctx: *mut c_void, what: About, place: &Vec3, a: u32) -> u32,
    pub(in crate::mutants) whom: unsafe extern "C-unwind" fn(ctx: *mut c_void, what: Whom, who: Somebody, a: u32) -> u32,
    pub(in crate::mutants) place_of: unsafe extern "C-unwind" fn(ctx: *mut c_void, what: Place, who: Somebody, place: &mut Vec3),
    pub(in crate::mutants) enemy: unsafe extern "C-unwind" fn(ctx: *mut c_void) -> Somebody,
    pub(in crate::mutants) motion_named: unsafe extern "C-unwind" fn(ctx: *mut c_void, name: *const c_char, is_cycle: u32) -> Motion,
    pub(in crate::mutants) part: unsafe extern "C-unwind" fn(ctx: *mut c_void, part: u32, what: Part, a: u32, data: *const c_void) -> u32,
    /// For the whole body (0), the legs or the torso
    pub(in crate::mutants) start_motion: unsafe extern "C-unwind" fn(ctx: *mut c_void, motion: Motion, of: u32) -> *mut Blend,
    pub(in crate::mutants) step_with: unsafe extern "C-unwind" fn(ctx: *mut c_void, motion: Motion, blend: *mut Blend),
    pub(in crate::mutants) play_effect: unsafe extern "C-unwind" fn(ctx: *mut c_void, name: *const c_char, amount: f32, may_be_missing: bool),
    pub(in crate::mutants) ground: unsafe extern "C-unwind" fn(ctx: *mut c_void, ground: *mut Ground),
    pub(in crate::mutants) body_velocity: unsafe extern "C-unwind" fn(ctx: *mut c_void, velocity: &mut Vec3),
    pub(in crate::mutants) strike: unsafe extern "C-unwind" fn(ctx: *mut c_void, who: Somebody, blow: &Blow),
    /// Of a section of the config. False if it has not so many
    pub(in crate::mutants) line: unsafe extern "C-unwind" fn(ctx: *mut c_void, section: *const c_char, n: u32, line: &mut Line) -> bool,
    pub(in crate::mutants) has_section: unsafe extern "C-unwind" fn(ctx: *mut c_void, section: *const c_char) -> bool,
    pub(in crate::mutants) complain: unsafe extern "C-unwind" fn(ctx: *mut c_void, what: Trouble, name: *const c_char),
    /// `CObject::XFORM` of the mutant
    pub(in crate::mutants) form: *mut [f32; 16],
    pub(in crate::mutants) mutant: *const Mutant,
    pub(in crate::mutants) settings: *const Settings,
    pub now: u32,
    /// Since the last frame, in seconds
    pub passed: f32,
}

/// `SControlLine`
#[repr(C)]
pub struct Line {
    pub(in crate::mutants) name: *const c_char,
    pub(in crate::mutants) value: *const c_char,
}

/// `CObject*`
pub type Somebody = *const c_void;

// SAFETY of all of these: C++ promises it, see `control_host.cpp`.
impl Host {
    pub fn number(&self, what: Ask, a: u32, b: u32) -> u32 {
        unsafe { (self.ask)(self.ctx, what, a, b) }
    }
    pub fn act(&self, what: Ask, a: u32) {
        self.number(what, a, 0);
    }
    pub fn is(&self, what: Ask, a: u32) -> bool {
        self.number(what, a, 0) != 0
    }
    pub fn float(&self, what: Ask, a: u32) -> f32 {
        f32::from_bits(self.number(what, a, 0))
    }

    pub fn about(&self, what: About, place: Vec3, a: u32) -> u32 {
        unsafe { (self.about)(self.ctx, what, &place, a) }
    }
    pub fn whom(&self, what: Whom, who: Somebody, a: u32) -> bool {
        unsafe { (self.whom)(self.ctx, what, who, a) != 0 }
    }
    pub fn place_of(&self, what: Place, who: Somebody) -> Vec3 {
        let mut place = Vec3::ZERO;
        unsafe { (self.place_of)(self.ctx, what, who, &mut place) };
        place
    }
    pub fn enemy(&self) -> Option<Somebody> {
        let enemy = unsafe { (self.enemy)(self.ctx) };
        (!enemy.is_null()).then_some(enemy)
    }
    pub fn motion_named(&self, name: *const c_char, is_cycle: bool) -> Motion {
        unsafe { (self.motion_named)(self.ctx, name, is_cycle.into()) }
    }
    pub fn part(&self, part: u32, what: Part, a: u32, data: *const c_void) -> bool {
        unsafe { (self.part)(self.ctx, part, what, a, data) != 0 }
    }

    pub fn start_motion(&self, motion: Motion, of: u32) -> *mut Blend {
        unsafe { (self.start_motion)(self.ctx, motion, of) }
    }
    pub fn step_with(&self, motion: Motion, blend: *mut Blend) {
        unsafe { (self.step_with)(self.ctx, motion, blend) }
    }
    pub fn play_effect(&self, name: &CStr, amount: f32, may_be_missing: bool) {
        unsafe { (self.play_effect)(self.ctx, name.as_ptr(), amount, may_be_missing) }
    }

    pub fn ground(&self) -> Ground {
        let mut ground = MaybeUninit::uninit();
        // SAFETY: it is all written.
        unsafe {
            (self.ground)(self.ctx, ground.as_mut_ptr());
            ground.assume_init()
        }
    }
    pub fn body_velocity(&self) -> Vec3 {
        let mut velocity = Vec3::ZERO;
        unsafe { (self.body_velocity)(self.ctx, &mut velocity) };
        velocity
    }
    pub fn strike(&self, who: Somebody, blow: &Blow) {
        unsafe { (self.strike)(self.ctx, who, blow) }
    }

    pub fn has_section(&self, section: *const c_char) -> bool {
        unsafe { (self.has_section)(self.ctx, section) }
    }
    /// The names of the lines of a section, and what they say
    pub fn lines(&self, section: *const c_char) -> impl Iterator<Item = (*const c_char, &CStr)> + '_ {
        (0..).map_while(move |n| {
            let mut line = Line { name: null(), value: null() };
            let is_there = unsafe { (self.line)(self.ctx, section, n, &mut line) };
            let value = if line.value.is_null() { c"" } else { unsafe { CStr::from_ptr(line.value) } };
            is_there.then_some((line.name, value))
        })
    }
    pub fn complain(&self, what: Trouble, name: &CStr) {
        unsafe { (self.complain)(self.ctx, what, name.as_ptr()) }
    }

    pub fn mutant(&self) -> &Mutant {
        unsafe { &*self.mutant }
    }
    /// How much faster it turns when it attacks
    pub fn melee_turn_factor(&self) -> f32 {
        unsafe { (*self.settings).melee_rotation_factor }
    }

    /// Where the mutant is
    pub fn place(&self) -> Vec3 {
        let form = unsafe { *self.form };
        Vec3::new(form[12], form[13], form[14])
    }
    /// It stays where it is.
    pub fn turn(&self, to: &Matrix) {
        let form = unsafe { &mut *self.form.cast::<Matrix>() };
        *form = Matrix { c: form.c, ..*to };
    }
    pub fn form(&self) -> Matrix {
        unsafe { *self.form.cast::<Matrix>() }
    }
    /// Where it looks
    pub fn dir(&self) -> Vec3 {
        let form = unsafe { *self.form };
        Vec3::new(form[8], form[9], form[10])
    }
}

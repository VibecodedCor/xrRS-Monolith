//! How the player moves: which state follows from the keys, the ground and their condition, how fast they
//! are in it, and which way they face. Was `src/xrGame/Actor_Movement.cpp` and the keys of `ActorInput.cpp`.
//!
//! Rust has the numbers ([`Movement`]), `CActor` has names for them, and scripts change them whenever they are
//! called. The body, scripts, the condition and the camera are asked with [`Calls`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::math::scalar::deg2rad;
use crate::math::{angle, Matrix, Vec3, EPS, EPS_L, PI_DIV_2, PI_DIV_4, PI_MUL_2, PI_MUL_4, SQRT1_2};
use crate::stop::{if_thrown, until_thrown};
use crate::weather_config::{Config, Section};
use core::ffi::{c_char, c_void, CStr};

// `EMoveCommand`
pub const FWD: u32 = 1;
pub const BACK: u32 = 1 << 1;
pub const L_STRAFE: u32 = 1 << 2;
pub const R_STRAFE: u32 = 1 << 3;
pub const CROUCH: u32 = 1 << 4;
/// The key for walking slowly
pub const ACCEL: u32 = 1 << 5;
pub const TURN: u32 = 1 << 6;
pub const JUMP: u32 = 1 << 7;
pub const FALL: u32 = 1 << 8;
pub const LANDING: u32 = 1 << 9;
pub const LANDING_2: u32 = 1 << 10;
pub const CLIMB: u32 = 1 << 11;
pub const SPRINT: u32 = 1 << 12;
pub const L_LOOKOUT: u32 = 1 << 13;
pub const R_LOOKOUT: u32 = 1 << 14;
pub const ANY_MOVE: u32 = FWD | BACK | L_STRAFE | R_STRAFE;
pub const LOOKOUT: u32 = L_LOOKOUT | R_LOOKOUT;
const LANDINGS: u32 = LANDING | LANDING_2;

/// How long a landing takes to be over: a soft one, and one that hurt
const LANDING_TIME: f32 = 0.1;
const LANDING_TIME_2: f32 = 0.3;
const JUMP_TIME: f32 = 0.3;
/// So long after a jump the ground ends it.
const JUMP_GROUND_TIME: f32 = 0.1;
const FALL_TIME: f32 = 0.2;

// `CPHMovementControl::EEnvironment`
const ON_GROUND: u32 = 0;
const AT_WALL: u32 = 1;
const IN_AIR: u32 = 2;

/// What the actor keeps from one update to the next
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Walk {
    pub real: u32,
    pub wishful: u32,
    pub old: u32,
    pub landing_time: f32,
    pub fall_time: f32,
    pub jump_time: f32,
    pub jump_key: i32,
}

/// `SActorMovement`: everything that is kept about how the player moves
#[repr(C)]
#[derive(Debug, Default)]
pub struct Movement {
    pub(crate) walk: Walk,
    pub(crate) speeds: Speeds,
    pub(crate) jump_speed: f32,
    /// Scripts change how far a lookout goes.
    pub(crate) lookout: f32,
    /// Where the model faces, where it is to face, and by how much it is turned for walking sideways
    yaw: f32,
    yaw_dest: f32,
    yaw_delta: f32,
    /// How far they lean to the side. The camera sets how far they can.
    pub(crate) roll: f32,
    strafe_yaws: StrafeYaws,
    /// Until this time they cannot run.
    lock_accel: u32,
    /// How often sprinting was forbidden, less how often it was allowed again
    block_sprint: i8,
}

impl Movement {
    /// Counts who keeps the player from sprinting.
    pub(crate) fn forbid_sprint(&mut self, change: i8) {
        self.block_sprint = self.block_sprint.wrapping_add(change);
        if self.block_sprint > 0 {
            self.walk.wishful &= !SPRINT;
        } else {
            self.block_sprint = 0;
        }
    }

    fn new() -> Self {
        let speeds = Speeds { run: 2.0, crouch: 0.2, climb: 1.0, sprint: 4.0, ..Speeds::default() };
        Self { walk: Walk { fall_time: FALL_TIME, ..Walk::default() }, speeds, lookout: 1.0, ..Self::default() }
    }

    /// `actor`: the section of the player, `animation`: `actor_animation`
    fn read(&mut self, actor: &Section, animation: &Section) {
        self.speeds.walk = actor.float(c"walk_accel");
        self.jump_speed = actor.float(c"jump_speed");
        self.speeds.run = actor.float(c"run_coef");
        self.speeds.run_back = actor.float(c"run_back_coef");
        self.speeds.walk_back = actor.float(c"walk_back_coef");
        self.speeds.crouch = actor.float(c"crouch_coef");
        self.speeds.climb = actor.float(c"climb_coef");
        self.speeds.sprint = actor.float(c"sprint_koef");
        self.speeds.walk_strafe = actor.float_if(c"walk_strafe_coef").unwrap_or(1.0);
        self.speeds.run_strafe = actor.float_if(c"run_strafe_coef").unwrap_or(1.0);
        self.speeds.sprint_strafe = actor.float_if(c"sprint_strafe_coef").unwrap_or(1.0);
        let yaw = |key| deg2rad(animation.float(key));
        self.strafe_yaws = StrafeYaws {
            fwd_left: yaw(c"fwd_l_strafe_yaw"),
            back_left: yaw(c"back_l_strafe_yaw"),
            fwd_right: yaw(c"fwd_r_strafe_yaw"),
            back_right: yaw(c"back_r_strafe_yaw"),
            left: yaw(c"l_strafe_yaw"),
            right: yaw(c"r_strafe_yaw"),
        };
    }

    /// Which movement goes on
    pub(crate) fn state(&self) -> u32 {
        self.walk.real
    }
    pub(crate) fn state_before(&self) -> u32 {
        self.walk.old
    }

    /// The player appears, moving like this.
    pub(crate) fn begins(&mut self, state: u32) {
        (self.walk.wishful, self.walk.old, self.walk.real) = (state, state, state);
    }

    /// Where the model faces
    pub(crate) fn yaw(&self) -> f32 {
        self.yaw
    }

    pub(crate) fn looks(&mut self, yaw: f32) {
        self.yaw = yaw;
    }

    /// And by how much it is turned for walking sideways
    pub(crate) fn yaws(&self) -> (f32, f32) {
        (self.yaw, self.yaw_delta)
    }

    /// `StopAnyMove`
    pub(crate) fn stops_any_move(&mut self) {
        self.walk.wishful &= !ANY_MOVE;
        self.walk.real &= !ANY_MOVE;
    }

    /// The dead do nothing.
    pub(crate) fn has_no_state(&mut self) {
        self.walk.real = 0;
    }

    pub(crate) fn wants_nothing(&mut self) {
        self.walk.wishful = 0;
    }

    pub(crate) fn wants_no_sprint(&mut self) {
        self.walk.wishful &= !SPRINT;
    }
    pub(crate) fn no_jump_key(&mut self) {
        self.walk.jump_key = 0;
    }

    pub(crate) fn may_accelerate(&mut self) {
        self.lock_accel = 0;
    }

    /// `CanSprint`. `fit`: neither the condition nor the game is against it.
    fn can_sprint(&self, fit: bool, zoom: bool) -> bool {
        let is = |state: u32| self.walk.real & state != 0;
        let sideways = is(L_STRAFE | R_STRAFE) && !is(FWD);
        fit && !zoom && !is(LOOKOUT) && !sideways && self.block_sprint <= 0
    }
}

/// `isActorAccelerated`: running, or fast for the state they are in
pub fn accelerated(state: u32, zoom: bool, in_lookout: bool) -> bool {
    let fast = state & ACCEL == 0;
    if state & (CROUCH | CLIMB | JUMP | LANDINGS) != 0 {
        return fast;
    }
    fast && !zoom && (state & LOOKOUT == 0 || in_lookout)
}

/// `fit`: neither the condition nor something that is carried is against it.
fn can_jump(w: &Walk, fit: bool) -> bool {
    fit && w.real & JUMP == 0 && w.jump_time <= 0.0 && w.jump_key == 0
}

/// What decides if a state is a fast one
#[derive(Clone, Copy, Debug, Default)]
struct Aim {
    zoom: bool,
    /// Running is possible in a lookout.
    in_lookout: bool,
}

impl Aim {
    fn accelerated(&self, state: u32) -> bool {
        accelerated(state, self.zoom, self.in_lookout)
    }
}

/// The acceleration from the config, and what it is multiplied by
#[repr(C)]
#[derive(Clone, Debug, Default)]
pub struct Speeds {
    pub walk: f32,
    pub run: f32,
    pub run_back: f32,
    pub walk_back: f32,
    pub crouch: f32,
    pub climb: f32,
    pub sprint: f32,
    pub walk_strafe: f32,
    pub run_strafe: f32,
    pub sprint_strafe: f32,
}

/// What [`Update::controls`] works on
#[derive(Clone, Copy, Debug)]
struct Controls {
    accel: Vec3,
    /// The keys, as far as they can be followed
    keys: u32,
    /// The box of the physics that is needed: 0 standing, 1 crouching, 2 crouching low, or -1
    need_box: i32,
    /// How hard the camera is shaken
    camera: f32,
    /// They run. After [`Walk::go`]: they would, if their condition lets them.
    runs: bool,
}

fn on_ground(environment: u32) -> bool {
    environment == ON_GROUND || environment == AT_WALL
}

impl Walk {
    // ---- g_cl_CheckControls ----

    /// Nothing under their feet for a while is a fall.
    fn check_fall(&mut self, environment: u32, dt: f32) {
        self.old = self.real;
        if self.real & FALL == 0 && environment == IN_AIR {
            self.fall_time -= dt;
            if self.fall_time <= 0.0 {
                self.fall_time = FALL_TIME;
                self.real |= FALL;
                self.real &= !JUMP;
            }
        }
    }

    /// The direction the keys ask for, and whether to crouch
    fn follow_keys(&self, c: &mut Controls, environment: u32, aim: Aim) {
        let side = if c.keys & SPRINT != 0 { 0.5 } else { 1.0 };
        for (key, x, z) in [(FWD, 0.0, 1.0), (BACK, 0.0, -1.0), (L_STRAFE, -side, 0.0), (R_STRAFE, side, 0.0)] {
            if c.keys & key != 0 {
                c.accel.x += x;
                c.accel.z += z;
            }
        }
        if on_ground(environment) && self.real & CROUCH == 0 && c.keys & CROUCH != 0 {
            if self.real & CLIMB != 0 {
                c.keys &= !CROUCH;
            } else {
                c.need_box = if aim.accelerated(c.keys) { 1 } else { 2 };
            }
        }
    }

    /// On the ground. True if they jump now.
    fn jump(&mut self, keys: u32, crouched: bool, dt: f32, fit: bool) -> bool {
        if crouched {
            self.real |= CROUCH;
        }
        self.jump_time -= dt;
        let jumps = can_jump(self, fit) && keys & JUMP != 0;
        if jumps {
            self.real |= JUMP;
            self.jump_key = 1;
            self.jump_time = JUMP_TIME;
        }
        jumps
    }

    /// Crouching low and crouching have boxes of their own.
    fn change_crouch(&self, c: &mut Controls, aim: Aim) {
        c.need_box = match (aim.accelerated(self.real), aim.accelerated(c.keys)) {
            _ if self.real & CROUCH == 0 => -1,
            (false, true) => 1,
            (true, false) => 2,
            _ => -1,
        };
    }

    /// The new state. `fits`: they got the box that they needed.
    fn go(&mut self, c: &mut Controls, fits: bool, can_sprint: bool, aim: Aim) {
        let mut keys_to_state = ANY_MOVE | ACCEL;
        match c.need_box {
            1 if !fits => keys_to_state &= !ACCEL,
            2 if fits => self.real &= !ACCEL,
            _ => {}
        }
        if !can_sprint {
            c.keys &= !SPRINT;
        }
        self.real = self.real & !(keys_to_state | SPRINT) | c.keys & (keys_to_state | SPRINT);
        if self.real & FWD == 0 || self.real & (CROUCH | CLIMB) != 0 || !aim.accelerated(c.keys) {
            self.real &= !SPRINT;
            // Not while they only wait for room to stand up
            if self.real & CROUCH == 0 || c.keys & CROUCH != 0 {
                self.wishful &= !SPRINT;
            }
        }
        c.runs = self.real & ANY_MOVE != 0 && aim.accelerated(self.real);
    }

    /// How fast the new state is
    fn go_fast(&mut self, c: &mut Controls, zoom: bool, speeds: &Speeds) {
        if self.real & ANY_MOVE == 0 {
            return;
        }
        // Keys that are against each other
        if c.accel.z.abs() < EPS {
            self.real &= !(FWD | BACK);
        }
        if c.accel.x.abs() < EPS {
            self.real &= !(L_STRAFE | R_STRAFE);
        }
        let length = c.accel.magnitude();
        if length > EPS {
            let scale = self.speed(speeds.walk / length, c.runs, zoom, speeds);
            c.accel = c.accel.mul(scale);
            c.camera = scale;
        }
    }

    fn speed(&self, mut scale: f32, fast: bool, zoom: bool, s: &Speeds) -> f32 {
        let is = |state: u32| self.real & state != 0;
        if fast && !zoom {
            scale *= if is(BACK) { s.run_back } else { s.run };
        } else if is(BACK) {
            scale *= s.walk_back;
        }
        if is(CROUCH) {
            scale *= s.crouch;
        }
        if is(CLIMB) {
            scale *= s.climb;
        }
        if is(SPRINT) {
            scale *= s.sprint;
        }
        if is(L_STRAFE | R_STRAFE) && !is(CROUCH) {
            scale *= if is(SPRINT) {
                s.sprint_strafe
            } else if fast {
                s.run_strafe
            } else {
                s.walk_strafe
            };
        }
        scale
    }

    /// Which move begins with this update: 1 sprint, 2 left, 3 right, 4 forwards, 5 back, 0 none
    fn begins(&self) -> u32 {
        let new = self.real & !self.old;
        let moves = [SPRINT, L_STRAFE, R_STRAFE, FWD, BACK];
        moves.iter().position(|&m| new & m != 0).map_or(0, |i| i as u32 + 1)
    }

    // ---- g_cl_ValidateMState ----

    /// Lookouts and landings. True if they have fallen and are on the ground again.
    fn land(&mut self, keys: u32, dt: f32, touched: bool, speed: f32, unhurt: bool) -> bool {
        let both = |state: u32| state & LOOKOUT == LOOKOUT;
        if both(keys) || both(self.real) || keys & LOOKOUT == 0 {
            self.real &= !LOOKOUT;
        } else {
            self.real |= keys & LOOKOUT;
        }
        if self.real & (JUMP | FALL | LANDINGS) != 0 {
            self.real &= !LOOKOUT;
        }
        if self.real & LANDINGS != 0 {
            self.landing_time -= dt;
            if self.landing_time <= 0.0 {
                self.real &= !(LANDINGS | FALL | JUMP);
            }
        }
        let landed = touched && self.real & FALL != 0;
        if landed && speed > 4.0 {
            if unhurt {
                self.landing_time = LANDING_TIME;
                self.real |= LANDING;
            } else {
                self.landing_time = LANDING_TIME_2;
                self.real |= LANDING_2;
            }
        }
        landed
    }

    /// What the surroundings change. The first is 1 if they are on a ladder now, 2 if they have left it. The
    /// second: they want to stand up.
    fn surroundings(&mut self, keys: u32, s: &Surroundings) -> (u32, bool) {
        if s.touched {
            self.jump_key = 1;
            self.jump_time = JUMP_TIME;
            self.real &= !(FALL | JUMP);
        }
        if keys & JUMP == 0 {
            self.jump_key = 0;
        }
        // Pressed against something
        let still = s.velocity < 0.2
            && (self.real & (FALL | JUMP | LANDINGS) == 0 || (self.real & CLIMB == 0 && s.environment == AT_WALL));
        if still || s.asleep {
            self.real &= !ANY_MOVE;
        }
        if on_ground(s.environment) && JUMP_TIME - self.jump_time > JUMP_GROUND_TIME && self.real & JUMP != 0 {
            self.real &= !JUMP;
            self.jump_time = JUMP_TIME;
        }
        let mut ladder = 0;
        if s.environment == AT_WALL {
            if self.real & CLIMB == 0 {
                self.real |= CLIMB;
                self.real &= !SPRINT;
                ladder = 1;
            }
        } else if self.real & CLIMB != 0 {
            self.real &= !CLIMB;
            ladder = 2;
        }
        (ladder, keys != self.real && self.real & CROUCH != 0 && (keys & CROUCH == 0 || self.real & CLIMB != 0))
    }

    /// The end. 1 if weapons are to be hidden from now on, 2 if they can be shown again.
    fn settle(&mut self, stands: bool, can_accelerate: bool, aim: Aim) -> u32 {
        if stands {
            self.real &= !CROUCH;
        }
        if !can_accelerate && aim.accelerated(self.real) {
            self.real ^= ACCEL;
        }
        match (self.real & CLIMB != 0, self.old & CLIMB != 0) {
            (true, false) => 1,
            (false, true) => 2,
            _ => 0,
        }
    }
}

/// What the body says
#[repr(C)]
#[derive(Debug, Default)]
pub struct Surroundings {
    pub(crate) velocity: f32,
    pub(crate) environment: u32,
    /// On the ground after a fall
    pub(crate) touched: bool,
    pub(crate) asleep: bool,
}

// ---- the update ----

/// What the game is asked or told, `EActorMoves`. Scripts run in `Jumped` and `Landed`.
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
pub enum Ask {
    /// Tells the player if they are too tired or carry too much.
    CanMove,
    /// 1: they aim, 2: they can run in a lookout
    Aim,
    /// Another box, by its number. 1 if there is room for it.
    Box,
    /// The box of who stands, without waking the body up
    StandUp,
    FitToJump,
    FitToSprint,
    CanAccelerate,
    StopMoving,
    Jumped,
    /// With the speed
    Landed,
    /// The animation of the camera for a move that begins, and how strong it is
    Camera,
    /// 1: they are on one now, 2: they have left it
    Ladder,
    /// 1: they are hidden from now on, 2: not any more
    Weapons,
}

#[repr(C)]
pub struct Calls {
    /// Less than 0: the game threw.
    pub(crate) ask: unsafe extern "C-unwind" fn(ctx: *mut c_void, what: Ask, which: u32, number: f32) -> i32,
    pub(crate) around: unsafe extern "C" fn(ctx: *mut c_void, to: *mut Surroundings),
}

struct Update<'a> {
    of: *mut Movement,
    calls: &'a Calls,
    ctx: *mut c_void,
}

// SAFETY of all of these: whoever makes an `Update` keeps the movement alive during the call. The borrow ends
// before the game is asked, which may change everything in it.
impl Update<'_> {
    fn m(&mut self) -> &mut Movement {
        unsafe { &mut *self.of }
    }

    fn walk(&mut self) -> &mut Walk {
        &mut self.m().walk
    }

    fn tell(&mut self, what: Ask, which: u32, number: f32) -> i32 {
        let answer = unsafe { (self.calls.ask)(self.ctx, what, which, number) };
        if_thrown(answer < 0);
        answer
    }

    fn ask(&mut self, what: Ask) -> bool {
        self.tell(what, 0, 0.0) != 0
    }

    fn aim(&mut self) -> Aim {
        let answer = self.tell(Ask::Aim, 0, 0.0);
        Aim { zoom: answer & 1 != 0, in_lookout: answer & 2 != 0 }
    }

    /// `g_cl_CheckControls`: the keys become a state and an acceleration. True with the speed of a jump that begins.
    fn controls(&mut self, mut keys: u32, environment: u32, dt: f32, accel: *mut Vec3, jump: *mut f32) {
        self.walk().check_fall(environment, dt);
        if !self.ask(Ask::CanMove) && keys & ANY_MOVE != 0 {
            self.ask(Ask::StopMoving);
            keys &= !(ANY_MOVE | JUMP);
        }
        let mut aim = self.aim();
        let mut c = Controls { accel: Vec3::ZERO, keys, need_box: -1, camera: 0.0, runs: false };
        self.walk().follow_keys(&mut c, environment, aim);
        if on_ground(environment) {
            let crouched = self.change_box(&c);
            let fit = self.ask(Ask::FitToJump);
            if self.walk().jump(c.keys, crouched, dt, fit) {
                unsafe { *jump = self.m().jump_speed };
                self.ask(Ask::Jumped);
                aim = self.aim(); // the script may have changed it
            }
            self.walk().change_crouch(&mut c, aim);
            let fits = self.change_box(&c);
            let can_sprint = c.keys & SPRINT != 0 && {
                let fit = self.ask(Ask::FitToSprint);
                self.m().can_sprint(fit, aim.zoom)
            };
            self.walk().go(&mut c, fits, can_sprint, aim);
            c.runs = c.runs && self.ask(Ask::CanAccelerate);
            let m = self.m();
            m.walk.go_fast(&mut c, aim.zoom, &m.speeds);
            let begins = self.walk().begins();
            if c.camera > EPS && begins != 0 {
                self.tell(Ask::Camera, begins, c.camera);
            }
        }
        // From where the model faces to the world
        let turned = Matrix::rotate_y(-self.m().yaw).transform_dir(c.accel);
        unsafe { *accel = turned };
    }

    fn change_box(&mut self, c: &Controls) -> bool {
        c.need_box >= 0 && self.tell(Ask::Box, c.need_box as u32, 0.0) != 0
    }

    /// `g_cl_ValidateMState`: once the body has moved. `speed`: with which they touched the ground
    fn after_moving(&mut self, keys: u32, dt: f32, touched: bool, speed: f32, unhurt: bool) {
        if self.walk().land(keys, dt, touched, speed, unhurt) {
            self.tell(Ask::Landed, 0, speed);
        }
        let mut around = Surroundings::default();
        unsafe { (self.calls.around)(self.ctx, &mut around) };
        around.touched = touched;
        let (ladder, wants_to_stand) = self.walk().surroundings(keys, &around);
        if ladder != 0 {
            self.tell(Ask::Ladder, ladder, 0.0);
        }
        let stands = wants_to_stand && self.ask(Ask::StandUp);
        let can_accelerate = self.ask(Ask::CanAccelerate);
        let aim = self.aim();
        let weapons = self.walk().settle(stands, can_accelerate, aim);
        if weapons != 0 {
            self.tell(Ask::Weapons, weapons, 0.0);
        }
    }
}

// ---- keys ----

/// Which keys switch their state on and off, and not only while they are held
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Toggles {
    pub sprint: bool,
    pub walk: bool,
    pub crouch: bool,
    pub lookout: bool,
}

/// What happens to a key that moves the player: `EActorWish`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
#[allow(dead_code)] // C++ makes the last
pub enum Wish {
    Press,
    Hold,
    Release,
    UpdateOver,
}

impl Movement {
    /// A key does something, or an update is over. `action`: `EGameActions`
    pub(crate) fn wish(&mut self, what: Wish, action: u32, toggles: &Toggles, looks_around: bool) {
        let key = state_of(action);
        if what == Wish::UpdateOver || key != 0 {
            self.walk.wishful = wishes(self.walk.wishful, what as u32, key, *toggles, looks_around);
        }
    }

    /// They want to move in one of these ways.
    pub(crate) fn wants(&self, state: u32) -> bool {
        self.walk.wishful & state != 0
    }

    pub(crate) fn wishes(&self) -> u32 {
        self.walk.wishful
    }

    /// Nothing keeps them slow for a time.
    pub(crate) fn may_hurry(&self, now: u32) -> bool {
        self.lock_accel < now
    }

    /// `lock_accel_for`
    pub(crate) fn slow_until(&mut self, time: u32) {
        self.lock_accel = time;
    }

    pub(crate) fn goes(&self, state: u32) -> bool {
        self.walk.real & state != 0
    }

    /// The wish for this is over.
    pub(crate) fn forget(&mut self, state: u32) {
        self.walk.wishful &= !state;
    }

    /// No update moves the player.
    pub(crate) fn stays(&mut self) {
        self.walk.old = self.walk.real;
    }

    /// Dead ones go nowhere.
    pub(crate) fn stops(&mut self) {
        self.walk.wishful &= !ANY_MOVE;
        self.walk.real &= !ANY_MOVE;
    }
}

/// The state that an `EGameActions` asks for, 0 if it asks for none
fn state_of(action: u32) -> u32 {
    const STATES: [u32; 10] = [JUMP, CROUCH, ACCEL, SPRINT, FWD, BACK, L_STRAFE, R_STRAFE, L_LOOKOUT, R_LOOKOUT];
    action.checked_sub(4).and_then(|i| STATES.get(i as usize)).copied().unwrap_or(0)
}

/// A key goes down (0), is held (1) or goes up (2), or the update of the player is over (3). Keys are given as
/// what they ask for. Lookouts are not to be held while looking around.
fn wishes(state: u32, what: u32, key: u32, t: Toggles, looks_around: bool) -> u32 {
    let sprint_ends = if t.walk { ACCEL } else { 0 } | if t.crouch { CROUCH } else { 0 };
    let toggles = match key {
        SPRINT => t.sprint,
        CROUCH => t.crouch,
        ACCEL => t.walk,
        L_LOOKOUT | R_LOOKOUT => t.lookout,
        _ => false,
    };
    match (what, key) {
        (0, JUMP) => state | JUMP,
        (0, SPRINT) if toggles => state & !sprint_ends ^ SPRINT,
        (0, L_LOOKOUT | R_LOOKOUT) if toggles => state & !(LOOKOUT & !key) ^ key,
        (0, _) if toggles => state ^ key,
        (0, _) => state,

        (1, JUMP) => state,
        (1, SPRINT) if !toggles => state & !sprint_ends | SPRINT,
        (1, L_LOOKOUT | R_LOOKOUT) if looks_around => state,
        (1, _) if !toggles => state | key,
        (1, _) => state,

        (2, JUMP) => state & !JUMP,
        (2, _) => state,

        _ => {
            let mut held = ANY_MOVE;
            for (toggle, states) in [(t.crouch, CROUCH), (t.walk, ACCEL), (t.sprint, SPRINT), (t.lookout && !looks_around, LOOKOUT)] {
                if !toggle {
                    held |= states;
                }
            }
            state & !held
        }
    }
}

// ---- turning ----

/// The model is turned towards where they go, in radians.
#[repr(C)]
#[derive(Debug, Default)]
pub struct StrafeYaws {
    fwd_left: f32,
    back_left: f32,
    fwd_right: f32,
    back_right: f32,
    left: f32,
    right: f32,
}

/// How far the model is turned from where the player looks
fn strafe_yaw(delta: &mut f32, state: u32, yaws: &StrafeYaws, scale: f32, dt: f32) {
    const FWD_L: u32 = FWD | L_STRAFE;
    const BACK_R: u32 = BACK | R_STRAFE;
    const FWD_R: u32 = FWD | R_STRAFE;
    const BACK_L: u32 = BACK | L_STRAFE;
    let yaw = match state & ANY_MOVE {
        FWD_L => yaws.fwd_left,
        BACK_R => yaws.back_right,
        FWD_R => -yaws.fwd_right,
        BACK_L => -yaws.back_left,
        L_STRAFE => yaws.left,
        R_STRAFE => -yaws.right,
        _ => 0.0,
    };
    angle::turn(delta, yaw * scale, PI_MUL_4 * scale, dt);
}

/// How far they lean to the side
fn lean(roll: f32, state: u32, factor: f32, height: f32, dt: f32) -> f32 {
    let target = match state & LOOKOUT {
        0 | LOOKOUT => 0.0,
        L_LOOKOUT => -PI_DIV_4 * factor,
        _ => PI_DIV_4 * factor,
    };
    if (target - roll).abs() < EPS {
        return roll;
    }
    angle::normalize_signed(angle::inertion_var(roll, target, 0.0, height * PI_MUL_2, PI_DIV_2, dt))
}

/// Facing a ladder with this normal, if it is steep enough
fn face_ladder(norm: Vec3) -> Option<Matrix> {
    if norm.y.abs() > SQRT1_2 {
        return None;
    }
    let length = norm.magnitude();
    if length < EPS_L {
        return None;
    }
    let k = norm.div(length).neg();
    let i = k.cross(Vec3::new(0.0, 1.0, 0.0)).normalize();
    let j = i.cross(k);
    Some(Matrix { i: i.neg(), j, k, ..Matrix::default() })
}

impl Movement {
    /// The way the model faces. `at_once`: it goes with the camera. Else it waits until the player walks.
    fn turn(&mut self, camera: f32, state: u32, at_once: bool, dt: f32) {
        let camera = angle::normalize(camera);
        let real = &mut self.walk.real;
        if at_once {
            self.yaw = camera;
            self.yaw_dest = camera;
            *real &= !TURN;
        } else if state & ANY_MOVE != 0 {
            self.yaw = camera;
            *real &= !TURN;
        } else {
            // The C++ took 30 radians off, not degrees, so any angle is enough.
            if (self.yaw - camera).abs() > PI_DIV_4 - 30.0 {
                self.yaw_dest = camera;
                *real |= TURN;
            }
            if (self.yaw - self.yaw_dest).abs() < EPS_L {
                *real &= !TURN;
            }
            if state & TURN != 0 {
                angle::turn(&mut self.yaw, self.yaw_dest, PI_MUL_2, dt);
            }
        }
    }
}

// ---- C interface, see src/xrGame/xr_rs_actor_movement.h ----

const _: () = assert!(size_of::<Movement>() == 124 && std::mem::offset_of!(Movement, block_sprint) == 120);

#[no_mangle]
pub extern "C" fn xr_rs_walk_begin(m: &mut std::mem::MaybeUninit<Movement>) {
    m.write(Movement::new());
}

/// # Safety
/// `config` must keep to `xr_rs_config.h`, and the names of the sections end with a zero byte.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_walk_read(m: &mut Movement, config: *const Config, actor: *const c_char, animation: *const c_char) {
    until_thrown(|| m.read(&Section::new(&*config, CStr::from_ptr(actor)), &Section::new(&*config, CStr::from_ptr(animation))));
}

#[no_mangle]
pub extern "C" fn xr_rs_walk_accelerated(state: u32, zoom: bool, in_lookout: bool) -> bool {
    accelerated(state, zoom, in_lookout)
}

/// # Safety
/// `m` must come from [`xr_rs_walk_new`], and `calls` keep to the header. `accel` gets a value at the end, and `jump`
/// when a jump begins.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_walk_controls(
    m: *mut Movement, calls: &Calls, ctx: *mut c_void, keys: u32, environment: u32, dt: f32, accel: *mut Vec3, jump: *mut f32,
) {
    until_thrown(|| Update { of: m, calls, ctx }.controls(keys, environment, dt, accel, jump));
}

/// # Safety
/// As [`xr_rs_walk_controls`]
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_walk_after_moving(
    m: *mut Movement, calls: &Calls, ctx: *mut c_void, keys: u32, dt: f32, touched: bool, speed: f32, unhurt: bool,
) {
    until_thrown(|| Update { of: m, calls, ctx }.after_moving(keys, dt, touched, speed, unhurt));
}

/// `g_Orientate`: the place of the model, turned to where they go, and how far they lean. `sideways`: how much of
/// the turn for walking sideways counts
#[no_mangle]
pub extern "C" fn xr_rs_walk_face(m: &mut Movement, state: u32, sideways: f32, dt: f32, height: f32, place: &Vec3, out: &mut Matrix) {
    strafe_yaw(&mut m.yaw_delta, state, &m.strafe_yaws, sideways, dt);
    let mut face = Matrix::rotate_y(-(m.yaw + m.yaw_delta));
    face.c = *place;
    *out = face;
    m.roll = lean(m.roll, state, m.lookout, height, dt);
}

#[no_mangle]
pub extern "C" fn xr_rs_walk_face_ladder(norm: &Vec3, place: &Vec3, out: &mut Matrix) -> bool {
    let Some(mut m) = face_ladder(*norm) else { return false };
    m.c = *place;
    *out = m;
    true
}

/// While the player looks around the body only goes along a little. `share`: from 0 to 1.
#[no_mangle]
pub extern "C" fn xr_rs_walk_look_around(yaw: &mut f32, pitch: &mut f32, old_yaw: f32, share: f32) {
    *yaw = angle::lerp(*yaw, -old_yaw, share);
    let less = if *pitch > 0.0 { *pitch * 0.6 } else { *pitch * 0.8 };
    *pitch = angle::lerp(*pitch, less, share);
}

#[no_mangle]
pub extern "C" fn xr_rs_walk_turn(m: &mut Movement, camera: f32, state: u32, at_once: bool, dt: f32) {
    m.turn(camera, state, at_once, dt)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AIM: Aim = Aim { zoom: false, in_lookout: false };
    const SPEEDS: Speeds = Speeds {
        walk: 17.0,
        run: 2.0,
        run_back: 1.5,
        walk_back: 0.8,
        crouch: 0.35,
        climb: 0.8,
        sprint: 2.6,
        walk_strafe: 0.9,
        run_strafe: 0.8,
        sprint_strafe: 0.5,
    };

    fn go(w: &mut Walk, keys: u32) -> Controls {
        let mut c = Controls { accel: Vec3::ZERO, keys, need_box: -1, camera: 0.0, runs: false };
        w.follow_keys(&mut c, ON_GROUND, AIM);
        assert_eq!(c.need_box, -1);
        w.go(&mut c, false, true, AIM);
        w.go_fast(&mut c, false, &SPEEDS);
        c
    }

    #[test]
    fn sprinting_is_forbidden() {
        let mut m = Movement::new();
        m.walk.wishful = SPRINT | 1;
        m.forbid_sprint(-1);
        assert_eq!((m.block_sprint, m.walk.wishful), (0, SPRINT | 1));
        m.forbid_sprint(1);
        assert_eq!((m.block_sprint, m.walk.wishful), (1, 1));
    }

    #[test]
    fn sprinting() {
        let mut w = Walk { wishful: FWD | SPRINT, ..Walk::default() };
        let c = go(&mut w, FWD | SPRINT);
        assert_eq!((w.real, w.begins(), c.accel.z), (FWD | SPRINT, 1, 17.0 * 2.0 * 2.6));
        // Not backwards, and then the wish is gone as well
        go(&mut w, BACK | SPRINT);
        assert_eq!((w.real, w.wishful), (BACK, FWD));
        let mut m = Movement::new();
        for (state, can) in [(FWD | L_STRAFE, true), (FWD | L_LOOKOUT, false), (L_STRAFE, false)] {
            m.walk.real = state;
            assert_eq!(m.can_sprint(true, false), can);
        }
        m.block_sprint = 1;
        m.walk.real = FWD;
        assert!(!m.can_sprint(true, false));
    }

    #[test]
    fn opposite_keys_do_not_move() {
        let mut w = Walk::default();
        let c = go(&mut w, FWD | BACK);
        assert_eq!((w.real, c.accel, c.camera), (0, Vec3::ZERO, 0.0));
    }

    #[test]
    fn a_jump_and_its_landing() {
        let mut w = Walk::default();
        assert!(w.jump(JUMP, false, 0.01, true));
        assert!(!w.jump(JUMP, false, 1.0, true), "the key is still held");
        w.check_fall(IN_AIR, 0.1);
        assert_eq!(w.real, FALL);
        assert!(w.land(0, 0.1, true, 5.0, false));
        let air = Surroundings { velocity: 1.0, environment: ON_GROUND, touched: true, asleep: false };
        assert_eq!(w.surroundings(0, &air), (0, false));
        assert_eq!((w.real, w.jump_key), (LANDING_2, 0));
        w.land(0, 0.4, false, 0.0, false);
        assert_eq!(w.real, 0);
    }

    #[test]
    fn keys() {
        let t = Toggles { sprint: true, walk: true, crouch: false, lookout: true };
        assert_eq!(wishes(ACCEL | CROUCH, 0, SPRINT, t, false), CROUCH | SPRINT);
        assert_eq!(wishes(L_LOOKOUT, 0, R_LOOKOUT, t, false), R_LOOKOUT);
        assert_eq!(wishes(0, 1, SPRINT, t, false), 0);
        assert_eq!(wishes(FWD | CROUCH | SPRINT | L_LOOKOUT | JUMP, 3, 0, t, false), SPRINT | L_LOOKOUT | JUMP);
        assert_eq!(wishes(L_LOOKOUT, 3, 0, t, true), 0);
        assert_eq!([4, 7, 13, 14, 3].map(state_of), [JUMP, SPRINT, R_LOOKOUT, 0, 0]);
    }

    #[test]
    fn weapons_in_turn() {
    }

    /// A game where a script stops the player in the middle of a jump
    struct Game {
        of: *mut Movement,
        told: Vec<(u32, u32)>,
        throws: bool,
    }

    unsafe extern "C-unwind" fn answer(ctx: *mut c_void, what: Ask, which: u32, _: f32) -> i32 {
        let game = &mut *ctx.cast::<Game>();
        game.told.push((what as u32, which));
        match what {
            Ask::Jumped if game.throws => return -1,
            Ask::Jumped => (*game.of).walk.wishful = 0,
            Ask::Aim => return 0,
            _ => {}
        }
        1
    }

    unsafe extern "C" fn around(_: *mut c_void, _: *mut Surroundings) {}

    #[test]
    fn scripts_in_a_jump() {
        for throws in [false, true] {
            let mut own = Movement::new();
            let m = &raw mut own;
            let calls = Calls { ask: answer, around };
            unsafe {
                (*m).speeds = SPEEDS;
                (*m).jump_speed = 6.0;
                (*m).walk.wishful = FWD | JUMP;
                let mut game = Game { of: m, told: vec![], throws };
                let (mut accel, mut jump) = (Vec3::ZERO, 0.0);
                xr_rs_walk_controls(m, &calls, (&raw mut game).cast(), FWD | JUMP, ON_GROUND, 0.01, &mut accel, &mut jump);
                assert_eq!(jump, 6.0);
                assert_eq!((*m).walk.wishful, if throws { FWD | JUMP } else { 0 });
                assert_eq!(accel.z, if throws { 0.0 } else { 34.0 });
                assert_eq!(game.told.last().unwrap(), &if throws { (Ask::Jumped as u32, 0) } else { (Ask::Camera as u32, 4) });
            }
        }
    }
}

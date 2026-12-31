//! The rules of weapons: how far bullets stray, recoil, wear and jams, the rate of fire, and which
//! ammunition comes next. The weapons themselves, their states, animations and sounds, are C++: they
//! gather the numbers and do what comes out.
//!
//! Port of `src/xrGame/weapon_rules.cpp`, which was taken out of `Weapon.cpp`, `WeaponFire.cpp`,
//! `WeaponDispersion.cpp`, `WeaponMagazined.cpp`, `WeaponShotgun.cpp`, `EffectorShot.cpp`,
//! `WeaponStatMgunFire.cpp`, `WeaponRG6.cpp`, `WeaponSSRS.cpp`, `Actor_Weapon.cpp` and `ai_stalker_fire.cpp`, bit for bit.

use crate::items::numbers::{Numbers, Swayed};
use crate::math::random::Random;
use crate::math::scalar::{clamp, is_zero, lerp};
use crate::math::{Matrix, Vec3, EPS_S, PI};
use crate::physics::transference_and_throw_vel_to_throw_dir as throw_dir;
use core::ffi::c_char;

// ---- spread ------------------------------------------------------------------------------

/// `SWeaponSpread`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WeaponSpread {
    pub base: f32,
    pub silencer: f32,
    pub cartridge: f32,
    pub worn_out: f32,
    pub condition: f32,
}

/// How far bullets stray because of the weapon, in radians.
pub fn weapon_spread(w: &WeaponSpread) -> f32 {
    let worn = 1.0 + w.worn_out * (1.0 - w.condition);
    w.base * w.silencer * w.cartridge * worn
}

/// Does the owner add to it? Not for the first shots of some weapons, unless for the crosshair.
pub fn owner_adds_spread(crosshair: bool, steady_shots: i32, shots: i32) -> bool {
    crosshair || steady_shots == 0 || shots == 0 || shots > steady_shots
}

/// `SActorSpread`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ActorSpread<'a> {
    pub(crate) weapon: Option<&'a Numbers>,
    pub(crate) base: f32,
    pub(crate) aiming: f32,
    pub(crate) by_speed: f32,
    pub(crate) by_running: f32,
    pub(crate) by_crouching: f32,
    pub(crate) by_lying: f32,
    pub(crate) turning: f32,
    pub(crate) speed: f32,
    pub(crate) smooth: u32,
    pub(crate) aiming_counts_all: u32,
    pub(crate) aims: u32,
    pub(crate) sights_move: u32,
    pub(crate) runs: u32,
    pub(crate) crouches: u32,
    pub(crate) pellets: u32,
}

/// `VEL_MAX`, `VEL_A_MAX`
const FULL_SPEED: f32 = 10.0;

fn times(x: f32, factors: &[f32; 4]) -> f32 {
    factors.iter().fold(x, |x, k| x * k)
}

/// `CActor::GetWeaponAccuracy`: how far bullets stray because of the actor.
pub fn actor_spread(a: &ActorSpread) -> f32 {
    let mut aim = 1.0;
    // 0 when the sights are at the eye, 1 when they are not there at all
    let aimed = a.weapon.map_or(1.0, |w| 1.0 - w.zoom.raised);
    let aims = if a.smooth != 0 { aimed < 1.0 } else { a.aims != 0 && a.sights_move == 0 };
    if a.weapon.is_some() && aims {
        if a.aiming_counts_all == 0 {
            return a.aiming;
        }
        aim = if a.smooth != 0 { lerp(a.aiming, 1.0, aimed) } else { a.aiming };
    }

    let k = a.weapon.map_or(Swayed::NONE, Numbers::swayed);
    let mut spread = times(a.base, &k.still);
    for speed in [a.turning, a.speed] {
        spread *= 1.0 + times(speed / FULL_SPEED * a.by_speed, &k.by_speed);
    }
    if a.runs != 0 || a.crouches == 0 {
        spread *= 1.0 + times(a.by_running, &k.by_turn);
    }
    if a.crouches != 0 {
        spread *= 1.0 + a.by_crouching * k.crouched;
        if a.runs == 0 {
            spread *= 1.0 + a.by_lying * k.crouched_still;
        }
    }
    if a.pellets != 0 {
        spread *= k.of_pellets;
    }
    spread * aim
}

/// `SStalkerSpread`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct StalkerSpread {
    pub(crate) rank: f32,
    pub(crate) walk_stand: f32,
    pub(crate) walk_crouch: f32,
    pub(crate) run_stand: f32,
    pub(crate) run_crouch: f32,
    pub(crate) stand: f32,
    pub(crate) stand_zoom: f32,
    pub(crate) crouch: f32,
    pub(crate) crouch_zoom: f32,
    pub(crate) factor: f32,
    pub(crate) base: f32,
    pub(crate) arrived: u32,
    pub(crate) movement: u32,
    pub(crate) body: u32,
    pub(crate) scope: u32,
}

const WALKS: u32 = 0;
const RUNS: u32 = 1;
const CROUCHES: u32 = 0;
const STANDS: u32 = 1;

/// `CAI_Stalker::GetWeaponAccuracy` without the script: how far bullets stray because of an NPC.
pub fn stalker_spread(s: &StalkerSpread) -> f32 {
    let base = PI / 180.0 * s.rank;
    let stands = s.body == STANDS;
    let now = match (s.arrived != 0, s.movement) {
        (false, WALKS) if stands => s.walk_stand,
        (false, WALKS) => s.walk_crouch,
        (false, RUNS) if stands => s.run_stand,
        (false, RUNS) => s.run_crouch,
        (false, _) => return base,
        (true, _) => match (s.body, s.scope != 0) {
            (STANDS, false) => s.stand,
            (STANDS, true) => s.stand_zoom,
            (CROUCHES, false) => s.crouch,
            (CROUCHES, true) => s.crouch_zoom,
            _ => s.run_stand, // the worst
        },
    };
    base * (now * s.factor + s.base)
}

// ---- recoil ------------------------------------------------------------------------------

/// `CameraRecoil`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CameraRecoil {
    relax_speed: f32,
    relax_speed_ai: f32,
    dispersion: f32,
    dispersion_inc: f32,
    dispersion_frac: f32,
    max_angle_vert: f32,
    max_angle_horz: f32,
    step_angle_horz: f32,
    return_mode: bool,
    stop_return: bool,
}

/// `SRecoil`: the camera is kicked up and to the side by every shot, and comes back.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Recoil {
    camera: CameraRecoil,
    up: f32,
    aside: f32,
    previous_up: f32,
    previous_aside: f32,
    change_up: f32,
    change_aside: f32,
    shot: i32,
    shot_end: bool,
    first_shot: bool,
    active: bool,
    single_shot: bool,
    random: Random,
    last_seed: i32,
}

impl Recoil {
    pub(crate) fn new(camera: &CameraRecoil) -> Recoil {
        Recoil {
            camera: *camera,
            up: 0.0,
            aside: 0.0,
            previous_up: 0.0,
            previous_aside: 0.0,
            change_up: 0.0,
            change_aside: 0.0,
            shot: 0,
            shot_end: true,
            first_shot: false,
            active: false,
            single_shot: false,
            random: Random::new(1),
            last_seed: 0,
        }
    }

    /// `Initialize`
    pub(crate) fn begin(&mut self, camera: &CameraRecoil) {
        self.camera = *camera;
        self.reset();
    }

    /// The next shot, with other numbers
    pub(crate) fn keeps_on(&mut self, camera: &CameraRecoil) {
        self.camera = *camera;
    }

    /// `SetRndSeed`: only the first one after a reset counts, and then the frame does.
    pub(crate) fn seed(&mut self, seed: i32, frame: u32) {
        if self.last_seed == 0 {
            self.last_seed = seed;
            self.random.seed(frame as i32);
        }
    }

    pub(crate) fn change(&self) -> [f32; 2] {
        [self.change_up, self.change_aside]
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    pub(crate) fn ends_shot(&mut self) {
        self.shot_end = true;
    }

    /// `Initialize`, with a weapon that comes back as fast as in the hands of an NPC
    pub(crate) fn begin_for_npc(&mut self, camera: &CameraRecoil) {
        *self = Recoil {
            camera: CameraRecoil { relax_speed: camera.relax_speed_ai, ..*camera },
            up: 0.0,
            aside: 0.0,
            previous_up: 0.0,
            previous_aside: 0.0,
            change_up: 0.0,
            change_aside: 0.0,
            shot: 0,
            shot_end: true,
            first_shot: false,
            active: false,
            single_shot: false,
            last_seed: 0,
            ..*self
        };
    }
}

/// `SRecoilShot`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RecoilShot {
    pub kick: [f32; 4],
    pub growth: [f32; 3],
    pub shots: i32,
    pub single: u32,
}

impl Recoil {
    /// Of somebody who has not fired yet
    pub(crate) fn at_rest() -> Recoil {
        // SAFETY: numbers and flags.
        let mut recoil: Recoil = unsafe { core::mem::zeroed() };
        recoil.shot_end = true;
        recoil
    }

    /// `GetDeltaAngle`: by which angles it throws the aim off now, if it does
    pub(crate) fn angles(&self) -> Option<Vec3> {
        self.active.then(|| Vec3::new(-self.up, -self.aside, 0.0))
    }

    fn reset(&mut self) {
        *self = Recoil {
            camera: self.camera,
            up: 0.0,
            aside: 0.0,
            previous_up: 0.0,
            previous_aside: 0.0,
            change_up: 0.0,
            change_aside: 0.0,
            shot: 0,
            shot_end: true,
            first_shot: false,
            active: false,
            single_shot: false,
            random: self.random,
            last_seed: 0,
        };
    }

    /// `CWeaponShotEffector::Shot`. `decoupled`: to the side it kicks as much at the start as later.
    pub fn shot(&mut self, s: &RecoilShot, decoupled: bool) {
        self.shot = s.shots.wrapping_sub(1);
        if self.shot <= 0 {
            self.reset();
        }
        self.single_shot = s.single != 0;

        let c = self.camera;
        let growth = s.growth.iter().fold(c.dispersion_inc, |x, k| x * k) * self.shot as f32;
        self.kick(times(c.dispersion, &s.kick) + growth, decoupled);
    }

    /// The kick alone.
    fn kick(&mut self, angle: f32, decoupled: bool) {
        let c = self.camera;
        self.up += angle * (c.dispersion_frac + self.random.rand_f_range(-1.0, 1.0) * (1.0 - c.dispersion_frac));
        self.up = clamp(self.up, -c.max_angle_vert, c.max_angle_vert);
        if is_zero(self.up - c.max_angle_vert, EPS_S) {
            self.up *= self.random.rand_f_range(0.96, 1.04);
        }

        let mut aside = self.random.rand_f_range(-1.0, 1.0);
        if !decoupled {
            aside *= self.up / c.max_angle_vert;
        }
        self.aside = clamp(self.aside + aside * c.step_angle_horz, -c.max_angle_horz, c.max_angle_horz);

        self.first_shot = true;
        self.active = true;
        self.shot_end = false;
    }

    /// `CWeaponShotEffector::Relax`
    fn relax(&mut self, dt: f32) {
        let speed = self.camera.relax_speed;
        let time = self.up.abs() / speed;
        let speed_aside = if is_zero(time, EPS_S) { 0.0 } else { self.aside.abs() / time };
        if self.aside >= 0.0 {
            self.aside -= speed_aside * dt;
        } else {
            self.aside += speed_aside * dt;
        }
        let back = if self.up >= 0.0 {
            self.up -= speed * dt;
            self.up < 0.0
        } else {
            self.up += speed * dt;
            self.up > 0.0
        };
        if back {
            self.up = 0.0;
            self.active = false;
        }
    }

    /// `CWeaponShotEffector::Update`
    pub fn update(&mut self, dt: f32) {
        if self.camera.return_mode {
            if self.active {
                self.relax(dt);
            }
        } else if self.shot_end && !self.single_shot {
            self.active = false;
        }
        self.change_up = self.up - self.previous_up;
        self.change_aside = self.aside - self.previous_aside;
        self.previous_up = self.up;
        self.previous_aside = self.aside;
    }
}

// ---- wear and jams -----------------------------------------------------------------------

/// How much condition a shot costs. The later ones of a burst cost something else.
pub fn wear(first_shot: f32, next_shots: f32, shots: i32, factor: f32) -> f32 {
    (if shots == 1 { first_shot } else { next_shots }) * factor
}

/// That much is added to the condition of the weapon.
pub fn condition_change(wear: f32, cartridge: f32, silencer: f32) -> f32 {
    -wear * cartridge * silencer
}

/// `SMisfire`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Misfire {
    pub condition: f32,
    pub start: f32,
    pub end: f32,
    pub start_chance: f32,
    pub end_chance: f32,
}

/// `CWeapon::GetConditionMisfireProbability` without the script. The better the weapon, the smaller.
pub fn misfire_chance(w: &Misfire) -> f32 {
    if w.condition > w.start {
        0.0
    } else if w.condition < w.end {
        w.end_chance
    } else {
        // Not from 0 to 1 if both are the same: that would divide by zero.
        let span = if w.start == w.end { w.start } else { w.start - w.end };
        w.start_chance + (w.start - w.condition) * (w.end_chance - w.start_chance) / span
    }
}

// ---- rate of fire ------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct RateOfFire {
    /// Until the next shot
    pub counter: f32,
    pub one_shot_time: f32,
    pub mode_shot_time: f32,
    pub shots: i32,
    pub queue: i32,
    pub mode: i32,
    pub loaded: bool,
    pub working: bool,
    pub owes_shot: bool,
    pub cycles_down: bool,
}

/// Is there a shot now? If so it is counted, and the time to the next one starts. `modes`: the fire
/// modes of the weapon, each as the number of shots.
pub fn next_shot(w: &mut RateOfFire, modes: &[i8]) -> bool {
    // Not `>=`: NaN is no time for a shot either.
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    if !w.loaded
        || !(w.counter < 0.0)
        || (!w.working && !w.owes_shot)
        || (w.queue >= 0 && w.shots >= w.queue)
    {
        return false;
    }
    w.owes_shot = false;
    let fast = w.mode >= 2 || {
        // `cycleDownCheck`: the first shots of a burst are faster than the rest.
        let longest = i32::from(modes.iter().copied().fold(0, i8::max));
        w.cycles_down && longest > 1 && w.shots < longest - 1
    };
    // Added, not set: what a frame was late counts for the next shot, or the rate would depend on the frame rate.
    w.counter += if fast { w.mode_shot_time } else { w.one_shot_time };
    w.shots = w.shots.wrapping_add(1);
    true
}

/// `UpdateFireMode`: the number of the fire mode after or before that one.
pub fn next_fire_mode(mode: i32, forward: bool, modes: u32) -> i32 {
    // As in C++, where the sum has 64 bits and no sign.
    let next = i64::from(mode.wrapping_add(if forward { 1 } else { -1 })) as u64;
    next.wrapping_add(modes.into()).checked_rem(modes.into()).unwrap_or(0) as i32
}

/// `ValidateFireMode`: a saved number can be too high for the modes that the configs give the weapon now.
pub fn there_is_mode(mode: i32, modes: usize) -> i32 {
    if usize::try_from(mode).is_ok_and(|mode| mode < modes) { mode } else { (modes as i32 - 1).max(0) }
}

// ---- ammunition --------------------------------------------------------------------------

/// The ammunition within reach. Its types are numbered as in the list of what the weapon takes.
pub trait Stock {
    fn types(&self) -> u32;
    /// How much there is, or only whether there is some. C++ keeps what it found last.
    fn count(&mut self, kind: u32) -> u32;
}

/// What a weapon has when it looks for something to reload with
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reload {
    pub kind: u32,
    /// The type to change to
    pub next: u32,
    pub loaded: i32,
    pub jammed: bool,
    pub unlimited: bool,
}

/// `undefined_ammo_type`
const NONE: u32 = 255;

/// `CWeaponMagazined::TryReload`: finds something to reload with. False if there is nothing.
pub fn find_reload(stock: &mut impl Stock, r: &mut Reload) -> bool {
    if r.next != NONE {
        r.kind = r.next;
        r.next = NONE;
    }
    let some = stock.count(r.kind) != 0;
    if some || r.unlimited || (r.jammed && r.loaded != 0) {
        return true;
    }
    if r.loaded == 0 {
        if let Some(i) = (0..stock.types()).find(|&i| stock.count(i) != 0) {
            r.next = i;
            return true;
        }
    }
    false
}

/// That type, or the first there is if there is none of it and others are allowed.
pub fn pick_ammo(stock: &mut impl Stock, kind: u32, only_this: bool) -> u32 {
    if stock.count(kind) != 0 || only_this {
        return kind;
    }
    (0..stock.types()).find(|&i| stock.count(i) != 0).unwrap_or(kind)
}

/// `CWeaponShotgun::HaveCartridgeInInventory`: are there so many, all types together? Changes to the
/// type that made it enough.
pub fn enough_ammo(stock: &mut impl Stock, kind: &mut u32, wanted: u32) -> bool {
    let first = *kind;
    let mut all = stock.count(first);
    for i in 0..stock.types() {
        if all >= wanted {
            break;
        }
        if i != first {
            all = all.wrapping_add(stock.count(i));
            if all >= wanted {
                *kind = i;
            }
        }
    }
    all >= wanted
}

/// `CWeapon::SwitchAmmoType`: the next type there is some of, or the same one. The C++ code never came back if there
/// was none and `kind` was no type of this magazine, which happens when the launcher is taken up in the wrong moment.
pub fn next_ammo_type(stock: &mut impl Stock, kind: u32, unlimited: bool) -> u32 {
    let mut next = kind;
    for _ in 0..stock.types() {
        next = u32::from((next.wrapping_add(1) % stock.types()) as u8);
        if next == kind || unlimited || stock.count(next) != 0 {
            return next;
        }
    }
    kind
}

/// How many cartridges go from a box into a magazine.
pub fn cartridges_to_load(loaded: i32, size: i32, in_box: u32, unlimited: bool) -> u32 {
    let room = if loaded < size { size.wrapping_sub(loaded) as u32 } else { 0 };
    if unlimited {
        room
    } else {
        room.min(in_box)
    }
}

/// Cartridges of one type, out of a magazine. The name stands for the type: the same names are at the same address.
#[derive(Clone, Copy, Debug)]
pub struct Unloaded {
    pub kind: *const c_char,
    pub count: u32,
}

impl Default for Unloaded {
    fn default() -> Unloaded {
        Unloaded { kind: core::ptr::null(), count: 0 }
    }
}

/// Counts cartridges by type, in the order of their addresses, as the C++ map had them. `result`
/// has room for as many types as there are cartridges. Returns how many there are.
pub fn unload(cartridges: &[*const c_char], result: &mut [Unloaded]) -> usize {
    let mut types = 0;
    for &kind in cartridges {
        let k = result[..types].partition_point(|r| r.kind < kind);
        if k == types || result[k].kind != kind {
            result.copy_within(k..types, k + 1);
            result[k] = Unloaded { kind, count: 0 };
            types += 1;
        }
        result[k].count += 1;
    }
    types
}

/// How many cartridges fit into a box that is there already.
pub fn back_into_box(size: u16, in_box: u16, cartridges: u16) -> u16 {
    size.wrapping_sub(in_box).min(cartridges)
}

/// `CWeapon::GetSuitableAmmoTotal`: all types together, and for each type as many as are on their way
/// to the owner.
pub fn all_ammo(stock: &mut impl Stock, on_the_way: u32) -> i32 {
    (0..stock.types()).fold(0, |all: u32, i| all.wrapping_add(stock.count(i)).wrapping_add(on_the_way)) as i32
}

// ---- cartridges one by one ---------------------------------------------------------------

/// A reload that takes its cartridges one by one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShellReload {
    pub step: u32,
    pub was_empty: bool,
    /// If it was empty: loads the rest after that.
    pub closes_after_first: bool,
    /// By the trigger
    pub cancelled: bool,
    /// The animation of an automatic one has shown the cartridge going in.
    pub marked: bool,
    pub automatic: bool,
    /// A cancelled reload finishes the cartridge in hand.
    pub finishes: bool,
}

// The steps: `eSubstateReload...`
const OPEN: u32 = 0;
const LOAD: u32 = 1;
const CLOSE: u32 = 2;
/// After the first cartridge
const CLOSE_EMPTY: u32 = 3;

/// What comes after a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    DoNothing,
    Go,
    Idle,
}

/// What happens when the animation of a step is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    NoShell,
    OneShell,
    ClosesNow,
}

impl ShellReload {
    /// A key is pressed while it reloads, and `finishes` is set. True if that is all it does.
    pub fn key(&mut self, reload_key: bool, fire_key: bool) -> bool {
        let loads = self.step == LOAD || (self.automatic && self.step == OPEN);
        if reload_key && self.cancelled && loads {
            self.cancelled = false;
            return true;
        }
        if !fire_key {
            return false;
        }
        if self.step == CLOSE_EMPTY {
            self.step = CLOSE; // it is closing already
            return true;
        }
        if loads {
            self.cancelled = true;
        }
        self.step == LOAD
    }

    /// Without `finishes`: does it stop now, with one last cartridge?
    pub fn stops(&self, reloading: bool, fire_key: bool) -> bool {
        let cancelled = if self.automatic { self.cancelled } else { fire_key };
        (reloading && cancelled && self.step == LOAD) || self.step == CLOSE_EMPTY
    }

    /// The first half of `OnAnimationEnd`: does a cartridge go in now?
    pub fn step_ended(&mut self) -> Ended {
        let finishes = self.finishes;
        if self.automatic && self.cancelled && self.marked && (!finishes || self.step == OPEN) {
            self.step = CLOSE;
            if finishes {
                return Ended::ClosesNow;
            }
        }
        if self.step == LOAD {
            Ended::OneShell
        } else {
            Ended::NoShell
        }
    }

    /// The second half: what comes next.
    pub fn next_step(&mut self, nothing_loaded: bool) -> After {
        match self.step {
            OPEN => self.step = LOAD,
            LOAD => {
                let cancelled = self.cancelled && (!self.automatic || self.finishes);
                if nothing_loaded || cancelled {
                    self.step = CLOSE;
                    self.marked = false;
                } else if self.was_empty && self.closes_after_first {
                    self.step = CLOSE_EMPTY;
                    self.marked = false;
                }
            }
            CLOSE => {
                self.was_empty = false;
                self.step = OPEN;
                if self.automatic {
                    self.cancelled = false;
                    self.marked = false;
                }
                return After::Idle;
            }
            CLOSE_EMPTY => self.step = OPEN,
            _ => return After::DoNothing,
        }
        After::Go
    }
}

/// `OnStateSwitch`: which of the steps to play. `ends`: it is full, or there is nothing to load.
pub fn shell_step(step: u32, ends: bool) -> u32 {
    if ends || step == CLOSE_EMPTY {
        CLOSE
    } else {
        step
    }
}

// ---- launchers and guns on a stand -------------------------------------------------------

/// How a rocket starts
#[derive(Clone, Copy, Debug)]
pub struct RocketLaunch {
    pub(crate) place: Matrix,
    pub(crate) dir: Vec3,
    pub(crate) velocity: Vec3,
}

/// Where a rocket starts and how fast. `range`: something is there, and the rocket has to fall onto
/// it. If that is too far it flies straight on.
pub fn launch(from: Vec3, dir: Vec3, speed: f32, range: Option<f32>, gravity: f32) -> RocketLaunch {
    let (up, right) = dir.orthonormal_basis();
    let mut place = Matrix::IDENTITY;
    (place.i, place.j, place.k, place.c) = (right, up, dir, from);

    let mut way = dir;
    if let Some(range) = range {
        let to = dir.mul(range);
        let (count, [[x, y, z], _]) = throw_dir(&[to.x, to.y, to.z], speed, gravity);
        if count != 0 {
            way = Vec3::new(x, y, z);
        }
    }
    let dir = way.normalize();
    RocketLaunch { place, dir, velocity: dir.mul(speed) }
}

/// `SGunHeat`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct GunHeat {
    pub value: f32,
    pub cooling: f32,
    pub heating: f32,
    pub limit: f32,
    /// This gun can get hot.
    pub on: u32,
    /// It is too hot to fire.
    pub stopped: u32,
}

pub const COOL: u32 = 1;
pub const SMOKES: u32 = 2;
pub const TOO_HOT: u32 = 4;

/// A frame of a gun on a stand (`CWeaponStatMgun::UpdateFire`). It smokes from 100.
pub fn gun_heat(g: &mut GunHeat, working: bool) -> u32 {
    let mut result = 0;
    if g.on != 0 {
        g.value -= g.cooling;
        if g.value < 100.0 {
            result = COOL;
            g.stopped = 0;
        }
        if working {
            g.value += g.heating;
        }
    }
    if g.on != 0 || !working {
        g.value = clamp(g.value, 0.0, g.limit);
    }
    if g.on != 0 && working && g.value >= 100.0 {
        result |= SMOKES;
        if g.value >= g.limit {
            result |= TOO_HOT;
            g.stopped = 1;
        }
    }
    result
}

/// Is there a shot now? Then the time to the next one starts.
pub fn gun_shot(counter: &mut f32, shot_time: f32) -> bool {
    let now = *counter <= 0.0;
    if now {
        *counter += shot_time;
    }
    now
}

/// `BarrelAllowFire`: a barrel stops once it has fired its share, unless the count is wrong.
pub fn barrel_fires(unlimited: bool, in_barrel: i32, in_all_barrels: i32, loaded: i32) -> bool {
    unlimited || in_barrel > 0 || loaded != in_all_barrels
}

/// `BarrelAmmoElapsedCorrecting`: the share of a barrel. The first ones get what is left over.
pub fn barrel_share(loaded: i32, barrels: u32, barrel: u32) -> i32 {
    // As in C++, where the numbers have 64 bits and no sign.
    let (loaded, barrels) = (i64::from(loaded) as u64, u64::from(barrels));
    let each = loaded.checked_div(barrels).unwrap_or(0) as i32;
    let more = loaded.checked_rem(barrels).unwrap_or(0) as i32;
    each.wrapping_add(((barrel as i32) < more).into())
}

/// `CWeaponStatMgun::GetFireDispersion`
pub fn gun_spread(base: f32, silencer: f32, cartridge: f32, owner: f32, owner_factor: f32) -> f32 {
    base * silencer * cartridge + owner * owner_factor
}

// ---- C interface, declared for C++ in src/xrGame/weapon_rules.cpp ------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_by_one() {
        let mut r = ShellReload { step: OPEN, was_empty: true, closes_after_first: true, cancelled: false, marked: false, automatic: false, finishes: true };
        assert_eq!((r.step_ended(), r.next_step(false), r.step), (Ended::NoShell, After::Go, LOAD));
        assert_eq!((r.step_ended(), r.next_step(false), r.step), (Ended::OneShell, After::Go, CLOSE_EMPTY));
        assert_eq!((r.step_ended(), r.next_step(false), r.step), (Ended::NoShell, After::Go, OPEN));
        r.step = LOAD;
        assert!(r.key(false, true) && r.cancelled && r.key(true, false) && !r.cancelled);
        assert!(r.key(false, true));
        assert_eq!((r.next_step(false), r.step, r.next_step(false)), (After::Go, CLOSE, After::Idle));
    }

    #[test]
    fn a_gun_gets_hot() {
        let mut g = GunHeat { value: 99.0, cooling: 1.0, heating: 6.0, limit: 110.0, on: 1, stopped: 0 };
        assert_eq!((gun_heat(&mut g, true), gun_heat(&mut g, true)), (COOL | SMOKES, SMOKES));
        assert_eq!((gun_heat(&mut g, true), g.stopped, gun_heat(&mut g, false), g.stopped), (SMOKES | TOO_HOT, 1, 0, 1));
        assert_eq!((barrel_share(7, 3, 0), barrel_share(7, 3, 1)), (3, 2));
    }

    #[test]
    fn layout() {
        assert_eq!((size_of::<WeaponSpread>(), size_of::<ActorSpread>(), size_of::<StalkerSpread>()), (20, 72, 60));
        assert_eq!((size_of::<Recoil>(), size_of::<RecoilShot>(), size_of::<CameraRecoil>()), (76, 36, 36));
        assert_eq!(size_of::<Misfire>(), 20);
        assert_eq!(size_of::<Unloaded>(), 16);
        assert_eq!(size_of::<GunHeat>(), 24);
    }

    struct Shelf(Vec<u32>);
    impl Stock for Shelf {
        fn types(&self) -> u32 {
            self.0.len() as u32
        }
        fn count(&mut self, kind: u32) -> u32 {
            self.0[kind as usize]
        }
    }

    #[test]
    fn ammunition() {
        let mut shelf = Shelf(vec![0, 1, 5]);
        assert_eq!(next_ammo_type(&mut shelf, 2, false), 1);
        assert_eq!(next_ammo_type(&mut shelf, 2, true), 0);
        assert_eq!(pick_ammo(&mut shelf, 0, false), 1);
        assert_eq!(pick_ammo(&mut shelf, 0, true), 0);
        let mut kind = 0;
        assert!(enough_ammo(&mut shelf, &mut kind, 3) && kind == 2);
        assert!(!enough_ammo(&mut shelf, &mut kind, 7) && kind == 2);
        let mut r = Reload { kind: 2, next: 0, loaded: 0, jammed: false, unlimited: false };
        assert!(find_reload(&mut shelf, &mut r) && (r.kind, r.next) == (0, 1));
        assert_eq!((cartridges_to_load(28, 30, 60, false), cartridges_to_load(0, 30, 7, false)), (2, 7));
        assert_eq!((back_into_box(20, 15, 30), back_into_box(20, 0, 7)), (5, 7));
    }

    #[test]
    fn a_burst_is_faster() {
        let mut w = RateOfFire {
            counter: -0.1,
            one_shot_time: 0.1,
            mode_shot_time: 0.03,
            shots: 0,
            queue: -1,
            mode: 1,
            loaded: true,
            working: false,
            owes_shot: true,
            cycles_down: true,
        };
        let modes = [1, 2, -1];
        assert!(next_shot(&mut w, &modes) && w.counter == -0.1 + 0.03 && w.shots == 1);
        assert!(!next_shot(&mut w, &modes));
        (w.counter, w.working) = (-0.1, true);
        assert!(next_shot(&mut w, &modes) && w.counter == 0.0);
        assert_eq!((next_fire_mode(0, false, 3), next_fire_mode(2, true, 3)), (2, 0));
    }

    #[test]
    fn the_rate_does_not_depend_on_the_frames() {
        let shots = |frame: f32| {
            let mut w = RateOfFire {
                counter: 0.0,
                one_shot_time: 0.09,
                mode_shot_time: 0.09,
                shots: 0,
                queue: -1,
                mode: -1,
                loaded: true,
                working: true,
                owes_shot: false,
                cycles_down: false,
            };
            for _ in 0..(9.0 / frame) as u32 {
                while next_shot(&mut w, &[-1]) {}
                w.counter -= frame;
            }
            w.shots
        };
        assert!([0.05, 0.02, 0.005].into_iter().all(|frame| (99..=101).contains(&shots(frame))));
    }

    #[test]
    fn a_saved_fire_mode_that_is_gone_is_the_usual_one() {
        assert_eq!([-1, 0, 2, 3].map(|mode| there_is_mode(mode, 3)), [2, 0, 2, 2]);
        assert_eq!(there_is_mode(4, 0), 0);
    }
}

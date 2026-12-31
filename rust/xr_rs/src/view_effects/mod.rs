//! All that moves the player's view or changes the picture for a while: [`Camera`](CameraEffect) for the first and
//! [`PictureEffect`] for the second. The engine keeps them in its lists (`camera_lists.rs`) as objects of C++, `CCameraEffect`
//! and `CPictureEffect` in `src/xrGame/view_effects.h`, which hold one of these each and ask it everything.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

pub mod bob;
pub(crate) mod ffi;
pub(crate) use ffi::{picture_of_file, CameraMotion, StrengthOf};
pub mod mutants;
pub mod parts;

use crate::actor_movement::accelerated;
use crate::camera::{Camera, Effect};
use crate::math::{angle, Matrix, Random, Vec3, PI};
use crate::motion::Animator;
use crate::items::gun::Arm;
use crate::object::Object;
use crate::weapon::{CameraRecoil, Recoil};
use bob::{Bobbing, Gait, Smoothing, Sway};
use crate::camera_lists::Seen;
use crate::demo_record::Recorder;
use crate::math::random::Shared;
use crate::paths::Play;
use core::ffi::{c_char, c_void, CStr};
use mutants::{AlienView, AuraFade, Drinking, View};
use parts::{Fall, Picture, Pull, Shock};
use std::cell::Cell;
use std::ffi::CString;
use std::rc::Rc;

/// `XrRsViewNow`: what effects need to know of a frame
#[repr(C)]
pub struct Now {
    /// Seconds
    dt: f32,
    time: f32,
    /// Milliseconds
    dt_ms: u32,
    time_ms: u32,
    /// `g_head_bob_factor`
    bobbing: f32,
    /// `first_person_death_direction_smoothing` and `_position_smoothing`
    smooth_direction: u32,
    smooth_place: u32,
    /// `AllowAccelDuringLookOut`
    fast_in_lookout: bool,
    /// That of the whole game
    random: *const Shared,
    /// Calls the function of a script with this name.
    pub(crate) run: unsafe extern "C-unwind" fn(name: *const c_char),
}

impl Now {
    /// What the engine and the settings say of this frame
    pub(crate) fn of_frame() -> Self {
        use crate::game_settings::{firstPersonDeathDirectionSmoothing, firstPersonDeathPositionSmoothing, g_head_bob_factor, AllowAccelDuringLookOut};
        // SAFETY: the device stays, and only its frame changes the numbers.
        let t = unsafe { &*(&raw const (*crate::engine_device::data()).time) };
        Now {
            dt: t.delta,
            time: t.global,
            dt_ms: t.delta_ms,
            time_ms: t.global_ms,
            bobbing: g_head_bob_factor.get(),
            smooth_direction: firstPersonDeathDirectionSmoothing.get() as u32,
            smooth_place: firstPersonDeathPositionSmoothing.get() as u32,
            fast_in_lookout: AllowAccelDuringLookOut.get() != 0,
            #[cfg(windows)]
            random: crate::engine_core::program::random(),
            #[cfg(not(windows))]
            random: { static NONE: Shared = Shared::new(1); &raw const NONE },
            run: run_script,
        }
    }
    #[cfg(test)]
    pub(crate) fn for_tests(dt: f32) -> Self {
        static NONE: Shared = Shared::new(1);
        unsafe extern "C-unwind" fn nothing(_: *const c_char) {}
        Now {
            dt,
            time: 0.0,
            dt_ms: (dt * 1000.0) as u32,
            time_ms: 0,
            bobbing: 1.0,
            smooth_direction: 1,
            smooth_place: 1,
            fast_in_lookout: false,
            random: &NONE,
            run: nothing,
        }
    }

    /// A number from the game's own generator
    fn draw<T>(&self, f: impl FnOnce(&mut Random) -> T) -> T {
        // SAFETY: it stays.
        unsafe { &*self.random }.draw(f)
    }

    /// Three of them. The last comes first, as compilers do it with the arguments of a function.
    fn draw_three(&self, f: impl Fn(&mut Random) -> f32) -> Vec3 {
        let [z, y, x] = [self.draw(&f), self.draw(&f), self.draw(&f)];
        Vec3::new(x, y, z)
    }
}

/// Calls the function of a script with this name.
unsafe fn run(name: *const c_char) {
    let name = CStr::from_ptr(name);
    crate::scripts::calls::Function::find(name.to_bytes()).unwrap_or_else(|| panic!("there is no function {name:?} in the scripts")).call(());
}
unsafe extern "C-unwind" fn run_script(name: *const c_char) {
    unsafe { run(name) }
}

/// `XrRsStrength`: a number that the game says anew every frame
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Asked {
    of: Option<unsafe extern "C-unwind" fn(who: *const c_void) -> f32>,
    who: *const c_void,
}
impl Asked {
}

/// How strong an effect from a file is
enum Strength {
    /// As it is
    Whole,
    Fixed(f32),
    Asked(Asked),
    /// As the shock of a loud noise, which also decides when it is over
    Shock(ShockPart),
}

impl Strength {
    fn now(&self, time: f32) -> Option<f32> {
        match self {
            Strength::Whole => None,
            Strength::Fixed(share) => Some(*share),
            // SAFETY: the game takes the effect away before it takes the one who is asked.
            Strength::Asked(Asked { of, who }) => of.map(|of| unsafe { of(*who) }),
            Strength::Shock(shock) => Some(shock.0.numbers.get().strength(time)),
        }
    }
}

/// `SndShockEffector`: a loud noise. Its effects of the camera and of the picture share it.
pub struct LoudNoise {
    numbers: Cell<Shock>,
    /// How many effects it has
    shown: Cell<u32>,
}

struct ShockPart(Rc<LoudNoise>);

impl ShockPart {
    fn new(of: &Rc<LoudNoise>) -> Self {
        of.shown.set(of.shown.get() + 1);
        ShockPart(of.clone())
    }

    fn is_there(&self) -> bool {
        let Shock { passed, length, .. } = self.0.numbers.get();
        passed <= length
    }
}

impl Drop for ShockPart {
    fn drop(&mut self) {
        self.0.shown.set(self.0.shown.get() - 1);
    }
}

// ---- the camera ----

/// `CAnimatorCamEffector` and those that came from it
struct Animated {
    animator: Animator,
    strength: Strength,
    /// Below 0 for the usual angle of view
    fov: f32,
    power: f32,
    cyclic: bool,
    /// It tells the place in the level. Its end stays for a frame.
    absolute: bool,
    /// It belongs to a motion of the hands.
    of_hands: bool,
    of_script: bool,
    /// The function of the script that wants to know when it is over
    then: Option<CString>,
}

/// `CFPCamEffector`: where a script or death wants the camera
#[repr(C)]
pub struct Follow {
    camera: Matrix,
    hpb: Vec3,
    at: Vec3,
    smoothing: u32,
    pub(crate) shows_hands: bool,
}

impl Follow {
    pub(crate) fn wish(&mut self, at: Vec3, turn: Vec3, smoothing: u32, shows_hands: bool) {
        (self.at, self.hpb, self.smoothing, self.shows_hands) = (at, turn, smoothing, shows_hands);
    }
}

/// `CCameraShotEffector`
#[repr(C)]
pub struct ShotRecoil {
    recoil: Recoil,
    /// The number of the weapon
    weapon: u16,
}

impl ShotRecoil {
    /// The recoil begins, or goes on with the next shot of the same weapon.
    pub(crate) fn shoots(&mut self, weapon: Object, numbers: &CameraRecoil, seed: i32, frame: u32) {
        if self.weapon != weapon.id() {
            self.recoil.begin(numbers);
        } else {
            self.recoil.keeps_on(numbers);
        }
        self.weapon = weapon.id();
        self.recoil.seed(seed, frame);
        if let Some(arm) = Arm::of(weapon) {
            arm.recoils(&mut self.recoil);
        }
    }

    /// How far up and aside it has moved in the last step
    pub(crate) fn change(&self) -> [f32; 2] {
        self.recoil.change()
    }

    pub(crate) fn is_active(&self) -> bool {
        self.recoil.is_active()
    }

    pub(crate) fn stops_shooting(&mut self) {
        self.recoil.ends_shot();
    }
}

impl Follow {
    pub(crate) fn goes_to(&mut self, at: Vec3, hpb: Vec3) {
        (self.at, self.hpb) = (at, hpb);
    }
}

/// `CAlienEffector`: who is asked where a bloodsucker looks from
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Eyes {
    pub(crate) of: unsafe extern "C-unwind" fn(who: *const c_void, head: &mut Vec3, dir: &mut Vec3, speed: &mut f32),
    pub(crate) who: *const c_void,
}

/// How the player walks, as `CEffectorBobbing::SetState` hears it
#[derive(Default)]
struct Walk {
    state: u32,
    limps: bool,
    aims: bool,
}

enum Kind {
    Animated(Box<Animated>),
    Recoil(Box<ShotRecoil>),
    Bobbing(Bobbing, Walk),
    Follow(Box<Follow>),
    Fall(Fall),
    /// `CEffectorDOF`: the focus goes back at that time.
    Focus(f32),
    Sway(Box<Sway>),
    Pull(Pull),
    /// `CMonsterEffectorHit`
    Hit { total: f32, strongest: f32, periods: f32, slower: Vec3 },
    /// `CPseudogigantStepEffector`
    Step { total: f32, strongest: f32, periods: f32, power: f32 },
    /// `CDemoRecord`
    Record(Box<Recorder>),
    /// `CDemoPlay`
    Play(Box<Play>),
    /// `CVampireCameraEffector`
    Drink { total: f32, way: Vec3, distance: f32, sway: Drinking },
    /// `CAlienEffector`
    Alien { eyes: Eyes, sway: Drinking, view: AlienView },
}

/// What an effect of the camera does next
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Goes {
    Over = 0,
    On = 1,
    /// On, and the focus has to go back.
    OnWithoutFocus = 2,
}

pub struct CameraEffect(Kind);

/// What an effect of the camera is
#[derive(Clone, Copy, Default)]
pub(crate) struct Traits {
    /// It sets the camera, so it comes after all that only move it.
    pub sets_camera: bool,
    /// It belongs to a motion of the hands.
    pub of_hands: bool,
}

fn view_of(c: &Camera) -> View {
    View { place: c.at, dir: c.dir, up: c.up }
}

fn look(c: &mut Camera, v: View) {
    (c.at, c.dir, c.up) = (v.place, v.dir, v.up);
}

fn look_with(c: &mut Camera, f: impl FnOnce(&mut View)) {
    let mut v = view_of(c);
    f(&mut v);
    look(c, v);
}

impl Animated {
    /// Is there more to see of it?
    fn is_there(&self, life: f32) -> bool {
        match &self.strength {
            Strength::Shock(shock) => shock.is_there(),
            _ => self.cyclic || life > 0.0,
        }
    }

    fn update(&mut self, c: &mut Camera, share: Option<f32>, dt: f32) {
        // Without a share it is shown as it was before this update.
        let before = self.animator.place;
        crate::motion::say_faults(self.animator.update(dt));
        match share {
            None => parts::play(c, &before, self.power, self.absolute, self.fov),
            Some(share) => parts::play_share(c, &self.animator.place, share, self.fov),
        }
    }
}

impl CameraEffect {
    /// `Valid`
    ///
    /// # Safety
    /// `this` is an effect. A script may change it meanwhile.
    pub(crate) unsafe fn is_there(this: *mut Self, life: f32, run: unsafe extern "C-unwind" fn(*const c_char)) -> bool {
        // SAFETY: as above, and no part of it is held while the script runs.
        let a = match unsafe { &mut (*this).0 } {
            Kind::Animated(a) => a,
            Kind::Record(r) => return life > 0.0 && !r.is_over(),
            _ => return life > 0.0,
        };
        let there = a.is_there(life);
        if !there {
            if let Some(name) = a.then.take() {
                unsafe { run(name.as_ptr()) };
            }
        }
        there
    }

    /// `ProcessCam`
    ///
    /// # Safety
    /// See [`Self::is_there`].
    pub(crate) unsafe fn update(this: *mut Self, seen: &mut Seen, life: &mut f32, now: &Now) -> Goes {
        let dt = now.dt;
        if matches!(unsafe { &(*this).0 }, Kind::Animated(_)) {
            *life -= dt;
            if !unsafe { Self::is_there(this, *life, now.run) } {
                return Goes::Over;
            }
        }
        if let Kind::Record(r) = unsafe { &mut (*this).0 } {
            if r.frame(dt, seen) {
                *life -= dt;
                if *life < 0.0 {
                    r.stop();
                }
            }
            return Goes::On;
        }
        let c = &mut seen.camera;
        // SAFETY: what is asked from here on only reads numbers of others.
        match unsafe { &mut (*this).0 } {
            Kind::Animated(a) => {
                let share = a.strength.now(now.time);
                a.update(c, share, dt);
            }
            Kind::Record(_) => {}
            Kind::Play(demo) => match demo.frame(dt, c) {
                None => return Goes::Over,
                Some(goes_on) => *life -= if goes_on { dt } else { 0.0 },
            },
            Kind::Recoil(r) => r.recoil.update(dt),
            Kind::Bobbing(b, walk) => {
                let fast = accelerated(walk.state, walk.aims, now.fast_in_lookout);
                let gait = Gait { state: walk.state, fast, limps: walk.limps, factor: now.bobbing, dt };
                look_with(c, |v| b.update(&gait, v));
            }
            Kind::Follow(f) => {
                let s = Smoothing { own: f.smoothing, direction: now.smooth_direction, place: now.smooth_place, dt: now.dt_ms };
                look(c, bob::follow(&mut f.camera, f.hpb, f.at, &s));
            }
            Kind::Fall(f) => {
                if !f.update(&mut c.at.y, dt) {
                    *life = -1.0;
                }
            }
            Kind::Focus(until) => {
                if *until < now.time {
                    *life = -1.0;
                    return Goes::OnWithoutFocus;
                }
            }
            Kind::Sway(s) => s.update(&mut c.dir, now.dt_ms),
            Kind::Pull(p) => now.draw(|r| p.update(c, dt, r)),
            Kind::Alien { eyes, sway, view } => {
                mutants::sway(&mut sway.now, &mut sway.to, dt, || angle::normalize(now.draw(mutants::sway_to)));
                let (mut head, mut dir, mut speed) = (Vec3::ZERO, Vec3::ZERO, 0.0);
                unsafe { (eyes.of)(eyes.who, &mut head, &mut dir, &mut speed) };
                look(c, view.update(head, dir, speed, sway.now, dt));
                c.fov = view.fov;
            }
            Kind::Hit { total, strongest, periods, slower } => {
                let Some(left) = pass(life, *total, dt) else { return Goes::Over };
                look_with(c, |v| mutants::hit_shake(v, left, *strongest, *periods, *slower));
            }
            Kind::Step { total, strongest, periods, power } => {
                let Some(left) = pass(life, *total, dt) else { return Goes::Over };
                look_with(c, |v| mutants::step_shake(v, left, *strongest, *periods, *power));
            }
            Kind::Drink { total, way, distance, sway } => {
                let Some(left) = pass(life, *total, dt) else { return Goes::Over };
                look_with(c, |v| mutants::drink_view(v, sway, *way, *distance, *life, left, dt, || now.draw(mutants::sway_to)));
            }
        }
        Goes::On
    }

    /// `ProcessIfInvalid`: the end of a script's camera that tells the place in the level
    pub(crate) fn stay(&self, c: &mut Camera) {
        if let Kind::Animated(a) = &self.0 {
            if a.absolute && a.of_script {
                parts::stay(c, &a.animator.place, a.fov);
            }
        }
    }
    pub(crate) fn traits(&self) -> Traits {
        match &self.0 {
            Kind::Animated(a) => Traits { sets_camera: a.absolute, of_hands: a.of_hands },
            _ => Traits::default(),
        }
    }
    pub(crate) fn record(recorder: Box<Recorder>) -> Self {
        CameraEffect(Kind::Record(recorder))
    }
    pub(crate) fn play(demo: Box<Play>) -> Self {
        CameraEffect(Kind::Play(demo))
    }
    #[cfg(test)]
    pub(crate) fn fall_for_tests() -> Self {
        CameraEffect(Kind::Fall(Fall::new(1.0)))
    }

    fn hit(total: f32, amplitude: f32, periods: f32, power: f32, now: &Now) -> Self {
        let [z, y, x] = [6.0, 6.0, 2.0].map(|most| now.draw(|r| r.rand_f_range(1.0, most)));
        CameraEffect(Kind::Hit { total, strongest: amplitude * power, periods, slower: Vec3::new(x, y, z) })
    }

    fn step(total: f32, amplitude: f32, periods: f32, power: f32) -> Self {
        CameraEffect(Kind::Step { total, strongest: amplitude * power, periods, power })
    }

    fn drink(total: f32, eyes: Vec3, bloodsucker: Vec3, now: &Now) -> Self {
        let (way, distance) = mutants::drink_way(eyes, bloodsucker);
        let to = now.draw_three(|r| r.rand_fs(SWAY_AT_FIRST));
        CameraEffect(Kind::Drink { total, way, distance, sway: Drinking { to, now: Vec3::ZERO } })
    }

    fn pull(from: Vec3, to: Vec3, time: f32, fov: [f32; 2], now: &Now) -> Self {
        let shake = now.draw_three(|r| angle::normalize(r.rand_fs(parts::SHAKE)));
        CameraEffect(Kind::Pull(Pull::new(from, to, time, fov, shake)))
    }

    fn alien(eyes: Eyes, now: &Now) -> Self {
        let to = now.draw_three(|r| angle::normalize(r.rand_fs(SWAY_AT_FIRST)));
        let (mut head, mut dir, mut speed) = (Vec3::ZERO, Vec3::ZERO, 0.0);
        // SAFETY: the game gave the function with the one it asks.
        unsafe { (eyes.of)(eyes.who, &mut head, &mut dir, &mut speed) };
        CameraEffect(Kind::Alien { eyes, sway: Drinking { to, now: Vec3::ZERO }, view: AlienView::new(head, dir) })
    }
}

/// How far the camera sways at first when a bloodsucker has the player
const SWAY_AT_FIRST: f32 = 10.0 * PI / 180.0;

/// Time goes on for an effect that lasts `total`. Which part of it is left, if any.
fn pass(life: &mut f32, total: f32, dt: f32) -> Option<f32> {
    *life -= dt;
    let over = *life < 0.0; // not with a NaN
    (!over).then(|| *life / total)
}

// ---- the picture ----

/// `CPostprocessAnimator` and those that came from it
pub struct FromFile {
    picture: Picture,
    strength: Strength,
    name: Vec<u8>,
    /// The name of its colour map
    map: Option<Rc<CStr>>,
}

/// `CScriptEffector`: the object of a script, which says how the picture looks. False: it is over.
#[derive(Clone, Copy)]
pub struct Script {
    look: unsafe extern "C-unwind" fn(who: *mut c_void, to: &mut Effect) -> bool,
    who: *mut c_void,
}
impl Script {
    pub(crate) fn new(look: unsafe extern "C-unwind" fn(*mut c_void, &mut Effect) -> bool, who: *mut c_void) -> Self {
        Script { look, who }
    }
    pub(crate) unsafe fn look(self, to: &mut Effect) -> bool {
        unsafe { (self.look)(self.who, to) }
    }
    pub(crate) fn is_of(self, who: *mut c_void) -> bool {
        self.who == who
    }
}

/// An effect of the picture. What it looks like in full strength is with those of the camera, which mixes it into the picture.
pub enum PictureEffect {
    Script(Script),
    File(Box<FromFile>),
    /// `CPPEffectorPsyDogAura`
    Aura { fade: AuraFade, since: u32, time: u32 },
    /// `CMonsterEffector`
    Hit { total: f32, attack: f32, release: f32, share: f32 },
    /// `CVampirePPEffector`
    Drink { total: f32 },
    /// `CAlienEffectorPP`
    Pulse { strength: f32, target: f32 },
}

/// How fast the picture pulses for a bloodsucker's eyes
const PULSE_SPEED: f32 = 0.3;

impl PictureEffect {
    fn hit(total: f32, attack: f32, release: f32, share: f32) -> Self {
        let or_half = |v: f32| if crate::math::scalar::is_zero(v, crate::math::EPS_S) { 0.5 } else { v };
        PictureEffect::Hit { total, attack: or_half(attack), release: or_half(release), share }
    }

    /// Its file, and the colour map that it names
    pub(crate) fn of_file(&self) -> Option<(&[u8], Option<&Rc<CStr>>)> {
        match self {
            PictureEffect::File(f) => Some((&f.name, f.map.as_ref())),
            _ => None,
        }
    }
    /// `Stop`: it fades with this speed. False if this effect cannot do that and has to end at once.
    pub(crate) fn stop(&mut self, speed: f32) -> bool {
        let PictureEffect::File(f) = self else { return false };
        f.picture.stop(speed);
        true
    }

    /// `Valid`
    pub(crate) fn is_there(&self, life: f32) -> bool {
        match self {
            PictureEffect::File(f) => match &f.strength {
                Strength::Shock(shock) => shock.is_there(),
                _ => f.picture.cyclic || life > 0.0,
            },
            _ => life > 0.0,
        }
    }

    /// `Process`: how strong it is now, or `None` if it is over. `look` is what it looks like, `none` is no effect.
    pub(crate) fn update(&mut self, look: &mut Effect, none: &Effect, life: &mut f32, now: &Now) -> Option<f32> {
        if let PictureEffect::File(f) = self {
            if f.picture.cyclic {
                *life = 100000.0;
            }
        }
        *life -= now.dt;
        let passed = |total: f32| (total - *life) / total;
        match self {
            PictureEffect::File(f) => {
                if !f.picture.ends {
                    if let Some(strength) = f.strength.now(now.time) {
                        f.picture.factor = strength;
                    }
                }
                let (goes_on, exact) = f.picture.update(look, none, now.time, now.dt);
                if !exact {
                    say_inexact(&f.name);
                }
                goes_on.then_some(f.picture.factor)
            }
            PictureEffect::Script(_) => None, // It is asked itself.
            PictureEffect::Aura { fade, since, time } => fade.update(*since, *time, now.time_ms).then_some(fade.factor),
            PictureEffect::Hit { total, attack, release, share } => Some(mutants::hit_strength(passed(*total), *attack, *release, *share)),
            PictureEffect::Drink { total } => Some(mutants::drink_strength(passed(*total))),
            PictureEffect::Pulse { strength, target } => {
                *target = mutants::pulse_target(*strength, *target);
                *strength = crate::mutants::powers::approach(*strength, *target, PULSE_SPEED, now.dt);
                Some(*strength)
            }
        }
    }
}

// ---- the log ----

fn say_once(said: &std::sync::atomic::AtomicBool, line: impl FnOnce() -> Vec<u8>) {
    if !said.swap(true, std::sync::atomic::Ordering::Relaxed) {
        crate::text_and_console::settings::say(line());
    }
}

fn say_inexact(name: &[u8]) {
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    say_once(&SAID, || [b"! A curve of the effect of the picture '", name, b"' has no exact value for a time, went on with the nearest one"].concat());
}

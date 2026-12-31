//! C interface, declared in `src/xrGame/xr_rs_view_effects.h`.

use super::*;
use crate::file_system::game::files;
use crate::stop::until_thrown;
use crate::weather_config::{Config, Section};
use core::ffi::CStr;
use core::ptr::{addr_of_mut, null, null_mut};
use std::sync::Mutex;

fn camera(kind: Kind) -> Box<CameraEffect> {
    Box::new(CameraEffect(kind))
}

/// `XrRsStrengthOf`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct StrengthOf {
    /// Whether `fixed` counts
    is_fixed: bool,
    fixed: f32,
    asked: Asked,
    /// Null without one
    noise: *const LoudNoise,
}

impl Default for StrengthOf {
    fn default() -> Self {
        StrengthOf { is_fixed: false, fixed: 0.0, asked: Asked { of: None, who: core::ptr::null() }, noise: core::ptr::null() }
    }
}

impl StrengthOf {
    pub(crate) fn noise(noise: *const LoudNoise) -> Self {
        StrengthOf { noise, ..Self::default() }
    }
    pub(crate) fn asked(of: unsafe extern "C-unwind" fn(*const c_void) -> f32, who: *const c_void) -> Self {
        StrengthOf { asked: Asked { of: Some(of), who }, ..Self::default() }
    }
    /// As its file says
    pub(crate) const WHOLE: StrengthOf = StrengthOf { is_fixed: false, fixed: 0.0, asked: Asked { of: None, who: null() }, noise: null() };
    /// Always so strong
    pub(crate) fn always(power: f32) -> StrengthOf {
        StrengthOf { is_fixed: true, fixed: power, ..StrengthOf::WHOLE }
    }
    /// As strong as `whom` says whenever it is asked. They have to be there as long as the effect.
    pub(crate) fn asks(of: unsafe extern "C-unwind" fn(*const c_void) -> f32, whom: *const c_void) -> StrengthOf {
        StrengthOf { asked: Asked { of: Some(of), who: whom }, ..StrengthOf::WHOLE }
    }
    pub(crate) fn fixed(fixed: f32) -> StrengthOf {
        StrengthOf { is_fixed: true, fixed, ..Self::WHOLE }
    }
    /// As strong as this number is at the moment. It has to be there as long as the effect.
    pub(crate) fn follows(number: *const f32) -> StrengthOf {
        unsafe extern "C-unwind" fn now(number: *const c_void) -> f32 {
            *number.cast()
        }
        StrengthOf { is_fixed: false, fixed: 0.0, asked: Asked { of: Some(now), who: number.cast() }, noise: core::ptr::null() }
    }

    fn take(&self) -> Strength {
        if !self.noise.is_null() {
            // SAFETY: from `xr_rs_shock_new`, and still held there
            let noise = unsafe {
                Rc::increment_strong_count(self.noise);
                Rc::from_raw(self.noise)
            };
            Strength::Shock(ShockPart::new(&noise))
        } else if self.asked.of.is_some() {
            Strength::Asked(self.asked)
        } else if self.is_fixed {
            Strength::Fixed(self.fixed)
        } else {
            Strength::Whole
        }
    }
}

// ---- the camera ----

/// `XrRsCameraMotion`: a camera that moves along a motion
#[repr(C)]
pub struct CameraMotion {
    file: *const c_char,
    /// The function of a script to call at its end, or null
    then: *const c_char,
    fov: f32,
    power: f32,
    speed: f32,
    cyclic: bool,
    absolute: bool,
    of_hands: bool,
    of_script: bool,
    strength: StrengthOf,
}

impl CameraMotion {
    /// What a section of a config names
    pub(crate) fn named(file: *const c_char, cyclic: bool, strength: &StrengthOf) -> Self {
        CameraMotion {
            file,
            then: null(),
            fov: -1.0,
            power: 1.0,
            speed: 1.0,
            cyclic,
            absolute: false,
            of_hands: false,
            of_script: false,
            strength: *strength,
        }
    }
    /// With what the player has in the hands: `file` is there while this is used.
    pub(crate) fn of_hands(file: &CStr) -> Self {
        CameraMotion { of_hands: true, ..Self::named(file.as_ptr(), false, &StrengthOf::WHOLE) }
    }

    /// What a script wants. 0 for a number leaves it as it is.
    pub(crate) fn of_script(file: *const c_char, then: *const c_char, cyclic: bool, fov: f32, power: f32, speed: f32) -> Self {
        let or_usual = |wanted: f32| if wanted == 0.0 { 1.0 } else { wanted };
        CameraMotion {
            file,
            then,
            fov: if fov == 0.0 { -1.0 } else { fov },
            power: or_usual(power),
            speed: or_usual(speed),
            cyclic,
            absolute: fov != 0.0,
            of_hands: false,
            of_script: true,
            strength: StrengthOf::WHOLE,
        }
    }
    /// `CAnimatorCamEffector::Start`: how many seconds it lasts, and what it does. The game ends if there is no such motion.
    ///
    /// # Safety
    /// The texts end with 0, or are null where that is allowed.
    pub(crate) unsafe fn open(&self) -> (f32, CameraEffect) {
        let mut animator = Animator::new();
        crate::motion::xr_rs_animator_open(&mut animator, self.file);
        animator.speed = self.speed;
        crate::motion::xr_rs_animator_play(&mut animator, self.cyclic, self.file);
        let life = animator.seconds();
        let then = (!self.then.is_null()).then(|| CStr::from_ptr(self.then).to_owned()).filter(|name| !name.is_empty());
        let animated = Animated {
            animator,
            strength: self.strength.take(),
            fov: self.fov,
            power: self.power,
            cyclic: self.cyclic,
            absolute: self.absolute,
            of_hands: self.of_hands,
            of_script: self.of_script,
            then,
        };
        (life, CameraEffect(Kind::Animated(Box::new(animated))))
    }
}

/// `recoil` is not set up by this.
#[no_mangle]
pub extern "C" fn xr_rs_view_recoil(recoil: &Recoil) -> Box<CameraEffect> {
    camera(Kind::Recoil(Box::new(ShotRecoil { recoil: *recoil, weapon: u16::MAX })))
}

#[no_mangle]
pub extern "C" fn xr_rs_view_bobbing(config: &Config) -> Box<CameraEffect> {
    let mut bobbing = Bobbing::default();
    until_thrown(|| bobbing = Bobbing::read(&Section::new(config, c"bobbing_effector")));
    camera(Kind::Bobbing(bobbing, Walk::default()))
}

#[no_mangle]
pub extern "C" fn xr_rs_view_follow() -> Box<CameraEffect> {
    let camera_now = Matrix::from_hpb(0.0, 0.0, 0.0);
    camera(Kind::Follow(Box::new(Follow { camera: camera_now, hpb: Vec3::ZERO, at: Vec3::ZERO, smoothing: 0, shows_hands: false })))
}

#[no_mangle]
pub extern "C" fn xr_rs_view_fall(power: f32) -> Box<CameraEffect> {
    camera(Kind::Fall(Fall::new(power)))
}

#[no_mangle]
pub extern "C" fn xr_rs_view_focus(until: f32) -> Box<CameraEffect> {
    camera(Kind::Focus(until))
}

const SWAY: &CStr = c"zoom_inertion_effector";

/// `weapon` can have its own numbers.
///
/// # Safety
/// `weapon` is a text that ends with 0.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_view_sway(config: &Config, weapon: *const c_char, seed: i32) -> Option<Box<CameraEffect>> {
    let weapon = CStr::from_ptr(weapon);
    let mut effect = None;
    until_thrown(|| {
        let usual = Section::new(config, SWAY);
        let mut sway = Sway::new(bob::SwaySettings::read(&usual, None), seed);
        sway.settings = bob::SwaySettings::read(&usual, Some(&usual.other(weapon)));
        effect = Some(camera(Kind::Sway(Box::new(sway))));
    });
    effect
}

#[no_mangle]
pub extern "C" fn xr_rs_view_pull(from: &Vec3, to: &Vec3, time: f32, from_fov: f32, to_fov: f32, now: &Now) -> Box<CameraEffect> {
    Box::new(CameraEffect::pull(*from, *to, time, [from_fov, to_fov], now))
}

#[no_mangle]
pub extern "C" fn xr_rs_view_hit(time: f32, amplitude: f32, periods: f32, power: f32, now: &Now) -> Box<CameraEffect> {
    Box::new(CameraEffect::hit(time, amplitude, periods, power, now))
}

#[no_mangle]
pub extern "C" fn xr_rs_view_step(time: f32, amplitude: f32, periods: f32, power: f32) -> Box<CameraEffect> {
    Box::new(CameraEffect::step(time, amplitude, periods, power))
}

#[no_mangle]
pub extern "C" fn xr_rs_view_drink(time: f32, eyes: &Vec3, bloodsucker: &Vec3, now: &Now) -> Box<CameraEffect> {
    Box::new(CameraEffect::drink(time, *eyes, *bloodsucker, now))
}

#[no_mangle]
pub extern "C-unwind" fn xr_rs_view_alien(eyes: &Eyes, now: &Now) -> Box<CameraEffect> {
    Box::new(CameraEffect::alien(*eyes, now))
}

/// How much of a script's motion there is, for reading and writing. Null if it is another effect.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_view_power(effect: *mut CameraEffect) -> *mut f32 {
    match &mut (*effect).0 {
        Kind::Animated(a) if a.of_script => addr_of_mut!(a.power),
        _ => null_mut(),
    }
}

/// Null if it is another effect. The same goes for the next.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_view_recoil_of(effect: *mut CameraEffect) -> *mut ShotRecoil {
    match &mut (*effect).0 {
        Kind::Recoil(r) => &mut **r,
        _ => null_mut(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_view_follow_of(effect: *mut CameraEffect) -> *mut Follow {
    match &mut (*effect).0 {
        Kind::Follow(f) => &mut **f,
        _ => null_mut(),
    }
}

/// `CEffectorBobbing::SetState`
#[no_mangle]
pub extern "C" fn xr_rs_view_walks(effect: &mut CameraEffect, state: u32, limps: bool, aims: bool) {
    if let Kind::Bobbing(_, walk) = &mut effect.0 {
        *walk = Walk { state, limps, aims };
    }
}

/// `CEffectorZoomInertion::SetRndSeed`
#[no_mangle]
pub extern "C" fn xr_rs_view_sway_seed(effect: &mut CameraEffect, seed: i32) {
    if let Kind::Sway(s) = &mut effect.0 {
        s.seed(seed);
    }
}

/// How far the aim sways with this dispersion of the weapon
#[no_mangle]
pub extern "C" fn xr_rs_view_sway_set(effect: &mut CameraEffect, dispersion: f32) {
    if let Kind::Sway(s) = &mut effect.0 {
        s.set(dispersion);
    }
}

/// How much more or less a script wants
#[no_mangle]
pub extern "C" fn xr_rs_view_sway_factor(effect: &mut CameraEffect, factor: f32) {
    if let Kind::Sway(s) = &mut effect.0 {
        s.user_factor = factor;
    }
}

// ---- the picture ----

/// `CPostprocessAnimator::Load`: how many seconds it lasts, and what it does. The game ends if there is no such file.
pub(crate) fn picture_of_file(name: &CStr, cyclic: bool, strength: &StrengthOf) -> (f32, PictureEffect) {
    let name = name.to_bytes();
    let mut picture = Picture::new(cyclic);
    let mut map = None;
    let files = files();
    let Some(path) = files.find(&[c"$level$", c"$game_anims$"], name) else {
        crate::crash::fatal([b"Can't find motion file '", name, b"'."].concat());
    };
    if let Some(dot) = path.iter().rposition(|&c| c == b'.') {
        if &path[dot..] != b".ppe" {
            crate::crash::fatal("ERROR: Can't support files with many animations set. Incorrect file.");
        }
        let file = files.open(&path);
        let (found, complete) = picture.load(file.as_deref().unwrap_or_default());
        map = found.and_then(|map| CString::new(map).ok()).filter(|map| !map.is_empty()).map(Rc::from);
        if !complete {
            say_cut_short(&path);
        }
    }
    let life = if cyclic { 100000.0 } else { picture.length };
    (life, PictureEffect::File(Box::new(FromFile { picture, strength: strength.take(), name: name.to_vec(), map })))
}

/// Says of each file once that it ends early.
fn say_cut_short(path: &[u8]) {
    static SAID: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.iter().any(|p| p == path) {
        said.push(path.to_vec());
        drop(said);
        crate::text_and_console::settings::say([b"! The effect of the picture '", path, b"' ends early, what is missing counts as 0"].concat());
    }
}

#[no_mangle]
pub extern "C" fn xr_rs_look_aura(time: u32, now: u32) -> Box<PictureEffect> {
    Box::new(PictureEffect::Aura { fade: AuraFade::NEW, since: now, time })
}

#[no_mangle]
pub extern "C" fn xr_rs_look_hit(total: f32, attack: f32, release: f32, share: f32) -> Box<PictureEffect> {
    Box::new(PictureEffect::hit(total, attack, release, share))
}

#[no_mangle]
pub extern "C" fn xr_rs_look_drink(total: f32) -> Box<PictureEffect> {
    Box::new(PictureEffect::Drink { total })
}

#[no_mangle]
pub extern "C" fn xr_rs_look_pulse() -> Box<PictureEffect> {
    Box::new(PictureEffect::Pulse { strength: 0.0, target: 1.0 })
}

/// `CPPEffectorPsyDogAura::switch_off`
#[no_mangle]
pub extern "C" fn xr_rs_look_fade_out(effect: &mut PictureEffect, now: u32) {
    if let PictureEffect::Aura { fade, since, .. } = effect {
        fade.fade_out();
        *since = now;
    }
}

/// The numbers of an effect from a file, or null
#[no_mangle]
pub unsafe extern "C" fn xr_rs_look_numbers(effect: *mut PictureEffect) -> *mut Picture {
    match &mut *effect {
        PictureEffect::File(f) => &mut f.picture,
        _ => null_mut(),
    }
}

// ---- a loud noise ----

#[no_mangle]
pub extern "C" fn xr_rs_shock_new() -> *const LoudNoise {
    Rc::into_raw(Rc::new(LoudNoise { numbers: Cell::new(Shock::NONE), shown: Cell::new(0) }))
}

/// Gives back the volume from before it.
///
/// # Safety
/// `noise` is from [`xr_rs_shock_new`]. The same goes for the functions below.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_shock_free(noise: *const LoudNoise) {
    drop(Rc::from_raw(noise))
}

/// `length` is in milliseconds. Returns the new volume of all sounds.
#[no_mangle]
pub extern "C" fn xr_rs_shock_start(noise: &LoudNoise, length: f32, power: f32, volume: f32, now: f32) -> f32 {
    let mut shock = noise.numbers.get();
    let volume = shock.start(length, power, volume, now);
    noise.numbers.set(shock);
    volume
}

#[no_mangle]
pub extern "C" fn xr_rs_shock_update(noise: &LoudNoise, dt: u32, volume: &mut f32) {
    let mut shock = noise.numbers.get();
    shock.update(dt, volume);
    noise.numbers.set(shock);
}

/// The volume of all sounds from before it
#[no_mangle]
pub extern "C" fn xr_rs_shock_volume(noise: &LoudNoise) -> f32 {
    noise.numbers.get().volume
}

/// Is there an effect of it left?
#[no_mangle]
pub extern "C" fn xr_rs_shock_is_shown(noise: &LoudNoise) -> bool {
    noise.shown.get() != 0
}

// ---- hits ----

/// Which of the eight animations fits the direction of a hit
#[no_mangle]
pub extern "C" fn xr_rs_hit_side(view: &Vec3, hit: &Vec3) -> i32 {
    parts::hit_side(*view, *hit)
}

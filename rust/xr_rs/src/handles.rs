//! What the rest of Rust owns of the engine: sounds, particles, lights and the animations of colors.
//!
//! Each type here is one reference. Nobody can copy it, and it is given back exactly once: when it is dropped. What it shows ends then
//! too, except for what [`Sound::leave`], [`Particles::leave`] or [`Particles::burst`] let go.
//!
//! None of this comes back into the game's own code. So it is safe to keep a reference to one of these in an object while it is used.
//!
//! A test program has no sound and no lights: there all of them are silent and dark.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::graphics::lamp::{game as lamps, Lamp};
use crate::graphics::lighting::Kind;
use crate::light_anim::{xr_rs_lanim_color, xr_rs_lanim_set_rate, xr_rs_lanims_find, Animation};
use crate::math::color::Color;
use crate::math::{Matrix, Vec3, EPS};
use crate::reactions::shown::Ref;
use crate::sound::engine::game::{self as sounds, SoundData};
use crate::sound::engine::sounds::Change;
use core::ffi::{c_int, c_void, CStr};
use core::ptr::null_mut;

/// `CObject`
pub type Object = *mut c_void;

/// How a sound is played: `sm_Looped`, `sm_2D`
pub const ONCE: u32 = 0;
pub const LOOPED: u32 = 1 << 0;
/// Not in the world, but around whoever listens
pub const TWO_D: u32 = 1 << 1;
/// Music, or the sound of a film: only its own volume counts
pub const INTRO: u32 = 1 << 2;

/// `esound_type`
const EFFECT: c_int = 0;
const MUSIC: c_int = 1;
/// `sg_SourceType`: creatures take it for what its file says.
const AS_THE_FILE_SAYS: c_int = -1;

/// `ref_sound`: a sound effect. Its pitch, volume and place only count while it plays. Null: the game has no sound
pub struct Sound(*mut SoundData);

impl Sound {
    pub fn new(name: &CStr) -> Sound {
        Sound::made(name, EFFECT, AS_THE_FILE_SAYS)
    }
    /// Creatures take it for this, one of `ESoundTypes`, and not for what its file says.
    pub fn of_kind(name: &CStr, kind: u32) -> Sound {
        Sound::made(name, EFFECT, kind as c_int)
    }
    /// As loud as music is
    pub fn music(name: &CStr) -> Sound {
        Sound::made(name, MUSIC, AS_THE_FILE_SAYS)
    }
    // SAFETY of all: what is in here stays until `drop`.
    fn made(name: &CStr, sound_type: c_int, kind: c_int) -> Sound {
        Sound(unsafe { sounds::made(name.as_ptr(), sound_type, kind) })
    }
    /// Another one from the same file, which `who` says. SAFETY: `who` is an object of the game.
    pub unsafe fn said(&self, who: Object, is_speech: bool) -> Sound {
        Sound(sounds::said(self.0, who, is_speech))
    }
    /// Its file is there.
    pub fn exists(&self) -> bool {
        unsafe { sounds::file_of(self.0) }.is_some()
    }
    pub fn plays(&self) -> bool {
        unsafe { sounds::is_playing(self.0) }
    }
    /// Milliseconds since it began. Only while it plays
    pub fn time(&self) -> u32 {
        unsafe { sounds::time_of(self.0) }
    }
    /// Seconds
    pub fn length(&self) -> f32 {
        unsafe { sounds::length(self.0) }
    }
    /// Heard at a place, but from `who`. SAFETY: `who` is an object of the game.
    pub unsafe fn play_from(&self, who: Object, at: &Vec3, flags: u32) {
        sounds::play_by(self.0, who, flags, 0.0, Some(*at))
    }
    /// It belongs to nobody.
    pub fn play_at(&self, at: &Vec3, flags: u32) {
        unsafe { self.play_from(null_mut(), at, flags) }
    }
    /// SAFETY: `who` is an object of the game, whose sound it is.
    pub unsafe fn play_by(&self, who: Object, flags: u32) {
        sounds::play_by(self.0, who, flags, 0.0, None)
    }
    /// Of `who`, but at this place. SAFETY: `who` is an object of the game.
    pub unsafe fn play_by_at(&self, who: Object, at: &Vec3, flags: u32) {
        self.play_from(who, at, flags)
    }
    fn change(&self, how: Change) {
        unsafe { sounds::change_of(self.0, how) }
    }
    pub fn stop(&self) {
        self.change(Change::Stop)
    }
    /// Lets it end.
    pub fn fade(&self) {
        self.change(Change::StopSoon)
    }
    pub fn set_pitch(&self, pitch: f32) {
        self.change(Change::Frequency(pitch))
    }
    pub fn move_to(&self, at: &Vec3) {
        self.change(Change::Position(*at))
    }
    pub fn set_volume(&self, volume: f32) {
        self.change(Change::Volume(volume))
    }
    /// It is heard to its end, though nobody has it any more.
    pub fn leave(mut self) {
        unsafe { SoundData::let_go(core::mem::replace(&mut self.0, null_mut())) }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.stop();
        unsafe { SoundData::let_go(self.0) }
    }
}

/// `CParticlesObject`. Dropped, they are gone at once.
pub struct Particles(Option<Ref>);

impl Particles {
    /// `once`: they end by themselves.
    pub fn new(name: &CStr, once: bool) -> Particles {
        Particles(Some(Ref::new(name, once, true)))
    }
    /// They belong to a level and stay when a saved game is loaded there. They play until they are dropped.
    pub fn of_level(name: &CStr) -> Particles {
        Particles(Some(Ref::new(name, false, false)))
    }
    /// Particles that nobody needs to look after. SAFETY: `like` is an object of the game or null, see [`mask`](Self::mask).
    pub unsafe fn burst(name: &CStr, like: Object, place: &Matrix, speed: &Vec3) {
        let particles = Particles::new(name, true);
        particles.mask(like);
        particles.move_to(place, speed);
        particles.play();
        particles.leave();
    }
    fn them(&self) -> &Ref {
        self.0.as_ref().expect("only who lets them go takes them out")
    }
    /// They get the mask bits for shaders that an object has, or none with null. SAFETY: `like` is an object of the game or null.
    pub unsafe fn mask(&self, like: Object) {
        self.them().mask(like)
    }
    pub fn move_to(&self, place: &Matrix, speed: &Vec3) {
        self.them().follow(place, speed)
    }
    pub fn play(&self) {
        self.play_in(false)
    }
    pub fn plays(&self) -> bool {
        self.them().plays()
    }
    pub fn stop(&self) {
        self.them().stop(false)
    }
    /// The last ones stay until their end.
    pub fn fade(&self) {
        self.them().stop(true)
    }
    /// Where they are, and which way they are turned. Nothing pushes them.
    pub fn place(&self, place: &Matrix) {
        self.them().put(place)
    }
    /// They go on changing where nobody looks.
    pub fn stay_live(&self) {
        self.them().stay_live()
    }
    /// `hands`: they are where the hands are, which are drawn in their own way.
    pub fn play_in(&self, hands: bool) {
        self.them().play(hands)
    }
    /// They never end by themselves.
    pub fn is_looped(&self) -> bool {
        self.them().is_looped()
    }
    pub fn is_alive(&self) -> bool {
        self.them().has_time()
    }
    /// The last ones stay until their end, and nobody needs to look after them.
    pub fn fade_away(self) {
        self.them().go_by_themselves();
        self.fade();
        self.leave();
    }
    /// They go on without anybody.
    pub fn leave(mut self) {
        drop(self.0.take());
    }
}

impl Drop for Particles {
    fn drop(&mut self) {
        if let Some(them) = &self.0 {
            them.end();
        }
    }
}

/// `IRender_Light::LT`
pub mod kind {
    pub const POINT: u32 = 1;
    pub const SPOT: u32 = 2;
}

/// `ref_light`. A new one shines to all sides, white, 8 meters far, and is not lit yet. Null in a test program
pub struct Light(*mut Lamp);

impl Light {
    #[allow(clippy::new_without_default)] // It costs something.
    pub fn new() -> Light {
        #[cfg(windows)]
        return Light(unsafe { crate::graphics::game::new_lamp() });
        #[cfg(not(windows))]
        Light(null_mut())
    }
    /// SAFETY of `does`: the lamp is there.
    fn with<R: Default>(&self, does: impl FnOnce(*mut Lamp) -> R) -> R {
        if self.0.is_null() { R::default() } else { does(self.0) }
    }
    pub fn shine(&self, on: bool) {
        self.with(|l| unsafe { lamps::xr_rs_lamp_activate(l, on) })
    }
    pub fn shines(&self) -> bool {
        self.with(|l| unsafe { (*l).active })
    }
    /// One of [`kind`]. Nothing happens with a number that is none.
    pub fn set_kind(&self, kind: u32) {
        if let Some(kind) = Kind::of(kind) {
            self.with(|l| unsafe { (*l).light.kind = kind })
        }
    }
    pub fn set_shadow(&self, on: bool) {
        self.with(|l| unsafe { lamps::xr_rs_lamp_shadow(l, on) })
    }
    /// The air shines too.
    pub fn set_volumetric(&self, on: bool) {
        self.with(|l| unsafe { lamps::xr_rs_lamp_beam(l, on) })
    }
    /// How good that looks. How bright it is and how far it is seen are up to the settings of the player.
    pub fn set_volume(&self, volume: &Vec3) {
        self.with(|l| unsafe {
            (*l).beam_length = 1.0;
            lamps::xr_rs_lamp_beam_strength(l);
            (*l).beam_quality = volume.x;
        })
    }
    pub fn set_range(&self, range: f32) {
        self.with(|l| unsafe { lamps::xr_rs_lamp_range(l, range) })
    }
    /// Radians
    pub fn set_cone(&self, cone: f32) {
        self.with(|l| unsafe { lamps::xr_rs_lamp_cone(l, cone) })
    }
    pub fn cone(&self) -> f32 {
        self.with(|l| unsafe { (*l).light.cone })
    }
    pub fn set_texture(&self, name: &CStr) {
        self.with(|l| unsafe { lamps::xr_rs_lamp_picture(l, name.as_ptr()) })
    }
    pub fn set_color(&self, color: &Color) {
        self.with(|l| unsafe { (*l).paint(*color) })
    }
    pub fn move_to(&self, at: &Vec3) {
        self.move_by(at, EPS)
    }
    /// Nothing changes if it is closer than that.
    pub fn move_by(&self, at: &Vec3, near: f32) {
        self.with(|l| unsafe { lamps::xr_rs_lamp_move(l, at, near) })
    }
    /// It shines to the front of a matrix.
    pub fn turn(&self, place: &Matrix) {
        self.turn_by(&place.k, &place.i, EPS)
    }
    pub fn turn_by(&self, ahead: &Vec3, right: &Vec3, near: f32) {
        self.with(|l| unsafe { lamps::xr_rs_lamp_turn(l, ahead, right, near) })
    }
    /// Where it is, where it shines to and what is right of that, as it was told
    pub fn place(&self) -> [Vec3; 3] {
        self.with(|l| unsafe { (*l).was_told() })
    }
    /// It is where the hands are, which are drawn in their own way.
    pub fn set_in_hands(&self, on: bool) {
        self.with(|l| unsafe { lamps::xr_rs_lamp_hands(l, on) })
    }
    pub fn is_in_hands(&self) -> bool {
        self.with(|l| unsafe { (*l).hud })
    }
    /// The player carries it.
    pub fn set_players(&self, on: bool) {
        self.with(|l| unsafe { (*l).player = on })
    }
    pub fn is_players(&self) -> bool {
        self.with(|l| unsafe { (*l).player })
    }
    /// All of its rays go the same way.
    pub fn set_straight(&self, on: bool) {
        self.with(|l| unsafe { (*l).light.ortho = on })
    }
    pub fn is_straight(&self) -> bool {
        self.with(|l| unsafe { (*l).light.ortho })
    }
}

impl Drop for Light {
    fn drop(&mut self) {
        self.with(|l| unsafe { lamps::xr_rs_lamp_leave(l) })
    }
}

/// `CLAItem`: colors that change with the time. The game keeps all of them until it ends, so nothing is given back.
#[derive(Clone, Copy)]
pub struct Colors(&'static Animation);

impl Colors {
    /// None if there are none of that name
    pub fn find(name: &CStr) -> Option<Colors> {
        // SAFETY: see above.
        unsafe { xr_rs_lanims_find(name.as_ptr()).as_ref() }.map(Colors)
    }
    /// At a time in seconds. Red and blue have changed places.
    pub fn at(&self, seconds: f32) -> u32 {
        xr_rs_lanim_color(self.0, seconds, 1, &mut 0)
    }
    /// Pictures in a second; 0 is as usual.
    pub fn set_rate(&self, rate: f32) {
        xr_rs_lanim_set_rate(self.0, (rate != 0.0).then_some(&rate))
    }
}

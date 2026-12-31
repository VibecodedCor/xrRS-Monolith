//! What Rust holds of everything that explodes (`CExplosive`): the numbers of the blast, of its splinters and of its light,
//! where it is, how long it burns and what is seen and heard of it, and of the fuse of cans and barrels (`CDelayedActionFuse`). The rules
//! are in [`crate::gear::blasts`] and [`crate::hit`], and what it does is in [`super::explosion`].

use super::carried::Text;
use crate::cars::rules;
use crate::entities::made::hit_kind;
use crate::graphics::kept_shaders::{xr_rs_marks_free, Marks};
use crate::game_sound::calls::{Ini, Who};
use crate::game_sound::ffi::Heard;
use crate::game_sound::weapon::Sounds;
use crate::gear::blasts::{self, Burning, LIGHT_FADES, LIGHT_GOES_OUT, LIGHT_STAYS};
use crate::handles::{Light, Particles};
use crate::math::color::Color;
use crate::math::{Matrix, Vec3};
use crate::mutants::settings::{if_there, needed};
use crate::object::Object;
use crate::hit::kind;
use super::{canister::Canister, missile::Missile, rocket::Rocket};
use crate::cars::Car;
use crate::helicopter::Heli;
use crate::whole::Kind as Class;
use crate::weather_config::Section;
use core::ffi::CStr;
use core::ptr::null;
use std::ffi::CString;

/// `SOUND_TYPE_WEAPON_SHOOTING`
const SHOOTING: u32 = 0x8020_0000;

/// The bits of [`Blast::flags`]
pub mod flag {
    pub const EXPLODES: u8 = 1;
    pub const EVENT_SENT: u8 = 2;
    pub const READY: u8 = 4;
    pub const EXPLODED: u8 = 8;
}

/// `XrRsExplosion`. C++ reads all of it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Blast {
    /// These four are [`crate::hit::Charge`].
    pub at: Vec3,
    pub hit: f32,
    pub impulse: f32,
    pub up: f32,
    pub radius: f32,
    pub size: Vec3,
    pub dir: Vec3,
    pub frags: i32,
    pub frag_reach: f32,
    pub frag_hit: f32,
    pub frag_impulse: f32,
    pub frag_speed: f32,
    pub frag_pierces: f32,
    pub frag_air: f32,
    pub mark_size: f32,
    pub light_color: [f32; 4],
    pub light_range: f32,
    pub light_time: f32,
    /// Seconds, until it is over
    pub left: f32,
    pub whole: f32,
    /// For what is still seen while it explodes, 0 if it stays
    pub hides_after: f32,
    /// Of the blast and of a splinter, see [`kind`]
    pub hit_type: u32,
    pub frag_hit_type: u32,
    /// Who has done it, or 0xffff
    pub by: u16,
    pub flags: u8,
    pub frag_color: u8,
    pub frag_tracer: bool,
    pub frag_one_tracer_in_five: bool,
    pub frag_beam: bool,
    pub frag_ricochets: bool,
    pub hides: bool,
    pub is_hidden: bool,
    /// The particles go with it
    pub moves: bool,
}

/// What the config says in words
pub struct BlastTexts {
    pub hit_type: Text,
    pub frag_hit_type: Text,
    pub particles: Text,
    /// Section of how the player is shaken
    pub effector: Text,
    /// The script to call
    pub script: Text,
}

/// What a frame has to do.
pub const NOTHING: u32 = 0;
pub const BURNS: u32 = 1;
/// The time is over: the light goes out.
pub const ENDS: u32 = 2;
/// The frame after that: it goes away.
pub const OVER: u32 = 3;

/// What else is new in a frame
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    pub hides: bool,
    /// One of `LIGHT_...` in [`blasts`]
    pub light: u32,
    pub color: [f32; 3],
    pub range: f32,
}

impl Blast {
    pub const NEW: Blast = Blast {
        at: Vec3::ZERO,
        hit: 50.0,
        impulse: 0.0,
        up: 0.0,
        radius: 10.0,
        size: Vec3::splat(0.001),
        dir: Vec3::ZERO,
        frags: 20,
        frag_reach: 30.0,
        frag_hit: 50.0,
        frag_impulse: 0.0,
        frag_speed: 0.0,
        frag_pierces: 1.0,
        frag_air: 1.0,
        mark_size: 0.0,
        light_color: [0.0; 4],
        light_range: 0.0,
        light_time: 0.0,
        left: 0.0,
        whole: 0.0,
        hides_after: 0.0,
        hit_type: kind::EXPLOSION,
        frag_hit_type: kind::FIRE_WOUND,
        by: u16::MAX,
        flags: 0,
        frag_color: 0,
        frag_tracer: false,
        frag_one_tracer_in_five: false,
        frag_beam: false,
        frag_ricochets: true,
        hides: true,
        is_hidden: false,
        moves: false,
    };

    /// `Load`
    pub fn read(&mut self, from: &Section) -> BlastTexts {
        let number = |key, usual| if_there(from, key).unwrap_or(usual);
        let yes = |key, usual| if_there(from, key).unwrap_or(usual);
        self.hit = needed(from, c"blast");
        self.radius = needed(from, c"blast_r");
        self.impulse = needed(from, c"blast_impulse");
        self.frags = needed(from, c"frags");
        self.frag_reach = needed(from, c"frags_r");
        self.frag_hit = needed(from, c"frag_hit");
        self.frag_impulse = needed(from, c"frag_hit_impulse");
        let (hit_type, frag_hit_type) = (needed(from, c"hit_type_blast"), needed(from, c"hit_type_frag"));
        self.up = needed(from, c"up_throw_factor");
        self.frag_pierces = number(c"frags_ap", 1.0);
        self.frag_air = number(c"frags_air_resistance", 1.0);
        self.frag_tracer = yes(c"frags_tracer", false);
        self.frag_one_tracer_in_five = yes(c"frags_4to1_tracer", false);
        self.frag_beam = yes(c"frags_magnetic_beam_shot", false);
        self.frag_ricochets = yes(c"frags_allow_ricochet", true);
        self.frag_color = if_there(from, c"frags_tracer_color_ID").unwrap_or(0);
        self.mark_size = needed(from, c"wm_size");
        let particles = needed(from, c"explode_particles");
        let [r, g, b] = needed(from, c"light_color");
        self.light_color[..3].copy_from_slice(&[r, g, b]);
        self.light_range = needed(from, c"light_range");
        self.light_time = needed(from, c"light_time");
        self.frag_speed = needed(from, c"fragment_speed");
        self.whole = needed(from, c"explode_duration");
        let effector = if_there(from, c"explode_effector_sect_name")
            .unwrap_or_else(|| needed(&from.other(c"explode_effector"), c"effect_sect_name"));
        self.hides = true;
        if let Some(hides) = if_there(from, c"hide_in_explosion") {
            self.hides = hides;
            self.hides_after = number(c"explode_hide_duration", 0.0);
        }
        self.moves = yes(c"dynamic_explosion_particles", false);
        BlastTexts { hit_type, frag_hit_type, particles, effector, script: if_there(from, c"on_explode").unwrap_or(null()) }
    }

    /// `ExplodeParams`: a little above the ground
    pub fn aim(&mut self, at: Vec3, dir: Vec3) {
        self.flags |= flag::READY;
        self.at = at;
        self.at.y += 0.1;
        self.dir = dir;
    }

    /// Where its particles start
    pub fn place(&self) -> Matrix {
        blasts::blast_place(self.dir, self.at)
    }

    /// `UpdateCL`: what this frame has to do. `waits`: there are things nearby that it has not reached yet.
    pub fn frame(&mut self, step: f32, waits: bool, is_lit: bool, frame: &mut Frame) -> u32 {
        *frame = Frame { light: LIGHT_STAYS, ..Default::default() };
        if self.flags & flag::EXPLODES == 0 {
            return NOTHING;
        }
        if self.flags & flag::EXPLODED != 0 {
            self.flags &= !flag::EXPLODES;
            return OVER;
        }
        let mut burning = Burning {
            left: self.left,
            whole: self.whole,
            step,
            hides_after: self.hides_after,
            is_hidden: (self.hides || self.is_hidden) as u32,
            has_waiting: waits as u32,
            light_time: self.light_time,
            is_lit: is_lit as u32,
            is_over: 0,
            hides: 0,
            light: LIGHT_STAYS,
            brightness: 0.0,
        };
        burning.decide();
        if burning.is_over != 0 {
            self.flags |= flag::EXPLODED;
            return ENDS;
        }
        self.left = burning.left;
        let [r, g, b, _] = self.light_color;
        frame.hides = burning.hides != 0;
        frame.light = burning.light;
        frame.color = [r, g, b].map(|part| part * burning.brightness);
        frame.range = self.light_range * burning.brightness;
        BURNS
    }
}

/// `XrRsExplosion`, with what C++ does not see behind it
#[repr(C)]
pub struct Explosion {
    pub blast: Blast,
    /// The pictures of what it leaves on walls, once it has exploded
    pub(super) marks: Marks,
    particles: CString,
    light: Option<Light>,
    /// Particles that go with it
    follows: Option<Particles>,
    /// `effect_sect_name`: how the player is shaken
    pub(crate) shakes_by: CString,
    /// `m_blasted_objects`: what the blast has not reached yet
    pub(crate) waiting: Vec<Object>,
    /// The function of the scripts that is called before it explodes. Empty: none
    pub(super) script: CString,
    sounds: Sounds,
    /// The rays of its blast start from everywhere in it, and nobody looks for a free place for it.
    pub(crate) is_whole: bool,
}

/// How it sounds
const NOISE: &CStr = c"sndExplode";

/// The explosion of a thing, which goes with it. Nothing of it may be borrowed while the game is asked, so it is a pointer.
pub struct Charge(*mut Explosion);

impl Charge {
    /// `is_whole`: see [`Explosion::is_whole`]
    pub fn new(is_whole: bool) -> Charge {
        Charge(Box::into_raw(Box::new(Explosion::new(is_whole))))
    }
    pub fn at(&self) -> *mut Explosion {
        self.0
    }
}
impl Drop for Charge {
    fn drop(&mut self) {
        // SAFETY: `new` has made it, and nobody has it any longer.
        drop(unsafe { Box::from_raw(self.0) });
    }
}

/// `cast_explosive`: how something explodes. None if it can not
pub(crate) fn of(object: Object) -> Option<*mut Explosion> {
    // SAFETY: whoever has an object knows that it exists.
    unsafe {
        match object.whole_kind()? {
            Class::Grenade => Missile::blast(object.whole::<Missile>()?),
            Class::Canister => Some((*object.whole::<Canister>()?).blast.at()),
            Class::Rocket => Some((*object.whole::<Rocket>()?).blast.at()),
            Class::Car => Some((*object.whole::<Car>()?).blast.at()),
            Class::Helicopter => Some((*object.whole::<Heli>()?).blast.at()),
            _ => None,
        }
    }
}

impl Explosion {
    /// `Initiator`: who has caused it
    pub(crate) fn caused_by(&self, own: Object) -> u16 {
        if self.blast.by == u16::MAX { own.id() } else { self.blast.by }
    }

    /// `IsExploding`
    pub(crate) fn explodes(&self) -> bool {
        self.blast.flags & flag::EXPLODES != 0
    }

    pub fn new(is_whole: bool) -> Explosion {
        Explosion {
            blast: Blast::NEW,
            marks: Marks::default(),
            particles: CString::default(),
            light: None,
            follows: None,
            shakes_by: CString::default(),
            waiting: Vec::new(),
            script: CString::default(),
            sounds: Sounds::default(),
            is_whole,
        }
    }

    /// `Load`. `sounds`: the config of the section, for what is heard.
    ///
    /// # Safety
    /// The texts of the config are there.
    pub unsafe fn read(&mut self, from: &Section, sounds: Ini, name: &CStr) {
        let texts = self.blast.read(from);
        assert!(self.blast.mark_size > 0.0, "the marks of explosive [{}] have no size", name.to_string_lossy());
        let text = |text: Text| if text.is_null() { c"" } else { unsafe { CStr::from_ptr(text) } };
        let hits = |name: Text| hit_kind(text(name).to_bytes()).unwrap_or_else(|| panic!("Unsupported hit type: {}", text(name).to_string_lossy()));
        (self.blast.hit_type, self.blast.frag_hit_type) = (hits(texts.hit_type), hits(texts.frag_hit_type));
        self.sounds.load(sounds, name, c"snd_explode", NOISE, false, SHOOTING as i32);
        self.particles = text(texts.particles).to_owned();
        self.shakes_by = text(texts.effector).to_owned();
        self.script = text(texts.script).to_owned();
    }

    /// `sndExplode`, by this object
    ///
    /// # Safety
    /// It is the thread of scripts, which may change how it sounds.
    pub unsafe fn sound(e: *mut Explosion, of: Object) {
        let heard = Heard { place: unsafe { (*e).blast.at }, who: Who(of.address()), in_hand: false, looped: false, index: u8::MAX, volume: 1.0, pitch: 1.0, delay: 1.0 };
        unsafe { heard.play(&raw mut (*e).sounds, NOISE) };
    }

    pub fn is_heard(&self) -> bool {
        self.sounds.is_playing(NOISE)
    }

    /// `Explode`: it is seen from now on. `speed`: that of what explodes
    pub fn show(&mut self, speed: &Vec3) {
        let blast = &self.blast;
        let particles = Particles::new(&self.particles, !blast.moves);
        particles.move_to(&blast.place(), speed);
        particles.play();
        if blast.moves {
            self.follows = Some(particles);
        } else {
            particles.leave();
        }

        if blast.light_time > 0.0 {
            let light = Light::new();
            light.set_shadow(true);
            let [r, g, b, _] = blast.light_color;
            light.set_color(&Color::new(r, g, b, 1.0));
            light.set_range(blast.light_range);
            light.move_to(&blast.at);
            light.shine(true);
            self.light = Some(light);
        }
    }

    /// `net_Destroy`
    pub fn forget(&mut self) {
        self.waiting.clear();
        self.go_dark();
        self.blast.flags = 0;
    }

    /// `StopLight`
    pub fn go_dark(&mut self) {
        if let Some(light) = self.light.take() {
            light.shine(false);
        }
    }

    /// `OnAfterExplosion`
    pub fn end(&mut self) {
        if let Some(particles) = self.follows.take() {
            particles.fade();
        }
    }

    /// `UpdateCL`: what this frame has to do, and whether the explosive disappears now. `place`: where it is
    pub fn frame(&mut self, step: f32, place: &Vec3) -> (u32, bool) {
        let mut frame = Frame::default();
        let is_lit = self.light.as_ref().is_some_and(Light::shines);
        let work = self.blast.frame(step, !self.waiting.is_empty(), is_lit, &mut frame);
        if work == ENDS || frame.light == LIGHT_GOES_OUT {
            self.go_dark();
        }
        if work == BURNS {
            if let Some(particles) = self.follows.as_ref().filter(|particles| particles.plays()) {
                // The particles have never told where they are, so that they fly as fast as the place is far from the middle of the level.
                particles.move_to(&Matrix::translate(*place), place);
            }
            if let Some(light) = self.light.as_ref().filter(|_| frame.light == LIGHT_FADES) {
                let [r, g, b] = frame.color;
                light.set_color(&Color::new(r, g, b, 1.0));
                light.set_range(frame.range);
            }
        }
        (work, frame.hides)
    }
}

impl Drop for Explosion {
    fn drop(&mut self) {
        self.sounds.destroy();
        // SAFETY: its own
        unsafe { xr_rs_marks_free(&mut self.marks) };
    }
}

/// What lets a can or a barrel burn before it explodes
#[derive(Clone, Copy, Default)]
pub struct Fuse {
    /// Seconds until it explodes, or when it does once it burns
    pub time: f32,
    /// The condition at which it starts to burn, and then what it loses of that in a second
    pub speed: f32,
    pub burns: bool,
    pub ready: bool,
    /// Only the time counts
    pub plain: bool,
}

impl Fuse {
    /// `Initialize`
    pub fn read(&mut self, from: &Section) {
        let (time, condition): (f32, f32) = (needed(from, c"time_to_explode"), needed(from, c"condition_to_explode"));
        if self.burns {
            return;
        }
        let is_zero = |x: f32| x.abs() < 0.000_000_1;
        (self.time, self.speed) = if is_zero(time) { (0.0, 0.0) } else { (time, condition) };
        self.plain |= is_zero(self.speed);
        self.ready = true;
    }

    fn rule(&self, now: f32, condition: f32) -> rules::Fuse {
        rules::Fuse {
            now,
            health: condition,
            is_plain: self.plain as u32,
            begins: !self.burns as u32,
            speed: self.speed,
            end: self.time,
            change: 0.0,
            ends: 0,
        }
    }

    /// `CheckCondition`: the change of the condition if it starts to burn now
    pub fn light(&mut self, now: f32, condition: f32) -> Option<f32> {
        if !self.ready || self.burns || !(self.speed >= condition) {
            return None;
        }
        let mut fuse = self.rule(now, condition);
        fuse.decide();
        self.burns = true;
        (self.speed, self.time) = (fuse.speed, fuse.end);
        Some(fuse.change)
    }

    /// `Update`: the change of the condition, and whether it explodes now
    pub fn burn(&mut self, now: f32, condition: f32) -> (Option<f32>, bool) {
        let mut fuse = self.rule(now, condition);
        fuse.decide();
        if fuse.ends != 0 {
            self.burns = false;
            self.ready = false;
        }
        ((!self.plain).then_some(fuse.change), fuse.ends != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blast_burns_ends_and_goes_away() {
        let mut blast = Blast { whole: 1.0, left: 1.0, light_time: 1.0, light_color: [2.0, 1.0, 0.0, 0.0], light_range: 8.0, ..Blast::NEW };
        let mut frame = Frame::default();
        assert_eq!(blast.frame(0.5, false, true, &mut frame), NOTHING);
        blast.aim(Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        blast.flags |= flag::EXPLODES;
        assert_eq!(blast.frame(0.5, true, true, &mut frame), BURNS);
        assert_eq!((frame.color, frame.range, blast.left), ([1.0, 0.5, 0.0], 4.0, 0.5));
        assert_eq!((blast.frame(1.0, false, true, &mut frame), frame.light), (BURNS, blasts::LIGHT_GOES_OUT));
        assert_eq!(blast.frame(1.0, false, true, &mut frame), ENDS);
        assert_eq!(blast.frame(1.0, false, false, &mut frame), OVER);
        assert_eq!((blast.frame(1.0, false, false, &mut frame), blast.left), (NOTHING, -0.5));
    }

    #[test]
    fn a_can_burns_until_it_explodes() {
        let mut fuse = Fuse { time: 10.0, speed: 0.3, ready: true, ..Default::default() };
        assert_eq!(fuse.light(100.0, 0.4), None);
        assert!((fuse.light(100.0, 0.2).unwrap() - 0.1).abs() < 1e-6 && fuse.burns && fuse.time == 110.0);
        assert_eq!(fuse.light(100.0, 0.2), None);
        let (change, ends) = fuse.burn(105.0, 0.3);
        assert!((change.unwrap() + 0.15).abs() < 1e-6 && !ends);
        assert!(fuse.burn(110.0, 0.15).1 && !fuse.burns && !fuse.ready);
    }
}

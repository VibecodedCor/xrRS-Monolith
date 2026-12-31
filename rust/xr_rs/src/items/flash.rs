//! What is seen of a shot: the flame, the smoke, the shell that drops and the light (`CShootingObject` and `SStmBarrel`). Rust owns all
//! of it.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::numbers::Light as Numbers;
use crate::handles::{Light, Particles};
use crate::math::color::Color;
use crate::math::random::Shared;
use crate::math::{Matrix, Vec3};
use crate::shooting;
use core::ffi::CStr;

/// What a flame is like, `XrRsFlame`
pub const MUZZLE: u32 = 0;
/// That of the launcher, which only goes on while it is asked to
pub const LAUNCHER: u32 = 1;

/// `CShootingObject`
pub struct Flash {
    flames: [Option<Particles>; 2],
    light: Option<Light>,
    /// The light of the last shot, and when that was
    lit: shooting::Light,
    lit_frame: Option<u32>,
}

/// Where something is seen: the matrix, but at another place
pub fn at(place: &Matrix, at: Vec3) -> Matrix {
    Matrix { c: at, ..*place }
}

impl Flash {
    pub fn new() -> Flash {
        Flash { flames: [None, None], light: None, lit: shooting::Light::default(), lit_frame: None }
    }

    // ---- light ----

    /// `Light_Create`
    pub fn make_light(&mut self) {
        let light = Light::new();
        light.set_shadow(true);
        self.light = Some(light);
    }

    pub fn drop_light(&mut self) {
        self.light = None;
    }

    /// `Light_Start`: at most once in a frame
    pub fn lights_up(&mut self, numbers: &mut Numbers, frame: u32, random: &Shared) {
        if self.light.is_none() {
            self.make_light();
        }
        if self.lit_frame != Some(frame) {
            self.lit_frame = Some(frame);
            self.lit = numbers.shot(random);
        }
    }

    pub fn shines(&self, numbers: &Numbers) -> bool {
        self.light.is_some() && numbers.left > 0.0
    }

    /// `RenderLight`
    pub fn show_light(&self, numbers: &Numbers, place: &Vec3) {
        let Some(light) = self.light.as_ref().filter(|_| numbers.left > 0.0) else { return };
        let now = shooting::light(&self.lit, numbers.left, numbers.lasts);
        let [r, g, b] = now.color;
        light.move_to(place);
        light.set_color(&Color { r, g, b, a: 1.0 });
        light.set_range(now.range);
        if !light.shines() {
            light.shine(true);
        }
    }

    /// `UpdateLight`: it burns on, and goes out at the end.
    pub fn fades(&self, numbers: &mut Numbers, time: f32) {
        if self.shines(numbers) {
            numbers.left -= time;
            if numbers.left <= 0.0 {
                self.goes_dark();
            }
        }
    }

    pub fn goes_dark(&self) {
        if let Some(light) = &self.light {
            light.shine(false);
        }
    }

    // ---- the flame ----

    pub fn burns(&self, which: u32) -> bool {
        self.flames[which as usize].is_some()
    }

    /// `StartFlameParticles`, or `StartParticles` for the launcher. `live`: also where nobody looks
    pub fn flares(&mut self, which: u32, name: &CStr, place: &Matrix, hands: bool, live: bool) {
        match &self.flames[which as usize] {
            Some(flame) if which == LAUNCHER || flame.is_looped() && flame.plays() => return self.move_flame(which, place),
            _ => self.flame_goes(which),
        }
        let flame = Particles::new(name, false);
        if live {
            flame.stay_live();
        }
        flame.place(place);
        flame.play_in(hands);
        self.flames[which as usize] = Some(flame);
    }

    /// It goes on where the weapon is now, if it is not over.
    pub fn move_flame(&mut self, which: u32, place: &Matrix) {
        let flame = &mut self.flames[which as usize];
        let Some(particles) = flame else { return };
        particles.place(place);
        let kept = which == MUZZLE && particles.plays();
        if !kept && !particles.is_looped() && !particles.is_alive() {
            particles.fade();
            *flame = None;
        }
    }

    /// No more of it. What there is burns out, but that of the launcher is gone at once.
    pub fn flame_goes(&mut self, which: u32) {
        let Some(flame) = self.flames[which as usize].take() else { return };
        if which == MUZZLE {
            flame.fade_away();
        } else {
            flame.fade();
        }
    }

    // ---- smoke and shells ----

    /// Particles that nobody looks after. `speed`: they fly on with it. Without it they are turned as the place is.
    pub fn puff(&self, name: &CStr, place: &Matrix, speed: Option<&Vec3>, hands: bool, live: bool) {
        let particles = Particles::new(name, true);
        if live {
            particles.stay_live();
        }
        match speed {
            Some(speed) => particles.move_to(place, speed),
            None => particles.place(place),
        }
        particles.play_in(hands);
        particles.leave();
    }
}

/// Whether the flame at the muzzle is one that goes on
pub fn burns_on(flash: &Flash) -> bool {
    flash.flames[MUZZLE as usize].as_ref().is_some_and(Particles::is_looped)
}

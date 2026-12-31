//! The wind in the grass: two waves that go over it, from the strength of the wind and the time. What `CDetailManager` had for it.

use crate::math::scalar::clamp;
use crate::math::{crt, Vec4, PI_MUL_2};
use std::sync::{Mutex, PoisonError};

/// `XrRsGrassSwing`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Swing {
    /// How long both waves take to turn once, in seconds
    pub(super) turn: [f32; 2],
    /// How far they bend the grass
    pub(super) bend: [f32; 2],
    pub(super) speed: f32,
}

impl Swing {
    fn lerp(a: &Swing, b: &Swing, f: f32) -> Swing {
        let g = 1.0 - f;
        let mix = |a: f32, b: f32| g * a + f * b;
        Swing { turn: [0, 1].map(|i| mix(a.turn[i], b.turn[i])), bend: [0, 1].map(|i| mix(a.bend[i], b.bend[i])), speed: mix(a.speed, b.speed) }
    }
}

/// `XrRsGrassWave`: what the shader needs for one of the lists: still, first wave, second wave.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Wave {
    pub wave: Vec4,
    pub dir: Vec4,
    /// In the last frame, for the vectors of motion
    pub wave_before: Vec4,
    pub dir_before: Vec4,
}

/// What goes on when another level is loaded.
struct Air {
    /// How strong the wind is, 0 to 1, a little behind the weather
    strength: Option<f32>,
    /// `Device.fTimeDelta` of the last frame
    delta: f32,
    /// The frame, and its time and directions
    frame: u32,
    pos_before: f32,
    dirs_before: [Vec4; 2],
}

static AIR: Mutex<Air> = Mutex::new(Air { strength: None, delta: 0.0, frame: u32::MAX, pos_before: 0.0, dirs_before: [Vec4::new(0.0, 0.0, 0.0, 0.0); 2] });

/// The wind over the grass of a level.
pub struct Wind {
    calm: Swing,
    storm: Swing,
    now: Swing,
    turned: [f32; 2],
    pos: f32,
    time: f32,
}

impl Wind {
    /// From the settings for normal and for fast wind.
    pub fn new([calm, storm]: [Swing; 2]) -> Wind {
        Wind { calm, storm, now: calm, turned: [0.0; 2], pos: 0.0, time: 0.0 }
    }

    /// Follows the weather, before the grass of the picture is drawn.
    pub fn blow(&mut self, weather: f32, delta: f32) {
        let mut air = AIR.lock().unwrap_or_else(PoisonError::into_inner);
        let strength = air.strength.unwrap_or(weather);
        // It gets stronger or weaker by the change of the time between frames, as it always did.
        let most = (delta - air.delta) * 0.5;
        let change = weather - strength;
        let strength = strength + clamp(change, -most, most);
        air.strength = Some(strength);
        air.delta = delta;
        self.now = Swing::lerp(&self.calm, &self.storm, strength);
    }

    /// Before each drawing.
    pub fn waves(&mut self, time: f32, frame: u32) -> [Wave; 3] {
        let mut air = AIR.lock().unwrap_or_else(PoisonError::into_inner);
        let mut delta = time - self.time;
        if !(0.0..=1.0).contains(&delta) && !delta.is_nan() {
            delta = 0.03;
        }
        self.time = time;
        for (turned, turn) in self.turned.iter_mut().zip(self.now.turn) {
            *turned += PI_MUL_2 * delta / turn;
        }
        self.pos += delta * self.now.speed;
        let dirs = [0, 1].map(|i| Vec4::new(crt::sinf(self.turned[i]), 0.0, crt::cosf(self.turned[i]), 0.0).normalize().mul(self.now.bend[i]));

        let first = |pos: f32| Vec4::new(1.0 / 5.0, 1.0 / 7.0, 1.0 / 3.0, pos).div(PI_MUL_2);
        let second = |pos: f32| Vec4::new(1.0 / 3.0, 1.0 / 7.0, 1.0 / 5.0, pos).div(PI_MUL_2);
        let (pos, before) = (self.pos, air.pos_before);
        let waves = [
            // The shader for still grass does not use it.
            Wave { wave: second(pos).div(PI_MUL_2), dir: dirs[1], wave_before: second(before).div(PI_MUL_2), dir_before: air.dirs_before[1] },
            Wave { wave: first(pos), dir: dirs[0], wave_before: first(before), dir_before: air.dirs_before[0] },
            Wave { wave: second(pos), dir: dirs[1], wave_before: second(before), dir_before: air.dirs_before[1] },
        ];
        if air.frame != frame {
            (air.frame, air.pos_before, air.dirs_before) = (frame, pos, dirs);
        }
        waves
    }
}

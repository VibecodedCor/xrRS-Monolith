//! What bars and round scales remember. The rules are in [`super::hud`].

use super::hud::*;
use crate::math::color::Color;
use crate::math::scalar::similar;
use crate::math::{Rect, Vec2, EPS, PI_MUL_2};

/// A bar that glides to its value. `XrRsGaugeState`, a base of `CUIProgressBar`
#[repr(C)]
pub struct Gauge {
    pub now: f32,
    pub target: f32,
    pub low: f32,
    pub high: f32,
    length: f32,
    pub inertia: f32,
    /// See [`Grows`]
    pub grows: u32,
    pub colors: [Color; 3],
    pub is_colored: bool,
    pub is_gradient: bool,
    pub snaps: bool,
    pub has_background: bool,
}

impl Default for Gauge {
    fn default() -> Self {
        let (low, high, colors) = (1.0, 1.0 + EPS, [Color::new(0.0, 0.0, 0.0, 0.0); 3]);
        let (is_colored, is_gradient, snaps, has_background) = (false, true, false, false);
        Gauge { now: 0.0, target: 0.0, low, high, length: 0.0, inertia: 0.0, grows: 0, colors, is_colored, is_gradient, snaps, has_background }
    }
}

/// `size` is always that of the bar's window.
impl Gauge {
    fn numbers(&self, size: Vec2) -> Bar {
        let coloring = if !self.is_colored {
            0
        } else if self.is_gradient {
            2
        } else {
            1
        };
        Bar { now: self.now, target: self.target, low: self.low, high: self.high, grows: self.grows, size, coloring, colors: self.colors }
    }

    /// Its range, its size or what it shows has changed. The color that it gets, if it has its own.
    pub fn fit(&mut self, size: Vec2) -> Option<u32> {
        let look = self.numbers(size).look();
        self.high = look.high;
        self.length = look.length;
        self.is_colored.then_some(look.color)
    }

    pub fn set(&mut self, value: f32, at_once: bool, size: Vec2) -> Option<u32> {
        self.target = self.numbers(size).within(value);
        if at_once {
            self.now = self.target;
        }
        self.fit(size)
    }

    /// `dt` seconds later. None: it is there already.
    pub fn glide(&mut self, dt: f32, size: Vec2) -> Option<Option<u32>> {
        if similar(self.now, self.target, EPS) {
            return None;
        }
        if let Some(now) = self.numbers(size).glide(self.inertia, self.snaps, dt) {
            self.now = now;
        }
        Some(self.fit(size))
    }

    /// The part of the screen that is filled. The bar is at `at`, and what fills it at `inside` from there.
    pub fn filled(&self, at: Vec2, inside: Vec2, size: Vec2) -> Option<Rect> {
        let grows = self.numbers(size).grows()?;
        let by = Vec2::new(at.x + inside.x, at.y + inside.y);
        let part = filled(grows, size, self.length);
        (self.length > 0.0).then(|| Rect::from_corners(part.lt().add(by), part.rb().add(by)))
    }
}

/// A round scale. `XrRsScaleState`, a base of `CUIProgressShape`
#[repr(C)]
pub struct Scale {
    pub value: f32,
    pub from: f32,
    pub to: f32,
    pub sectors: u32,
    pub is_clockwise: bool,
    pub is_soft: bool,
}

impl Default for Scale {
    fn default() -> Self {
        Scale { value: 0.0, from: 0.0, to: PI_MUL_2, sectors: 0, is_clockwise: false, is_soft: true }
    }
}

impl Scale {
    /// `place` and `picture` as in [`Dial`]. `to` has three points for each sector.
    pub fn draw(&self, place: Rect, picture: Rect, texture: Vec2, to: &mut [DialPoint]) {
        let (is_clockwise, is_soft) = (self.is_clockwise as u32, self.is_soft as u32);
        Dial { place, picture, texture, from: self.from, to: self.to, value: self.value, is_clockwise, is_soft }.draw(to);
    }
}

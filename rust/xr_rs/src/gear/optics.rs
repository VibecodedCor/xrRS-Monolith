//! Lights and sights: the torch (`CTorch`), the flashlight (`CFlashlight`), how binoculars and scopes
//! zoom (`CWeaponBinoculars`, `CWeapon`), and the frames around what binoculars show
//! (`CUIBinocularsVision`).

use crate::math::{angle, crt, rect::Rect, scalar, Matrix, Vec2, Vec3, PI, PI_DIV_2};

// ---- lights --------------------------------------------------------------------------------

/// A light that flickers changes, or does not, whenever `delay` seconds are over.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Flicker {
    pub now: f32,
    pub delay: f32,
    /// When it last could, 0 before the first time. Also an answer.
    pub last: f32,
    /// Answer
    pub due: u32,
}

impl Flicker {
    pub fn decide(&mut self) {
        if self.last == 0.0 {
            self.last = self.now;
        }
        self.due = (self.now - self.last >= self.delay) as u32;
        if self.due != 0 {
            self.last = self.now;
        }
    }
}

/// Whether it changes, by a number from 1 to 100. For the flashlight, `chance` is that of staying.
pub fn flickers(number: i32, chance: i32, flashlight: bool) -> bool {
    if flashlight {
        number >= chance
    } else {
        number <= chance
    }
}

/// The light of the player's torch. It follows the camera, but with a delay.
pub struct Beam {
    pub time: f32,
    /// Of the camera
    pub yaw: f32,
    pub pitch: f32,
    pub speed_min: f32,
    pub speed_max: f32,
    /// How far it may stay behind.
    pub limit: f32,
    /// How far it is turned to the side to light up the middle, see [`tilt`].
    pub tilt: f32,
    /// Without delay: then `frame` is the camera and not the head.
    pub steady: bool,
    pub offset: Vec3,
    pub frame: Matrix,
}

/// Where that is
pub struct Shines {
    /// Heading and pitch
    pub turned: Vec2,
    pub place: Vec3,
    pub dir: Vec3,
    pub right: Vec3,
}

impl Beam {
    /// `turned`: as it was in the last picture
    pub fn follow(&self, turned: Vec2) -> Shines {
        let follow = |from, to: f32| angle::inertion_var(from, -to, self.speed_min, self.speed_max, self.limit, self.time);
        let turned = Vec2::new(follow(turned.x, self.yaw), follow(turned.y, self.pitch));
        let Matrix { i, j, k, c, .. } = self.frame;
        let place = c.mad(i, self.offset.x).mad(j, self.offset.y).mad(k, self.offset.z);
        let (dir, right) = if self.steady {
            (k, i)
        } else {
            let (dir, _, right) = Vec3::from_hp(turned.x + self.tilt, turned.y).orthonormal_basis_normalized();
            (dir, right)
        };
        Shines { turned, place, dir, right }
    }
}

/// How far the torch at the side of the head is turned to light up the middle at half its range.
pub fn tilt(range: f32, side: f32) -> f32 {
    PI_DIV_2 - crt::atanf(range * 0.5 / side.abs())
}

/// Where the light of someone else's torch is: exact near the camera.
pub fn is_near(place: Vec3, camera: Vec3) -> bool {
    place.distance_to_sqr(camera) < 100.0 * 100.0
}

/// Far from the camera: about where the head is, from the middle of the body.
pub fn head(middle: Vec3, radius: f32) -> Vec3 {
    Vec3::new(middle.x, middle.y + radius * 2.0 / 3.0, middle.z)
}

/// How far a torch has to move before its light is moved.
pub fn tolerance(distance: f32) -> f32 {
    scalar::clamp(distance * 0.002, 0.01, 0.12)
}

/// The light in a color animation, which has red in the lowest byte.
pub fn glow(bgr: u32, brightness: f32) -> Vec3 {
    let part = |shift: u32| (bgr >> shift & 0xff) as f32 * (brightness / 255.0);
    Vec3::new(part(0), part(8), part(16))
}

/// The flashlight in the hand points where the body looks while the head turns away.
pub fn free_look(hand: Vec3, body_yaw: f32, part: f32) -> Vec3 {
    let pitch = hand.p();
    let pitch = if pitch > 0.0 { pitch * 0.6 } else { pitch * 0.8 };
    hand.lerp(Vec3::from_hp(-angle::normalize_signed(body_yaw), pitch), part)
}

// ---- zoom ----------------------------------------------------------------------------------

/// The steps in which something zooms. All angles are fields of view: a smaller one is closer.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Zoom {
    /// The closest
    pub closest: f32,
    /// How many steps there are, or 0.
    pub steps: f32,
    pub other_steps: f32,
    /// Of the game
    pub fov: f32,
    /// The widest that is allowed.
    pub setting: f32,
    /// Of a weapon with the new zoom: how much closer it is without a scope, or 0.
    pub sights: f32,
    /// Of a scope in which only the lens shows the zoom.
    pub power: f32,
    /// Every step is the same factor, not the same angle.
    pub by_factor: u32,
    /// Answer: an angle or a factor.
    pub step: f32,
    /// Answer
    pub widest: f32,
}

impl Zoom {
    pub fn decide(&mut self) {
        self.widest = if self.sights == 0.0 {
            let widest = self.fov - (self.fov - self.closest) * 0.3;
            if widest > self.setting { self.setting } else { widest }
        } else {
            let half: f64 = 0.5 * PI as f64 / 180.0;
            let tangent = (self.fov as f64 * half).tan() / self.sights as f64;
            let widest = (tangent.atan() / half / 0.75 * self.power as f64) as f32;
            if self.setting < widest { self.setting } else { widest }
        };
        let steps = if self.steps != 0.0 { self.steps } else { self.other_steps };
        self.step = if self.by_factor != 0 {
            crt::powf(self.closest / self.widest, 1.0 / steps)
        } else {
            (self.widest - self.closest) / steps
        };
    }
}

/// `ZoomInc`, `ZoomDec`: one step closer or back.
pub fn zoomed(now: f32, closer: bool, step: f32, by_factor: bool, closest: f32, widest: f32) -> f32 {
    let next = match (by_factor, closer) {
        (true, true) => now * step,
        (true, false) => now / if step < 0.001 { 0.001 } else { step },
        (false, true) => now - step,
        (false, false) => now + step,
    };
    scalar::clamp(next, closest, widest)
}

// ---- frames --------------------------------------------------------------------------------

/// Whether something is behind the camera, seen from the player.
pub fn is_behind(place: Vec3, player: Vec3, camera_dir: Vec3) -> bool {
    place.sub(player).dot(camera_dir) < 0.0
}

/// The interface is made for a screen of this size.
const SCREEN: Vec2 = Vec2 { x: 1024.0, y: 768.0 };

/// The frame around someone seen through binoculars.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// The box around the model
    pub low: Vec3,
    pub high: Vec3,
    pub camera: Matrix,
    pub place: Matrix,
    /// Magnification of a circle in the middle of the screen.
    pub zoom: f32,
    /// Of the circle, in heights of the screen, or 0.
    pub zoom_radius: f32,
    pub width: u32,
    pub height: u32,
    pub least_size: Vec2,
    pub speed: f32,
    pub time: f32,
    pub locked: u32,
    /// Also an answer.
    pub rect: Rect,
    /// Answer
    pub is_seen: u32,
    /// Answer: has just reached its target.
    pub locks: u32,
}

impl Frame {
    /// Around all corners of the box, from -1 to 1 on the screen.
    fn target(&self) -> (Vec2, Vec2) {
        let m = self.camera.mul(&self.place);
        let mut low = Vec2::new(f32::MAX, f32::MAX);
        let mut high = Vec2::new(f32::MIN, f32::MIN);
        for corner in 0..8 {
            let of = |bit: u32, low: f32, high: f32| if corner >> bit & 1 != 0 { high } else { low };
            let corner = Vec3::new(of(0, self.low.x, self.high.x), of(1, self.low.y, self.high.y), of(2, self.low.z, self.high.z));
            let p = m.transform(corner);
            low = Vec2::new(scalar::min(low.x, p.x), scalar::min(low.y, p.y));
            high = Vec2::new(scalar::max(high.x, p.x), scalar::max(high.y, p.y));
        }
        (low, high)
    }

    pub fn decide(&mut self) {
        (self.is_seen, self.locks) = (0, 0);
        let (mut low, mut high) = self.target();
        if self.zoom_radius > 0.0 {
            (low, high) = (low.mul(self.zoom), high.mul(self.zoom));
            let center = low.add(high).mul(0.5);
            let ratio = self.width as f32 / self.height as f32;
            if Vec2::new(center.x / 2.0 * ratio, center.y / 2.0).magnitude() >= self.zoom_radius {
                return;
            }
        }

        let screen = Rect::new(-1.0, -1.0, 1.0, 1.0);
        let target = Rect::from_corners(low, high);
        if !screen.intersected(&target) || target.contains(screen.lt()) && target.contains(screen.rb()) {
            return;
        }
        self.is_seen = 1;

        let x = |x: f32| (1.0 + x) / 2.0 * SCREEN.x;
        let y = |y: f32| (1.0 - y) / 2.0 * SCREEN.y;
        let lt = Vec2::new(x(low.x), y(high.y));
        let mut rb = Vec2::new(x(high.x), y(low.y));
        if rb.x - lt.x < self.least_size.x {
            rb.x = lt.x + self.least_size.x;
        }
        if rb.y - lt.y < self.least_size.y {
            rb.y = lt.y + self.least_size.y;
        }

        if self.locked != 0 {
            self.rect = Rect::from_corners(lt, rb);
            return;
        }
        let part = scalar::min(self.speed * self.time, 1.0);
        let go = |from: Vec2, to: Vec2| Vec2::new(from.x + (to.x - from.x) * part, from.y + (to.y - from.y) * part);
        let (now_lt, now_rb) = (go(self.rect.lt(), lt), go(self.rect.rb(), rb));
        self.rect = Rect::from_corners(now_lt, now_rb);
        self.locks = (lt.similar(now_lt, 2.0) && rb.similar(now_rb, 2.0)) as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_flickers_after_a_while() {
        let mut f = Flicker { now: 5.0, delay: 0.5, last: 0.0, due: 0 };
        f.decide();
        assert_eq!((f.due, f.last), (0, 5.0));
        f.now = 5.6;
        f.decide();
        assert_eq!((f.due, f.last), (1, 5.6));
    }

    #[test]
    fn steps_lead_from_wide_to_close() {
        for by_factor in [0, 1] {
            let mut z = Zoom { closest: 10.0, steps: 4.0, fov: 75.0, setting: 50.0, by_factor, ..Default::default() };
            z.decide();
            assert_eq!(z.widest, 50.0);
            let mut now = z.widest;
            for _ in 0..4 {
                now = zoomed(now, true, z.step, by_factor != 0, z.closest, z.widest);
            }
            assert!((now - 10.0).abs() < 0.001);
            for _ in 0..5 {
                now = zoomed(now, false, z.step, by_factor != 0, z.closest, z.widest);
            }
            assert!((now - 50.0).abs() < 0.001);
        }
    }

    #[test]
    fn a_frame_closes_in_and_locks() {
        let place = Matrix::translate(Vec3::new(0.0, 0.0, 10.0));
        let half = Vec3::new(0.5, 1.0, 0.5);
        let mut f = Frame {
            low: half.neg(),
            high: half,
            camera: Matrix::projection(1.0, 0.75, 0.1, 100.0),
            place,
            zoom: 1.0,
            zoom_radius: 0.0,
            width: 1024,
            height: 768,
            least_size: Vec2::new(11.0, 11.0),
            speed: 8.0,
            time: 0.05,
            locked: 0,
            rect: Rect::new(0.0, 0.0, 1024.0, 768.0),
            is_seen: 0,
            locks: 0,
        };
        let mut frames = 0;
        while f.locks == 0 && frames < 100 {
            f.decide();
            assert_eq!(f.is_seen, 1);
            frames += 1;
        }
        assert!(frames > 5 && frames < 100);
        assert!((f.rect.center().x - 512.0).abs() < 3.0 && (f.rect.center().y - 384.0).abs() < 3.0);
        f.place = Matrix::translate(Vec3::new(50.0, 0.0, 10.0));
        f.decide();
        assert_eq!(f.is_seen, 0);
        assert!(is_behind(Vec3::new(0.0, 0.0, -1.0), Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0)));
    }
}

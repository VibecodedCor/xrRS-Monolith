//! Whoever sits in something and looks around with the mouse: in a car (`CCar`), at a mounted gun
//! (`CWeaponStatMgun`) or on a seat that scripts make (`CHolderEntityObject`). Also the camera that is a part
//! of a car (`SVisualCamera`), and what a car sees.

use super::joints;
use crate::graphics::hands::Bones;
use crate::math::scalar::{self, clamp};
use crate::math::{angle, Vec2, Vec3, PI};
use crate::materials::is_true;
use crate::physics::hands::Shell;
use crate::weather_config::Section;
use core::ffi::CStr;

/// `OnMouseMove`: how far the mouse turns a camera.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Mouse {
    pub dx: i32,
    pub dy: i32,
    pub fov: f32,
    pub usual_fov: f32,
    pub sens: f32,
    pub sens_scale: f32,
    /// Up and down. Mounted guns don't ask the settings for it. Kept.
    pub vertical: f32,
    pub is_inverted: u32,
    /// Answers
    pub right: f32,
    pub up: f32,
}

impl Mouse {
    fn scale(&self) -> f32 {
        (self.fov / self.usual_fov) * self.sens * self.sens_scale / 50.0
    }
    fn sign(&self) -> f32 {
        if self.is_inverted != 0 { -1.0 } else { 1.0 }
    }
    pub fn decide(&mut self) {
        let scale = self.scale();
        self.right = self.dx as f32 * scale;
        self.up = self.sign() * self.dy as f32 * scale * self.vertical * 3.0 / 4.0;
    }
}

/// The camera that is a part of a car: the mouse tells it where to look, and it turns there. Of all pairs `x` is up and down.
/// `SVisualCamera`. Its bones turn the other way round.
#[derive(Clone, Copy, Default)]
pub struct Turret {
    limit_x: Vec2,
    limit_y: Vec2,
    /// In a second
    speed: Vec2,
    target: Vec2,
    pub now: Vec2,
    pub wish: Vec2,
    /// The car has one,
    pub is_there: bool,
    /// and somebody uses it.
    is_used: bool,
    pub at_once: bool,
    bones: [u16; 2],
}

impl Turret {
    /// `OnMouseMove`
    pub fn hear(&mut self, m: &Mouse) {
        let within = |x: f32, limit: Vec2| clamp(x, limit.x, limit.y);
        if m.dx != 0 {
            self.wish.y = within(self.wish.y - m.dx as f32 * m.scale(), self.limit_y);
        }
        if m.dy != 0 {
            self.wish.x = within(self.wish.x - m.dy as f32 * m.scale() * m.sign() * m.vertical * 0.75, self.limit_x);
        }
    }

    /// `UpdateDir`
    /// False if it does not, because it is not there or nobody uses it
    pub fn turns(&mut self, time: f32) -> bool {
        let turns = self.is_there && self.is_used;
        if turns {
            self.turn(time);
        }
        turns
    }

    fn turn(&mut self, time: f32) {
        let target = |angle: f32, limit: Vec2| clamp(angle::normalize_signed(-angle), -limit.y, -limit.x);
        self.target = Vec2::new(target(self.wish.x, self.limit_x), target(self.wish.y, self.limit_y));
        let turned = |now: f32, target: f32, speed: f32| angle::inertion_var(now, target, speed, speed, PI, time);
        self.now = if self.at_once {
            self.target
        } else {
            Vec2::new(turned(self.now.x, self.target.x, self.speed.x), turned(self.now.y, self.target.y, self.speed.y))
        };
    }
}

/// No if there is no such line
fn says_yes(from: &Section, key: &CStr) -> bool {
    from.ask_text(key, false).is_some_and(|text| is_true(text.to_bytes()))
}

impl Turret {
    /// `net_Spawn`: whether the model of the car has one, and how it turns. `from`: what the model says of it
    pub unsafe fn appear(&mut self, model: Bones, from: &Section) {
        self.is_there = says_yes(from, c"enable");
        if !self.is_there {
            return;
        }
        self.bones = joints::named(model, from);
        assert!(joints::are_there(self.bones), "the camera of a car needs two bones that its model has");
        let speed = |key| scalar::deg2rad(from.float_if(key).unwrap_or(20.0));
        self.speed = Vec2::new(speed(c"rotate_x_speed"), speed(c"rotate_y_speed"));
        self.at_once = says_yes(from, c"snap");
        [self.limit_x, self.limit_y] = joints::limits(model, self.bones);
    }
}

/// `Activate`: somebody begins or ends to use it, if it is there. It stays where it is as long as the model has these bones.
pub unsafe fn use_turret(turret: *mut Turret, model: Bones, shell: Shell, on: bool) {
    if !(*turret).is_there {
        return;
    }
    (*turret).is_used = on;
    if on {
        joints::take(model, (*turret).bones, &raw const (*turret).now);
    } else {
        joints::give_back(shell, model, (*turret).bones);
    }
}

/// Where the gun of a car is to shoot: at what is ahead of the eyes, or 30 m away if that is too near.
pub fn aim(eyes: Vec3, dir: Vec3, distance: f32) -> Vec3 {
    eyes.mad(dir, if distance > 3.0 { distance } else { 30.0 })
}

/// `isObjectVisible`: the ray from a car to something, and how long it is.
pub fn sight(from: Vec3, to: Vec3) -> (Vec3, f32) {
    (to.sub(from).normalize_safe(), from.distance_to(to))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUSE: Mouse = Mouse {
        dx: 0,
        dy: 10,
        fov: 60.0,
        usual_fov: 60.0,
        sens: 0.5,
        sens_scale: 1.0,
        vertical: 1.0,
        is_inverted: 0,
        right: 0.0,
        up: 0.0,
    };

    #[test]
    fn looks_up_without_looking_aside() {
        let mut m = MOUSE;
        m.decide();
        assert!(m.right == 0.0 && (m.up - 0.075).abs() < 1e-6);
        let limit = Vec2::new(-1.0, 1.0);
        let mut t = Turret { limit_x: limit, limit_y: limit, ..Turret::default() };
        t.hear(&MOUSE);
        assert!(t.wish.y == 0.0 && (t.wish.x + 0.075).abs() < 1e-6);
    }

    #[test]
    fn aims_far_enough() {
        let ahead = Vec3::new(0.0, 0.0, 1.0);
        assert_eq!(aim(Vec3::ZERO, ahead, 2.0).z, 30.0);
        assert_eq!(aim(Vec3::ZERO, ahead, 4.0).z, 4.0);
    }
}

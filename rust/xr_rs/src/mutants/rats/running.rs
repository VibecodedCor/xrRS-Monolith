//! How a rat moves in each frame: `move` and what belongs to it in `ai_rat_templates.cpp`

use super::Mind;
use crate::navigation::here;
use crate::math::angle::{difference, normalize, normalize_signed};
use crate::math::scalar::{clamp, is_zero};
use crate::math::{crt, Plane, Vec3, EPS_L, EPS_S, PI, PI_DIV_2, PI_DIV_3, PI_DIV_4, PI_DIV_6};

impl Mind<'_> {
    fn set_speed(&mut self, speed: f32, turn_speed: f32) {
        self.o.speed = speed;
        self.o.turn_speed = turn_speed;
    }

    fn is_outside(&self, dir: Vec3, speed: f32) -> bool {
        let (from, place) = (unsafe { self.rat.cell() }, self.b.at.mad(dir, speed * self.b.dt));
        here::level(|level, _| level.valid_position(place) && level.cell_from(from, place).is_none()).unwrap_or(false)
    }

    /// Slower if it has to turn a lot, or if it would leave the level
    fn choose_pace(&mut self) {
        let to = self.o.goal.sub(self.b.at).normalize_safe();
        let yaw = to.h();
        let dir = self.b.ahead.normalize_safe();
        let angle = crt::acosf(clamp(to.dot(dir), -0.99999, 0.99999));

        let is = |speed: f32, other: f32| (speed - other).abs() <= EPS_L;
        let (slow, fast) = ((self.k.slow, self.s.turn_slow), (self.k.fast, self.s.turn_fast));
        let choice = if is(self.o.speed, self.k.slow) {
            if angle >= 2.0 * PI_DIV_3 {
                None
            } else {
                Some(slow)
            }
        } else if is(self.o.speed, self.k.fast) {
            if angle >= 2.0 * PI_DIV_3 {
                None
            } else if angle >= PI_DIV_2 {
                Some(slow)
            } else {
                Some(fast)
            }
        } else if is(self.o.speed, self.k.attack) {
            Some(if angle >= PI_DIV_2 {
                slow
            } else if angle >= PI_DIV_4 {
                fast
            } else {
                (self.k.attack, self.s.turn_attack)
            })
        } else {
            None
        };
        match choice {
            Some((speed, turn_speed)) => self.set_speed(speed, turn_speed),
            None => {
                self.b.to_yaw = -yaw;
                self.set_speed(0.0, self.s.turn_still);
            }
        }

        if self.is_outside(dir, self.o.speed) {
            if (self.o.speed - self.k.attack).abs() < EPS_L && !self.is_outside(dir, self.k.fast) {
                self.set_speed(self.k.fast, self.s.turn_fast);
            } else {
                self.set_speed(self.k.slow, self.s.turn_slow);
            }
        }
    }

    /// Is it placed anew?
    fn turn_round(&mut self) -> bool {
        self.o.speed = 0.0;
        self.b.now_speed = 0.0;
        if self.o.bites && difference(self.b.to_yaw, self.b.yaw) < PI_DIV_6 {
            return false;
        }
        self.o.turns_round = true;
        self.o.hpb.x = -self.b.yaw;
        self.o.hpb.y = -self.b.pitch;
        true
    }

    /// Turns towards the goal, and along the ground. Where it comes to
    unsafe fn go_ahead(&mut self) {
        let turn = self.o.turn_speed * self.b.dt;
        let to = self.o.goal.sub(self.b.at).normalize_safe();
        let dir = self.b.ahead.normalize_safe();
        let cosine = dir.dot(to);
        let drift = (1.0 - cosine) / 2.0 * turn * 10.0;
        // The height of a cross product that the C++ writes into one of its own arguments: x has changed already
        let side = to.z * dir.x - (to.y * dir.z - to.z * dir.y) * dir.z;
        if self.o.is_straight && (side > 0.01 || side < 0.01) {
            if cosine > 0.95 {
                self.o.drift = 0.0;
            } else if cosine > 0.75 {
                self.o.drift = if side > 0.01 { 0.1 } else { -0.1 };
            }
        }
        if side > 0.01 {
            self.o.drift = (self.o.drift * 9.0 + drift) * 0.1;
        } else if side < 0.01 {
            self.o.drift = (self.o.drift * 9.0 - drift) * 0.1;
        }
        self.o.hpb.x += self.o.drift;

        let [a, b, c, _] = here::level(|level, _| level.contour(self.rat.cell())).expect("a rat is in a level");
        let ground = Plane::from_points(a, b, c);
        let here = ground.project(self.b.at);
        let there = ground.project(here.mad(dir, 1.0));
        self.o.pitch_ahead = -there.sub(here).p();
        self.o.hpb.x = normalize_signed(self.o.hpb.x);
        self.o.hpb.y = -self.b.pitch;
        self.o.next = self.b.at.mad(dir, self.o.speed * self.b.dt);
    }

    /// Is there ground, and may it go there? Or it may not be where it is either
    unsafe fn may_go(&mut self) -> bool {
        let (from, next) = (self.rat.cell(), self.o.next);
        let height = here::level(|level, _| {
            let cell = level.valid_position(next).then(|| level.cell_from(from, next)).flatten()?;
            Some(level.plane_y(&level.vertex(cell), next.x, next.z))
        });
        let Some(height) = height.flatten() else { return false };
        self.o.next.y = height;
        let zones = &*self.rat.links().zones;
        zones.allow_place(self.o.next) || !zones.allow_place(self.b.at)
    }

    /// Is it placed anew?
    pub unsafe fn run(&mut self) -> bool {
        let (hpb, drift, to_yaw, to_pitch) = (self.o.hpb, self.o.drift, self.b.to_yaw, self.b.to_pitch);
        if self.o.adjusts {
            self.choose_pace();
        }
        if difference(self.b.to_yaw, self.b.yaw) > PI_DIV_6 {
            return self.turn_round();
        }
        if is_zero(self.o.speed, EPS_S) {
            return false;
        }
        self.b.now_speed = self.o.speed;
        if self.o.is_stuck {
            self.o.next = self.o.before;
        } else {
            self.go_ahead();
        }
        if self.may_go() {
            self.o.before = self.b.at;
            self.b.at = self.o.next;
            self.b.to_pitch = self.o.pitch_ahead;
            self.b.to_yaw = -self.o.hpb.x;
            self.o.is_stuck = false;
        } else {
            self.o.speed = EPS_S;
            self.o.is_stuck = true;
            self.o.hpb = hpb;
            self.b.to_yaw = to_yaw;
            self.b.to_pitch = to_pitch;
            self.o.drift = drift;
            if !self.o.turns_round || difference(self.b.to_yaw, self.b.yaw) < EPS_L {
                self.turn_back();
            }
        }
        self.o.turns_round = false;
        true
    }

    fn turn_back(&mut self) {
        if self.b.now.wrapping_sub(self.o.queried) > 500 || self.o.queried == 0 {
            self.b.to_yaw = normalize(self.b.yaw + PI);
            let mut dir = Vec3::from_hp(-self.b.to_yaw, -self.b.to_pitch);
            if self.o.is_straight {
                dir = dir.mul(100.0);
            }
            if !self.o.on_path {
                self.o.goal = self.b.at.add(dir);
            }
            self.o.queried = self.b.now;
        }
        if !self.o.on_path {
            self.turn_round();
        }
    }
}

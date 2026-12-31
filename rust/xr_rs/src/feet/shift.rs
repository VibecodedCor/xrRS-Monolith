//! `ik_object_shift.cpp` and `IKLimbsController.cpp`: how far the whole body goes up or down so that the feet
//! reach the ground. It gets there with a speed that changes smoothly: a polynomial of the third degree.

use crate::math::{scalar, EPS_S};

/// `global_max_shift`
const MOST: f32 = 1.0;
/// `half_shift_restrict_up`, `half_shift_restrict_down`: less than this may swing.
const SMALL_UP: f32 = 0.1;
const SMALL_DOWN: f32 = 0.15;
/// `static_shift_object_speed`
const SPEED: f32 = 0.2;
/// `doun_shift_to_correct`: only a body that is lower comes up before the foot is on the ground.
const LOW: f32 = 0.3;
/// The camera of the player moves with the body, but not more than this.
const MOST_SEEN: f32 = 0.1;

/// `object_shift`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Shift {
    pub current: f32,
    pub target: f32,
    pub target_time: f32,
    pub time: f32,
    pub speed: f32,
    pub accel: f32,
    pub jerk: f32,
    pub freeze: u32,
}

/// `square_equation`
fn roots(a: f32, b: f32, c: f32) -> Option<[f32; 2]> {
    let d = b * b - 4.0 * a * c;
    if d < 0.0 {
        return None;
    }
    let (root, middle) = (0.5 * d.sqrt() / a, 0.5 * b / a);
    Some([-middle - root, -middle + root])
}

impl Shift {
    fn moved(&self, t: f32) -> f32 {
        if self.freeze != 0 {
            return 0.0;
        }
        let tt = t * t;
        self.speed * t + self.accel * tt / 2.0 + self.jerk * tt * t / 6.0
    }
    fn at_any(&self, now: f32) -> f32 {
        scalar::clamp(self.current + self.moved(now - self.time), -MOST, MOST)
    }
    /// `shift`
    pub fn at(&self, now: f32) -> f32 {
        self.at_any(if now > self.target_time { self.target_time } else { now })
    }
    /// `set_taget`: be at `target` in `time`. `frame` is the time of a frame.
    pub fn go(&mut self, target: f32, mut time: f32, now: f32, frame: f32) {
        if self.freeze != 0 {
            return;
        }
        let target = scalar::clamp(target, -MOST, MOST);
        self.target = target;
        if scalar::is_zero(target - self.at_any(now + time), EPS_S) {
            self.target_time = now + time;
            return;
        }
        if time < EPS_S {
            time = frame;
        }
        self.current = self.at(now);
        let passed = if now > self.target_time { self.target_time - self.time } else { now - self.time };
        self.speed = self.speed + self.accel * passed + self.jerk * passed * passed / 2.0;
        let x = target - self.current;
        let tt = time * time;
        self.accel = 2.0 * (3.0 * x / tt - 2.0 * self.speed / time);
        self.jerk = 6.0 * (self.speed / tt - 2.0 * x / tt / time);

        if x > SMALL_UP || x < -SMALL_DOWN {
            // Where it turns round on the way. If it swings twice as far as it should go, it just stops there.
            let turns = roots(self.jerk / 2.0, self.accel, self.speed);
            let swings = |t: f32| t > 0.0 && t < time - EPS_S && self.moved(t).abs() > 2.0 * x.abs();
            if turns.is_some_and(|t| t.into_iter().any(swings)) {
                self.jerk = 0.0;
                self.speed = 2.0 * x / time;
                self.accel = -self.speed / time;
            }
        }
        self.time = now;
        self.target_time = now + time;
    }
}

/// `StaticObjectShift`, `LegLengthShiftLimit`: for the feet that are on the ground.
#[derive(Clone, Copy, Debug, Default)]
pub struct Standing {
    pub legs: u32,
    pub on_ground: [u32; 4],
    /// How far the foot was moved up
    pub up: [f32; 4],
    /// [`down`](super::leg::down)
    pub down: [f32; 4],
    /// Of the body now
    pub now: f32,
    /// It is the player, and the camera is in the head.
    pub is_eye: u32,
    /// Answer
    pub shift: f32,
    /// Answer
    pub time: f32,
}

impl Standing {
    pub fn decide(&mut self) {
        let legs = (0..self.legs.min(4) as usize).filter(|&i| self.on_ground[i] != 0);
        let (mut count, mut up, mut down) = (0, 0.0, f32::NEG_INFINITY);
        for i in legs {
            let more = self.up[i] + self.now;
            if 0.0 < more {
                up += more;
                count += 1;
            }
            if down < self.down[i] {
                down = self.down[i];
            }
        }
        if 0 < count {
            up /= count as f32;
        }
        if self.is_eye != 0 {
            down = scalar::clamp(down, -MOST_SEEN, MOST_SEEN);
        }
        self.shift = if down > 0.0 || -down < up { -down } else { up };
        self.time = (self.now - self.shift).abs() / SPEED;
    }
}

/// `PredictObjectShift`: for the feet that are in the air and will be on the ground.
#[derive(Clone, Copy, Debug, Default)]
pub struct Walking {
    pub legs: u32,
    pub on_ground: [u32; 4],
    /// Until the foot is on the ground
    pub times: [f32; 4],
    /// How far it will be moved up
    pub shifts: [f32; 4],
    pub now: f32,
    /// Of a frame
    pub frame: f32,
    pub is_eye: u32,
    /// Answer: there is something to do.
    pub goes: u32,
    /// Answer
    pub shift: f32,
    /// Answer
    pub time: f32,
}

impl Walking {
    pub fn decide(&mut self) {
        let (mut down, mut up): (Option<(f32, f32)>, Option<f32>) = (None, None);
        for i in (0..self.legs.min(4) as usize).filter(|&i| self.on_ground[i] == 0) {
            let (time, shift) = (self.times[i], self.shifts[i]);
            if shift < 0.0 {
                if time < down.map_or(f32::MAX, |d| d.0) {
                    down = Some((time, shift));
                }
            } else if self.now < -LOW && time < up.unwrap_or(f32::MAX) {
                up = Some(time);
            }
        }
        let Some((mut time, mut shift)) = down.or(up.map(|time| (time, 0.0))) else {
            self.goes = 0;
            return;
        };
        if time < EPS_S {
            time = self.frame;
        }
        if self.is_eye != 0 {
            shift = scalar::clamp(shift, -MOST_SEEN, MOST_SEEN);
        }
        (self.goes, self.shift, self.time) = (1, shift, time);
    }
}

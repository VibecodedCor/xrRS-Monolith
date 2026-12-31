//! `imotion_position.cpp`: a death animation leads the body, in steps short enough that it goes through no wall.
//! When the body is stuck in something, or the animation is over, the physics take it from there.

use super::SAMPLE;
use crate::math::{Quat, Vec3, EPS};

/// `max_collide_timedelta`
const LONGEST_STEP: f32 = 0.02;
/// `end_delta`: how far a body still follows the animation when it is let go; that gives it its speed.
pub(super) const LAST_STEP: f32 = 0.5 * LONGEST_STEP;
/// `collide_adwance_delta`
const LOOK_AHEAD: f32 = 2.0 * LONGEST_STEP;
/// `depth_resolve`: this deep in something is no contact yet.
const DEPTH: f32 = 0.01;

/// What a dying body needs of its model and its physics
pub trait Falls {
    /// Remembers where all animations of the model are. There are two places for that.
    fn keep(&self, place: usize);
    /// Puts them back there.
    fn put_back(&self, place: usize);
    /// The animations go on, and the bones with them. An animation that ends lets the body go.
    fn play(&self, seconds: f32);
    /// The bones go to where the animations are.
    fn bones(&self);
    /// The body goes to where the bones are.
    fn pose(&self);
    /// How deep the body is in something
    fn depth(&self) -> f32;
    fn let_go(&self);
    fn is_let_go(&self) -> bool;
}

/// How long the animation leads the body.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dying {
    pub left: f32,
}

/// `imotion_position::move`: how many steps a frame takes, and how long they are.
fn steps(time: f32) -> (u32, f32) {
    if time > LONGEST_STEP {
        let count = (time / LONGEST_STEP).ceil();
        return (count as i64 as u32, time / count);
    }
    (1, time)
}

impl Dying {
    /// `state_start`, for an animation of `total` seconds that is at `now`.
    pub fn begin(&mut self, total: f32, now: f32, speed: f32) {
        self.left = total - (SAMPLE + EPS) - now;
        self.left /= speed;
    }

    /// `advance_animation`
    fn play(&mut self, step: f32, body: &impl Falls) {
        self.left -= step;
        body.play(step);
    }

    /// `collide_animation`. Returns how deep the body is in something then.
    fn touch(&mut self, step: f32, body: &impl Falls) -> f32 {
        self.play(step, body);
        body.pose();
        body.depth()
    }

    /// `motion_collide`: one step. Returns how much time went by.
    fn step(&mut self, step: f32, body: &impl Falls) -> f32 {
        let depth = self.touch(step, body);
        if self.left < LONGEST_STEP + LAST_STEP {
            body.let_go();
            return step;
        }
        if !(depth > DEPTH) {
            return step;
        }

        // It touches something. Does the animation lead it out again?
        body.keep(1);
        let mut passed = step + LOOK_AHEAD;
        let mut is_stuck = self.touch(LOOK_AHEAD, body) > depth;
        if !is_stuck {
            passed += LOOK_AHEAD;
            is_stuck = self.touch(LOOK_AHEAD, body) > DEPTH;
        }
        if is_stuck {
            body.let_go();
        }
        body.put_back(1);

        // Kept as it is, with the rounding: the sum of `step - passed` and `passed` need not be `step`.
        self.left += step - passed;
        passed += step - passed;
        body.bones();
        body.pose();
        passed
    }

    /// `collide_not_move`: is it stuck already where it starts? The animations stay where they are.
    pub fn look(&mut self, body: &impl Falls) {
        body.keep(0);
        self.step(0.5 * LONGEST_STEP, body);
        body.put_back(0);
    }

    /// `move`: a frame.
    pub fn go_on(&mut self, time: f32, body: &impl Falls) {
        let (count, step) = steps(time);
        for _ in 0..count {
            let is_led = !body.is_let_go();
            let mut passed = 0.0;
            if is_led {
                body.keep(0);
                passed = self.step(step, body);
            }
            if body.is_let_go() {
                if is_led {
                    body.put_back(0);
                }
                self.left -= passed;
                body.bones();
                body.pose();
                self.play(LAST_STEP, body);
                return;
            }
        }
    }
}

/// `rootbone_callback`: the way the body falls, about the axis up.
pub fn turned(angle: f32) -> Quat {
    Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), angle)
}

/// `interactive_animation::collide`: whether an animation that is no death stops there. C++ compares with a
/// number of double precision.
pub fn is_blocked(depth: f32) -> bool {
    f64::from(depth) > 0.05
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    #[test]
    fn a_long_time_is_cut_into_short_steps() {
        assert_eq!(steps(0.02), (1, 0.02));
        assert_eq!(steps(0.05), (3, 0.05 / 3.0));
    }

    /// Touches something as deep as it says there, one after the other.
    struct Wall<'a> {
        depths: &'a [f32],
        looks: Cell<usize>,
        is_let_go: Cell<bool>,
    }

    impl Falls for Wall<'_> {
        fn keep(&self, _: usize) {}
        fn put_back(&self, _: usize) {}
        fn play(&self, _: f32) {}
        fn bones(&self) {}
        fn pose(&self) {}
        fn depth(&self) -> f32 {
            self.looks.set(self.looks.get() + 1);
            self.depths[self.looks.get() - 1]
        }
        fn let_go(&self) {
            self.is_let_go.set(true);
        }
        fn is_let_go(&self) -> bool {
            self.is_let_go.get()
        }
    }

    /// Whether a step of 0.02 seconds lets the body go
    fn is_let_go(left: f32, depths: &[f32]) -> bool {
        let wall = Wall { depths, looks: Cell::new(0), is_let_go: Cell::new(false) };
        Dying { left }.step(0.02, &wall);
        assert_eq!(wall.looks.get(), depths.len());
        wall.is_let_go()
    }

    #[test]
    fn a_body_is_let_go_only_if_it_stays_in_the_wall() {
        assert!(!is_let_go(1.0, &[0.01]));
        assert!(is_let_go(0.049, &[0.0]));
        assert!(is_let_go(1.0, &[0.02, 0.03]));
        assert!(is_let_go(1.0, &[0.03, 0.03, 0.02]));
        assert!(!is_let_go(1.0, &[0.03, 0.02, 0.01]));
    }
}

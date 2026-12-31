//! `animation_movement_controller.cpp` and `poses_blending.cpp`: an animation whose root moves the object itself.
//! At first the object comes from where it stood.

use super::SAMPLE;
use crate::math::{Matrix, Quat, Vec3, EPS};

/// `percent_blending`: the part of the animation in which the object comes from where it stood
const COMING: f32 = 0.2;

/// `poses_blending`: from one pose to another in a time. If that is below 0 there is nothing to do.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Path {
    pub from: Vec3,
    pub to: Vec3,
    pub turned_from: Quat,
    pub turned_to: Quat,
    pub time: f32,
}

impl Path {
    pub fn new(from: &Matrix, to: &Matrix, time: f32) -> Path {
        let turned = |m| Quat::from_matrix(m).unwrap_or(Quat::new(0.0, 0.0, 0.0, 0.0));
        Path { from: from.c, to: to.c, turned_from: turned(from), turned_to: turned(to), time }
    }

    fn none() -> Path {
        Path::new(&Matrix::IDENTITY, &Matrix::IDENTITY, -1.0)
    }

    /// `target_reached`
    pub fn is_over(&self, time: f32) -> bool {
        time >= self.time
    }

    pub fn pose(&self, time: f32) -> Matrix {
        let part = time / self.time;
        Matrix::from_quat_pos(self.turned_from.slerp(self.turned_to, part), self.from.lerp(self.to, part))
    }
}

/// `SetPosesBlending`: when the object has come from where it stood.
pub fn coming(total: f32) -> f32 {
    COMING * total
}

/// `animation_movement_controller`: how an animation leads an object.
#[derive(Clone, Copy, Debug)]
pub struct Led {
    /// From where the object stood
    pub path: Path,
    /// Where the animation starts
    pub start: Matrix,
    /// The next animation starts anew.
    pub stopped: bool,
}

/// `NewBlend`: how another animation leads on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Next {
    /// It starts where the one before has the root at [`end`](Self::end): [`Led::go_on_from`].
    pub goes_on: bool,
    /// The last moment of the one before
    pub end: f32,
    /// The object comes from where it stands: [`Led::come`].
    pub comes: bool,
}

impl Led {
    pub fn new(start: &Matrix) -> Led {
        Led { path: Path::none(), start: *start, stopped: false }
    }

    /// `SetPosesBlending`: the object comes from `own` to where the animation has the root at `time`.
    pub fn come(&mut self, own: &Matrix, root: &Matrix, time: f32) {
        self.path = Path::new(own, &self.start.mul_43(root), time);
    }

    /// `OnFrame`: where the object is when the animation has the root there.
    pub fn pose(&self, root: &Matrix, time: f32) -> Matrix {
        if !self.path.is_over(time) {
            return self.path.pose(time);
        }
        self.start.mul_43(root)
    }

    /// `NewBlend`, for an animation of `total` seconds that was at `time`. The next is local if it starts where that
    /// one ends, and starts at `start` if this was stopped.
    pub fn next(&mut self, time: f32, total: f32, is_local: bool, start: &Matrix) -> Next {
        let starts_anew = self.stopped;
        let comes = starts_anew || !self.path.is_over(time);
        if starts_anew {
            self.start = *start;
            self.stopped = false;
        }
        if !comes {
            self.path = Path::none();
        }
        Next { goes_on: !starts_anew && is_local, end: total - SAMPLE, comes }
    }

    pub fn go_on_from(&mut self, root: &Matrix) {
        self.start = self.start.mul_43(root);
    }
}

/// `is_blending_in`: whether an animation is not fully there yet.
pub fn is_starting(gets_stronger: bool, most: f32, strength: f32) -> bool {
    gets_stronger && most - EPS > strength
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_is_led_comes_from_where_they_stood() {
        let at = |x| Matrix { c: Vec3::new(x, 0.0, 0.0), ..Matrix::IDENTITY };
        let mut led = Led::new(&at(1.0));
        led.come(&at(0.0), &at(3.0), 2.0);
        assert_eq!(led.pose(&at(7.0), 0.5).c.x, 1.0);
        assert_eq!(led.pose(&at(7.0), 2.0).c.x, 8.0);
    }

    #[test]
    fn the_next_animation_starts_anew_only_after_a_stop() {
        let at = |x| Matrix { c: Vec3::new(x, 0.0, 0.0), ..Matrix::IDENTITY };
        let mut led = Led::new(&at(1.0));
        let next = led.next(1.0, 2.0, true, &at(5.0));
        assert!(next.goes_on && !next.comes && led.start.c.x == 1.0);
        led.stopped = true;
        let next = led.next(1.0, 2.0, true, &at(5.0));
        assert!(!next.goes_on && next.comes && led.start.c.x == 5.0 && !led.stopped);
    }
}

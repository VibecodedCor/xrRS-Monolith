//! What a detector finds and shows, from `CustomDetector.cpp` and the simple, the advanced, the
//! elite and the scientific detector.

use crate::math::scalar::{clamp, i_floor, is_zero};
use crate::math::{angle, Matrix, Vec2, Vec3, EPS_S};
use core::f32::consts::PI;

/// `CAfList::feel_touch_contact`: whether a detector is good enough for an artefact.
pub fn knows(best_rank: i32, rank: i32) -> bool {
    rank <= best_rank
}

/// `UpdateAf`: a look at one artefact in range after the other.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    pub detector: Vec3,
    pub artefact: Vec3,
    /// Someone has it.
    pub carried: u32,
    /// `CanBeInvisible`
    pub can_hide: u32,
    /// `m_fAfVisRadius`: how near one has to be to see it.
    pub sight: f32,
    /// How far the nearest one is until now. Also an answer.
    pub nearest: f32,
    /// Answer: the detector shows it.
    pub counts: u32,
    /// Answer: it is the nearest one until now.
    pub is_nearest: u32,
    /// Answer: it can be seen from now on.
    pub appears: u32,
}

impl Look {
    pub fn decide(&mut self) {
        (self.counts, self.is_nearest, self.appears) = (0, 0, 0);
        if self.carried != 0 {
            return;
        }
        self.counts = 1;
        let distance = self.detector.distance_to(self.artefact);
        if distance < self.nearest {
            self.nearest = distance;
            self.is_nearest = 1;
        }
        self.appears = (self.can_hide != 0 && distance < self.sight) as u32;
    }
}

/// `UpdateAf`: when it beeps, and how high.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Beep {
    /// How far the nearest artefact is.
    pub distance: f32,
    /// `m_fAfDetectRadius`
    pub range: f32,
    /// Seconds between two beeps right at the artefact, and at the edge of the range.
    pub near: f32,
    pub far: f32,
    pub passed: f32,
    /// Since the last beep. Also an answer.
    pub time: f32,
    /// Answer: 0 at the artefact, 1 at the edge.
    pub part: f32,
    /// Answer: seconds between two beeps.
    pub period: f32,
    /// Answer
    pub pitch: f32,
    /// Answer
    pub beeps: u32,
}

impl Beep {
    pub fn decide(&mut self) {
        self.part = clamp(self.distance / self.range, 0.0, 1.0);
        self.period = self.near + (self.far - self.near) * (self.part * self.part);
        let (low, high) = (0.9f32, 1.4f32);
        self.pitch = low + (high - low) * (1.0 - self.part);
        self.beeps = (self.time > self.period) as u32;
        if self.beeps != 0 {
            self.time = 0.0;
        } else {
            self.time += self.passed;
        }
    }
}

/// `CUIArtefactDetectorSimple::Flash`: until when the lamp shines.
pub fn flash_end(now: u32, part: f32) -> u32 {
    now.wrapping_add(i_floor(part * 1000.0) as u32)
}

/// `CUIArtefactDetectorAdv::update`: turns the needle of the advanced detector.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Needle {
    /// Where the detector is in the world.
    pub detector: Matrix,
    /// From the eyes to the artefact, 0 if there is none.
    pub target: Vec3,
    pub passed: f32,
    /// Also an answer.
    pub angle: f32,
    /// Answer
    pub visible: u32,
}

impl Needle {
    pub fn decide(&mut self) {
        self.visible = !is_zero(self.target.magnitude(), EPS_S) as u32;
        if self.visible == 0 {
            return;
        }
        let to = self.detector.invert().transform_dir(self.target);
        self.angle = angle::inertion_var(self.angle, -to.h(), PI / 4.0, PI * 4.0, PI * 2.0, self.passed);
    }

    /// `CurrentYRotation`: the needle has 24 places.
    pub fn shown(angle: f32) -> f32 {
        angle - angle % (PI * 2.0 / 24.0)
    }
}

/// From the eyes to the artefact
pub fn direction(eyes: Vec3, artefact: Vec3) -> Vec3 {
    artefact.sub(eyes).normalize()
}

/// `CUIArtefactDetectorElite::Draw`: where on the screen of the detector something in the world is.
/// Up is where the player looks, and the player is at the bottom.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Screen {
    pub eyes: Vec3,
    pub looks: Vec3,
    pub item: Vec3,
    pub size: Vec2,
    /// The upper left corner
    pub corner: Vec2,
    /// `m_fAfDetectRadius`
    pub range: f32,
    /// Answer
    pub at: Vec2,
}

impl Screen {
    pub fn decide(&mut self) {
        let mut view = Matrix::from_hpb(self.looks.h(), 0.0, 0.0);
        view.c = self.eyes;
        let p = view.invert().transform_tiny(self.item);
        let scale = self.size.y / self.range;
        let (x, z) = (p.x * scale + self.size.x / 2.0, p.z * scale - self.size.y);
        self.at = Vec2::new(x - self.corner.x, -z - self.corner.y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_counts() {
        let mut look = Look { nearest: f32::MAX, sight: 2.0, can_hide: 1, ..Default::default() };
        let mut seen = vec![];
        for (x, carried) in [(5.0, 0), (1.0, 1), (3.0, 0), (4.0, 0), (1.5, 0)] {
            look = Look { artefact: Vec3::new(x, 0.0, 0.0), carried, ..look };
            look.decide();
            seen.push((look.counts, look.is_nearest, look.appears));
        }
        assert_eq!(seen, [(1, 1, 0), (0, 0, 0), (1, 1, 0), (1, 0, 0), (1, 1, 1)]);
        assert_eq!(look.nearest, 1.5);
    }

    #[test]
    fn beeps_come_faster_nearby() {
        let mut b = Beep { range: 10.0, near: 0.5, far: 2.5, passed: 0.1, distance: 5.0, ..Default::default() };
        b.decide();
        assert_eq!((b.part, b.period, b.beeps), (0.5, 1.0, 0));
        b.time = 1.1;
        b.decide();
        assert_eq!((b.beeps, b.time), (1, 0.0));
    }

    #[test]
    fn straight_ahead_is_up() {
        let mut s = Screen {
            looks: Vec3::new(0.0, 0.0, 1.0),
            item: Vec3::new(0.0, 0.0, 10.0),
            size: Vec2::new(100.0, 100.0),
            range: 20.0,
            ..Default::default()
        };
        s.decide();
        assert_eq!((s.at.x, s.at.y), (50.0, 50.0));
    }
}

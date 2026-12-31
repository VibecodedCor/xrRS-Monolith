//! What mutants do to the player's view: how strong the picture changes, and how the camera shakes and sways, from
//! `ai_monster_effector.cpp`, `psy_dog_aura.cpp`, `bloodsucker_vampire_effector.cpp`, `bloodsucker_alien.cpp` and
//! `pseudo_gigant_step_effector.cpp`.

#![allow(clippy::neg_cmp_op_on_partial_ord)] // that decides what NaN does

use crate::math::scalar::{clamp, similar};
use crate::mutants::powers::approach;
use crate::math::{angle, crt, Matrix, Random, Vec3, EPS, EPS_L, PI, PI_DIV_2, PI_MUL_2};

/// Where the camera is, the first numbers of `SCamEffectorInfo`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub place: Vec3,
    pub dir: Vec3,
    pub up: Vec3,
}

impl View {
    fn axes(&self) -> Matrix {
        Matrix { i: self.up.cross(self.dir), j: self.up, k: self.dir, c: self.place, ..Matrix::default() }
    }

    /// Turns by three angles. The camera stays where it was.
    fn turn(&mut self, by: Vec3) {
        let m = self.axes().mul(&Matrix::from_hpb(by.x, by.y, by.z));
        self.dir = m.k;
        self.up = m.j;
    }
}

const DEGREE: f32 = PI / 180.0;

// ---- the picture ----

/// `CMonsterEffector`: how strong it is `passed` of its time, which grows until `attack` and fades from `release` on
pub fn hit_strength(passed: f32, attack: f32, release: f32, share: f32) -> f32 {
    let strength = if passed < attack {
        passed / attack
    } else if passed >= attack && passed <= release {
        1.0
    } else {
        (1.0 - passed) / (1.0 - release)
    };
    clamp(strength, 0.01, 1.0) * share
}

/// The first and the last part of a bloodsucker's drinking
const EDGE: f32 = 0.2;
const PULSES: f32 = 2.0;

/// `CVampirePPEffector`: grows, pulses, and fades
pub fn drink_strength(passed: f32) -> f32 {
    let strength = if passed < EDGE {
        0.75 * passed / EDGE
    } else if passed > 1.0 - EDGE {
        0.75 * (1.0 - passed) / EDGE
    } else {
        let share = (passed - EDGE) * (1.0 / (1.0 - EDGE + EDGE));
        0.5 + 0.25 * crt::sinf(share * (PULSES * PI_MUL_2) + PI_DIV_2)
    };
    clamp(strength, 0.01, 1.0)
}

/// `CAlienEffectorPP`: goes to and fro between two strengths. Where it goes to now.
pub fn pulse_target(strength: f32, target: f32) -> f32 {
    if !similar(strength, target, EPS) {
        target
    } else if target > 0.5 {
        0.3
    } else {
        0.6
    }
}

// ---- the camera ----

/// `CMonsterEffectorHit`: `left` of its time, `slower` is by how much each angle shakes slower and less
pub fn hit_shake(view: &mut View, left: f32, strongest: f32, periods: f32, slower: Vec3) {
    let period = periods * PI_MUL_2;
    let strength = strongest * DEGREE * left;
    let phase = |slower: f32| period / slower * (1.0 - left);
    view.turn(Vec3::new(
        strength / slower.x * crt::sinf(phase(slower.x)),
        strength / slower.y * crt::cosf(phase(slower.y)),
        strength / slower.z * crt::sinf(phase(slower.z)),
    ));
}

/// `CPseudogigantStepEffector`: a step of a pseudogiant, which fades fast
pub fn step_shake(view: &mut View, left: f32, strongest: f32, periods: f32, power: f32) {
    let period = periods * PI_MUL_2;
    let k = 1.0 - left + EPS_L + (1.0 - power);
    let strength = strongest * DEGREE / (10.0 * k * k);
    let phase = |slower: f32| period / slower * (1.0 - left);
    view.turn(Vec3::new(
        strength / 2.0 * crt::sinf(period * (1.0 - left)),
        strength * crt::cosf(phase(2.0)),
        strength / 4.0 * crt::sinf(phase(4.0)),
    ));
}

/// How fast the camera sways, radians a second
const SWAY_SPEED: f32 = 0.2;
/// And how far to either side
const SWAY: f32 = 10.0 * PI / 180.0;

/// Where the camera could sway to
pub fn sway_to(random: &mut Random) -> f32 {
    random.rand_f_range(-SWAY, SWAY)
}

/// Turns three angles towards others. `draw` finds another one for each that has arrived.
pub fn sway(now: &mut Vec3, to: &mut Vec3, dt: f32, mut draw: impl FnMut() -> f32) {
    for (now, to) in [(&mut now.x, &mut to.x), (&mut now.y, &mut to.y), (&mut now.z, &mut to.z)] {
        if angle::turn(now, *to, SWAY_SPEED, dt) {
            *to = draw();
        }
    }
}

/// How near the eyes of the bloodsucker the camera goes
const NEAREST: f32 = 0.3;

/// Which way the camera goes from `eyes` of the player to the bloodsucker, or away if it is too near. How far, too.
pub fn drink_way(eyes: Vec3, bloodsucker: Vec3) -> (Vec3, f32) {
    let distance = eyes.distance_to(bloodsucker);
    let (way, distance) = if distance < NEAREST {
        (eyes.sub(bloodsucker), NEAREST - distance)
    } else {
        (bloodsucker.sub(eyes), distance - NEAREST)
    };
    (way.normalize(), distance)
}

/// How far the camera sways, and where it sways to
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drinking {
    pub to: Vec3,
    pub now: Vec3,
}

/// Goes there and back, swaying, with `life` seconds and `left` of the time to go
pub fn drink_view(view: &mut View, d: &mut Drinking, way: Vec3, distance: f32, life: f32, left: f32, dt: f32, draw: impl FnMut() -> f32) {
    let passed = 1.0 - left;
    let far = distance * (0.5f32 * 0.5 - (passed - 0.5) * (passed - 0.5)).sqrt();
    view.place = view.place.mad(way, far);
    if left < 0.2 {
        d.to = Vec3::ZERO;
        for now in [&mut d.now.x, &mut d.now.y, &mut d.now.z] {
            let speed = (*now / life + 0.001).abs();
            angle::turn(now, 0.0, speed, dt);
        }
    } else {
        sway(&mut d.now, &mut d.to, dt, draw);
    }
    let m = view.axes().mul(&Matrix::from_hpb(d.now.x, d.now.y, d.now.z));
    *view = View { place: m.c, dir: m.k, up: m.j };
}

/// `SAuraFade`
#[derive(Clone, Copy, Debug)]
pub struct AuraFade {
    state: u32,
    pub factor: f32,
}

/// `CPPEffectorPsyDogAura::EEffectorState`
const FADES_IN: u32 = 0;
const FADES_OUT: u32 = 1;
const PERMANENT: u32 = 2;

impl AuraFade {
    pub const NEW: AuraFade = AuraFade { state: FADES_IN, factor: 0.0 };

    pub fn fade_out(&mut self) {
        self.state = FADES_OUT;
    }

    /// `CPPEffectorPsyDogAura::update`. False: it is gone.
    pub fn update(&mut self, since: u32, time: u32, now: u32) -> bool {
        if self.state != PERMANENT {
            let part = now.wrapping_sub(since) as f32 / time as f32;
            self.factor = if self.state == FADES_OUT { 1.0 - part } else { part };
            if !(self.factor > 1.0) {
                return !(self.factor < 0.0);
            }
            self.state = PERMANENT;
        }
        self.factor = 1.0;
        true
    }
}

/// `SAlienView`
#[derive(Clone, Copy, Debug)]
pub struct AlienView {
    place: Vec3,
    dir: Vec3,
    inertia: f32,
    pub fov: f32,
}

fn share(part: f32, whole: f32) -> f32 {
    clamp(part / whole, 0.0, 1.0)
}

impl AlienView {
    pub fn new(head: Vec3, dir: Vec3) -> AlienView {
        AlienView { place: head, dir, inertia: 1.0, fov: 70.0 }
    }

    /// `CAlienEffector::ProcessCam`: the camera follows the head, swaying by `angles`, and sees more the faster it goes.
    pub fn update(&mut self, head: Vec3, dir: Vec3, speed: f32, angles: Vec3, dt: f32) -> View {
        let away = share(self.place.distance_to(head), 3.5);
        self.inertia = approach(self.inertia, 1.0 - away, away, dt);
        self.place = self.place.inertion(head, self.inertia);

        let (dir, up, right) = self.dir.inertion(dir, self.inertia).orthonormal_basis_normalized();
        self.dir = dir;
        self.fov = approach(self.fov, 70.0 + (175.0 - 70.0) * share(speed, 15.0), 80.0, dt);

        let eye = Matrix::from_axes(right, up, dir, self.place);
        let view = eye.mul(&Matrix::from_hpb(angles.x, angles.y, angles.z));
        View { place: view.c, dir: view.k, up: view.j }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AHEAD: View = View { place: Vec3::new(1.0, 2.0, 3.0), dir: Vec3::new(0.0, 0.0, 1.0), up: Vec3::new(0.0, 1.0, 0.0) };

    #[test]
    fn pictures_grow_and_fade() {
        assert_eq!(hit_strength(0.1, 0.2, 0.8, 1.0), 0.5);
        assert_eq!(hit_strength(0.5, 0.2, 0.8, 0.5), 0.5);
        assert_eq!(hit_strength(1.0, 0.2, 0.8, 1.0), 0.01);
        assert_eq!(drink_strength(0.0), 0.01);
        assert_eq!(drink_strength(0.2), 0.75);
        assert_eq!(pulse_target(0.6, 0.6), 0.3);
        assert_eq!(pulse_target(0.3, 0.3), 0.6);
        assert_eq!(pulse_target(0.4, 0.3), 0.3);
    }

    #[test]
    fn drinking_ends_where_it_began() {
        let (way, distance) = drink_way(Vec3::ZERO, Vec3::new(0.0, 0.0, 2.3));
        assert_eq!((way, distance), (Vec3::new(0.0, 0.0, 1.0), 2.0));
        let mut d = Drinking { to: Vec3::ZERO, now: Vec3::ZERO };
        let mut halfway = AHEAD;
        drink_view(&mut halfway, &mut d, way, distance, 3.0, 0.5, 0.0, || 0.0);
        assert_eq!(halfway.place, Vec3::new(1.0, 2.0, 4.0));
        let mut end = AHEAD;
        drink_view(&mut end, &mut d, way, distance, 1.0, 0.0, 0.0, || 0.0);
        assert_eq!(end, AHEAD);
    }
}

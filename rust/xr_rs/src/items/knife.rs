//! What Rust holds of a knife (`CWeaponKnife`): its two attacks, the one that goes on now, and who is looked at. What is
//! right ahead is hit with all strength. If nothing is, everybody close to the end of the swing is looked at, bone by bone,
//! and what is nearest to the cut is hit, each time more weakly.

use crate::collide_form::{Element, Solid};
use crate::math::{Cylinder, Matrix, Obb, Sphere, Vec3};
use crate::mutants::settings::needed;
use crate::shooting::powers;
use crate::weather_config::Section;

use super::numbers::without_quotes;

/// `XrRsKnifeAttack`: what the config says of one, and scripts may change.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attack {
    /// The same for every difficulty
    pub power: f32,
    pub critical_power: f32,
    pub impulse: f32,
    /// `ALife::EHitType`
    pub hit_type: i32,
    pub cut: Cut,
}

/// `XrRsKnifeCut`: where an attack goes, and whom it may hit.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    /// As far as this somebody right ahead is hit, and that far ahead the swing ends.
    pub reach: f32,
    /// To which side, as the player sees it
    pub dir: Vec3,
    /// Around the end of the swing
    pub radius: f32,
    /// At most that many bones,
    pub hits: u32,
    /// and that many of one victim. 0 is no limit.
    pub per_victim: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head {
    pub attacks: [Attack; 2],
    /// The attack of now: what it does, since its state began,
    pub power: f32,
    pub impulse: f32,
    pub hit_type: i32,
    /// and where, since the moment it cuts
    pub cut: Cut,
    /// How much of its strength is left after each hit of a swing
    pub weaker_by: f32,
    pub mark_size: f32,
}

/// A bone near the cut
struct Seen {
    victim: u16,
    solid: Solid,
    center: Vec3,
    distance: f32,
}

/// `XrRsKnifeShot`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub dir: Vec3,
    pub strength: f32,
}

pub struct Knife {
    pub head: Head,
    /// The end of the swing
    ball: Sphere,
    /// What it is made of
    pub material: u16,
    seen: Vec<Seen>,
    shots: Vec<Shot>,
}

/// Around the end of a swing, whoever is farther away than this is not looked at.
const AROUND: f32 = 2.0;

impl Knife {
    pub fn new() -> Knife {
        let cut = Cut { reach: 1.0, dir: Vec3::new(0.0, 0.0, 1.0), radius: 1.0, hits: 0, per_victim: 0 };
        let attack = Attack { power: 0.0, critical_power: 0.0, impulse: 0.0, hit_type: 0, cut };
        let head = Head { attacks: [attack; 2], power: 0.0, impulse: 0.0, hit_type: 0, cut, weaker_by: 0.0, mark_size: 0.0 };
        Knife { head, ball: Sphere { p: Vec3::ZERO, r: 0.0 }, material: u16::MAX, seen: Vec::new(), shots: Vec::new() }
    }

    /// `Load`
    pub fn read(&mut self, from: &Section) {
        let h = &mut self.head;
        h.mark_size = needed(from, c"wm_size");
        let [first, second] = &mut h.attacks;
        for (cut, dir) in [(&mut first.cut, c"splash1_direction"), (&mut second.cut, c"splash2_direction")] {
            let [x, y, z] = needed(from, dir);
            cut.dir = Vec3::new(x, y, z);
        }
        first.cut.reach = needed(from, c"spash1_dist");
        second.cut.reach = needed(from, c"spash2_dist");
        first.cut.radius = needed(from, c"spash1_radius");
        second.cut.radius = needed(from, c"spash2_radius");
        first.cut.hits = needed(from, c"splash1_hits_count");
        first.cut.per_victim = needed(from, c"splash1_pervictim_hcount");
        second.cut.hits = needed(from, c"splash2_hits_count");
        h.weaker_by = needed(from, c"splash_hit_divide_factor");
    }

    /// `LoadFireParams`: the first attack does what is said of every weapon.
    pub fn read_shots(&mut self, from: &Section, power: f32, critical_power: f32, impulse: f32) {
        let power_of = |key| powers(without_quotes(from.ask_text(key, true).unwrap_or_default()).to_bytes())[3];
        let [first, second] = &mut self.head.attacks;
        (first.power, first.critical_power, first.impulse) = (power, critical_power, impulse);
        second.power = power_of(c"hit_power_2");
        second.critical_power = power_of(c"hit_power_critical_2");
        second.impulse = needed(from, c"hit_impulse_2");
    }

    /// `OnStateSwitch`: an attack begins.
    pub fn swings(&mut self, second: bool) {
        let h = &mut self.head;
        let a = &h.attacks[second as usize];
        (h.power, h.impulse, h.hit_type) = (a.power, a.impulse, a.hit_type);
    }

    /// `OnMotionMark`: it cuts. How far it goes in all
    pub fn cuts(&mut self, second: bool) -> f32 {
        let h = &mut self.head;
        h.cut = h.attacks[second as usize].cut;
        h.cut.reach + h.cut.radius
    }

    /// The two are told apart by what they do, not by which it is. Kept.
    fn does_as(&self, attack: usize) -> bool {
        self.head.hit_type == self.head.attacks[attack].hit_type
    }

    /// `KnifeStrike`: how much stronger a hit straight ahead is
    pub fn straight(&self) -> f32 {
        let [first, second] = &self.head.attacks;
        (if self.does_as(0) { first.cut.per_victim } else { second.cut.hits }) as f32
    }

    /// `SelectBestHitVictim`: where the swing ends for somebody who looks like that, and how far around it counts
    pub fn aims(&mut self, view: &Matrix, from: Vec3) -> Sphere {
        self.seen.clear();
        self.shots.clear();
        let cut = &mut self.head.cut;
        cut.dir = view.transform_dir(cut.dir);
        self.ball = Sphere { p: from.mad(cut.dir, cut.reach), r: cut.radius };
        self.ball
    }

    /// `victim_filter` and `best_victim_selector`: who of those with these centers may be hit. The second attack takes
    /// only the nearest one.
    pub fn choose(&self, centers: &[Vec3], is_hit: &mut [bool]) {
        let mut nearest: Option<(usize, f32)> = None;
        for (i, (center, is_hit)) in centers.iter().zip(is_hit.iter_mut()).enumerate() {
            let distance = center.sub(self.ball.p).magnitude();
            let is_far = distance > AROUND;
            *is_hit = !is_far;
            if !is_far && nearest.is_none_or(|(_, other)| other > distance) {
                nearest = Some((i, distance));
            }
        }
        if self.does_as(1) {
            is_hit.fill(false);
            if let Some((i, _)) = nearest {
                is_hit[i] = true;
            }
        }
    }

    /// `fill_shapes_list`: the bones of a victim. The first attack goes from side to side, so only the height counts, and
    /// the second one goes down. The distance is a square, and it is compared with one that is none. Kept.
    pub fn sees(&mut self, victim: u16, bones: &[Element]) {
        let (only, near) =
            if self.does_as(0) { (Vec3::new(0.0, 1.0, 0.0), 0.2) } else { (Vec3::new(1.0, 0.0, 0.0), 0.1) };
        let end = self.ball.p.mul_v(only);
        for bone in bones {
            let (Some(solid), Some(center)) = (bone.solid(), bone.center()) else { continue };
            let distance = center.mul_v(only).distance_to_sqr(end);
            if distance < near {
                self.seen.push(Seen { victim, solid, center, distance });
            }
        }
    }

    /// `SelectHitsToShot` and `fill_shots_list`: how many hits there are. The first one has all the strength.
    pub fn strikes(&mut self, from: Vec3) -> usize {
        let Head { cut, weaker_by, .. } = self.head;
        self.seen.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        let mut hits: Vec<(u16, u32)> = Vec::new();
        let mut strength = 1.0;
        for bone in &self.seen {
            if self.shots.len() >= cut.hits as usize {
                break;
            }
            if !touches(&bone.solid, &self.ball) {
                continue;
            }
            let i = hits.iter().position(|h| h.0 == bone.victim).unwrap_or_else(|| {
                hits.push((bone.victim, 0));
                hits.len() - 1
            });
            if cut.per_victim != 0 && hits[i].1 >= cut.per_victim {
                continue;
            }
            hits[i].1 += 1;
            self.shots.push(Shot { dir: bone.center.sub(from).normalize(), strength });
            strength *= weaker_by;
        }
        self.shots.len()
    }

    pub fn shot(&self, index: usize) -> Option<Shot> {
        self.shots.get(index).copied()
    }
}

impl Default for Knife {
    fn default() -> Knife {
        Knife::new()
    }
}

fn sqr(x: f32) -> f32 {
    x * x
}

/// `intersect`: whether the ball at the end of a swing touches a bone.
fn touches(bone: &Solid, ball: &Sphere) -> bool {
    match bone {
        Solid::Box { to_box, half_size } => touches_box(to_box, *half_size, ball),
        Solid::Sphere(s) => s.p.distance_to_sqr(ball.p) < sqr(s.r + ball.r),
        Solid::Cylinder(c) => touches_cylinder(c, ball),
    }
}

/// The box grows by the ball. At its corners that is too much, and kept.
fn touches_box(to_box: &Matrix, half_size: Vec3, ball: &Sphere) -> bool {
    let Some(place) = to_box.try_invert() else { return false };
    let grown = Obb { halfsize: half_size.add(Vec3::splat(ball.r)), ..Obb::UNIT }.with_xform(&place);
    let at = grown.xform_full().invert().transform_tiny(ball.p);
    [at.x, at.y, at.z].iter().all(|x| (-1.0..=1.0).contains(x))
}

fn touches_cylinder(c: &Cylinder, ball: &Sphere) -> bool {
    let to_ball = ball.p.sub(c.center);
    let along = to_ball.dot(c.direction);
    let half = c.height / 2.0;
    if along.abs() > half + ball.r {
        return false;
    }
    let from_axis = to_ball.square_magnitude() - sqr(along);
    if from_axis > sqr(c.radius + ball.r) {
        return false;
    }
    if along.abs() <= half || from_axis <= sqr(c.radius) {
        return true;
    }
    // Only the edge of an end can still be touched: by the circle that the ball cuts out of its plane
    let out = c.direction.mul(if along >= 0.0 { 1.0 } else { -1.0 });
    let end = c.center.mad(out, half);
    let above = ball.p.sub(end).dot(out);
    let radius = (sqr(ball.r) - sqr(above)).sqrt();
    end.distance_to_sqr(ball.p.mad(out, -above)) <= sqr(c.radius + radius)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cylinder(at: Vec3) -> bool {
        let c = Cylinder { center: Vec3::ZERO, direction: Vec3::new(0.0, 1.0, 0.0), height: 2.0, radius: 0.5 };
        touches_cylinder(&c, &Sphere { p: at, r: 0.5 })
    }

    #[test]
    fn touches_bones() {
        assert!(cylinder(Vec3::new(0.9, 0.0, 0.0)) && !cylinder(Vec3::new(1.1, 0.0, 0.0)));
        assert!(cylinder(Vec3::new(0.0, 1.4, 0.0)) && !cylinder(Vec3::new(0.0, 1.6, 0.0)));
        // Past the edge of its end
        assert!(cylinder(Vec3::new(0.8, 1.3, 0.0)) && !cylinder(Vec3::new(0.9, 1.4, 0.0)));
        let ball = |x| Sphere { p: Vec3::new(x, 0.0, 0.0), r: 0.5 };
        let half = Vec3::new(0.5, 0.5, 0.5);
        assert!(touches_box(&Matrix::IDENTITY, half, &ball(0.9)) && !touches_box(&Matrix::IDENTITY, half, &ball(1.1)));
    }

    /// Swings from the origin, one meter ahead
    fn knife(second: bool) -> Knife {
        let mut k = Knife::new();
        k.head.attacks[1].hit_type = 1;
        k.head.weaker_by = 0.5;
        for a in &mut k.head.attacks {
            (a.cut.radius, a.cut.hits) = (0.5, 2);
        }
        k.swings(second);
        assert_eq!(k.cuts(second), 1.5);
        k.aims(&Matrix::IDENTITY, Vec3::ZERO);
        k
    }

    #[test]
    fn who_is_hit() {
        let centers = [Vec3::new(0.0, 0.0, 2.5), Vec3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 0.0, 9.0), Vec3::new(1.0, 0.0, 1.0)];
        let chosen = |second| {
            let mut is_hit = [false; 4];
            knife(second).choose(&centers, &mut is_hit);
            is_hit
        };
        assert_eq!(chosen(false), [true, true, false, true]);
        assert_eq!(chosen(true), [false, true, false, false]); // the first of two that are as near
    }

    #[test]
    fn hits_become_weaker() {
        let mut k = knife(false);
        let bone = |x, y| Seen {
            victim: 1,
            solid: Solid::Sphere(Sphere { p: Vec3::new(x, y, 1.0), r: 0.1 }),
            center: Vec3::new(x, y, 1.0),
            distance: y * y,
        };
        k.seen = vec![bone(0.0, 0.3), bone(0.0, 0.1), bone(3.0, 0.0), bone(0.0, 0.0)];
        assert_eq!(k.strikes(Vec3::ZERO), 2);
        assert_eq!(k.shot(0), Some(Shot { dir: Vec3::new(0.0, 0.0, 1.0), strength: 1.0 }));
        assert_eq!(k.shot(1).map(|s| s.strength), Some(0.5));
        assert_eq!(k.shot(2), None);
        let mut k = knife(false);
        k.head.cut.per_victim = 1;
        k.seen = vec![bone(0.0, 0.3), bone(0.0, 0.1)];
        assert_eq!(k.strikes(Vec3::ZERO), 1);
    }
}

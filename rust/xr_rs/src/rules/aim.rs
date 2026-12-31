//! How stalkers aim and when they shoot, from `aimers_*.cpp` and `ai_stalker_fire.cpp`.

use super::sight::Ask;
use super::Game;
use crate::game_settings::{g_ai_fire_make_sense_interval, g_ai_fire_max_height_diff, g_ai_fire_min_dist, g_ai_fire_range_extension};
use crate::math::random::{random_dir, Shared};
use crate::math::scalar::{clamp, is_zero, similar};
use crate::math::{crt, Matrix, Plane, Vec3, EPS, EPS_L, EPS_S, PI, PI_DIV_8};

/// Something short, instead of nothing, gets a direction.
fn not_nothing(v: Vec3) -> Vec3 {
    if v.magnitude() < EPS_L {
        Vec3::new(0.0, 0.0, EPS_L)
    } else {
        v
    }
}

/// The angle between two directions, as sine and cosine, and the axis. The sine is at least 0.
fn axis_between(from: Vec3, to: Vec3) -> (Vec3, f32) {
    let axis = from.cross(to);
    (axis, clamp(axis.magnitude(), -1.0, 1.0))
}

/// The rotation from one direction to the other, if they are not on one line.
fn rotation_between(from: Vec3, to: Vec3) -> Option<Matrix> {
    let (axis, sin) = axis_between(from, to);
    (!is_zero(sin, EPS_S)).then(|| {
        let cos = clamp(from.dot(to), -1.0, 1.0);
        Matrix::from_axis_angle(axis.div(sin), crt::atan2f(sin, cos))
    })
}

/// `base::aim_at_position`: how a bone has to turn so that something it carries points at `target`.
pub fn aim_at(target: Vec3, bone: Vec3, object: Vec3, object_direction: Vec3) -> Matrix {
    let object_direction = object_direction.normalize();
    // The point of the line of fire that is closest to the bone. It stays on a sphere around it.
    let closest = object.mad(object_direction, bone.sub(object).dot(object_direction));
    let to_closest = not_nothing(closest.sub(bone));
    let radius_sqr = to_closest.square_magnitude();

    let to_target = not_nothing(target.sub(bone));
    let per_length = 1.0 / to_target.magnitude();
    let to_target = to_target.mul(per_length);

    // The lines through the target that touch the sphere do so in a circle.
    let to_circle = radius_sqr * per_length;
    let circle = bone.mad(to_target, to_circle);
    let projection = Plane::from_point_normal(circle, to_target).project(closest);
    let outwards = not_nothing(projection.sub(circle)).normalize();
    let circle_radius_sqr = radius_sqr - to_circle * to_circle;
    let circle_radius = if circle_radius_sqr < 0.0 { 0.0 } else { circle_radius_sqr }.sqrt();
    let touching = circle.mad(outwards, circle_radius);

    let current = to_closest.normalize();
    let wanted = not_nothing(touching.sub(bone)).normalize();
    let half_turn = |cos: f32| if cos > 0.0 { 0.0 } else { PI };

    let onto_the_line = rotation_between(current, wanted).unwrap_or_else(|| {
        let cos = clamp(current.dot(wanted), -1.0, 1.0);
        if similar(cos.abs(), 0.0, EPS) {
            return Matrix::IDENTITY;
        }
        let (axis, sin) = axis_between(current, to_target);
        let axis = if is_zero(sin, EPS_S) { Vec3::new(0.0, 0.0, 1.0) } else { axis.div(sin) };
        Matrix::from_axis_angle(axis, half_turn(cos))
    });

    let new_direction = not_nothing(target.sub(touching)).normalize();
    let old_direction = onto_the_line.transform_dir(object_direction);
    let along_the_line = rotation_between(old_direction, new_direction).unwrap_or_else(|| {
        let cos = clamp(current.dot(wanted), -1.0, 1.0);
        if similar(cos.abs(), 0.0, EPS) {
            Matrix::IDENTITY
        } else {
            Matrix::from_axis_angle(wanted, half_turn(cos))
        }
    });
    along_the_line.mul_43(&onto_the_line)
}

/// How a weapon is held, and where the bones are.
#[repr(C)]
pub struct WeaponPose {
    pub start: Matrix,
    /// The hands before `start`.
    pub left: Matrix,
    pub right: Matrix,
    /// From the config of the weapon, in degrees.
    pub position: Vec3,
    pub orientation: Vec3,
    pub fire_point: Vec3,
    pub bone: Vec3,
    pub target: Vec3,
}

/// `weapon::compute_bone`
pub fn aim_weapon(pose: &WeaponPose) -> Matrix {
    let angles = pose.orientation.mul(PI / 180.0);
    let offset = Matrix { c: pose.position, ..Matrix::from_hpb(angles.x, angles.y, angles.z) };

    let between = pose.left.c.sub(pose.right.c);
    let length = between.magnitude();
    let forward = if is_zero(length, EPS_S) { Vec3::new(0.0, 0.0, 1.0) } else { between.div(length) };
    let right = pose.right.j.cross(forward);
    let up = forward.cross(right).normalize();
    let hands = pose.start.mul_43(&Matrix::from_axes(right, up, forward, pose.right.c));

    let weapon = hands.mul(&offset);
    let muzzle = weapon.transform_tiny(pose.fire_point);
    let direction = weapon.transform_dir(Vec3::new(0.0, 0.0, 1.0));
    to_local(&pose.start, &aim_at(pose.target, pose.bone, muzzle, direction))
}

/// A rotation of the world as one of the bones before `start`.
pub fn to_local(start: &Matrix, rotation: &Matrix) -> Matrix {
    start.invert().mul_43(rotation).mul_43(start)
}

/// Only a part of a rotation, because the next bones turn too.
pub fn part_of(rotation: &Matrix, part: f32) -> Matrix {
    Matrix::from_xyz(rotation.xyz().mul(part))
}

/// What a shot has met so far, `ray_query_param`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Shot {
    /// How much of it is left.
    pub power: f32,
    pub distance: f32,
    pub hits_enemy: u32,
    pub hits_member: u32,
    pub goes_on: u32,
}

/// `ray_query_callback`: `lets_through` of the shot gets through what it meets at `range`.
pub fn meet(shot: &mut Shot, threshold: f32, lets_through: f32, range: f32, is_somebody: bool, game: Game<Ask>) {
    shot.power *= lets_through;
    shot.goes_on = (!is_somebody && shot.power > threshold) as u32;
    if shot.goes_on != 0 {
        return;
    }
    if is_somebody {
        if game.is(Ask::IsEnemy) {
            shot.hits_enemy = 1;
        } else {
            shot.hits_member = 1;
        }
    }
    shot.distance = range;
}

/// `can_kill_entity_from`: who could be hit in the direction of `yaw` and `pitch`, or by missing a
/// bit. Being able to hit an enemy only to the left or right does not count.
pub fn look_who_is_there(direction: Vec3, game: Game<Ask>) {
    const ASIDE: f32 = PI_DIV_8 * 0.125;
    const ENEMY: u32 = 1;
    const MEMBER: u32 = 2;
    if game.number(Ask::ShootAhead) == ENEMY | MEMBER {
        return;
    }
    let (yaw, pitch) = direction.hp();
    let shoot = |yaw: f32, pitch: f32| game.ask(Ask::Shoot, yaw.to_bits(), pitch.to_bits());
    if shoot(yaw, pitch - ASIDE) == ENEMY | MEMBER {
        return;
    }
    let found = shoot(yaw, pitch + ASIDE);
    if found & MEMBER != 0 {
        return;
    }
    for yaw in [yaw - ASIDE, yaw + ASIDE] {
        let now = shoot(yaw, pitch);
        game.act(Ask::SetCanKillEnemy, found & ENEMY);
        if now & MEMBER != 0 {
            return;
        }
    }
}

#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FireSense {
    No,
    Yes,
    /// Only with an automatic weapon: he knew not long ago that the enemy was there.
    IfAutomatic,
}

/// `fire_make_sense`: `reach` is how far a shot goes, `seen` when he saw the enemy last, -1 if never.
pub fn does_fire_make_sense(
    position: Vec3,
    enemy: Vec3,
    now: u32,
    reach: f32,
    is_visible: impl FnOnce() -> bool,
    seen: impl FnOnce() -> u32,
) -> FireSense {
    if reach + g_ai_fire_range_extension.get() < position.distance_to(enemy)
        || (position.y - enemy.y).abs() > g_ai_fire_max_height_diff.get()
        || reach < g_ai_fire_min_dist.get()
    {
        return FireSense::No;
    }
    if is_visible() {
        return FireSense::Yes;
    }
    let seen = seen();
    if seen != u32::MAX && now <= seen.wrapping_add(g_ai_fire_make_sense_interval.get()) {
        FireSense::IfAutomatic
    } else {
        FireSense::No
    }
}

/// Of the types of weapons that `ef_weapon_type` knows
pub fn is_automatic(weapon_type: u32) -> bool {
    matches!(weapon_type, 6 | 7 | 8 | 10)
}

/// How somebody stands who may shoot
#[derive(Clone, Copy)]
pub struct Stance {
    pub is_crouching: bool,
    pub stands_still: bool,
    /// Or he goes in
    pub is_in_smart_cover: bool,
}

/// `zoom_state`: does the stalker look through the sights of what he holds?
pub fn uses_sights(stance: Stance, has_arrived: bool, hands_do: u32) -> bool {
    // `ObjectHandlerSpace::EWorldOperators`: aiming 10 and 11, reloading 14 to 17, which is there so
    // that the view does not change, firing 18, waiting between shots 23 and 24, ready 25 and 26
    (stance.stands_still || stance.is_crouching || has_arrived) && matches!(hands_do, 10 | 11 | 14..=18 | 23..=26)
}

/// Where a shot starts and goes, for [`line_of_fire`]
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Line {
    /// There is nothing to shoot with.
    Nothing,
    /// As a grenade is thrown.
    Throw,
    /// From the eyes.
    Eyes,
    /// As the weapon points.
    Weapon,
    /// From in front of the body, where the head turns.
    Walking,
}

/// Who may shoot, and with what
#[repr(C)]
pub struct Shooter {
    pub(crate) has_thing: bool,
    pub(crate) has_weapon: bool,
    pub(crate) has_missile: bool,
    pub(crate) is_alive: bool,
    /// Does a script or an animation of the whole body move the hands?
    pub(crate) is_animated: bool,
    pub(crate) is_sniper: bool,
}

/// `g_fireParams`: where a shot starts, and whether it goes exactly where the head should look.
pub fn line_of_fire(stance: Stance, by: &Shooter) -> (Line, bool) {
    match by {
        Shooter { has_thing: false, .. } => (Line::Nothing, false),
        Shooter { has_weapon: false, has_missile: true, .. } => (Line::Throw, false),
        Shooter { has_weapon: false, .. } => (Line::Eyes, false),
        Shooter { is_alive: false, .. } => (Line::Weapon, false),
        Shooter { is_animated: true, .. } => (Line::Weapon, by.is_sniper),
        _ if stance.is_crouching || stance.stands_still => (Line::Eyes, by.is_sniper),
        _ => (Line::Walking, by.is_sniper),
    }
}

/// `compute_throw_miss`: a place around `target` that can be reached, if there is one.
pub fn miss(target: Vec3, random: &Shared, can_reach: impl Fn(Vec3) -> bool) -> Vec3 {
    let radius = random.rand_f_range(2.0, 5.0);
    let mut places = (0..6).map(|_| target.mad(random_dir(random), radius));
    places.find(|&place| can_reach(place)).unwrap_or(target)
}

/// `critical_wound_external_conditions_suitable`: can the stalker show that the hit hurt badly? Only with a pistol, an
/// automatic weapon or a rifle.
pub fn can_show_wound(stance: Stance, animation_slot: u32) -> bool {
    !stance.is_crouching && !stance.is_in_smart_cover && matches!(animation_slot, 1..=3)
}

/// `can_cry_enemy_is_wounded`
pub fn can_cry(game: Game<Ask>) -> bool {
    game.is(Ask::IsReady)
        && game.is(Ask::IsFighting)
        && game.is(Ask::IsInGroup)
        // `StalkerDecisionSpace::EWorldOperators`: getting ready 17 and 18, killing 19, 29 and 37,
        // cover 21 to 23, distance 24, going around 25, searching 26, grenades 39, low cover 45,
        // smart cover 46
        && matches!(game.number(Ask::FightAction), 17..=19 | 21..=26 | 29 | 37 | 39 | 45 | 46)
}

/// What a bullet is up against, `CAI_Stalker::Hit`
#[repr(C)]
pub struct Armor {
    pub piercing: f32,
    /// Of the bone.
    pub armor: f32,
    pub piercing_scale: f32,
    /// What always gets through.
    pub least: f32,
}

/// How much of the power of a bullet gets through.
pub fn through_armor(power: f32, a: &Armor) -> f32 {
    if is_zero(a.armor, EPS) {
        power
    } else if a.piercing > a.armor {
        power * clamp((a.piercing - a.armor) / (a.piercing * a.piercing_scale), a.least, 1.0)
    } else {
        power * a.least
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_bone_carries_points_at_the_target() {
        let (target, bone) = (Vec3::new(10.0, 3.0, 20.0), Vec3::new(0.0, 1.2, 0.0));
        let (muzzle, direction) = (Vec3::new(0.2, 1.5, 0.6), Vec3::new(0.1, 0.0, 1.0));
        let turn = aim_at(target, bone, muzzle, direction);
        let muzzle = turn.transform_dir(muzzle.sub(bone)).add(bone);
        let direction = turn.transform_dir(direction).normalize();
        let way = target.sub(muzzle);
        let miss = target.sub(muzzle.mad(direction, way.dot(direction))).magnitude();
        assert!(miss < 0.001, "{miss}");
    }

    #[test]
    fn half_of_a_turn() {
        let half = part_of(&Matrix::rotate_y(1.0), 0.5);
        assert!((half.xyz().y.abs() - 0.5).abs() < 0.0001);
    }

    #[test]
    fn armor() {
        let a = |piercing| Armor { piercing, armor: 0.2, piercing_scale: 1.0, least: 0.1 };
        assert_eq!(through_armor(2.0, &a(0.4)), 1.0);
        assert_eq!(through_armor(2.0, &a(0.1)), 0.2);
        assert_eq!(through_armor(2.0, &Armor { armor: 0.0, ..a(0.1) }), 2.0);
    }

    #[test]
    fn a_friend_to_the_left_ends_the_search() {
        let shots = std::cell::Cell::new(0);
        let game = |what: Ask, _: u32, _: u32| match what {
            Ask::Shoot | Ask::ShootAhead => {
                shots.set(shots.get() + 1);
                if shots.get() < 4 { 1 } else { 3 }
            }
            _ => 0,
        };
        look_who_is_there(Vec3::new(0.0, 0.0, 1.0), Game(&game));
        assert_eq!(shots.get(), 4);
    }
}

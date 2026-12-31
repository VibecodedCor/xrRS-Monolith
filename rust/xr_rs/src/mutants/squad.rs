//! How a squad of mutants surrounds an enemy, and how it follows its leader.
//!
//! Port of a part of
//! `ai_monster_squad_attack.cpp`, `ai_monster_squad_rest.cpp` and `basemonster/base_monster.cpp`, bit
//! for bit.

// The comparisons are written the way C++ has them: that decides what NaN does.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::math::angle::normalize_signed;
use crate::math::scalar::similar;
use crate::math::{Vec3, PI, PI_MUL_2};

/// `SPlace`: of a member of a squad, or its direction.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub member: u32,
    pub at: Vec3,
}

/// The members, those with the largest number first.
///
/// `std::sort` puts up to 32 in order by insertion, which keeps the order of equal ones, and so does
/// this for any length.
fn largest_first(members: &[Vec3], number: impl Fn(Vec3) -> f32) -> Vec<Place> {
    let mut sorted: Vec<(f32, Place)> = Vec::with_capacity(members.len());
    for (i, &at) in members.iter().enumerate() {
        let n = number(at);
        // Compared with the first one before all others: with NaN in the list it matters.
        let to = match sorted.first() {
            Some(first) if n > first.0 => 0,
            _ => sorted.iter().rposition(|other| !(n > other.0)).map_or(0, |i| i + 1),
        };
        sorted.insert(to, (n, Place { member: i as u32, at }));
    }
    sorted.into_iter().map(|(_, place)| place).collect()
}

pub fn farthest_first(members: &[Vec3], from: Vec3) -> Vec<Place> {
    largest_first(members, |at| at.distance_to(from))
}

/// `Attack_AssignTargetDir`: the nearest one comes from where it is, the farthest from behind the
/// enemy, and the others from between, each on the side where it is if there is still room.
pub fn surround(members: &[Vec3], enemy: Vec3) -> Vec<Place> {
    let sorted = farthest_first(members, enemy);
    let Some((&first, others)) = sorted.split_last() else { return Vec::new() };
    let step = PI_MUL_2 / members.len() as f32;
    let (heading, pitch) = enemy.sub(first.at).hp();
    let from = |who: Place, yaw: f32| Place { at: Vec3::from_hp(heading + yaw, pitch), ..who };

    let mut lines = vec![from(first, 0.0)];
    if let Some((&last, others)) = others.split_first() {
        lines.push(from(last, PI));
        let has_room = |yaw: f32| yaw < PI && !similar(yaw, PI, PI / 60.0);
        let (mut right, mut left) = (step, step);
        for &who in others.iter().rev() {
            let is_right = normalize_signed(enemy.sub(who.at).h() - heading) > 0.0;
            if if is_right { has_room(right) } else { !has_room(left) } {
                lines.push(from(who, right));
                right += step;
            } else {
                lines.push(from(who, -left));
                left += step;
            }
        }
    }
    lines
}

/// `SLeader`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Leader {
    pub place: Vec3,
    pub dir: Vec3,
    pub(super) right: Vec3,
}

/// `SScatter`: away from the middle of a side.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Scatter {
    pub(super) dir: Vec3,
    pub(super) distance: f32,
}

/// `Idle_AssignAction`: in turn, one goes ahead of the leader, one behind it, one to the left and one
/// to the right of it, each time the nearest one.
pub fn follow(members: &[Vec3], scatter: &[Scatter], leader: &Leader) -> Vec<Place> {
    let middles = [leader.dir, leader.dir.neg(), leader.right.neg(), leader.right].map(|dir| leader.place.mad(dir, 20.0));
    let mut sides = middles.map(|middle| largest_first(members, |at| at.distance_to_sqr(middle)));
    let mut places = Vec::with_capacity(members.len());
    for (i, away) in scatter.iter().enumerate() {
        let side = i % 4;
        let Some(who) = sides[side].pop() else { break };
        for (other, list) in sides.iter_mut().enumerate() {
            if other != side {
                if let Some(at) = list.iter().position(|p| p.member == who.member) {
                    list.swap_remove(at);
                }
            }
        }
        places.push(Place { at: middles[side].mad(away.dir, away.distance), ..who });
    }
    places
}

/// The middle of `update_pos_by_grouping_behaviour`: where it gets to, at most half a centimetre at once
pub fn push(place: Vec3, force: Vec3, time: u32) -> Option<Vec3> {
    let way = force.mul(0.001 * time as f32);
    let length = way.magnitude();
    if length < 0.000_001 {
        return None;
    }
    let way = if length > 0.005 { way.set_length(0.005) } else { way };
    Some(place.add(way))
}

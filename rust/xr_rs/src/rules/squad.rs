//! What a squad agrees on, from `agent_enemy_manager.cpp`, `agent_corpse_manager.cpp`,
//! `agent_explosive_manager.cpp`, `agent_location_manager.cpp` and `agent_member_manager.cpp`: who
//! takes which enemy, who looks after a corpse or a grenade, and which cover is free.
//!
//! Members are bits in a mask, by their place in the squad. "In combat" are those who fight at the
//! moment.

use super::{questions, Game};
use crate::math::scalar::similar;
use crate::math::{Vec3, EPS, EPS_L};

questions! {
    /// What these rules ask of the game.
    pub enum Ask {
        /// (enemy, member) How likely the enemy is to win, the bits of a float. An enemy is named by
        /// [`Enemy::who`].
        EnemyWins,
        /// (member, enemy) How likely the member is to win.
        MemberWins,
        /// (member, enemy)
        Sees,
        /// (member, enemy) Was it the last who hit the member?
        WasHitBy,
        /// (member, thing) Does the member see the corpse or the grenade?
        SeesThing,
    }
}

/// An enemy of a squad: `CMemberEnemy`.
#[derive(Clone, Copy, Debug)]
pub struct Enemy {
    /// Who knows about it.
    pub known_by: u64,
    /// Who takes it.
    pub taken_by: u64,
    pub position: Vec3,
    /// How likely it is to win.
    pub chance: f32,
    /// What the game knows it by.
    pub who: u32,
    /// Does it lie on the ground?
    pub is_wounded: bool,
}

/// A member of a squad: `CMemberOrder`.
#[derive(Clone, Copy, Debug)]
pub struct Member {
    pub position: Vec3,
    /// How likely it is to win against the enemy it takes. 1 as long as it has none.
    pub chance: f32,
    /// Its enemy, by the place in the list.
    pub enemy: u32,
    pub is_done: bool,
    pub in_combat: bool,
}

/// The members of a mask, the first one first.
fn members_of(mask: u64) -> impl Iterator<Item = usize> {
    std::iter::successors(Some(mask), |rest| Some(rest & rest.wrapping_sub(1)))
        .take_while(|&rest| rest != 0)
        .map(|rest| rest.trailing_zeros() as usize)
}

/// From `fill_enemies`: the squad leaves the wounded alone while others stand. Returns how many
/// enemies are left at the beginning of the list, and whether only wounded ones are.
pub fn leave_wounded(enemies: &mut [Enemy]) -> (usize, bool) {
    if enemies.iter().all(|enemy| enemy.is_wounded) {
        return (enemies.len(), true);
    }
    let mut kept = 0;
    for i in 0..enemies.len() {
        if !enemies[i].is_wounded {
            enemies[kept] = enemies[i];
            kept += 1;
        }
    }
    (kept, false)
}

/// `compute_enemy_danger`, `assign_enemies` and `permutate_enemies`: who takes which enemy.
pub fn share_enemies(enemies: &mut [Enemy], members: &mut [Member], game: Game<Ask>) {
    rate(enemies, members, game);
    assign(enemies, members, game);
    exchange(enemies, members, game);
    take_what_is_near(enemies, members, game);
}

/// The most dangerous enemy first.
fn rate(enemies: &mut [Enemy], members: &[Member], game: Game<Ask>) {
    for enemy in enemies.iter_mut() {
        let mut best = -1.0;
        for (i, _) in members.iter().enumerate().filter(|(_, member)| member.in_combat) {
            let value = game.float_of(Ask::EnemyWins, enemy.who, i as u32);
            if value > best {
                best = value;
            }
        }
        enemy.chance = best;
    }
    // Enemies with equal chances stay in their order
    for i in 1..enemies.len() {
        let mut at = i;
        while at > 0 && enemies[at].chance > enemies[at - 1].chance {
            enemies.swap(at, at - 1);
            at -= 1;
        }
    }
}

/// The enemy that is the most dangerous gets the member that is the best against it, again and again,
/// until nobody is left.
fn assign(enemies: &mut [Enemy], members: &mut [Member], game: Game<Ask>) {
    loop {
        let found = enemies.iter().enumerate().find_map(|(at, enemy)| {
            let (mut best, mut chosen) = (-1.0, None);
            for i in members_of(enemy.known_by) {
                if !similar(members[i].chance, 1.0, EPS) {
                    continue;
                }
                let value = game.float_of(Ask::MemberWins, i as u32, enemy.who);
                if value > best {
                    (best, chosen) = (value, Some(i));
                }
            }
            chosen.map(|i| (at, i, best))
        });
        let Some((at, i, chance)) = found else { return };
        enemies[at].taken_by |= 1 << i;
        members[i].chance = chance;
        enemies[at].chance *= 1.0 - chance;

        // As in the C++, this starts at the beginning, not at the enemy that has changed
        for at in 1..enemies.len() {
            if enemies[at].chance > enemies[at - 1].chance {
                enemies.swap(at, at - 1);
            } else {
                break;
            }
        }
    }
}

/// Members exchange enemies if one of them is nearer to that of the other, and both are as good
/// against either.
fn exchange(enemies: &mut [Enemy], members: &mut [Member], game: Game<Ask>) {
    for (i, member) in members.iter_mut().enumerate().filter(|(_, member)| member.in_combat) {
        let taken = enemies.iter().rposition(|enemy| enemy.taken_by >> i & 1 != 0);
        if let Some(at) = taken {
            member.enemy = at as u32;
        }
        member.is_done = taken.is_none();
    }
    loop {
        let mut changed = false;
        for i in 0..members.len() {
            if !members[i].in_combat || members[i].is_done {
                continue;
            }
            if let Some(other) = partner(enemies, members, i, game) {
                let (mine, his) = (members[i].enemy as usize, members[other].enemy as usize);
                enemies[mine].taken_by &= !(1 << i);
                enemies[his].taken_by &= !(1 << other);
                enemies[mine].taken_by |= 1 << other;
                enemies[his].taken_by |= 1 << i;
                (members[i].enemy, members[other].enemy) = (his as u32, mine as u32);
                changed = true;
            } else {
                members[i].is_done = true;
            }
        }
        if !changed {
            return;
        }
    }
}

/// With whom member `i` should exchange enemies.
fn partner(enemies: &[Enemy], members: &[Member], i: usize, game: Game<Ask>) -> Option<usize> {
    let me = &members[i];
    let mine = me.enemy as usize;
    let my_way = me.position.distance_to(enemies[mine].position);
    for (at, enemy) in enemies.iter().enumerate() {
        if at == mine || enemy.known_by >> i & 1 == 0 {
            continue;
        }
        let distance = me.position.distance_to(enemy.position);
        let takers = if distance < my_way { enemy.taken_by } else { 0 };
        for other in members_of(takers) {
            if enemies[mine].known_by >> other & 1 == 0 {
                continue;
            }
            if members[other].position.distance_to(enemy.position) <= distance {
                continue;
            }
            let mine_to_his = game.float_of(Ask::MemberWins, i as u32, enemies[members[other].enemy as usize].who);
            let his_to_mine = game.float_of(Ask::MemberWins, other as u32, enemies[mine].who);
            if similar(mine_to_his, members[other].chance, EPS) && similar(his_to_mine, me.chance, EPS) {
                return Some(other);
            }
        }
    }
    None
}

/// Everybody also takes the enemies that it sees and the one that hit it.
fn take_what_is_near(enemies: &mut [Enemy], members: &[Member], game: Game<Ask>) {
    for (i, _) in members.iter().enumerate().filter(|(_, member)| member.in_combat) {
        for enemy in enemies.iter_mut() {
            if game.about(Ask::Sees, i as u32, enemy.who) || game.about(Ask::WasHitBy, i as u32, enemy.who) {
                enemy.taken_by |= 1 << i;
            }
        }
    }
}

/// Who finishes a wounded enemy: a part of `m_wounded`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finisher {
    /// Their places in the lists.
    pub enemy: usize,
    pub member: usize,
}

/// So near a member has reached a wounded enemy.
const REACHED: f32 = 3.0;

/// `assign_wounded`, if all enemies left are wounded. `before` is who finished whom until now, of
/// those who are still there, and the result who does it from now on. Every enemy is taken by as few as possible.
pub fn share_wounded(enemies: &mut [Enemy], members: &[Member], before: &[Finisher]) -> Vec<Finisher> {
    let mut finishers: Vec<Finisher> = Vec::with_capacity(enemies.len());
    let mut assigned = 0u64;
    for finisher in before {
        let Finisher { enemy: at, member: i } = *finisher;
        if !members[i].in_combat
            || enemies[at].position.distance_to_sqr(members[i].position) > REACHED * REACHED
            || finishers.iter().any(|other| other.enemy == at)
        {
            continue;
        }
        finishers.push(*finisher);
        enemies[at].taken_by |= 1 << i;
        assigned |= 1 << i;
    }

    let fighting = members.iter().filter(|member| member.in_combat).count() as u32;
    let mut most = 0;
    while assigned.count_ones() < fighting {
        let mut nearest = None;
        let mut best = f32::MAX;
        for _ in 0..2 {
            for (at, enemy) in enemies.iter().enumerate().filter(|(_, enemy)| enemy.taken_by.count_ones() <= most) {
                for i in members_of(enemy.known_by & !assigned) {
                    let distance = members[i].position.distance_to_sqr(enemy.position);
                    if distance < best {
                        (best, nearest) = (distance, Some((at, i)));
                    }
                }
            }
            if nearest.is_some() {
                break;
            }
            most += 1;
        }
        // Somebody may fight who does not know of any of these
        let Some((at, i)) = nearest else { break };
        if !finishers.iter().any(|other| other.enemy == at) {
            finishers.push(Finisher { enemy: at, member: i });
        }
        enemies[at].taken_by |= 1 << i;
        assigned |= 1 << i;
    }
    finishers
}

/// A corpse or a grenade that somebody should react to.
#[derive(Clone, Copy, Debug)]
pub struct Thing {
    pub position: Vec3,
    /// Who does.
    pub member: Option<usize>,
}

/// Somebody who could react.
#[derive(Clone, Copy, Debug)]
pub struct Witness {
    pub position: Vec3,
    /// Does it already react to something?
    pub is_busy: bool,
}

/// `react_on_member_death` and `react_on_explosives`: who reacts to what.
pub fn react(things: &mut [Thing], members: &[Witness], game: Game<Ask>) {
    loop {
        // As in the C++, only the last member that is not busy tells whether to go on
        let mut changed = false;
        for (i, member) in members.iter().enumerate().filter(|(_, member)| !member.is_busy) {
            changed = false;
            let mut nearest = f32::MAX;
            let mut chosen = None;
            for (at, thing) in things.iter().enumerate() {
                if !game.about(Ask::SeesThing, i as u32, at as u32) {
                    continue;
                }
                let distance = thing.position.distance_to_sqr(member.position);
                if distance < nearest {
                    let other = thing.member.map(|other| members[other].position);
                    if other.is_some_and(|other| other.distance_to_sqr(thing.position) <= nearest) {
                        continue;
                    }
                    (nearest, chosen) = (distance, Some(at));
                }
            }
            if let Some(at) = chosen {
                things[at].member = Some(i);
                changed = true;
            }
        }
        if !changed {
            return;
        }
    }
}

/// Where a member is and where it has cover.
#[derive(Clone, Copy)]
pub struct Post {
    pub position: Vec3,
    pub cover: Option<Vec3>,
    pub in_combat: bool,
    /// Is it the one who asks?
    pub is_self: bool,
}

/// So far apart members should be.
const APART: f32 = 5.0;
/// Covers this near to an enemy are no good.
const TOO_NEAR: f32 = 3.0;

fn is_near(a: Vec3, b: Vec3, distance: f32) -> bool {
    a.distance_to_sqr(b) <= distance * distance
}

/// `suitable`: may a member who is at `position` take this cover? `enemies` is where the squad thinks
/// its enemies are, if that matters.
pub fn is_cover_free(
    position: Vec3,
    cover: Vec3,
    mut posts: impl Iterator<Item = Post>,
    mut enemies: impl Iterator<Item = Vec3>,
) -> bool {
    let is_taken = |post: Post| match post.cover {
        None => !post.in_combat && is_near(post.position, cover, APART),
        Some(other) => {
            is_near(other, cover, APART) && post.position.distance_to_sqr(other) <= position.distance_to_sqr(cover) + 2.0
        }
    };
    !posts.any(|post| !post.is_self && is_taken(post))
        && !enemies.any(|enemy| enemy.distance_to_sqr(cover) < TOO_NEAR * TOO_NEAR)
}

/// From `make_suitable`: does somebody have to give up its cover for this one?
pub fn is_cover_blocked(theirs: Vec3, cover: Vec3) -> bool {
    is_near(theirs, cover, APART)
}

/// `can_throw_grenade`, but for the time: is nobody there, and nobody's cover?
pub fn is_safe_to_throw(at: Vec3, mut posts: impl Iterator<Item = Post>) -> bool {
    !posts.any(|post| is_near(post.position, at, APART) || post.cover.is_some_and(|cover| is_near(cover, at, APART)))
}

/// A place to keep away from: `CDangerLocation`.
#[derive(Clone, Copy)]
pub struct DangerPlace {
    pub position: Vec3,
    pub time: u32,
    pub interval: u32,
    pub radius: f32,
}

/// `danger`: what a cover is worth, from 0 to 1, with these dangers.
pub fn safety(cover: Vec3, places: impl Iterator<Item = DangerPlace>, now: u32) -> f32 {
    places
        .filter(|place| now <= place.time.wrapping_add(place.interval))
        .filter(|place| 1.0 + place.position.distance_to(cover) <= place.radius)
        .fold(1.0, |result, place| result * (now.wrapping_sub(place.time) as f32 / place.interval as f32))
}

/// `location(position)`: is a place there already?
pub fn is_known_place(position: Vec3, known: Vec3) -> bool {
    known.similar(position, EPS_L)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enemy(who: u32, x: f32) -> Enemy {
        Enemy { known_by: 3, taken_by: 0, position: Vec3::new(x, 0.0, 0.0), chance: 1.0, who, is_wounded: false }
    }
    fn member(x: f32) -> Member {
        Member { position: Vec3::new(x, 0.0, 0.0), chance: 1.0, enemy: 0, is_done: false, in_combat: true }
    }

    #[test]
    fn everybody_takes_the_nearest() {
        let mut enemies = [enemy(0, 0.0), enemy(1, 100.0)];
        let mut members = [member(90.0), member(10.0)];
        let ask = |what: Ask, _: u32, _: u32| if matches!(what, Ask::EnemyWins | Ask::MemberWins) { 0.5f32.to_bits() } else { 0 };
        share_enemies(&mut enemies, &mut members, Game(&ask));
        assert_eq!(enemies.map(|e| (e.who, e.taken_by)), [(1, 1), (0, 2)]);
    }

    #[test]
    fn one_wounded_each() {
        let mut enemies = [enemy(0, 0.0), enemy(1, 100.0)];
        let finishers = share_wounded(&mut enemies, &[member(1.0), member(2.0)], &[]);
        assert_eq!(finishers, [Finisher { enemy: 0, member: 0 }, Finisher { enemy: 1, member: 1 }]);
        assert_eq!(enemies.map(|e| e.taken_by), [1, 2]);
    }
}

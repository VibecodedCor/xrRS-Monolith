//! Is a group strong enough for its enemies? Takes the place of `ai/ai_monsters_misc.cpp`.

use super::ratings::{judge, Rating};
use super::{crew, is_alive, mind_of, now, Place};
use crate::object::{Kind, Object};
use crate::rules::world::{self, Ask};
use crate::rules::Game;

/// `dwfChooseAction`: with which of the four chances his group wins, as far as it is near. 4: with none of them
pub fn choose(him: Object, place: Place, refresh_time: u32, chances: &[f32; 4], max_distance: f32) -> u32 {
    if chances[0].abs() < crate::math::EPS_S {
        return 0;
    }
    let crew = crew(place);
    let member = |i: u32| crew.members()[i as usize];
    let enemies = || {
        let (at, count) = mind_of(him).shown.enemies.shown();
        // SAFETY: the list of somebody who is there. Nobody is remembered or forgotten while his group counts.
        if count == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(at, count) } }
    };
    let answer = |what, a: u32, b: u32| {
        let here = judge().here();
        match what {
            Ask::MemberCount => {
                (here.item, here.enemy_item) = (None, None);
                crew.members().len() as u32
            }
            Ask::IsMemberThere => (is_alive(member(a)) && member(a).is_shown_to_ai()).into(),
            Ask::MemberAt => <[f32; 3]>::from(member(a).position())[b as usize].to_bits(),
            Ask::IsMemberStalker => member(a).is(Kind::Stalker).into(),
            // SAFETY: it is there as long as the group has stalkers.
            Ask::IsMemberFighting => unsafe { crew.stalkers().as_ref() }.is_some_and(|all| all.is_fighting(member(a).address())).into(),
            Ask::IsMemberMe => (member(a).id() == him.id()).into(),
            Ask::EnemyCount => enemies().len() as u32,
            Ask::ChooseMember => {
                here.him = Some(member(a)).filter(|member| member.is(Kind::EntityAlive));
                here.him.is_some_and(is_alive).into()
            }
            Ask::ChooseEnemy => {
                here.enemy = Object::new(enemies()[a as usize] as *mut _);
                here.enemy.is_some_and(is_alive).into()
            }
            Ask::Victory => judge().rate(Rating::VictoryProbability as u32).to_bits(),
            _ => 0,
        }
    };
    // SAFETY: only this changes it.
    let last = unsafe { &mut *crew.last.get() };
    world::choose(last, now(), refresh_time, chances, (him.position(), max_distance, him.is(Kind::Stalker)), Game(&answer))
}

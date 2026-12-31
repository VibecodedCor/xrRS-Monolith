//! Somebody comes into the world: how he stands, what the server knows of him, and where he goes first. The second half of
//! `CCustomMonster::net_Spawn`. 
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::living::Moment;
use crate::common_npc::Npc;
use crate::entities::fields::{ALifeCreatureAbstractFields, ALifeObjectFields, Entity, MovementFields};
use crate::entities::kinds::Kind;
use crate::navigation::movement::Whereabouts;
use crate::whole::everybody;
use core::ffi::c_void;

/// `NET_Latency`
const LATENCY: u32 = 50;
/// Nobody carries him.
const NOBODY: u16 = u16::MAX;

/// `has_ways`: there are cells for him to walk on. Returns the cell to go to first, or `u32::MAX`.
///
/// # Safety
/// He is there, and `record` is a `CSE_Abstract`.
pub(crate) unsafe fn comes(comer: &Npc, record: *mut c_void, has_ways: bool) -> u32 {
    let server_time = everybody().server_time();
    let known = Entity::new(record.cast());
    assert!(known.is(Kind::ALifeMonsterAbstract), "a creature whose record is not one of a creature");
    let of = known.of::<ALifeCreatureAbstractFields>();
    let (torso, health) = (of.torso, of.health);
    let (it, present, movement) = (comer.it, &*comer.present, &*comer.movement);

    present.opens_eyes();
    movement.faces(-torso[0], 0.0);
    (*comer.condition).health = health;
    if !(health > 0.0) {
        (*comer.being).dies_now();
    }

    let goal = if has_ways && (*known.address()).id_parent == NOBODY {
        let here = known.of::<ALifeObjectFields>().graph_id;
        let next = known.of::<MovementFields>().next_graph_id;
        movement.first_goal(&mut *it.stands_on().cast::<Whereabouts>(), here.into(), next.into())
    } else {
        u32::MAX
    };

    if it.is_local() {
        let time = server_time.wrapping_sub(LATENCY);
        let moment = Moment { time, model_yaw: -torso[0], yaw: -torso[0], pitch: 0.0, place: it.position(), ..Moment::default() };
        let moments = &mut (*comer.moments).0;
        moments.push_back(moment);
        moments.push_back(Moment { time: server_time, ..moment });
        it.show(true);
        it.enable(true);
    }
    present.note_place(it.position());
    goal
}

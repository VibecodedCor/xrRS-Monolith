//! What a script or the player orders for somebody of the offline world, from `alife_update_manager`.

use super::host::{Host, Need, Result};
use super::life::{Face, Life};
use super::switching;
use crate::math::Vec3;
use crate::navigation::engine::{Engine, GameQuery};
use crate::navigation::game_graph::GameGraph;

/// Where somebody goes.
#[derive(Clone, Copy)]
pub struct Spot {
    pub place: u16,
    pub vertex: u32,
    /// It may be the position of somebody who is moved himself, so it is read only when he takes it.
    pub position: *const Vec3,
}

/// No squad
const NONE: u32 = 0xffff;
/// Not somebody who could be in a squad
const NO_MONSTER: u32 = 1 << 16;

/// `CALifeUpdateManager::teleport_object`: goes offline and is there. An online squad goes as a whole.
///
/// # Safety
/// `life`, the objects in it and the position are valid.
pub unsafe fn teleport(life: *mut Life, id: u16, to: &Spot, host: Host) -> Result<()> {
    let face: Face = (*life).objects.face(id);
    if face.is_null() {
        return host.number(Need::NotThere, face, id as u32).map(|_| ());
    }
    let object = (*life).object(face);
    let squad = host.number(Need::Squad, face, 0)?;
    let has_squad = squad != NONE && squad != NO_MONSTER;
    if object.is_online() && has_squad && host.number(Need::IsSquadOnline, core::ptr::null_mut(), squad)? != 0 {
        let whole = (*life).objects.face(squad as u16);
        // Their numbers first: the squad changes on the way
        let mut members = Vec::new();
        for i in 0..host.number(Need::MemberCount, whole, 0)? {
            members.push(host.number(Need::Member, whole, i)? as u16);
        }
        teleport(life, squad as u16, to, host)?;
        for member in members {
            teleport(life, member, to, host)?;
        }
        return Ok(());
    }

    if object.is_online() {
        host.act(Need::SwitchOffline, face)?;
    }
    // Of a squad, only the squad itself is at a place
    if has_squad {
        object.set_place(to.place);
    } else {
        switching::change_place(life, face, object.place(), to.place, host)?;
    }
    object.set_vertex(to.vertex);
    object.set_position(*to.position);
    if squad != NO_MONSTER {
        host.act(Need::StayHere, face)?;
    }
    Ok(())
}

/// Where on a level somebody comes out who is at `from`: at the end of the shortest way, or if there is
/// none, at the nearest place. None if the level has no places.
pub fn place_on_level(graph: &GameGraph, from: u32, level: u8) -> (Option<u32>, bool) {
    let mut engine = Engine::new(graph.vertices().len() as u32);
    if engine.search_game(graph, from, GameQuery::Level(level as u32)) {
        return (engine.path.last().copied(), true);
    }
    let here = graph.vertex(from).game_point;
    let mut best = (None, f32::MAX);
    for (id, place) in graph.vertices().iter().enumerate().filter(|(_, place)| place.level_id() == level) {
        let distance = { place.game_point }.distance_to_sqr(here);
        if distance < best.1 {
            best = (Some(id as u32), distance);
        }
    }
    (best.0, false)
}

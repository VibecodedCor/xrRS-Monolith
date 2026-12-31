//! A pack that is one object until somebody sees it, from `alife_group_abstract`: only the section "flesh_group" still is one. Squads
//! are something else ([`super::squad`]).

use super::coming;
use super::host::{Host, Need, Result};
use super::life::{Face, Life};
use super::switching;
use crate::entities::fields::*;
use crate::entities::kinds::Kind;

/// The number of one of its members, if there are so many
unsafe fn member(life: *mut Life, face: Face, at: usize) -> Option<u16> {
    let group = (*life).entity((*life).object(face).id())?;
    group.of::<ALifeGroupAbstractFields>().members.all().get(at).copied()
}

/// Its members one after the other. They may change on the way.
unsafe fn each(life: *mut Life, face: Face, mut f: impl FnMut(usize, u16, Face) -> Result<()>) -> Result<()> {
    let mut at = 0;
    while let Some(id) = member(life, face, at) {
        let there = (*life).objects.face(id);
        if !there.is_null() {
            f(at, id, there)?;
        }
        at += 1;
    }
    Ok(())
}

/// `CSE_ALifeGroupAbstract::own_switch_online`: the members come, and the group itself is nowhere.
///
/// # Safety
/// `life` and the objects in it are valid, and `face` is a group. That goes for all functions here.
pub unsafe fn go_online(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let object = (*life).object(face);
    object.set_online(true);
    let Some(group) = (*life).entity(object.id()) else { return Ok(()) };
    each(life, face, |_, id, there| {
        let member = (*life).object(there);
        if group.of::<ALifeGroupAbstractFields>().create_spawn_positions {
            member.set_position(object.position());
            member.set_vertex(object.vertex());
            if let Some(monster) = (*life).entity(id).filter(|e| e.is(Kind::ALifeMonsterAbstract)) {
                monster.of::<ALifeCreatureAbstractFields>().torso[0] = 0.0;
            }
        }
        if member.is_online() { Ok(()) } else { host.act(Need::AddOnline, there) }
    })?;
    group.of::<ALifeGroupAbstractFields>().create_spawn_positions = false;
    host.act(Need::Unschedule, face)?;
    switching::leave(life, face, object.place(), false, host)
}

/// `CSE_ALifeGroupAbstract::own_switch_offline`: it is where its first member was.
pub unsafe fn go_offline(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let object = (*life).object(face);
    object.set_online(false);
    each(life, face, |at, id, there| {
        let is_monster = (*life).entity(id).is_some_and(|e| e.is(Kind::ALifeMonsterAbstract));
        if at == 0 && is_monster {
            if let Some(group) = (*life).entity(object.id()) {
                start_at(life, face, there, group.of::<MovementFields>(), host)?;
            }
        }
        host.act(Need::RemoveOnline, there)
    })?;
    host.act(Need::Schedule, face)?;
    switching::enter(life, face, object.place(), false, host)
}

unsafe fn start_at(life: *mut Life, face: Face, first: Face, way: &mut MovementFields, host: Host) -> Result<()> {
    let object = (*life).object(face);
    way.cur_speed = way.current_level_going_speed;
    object.set_position((*life).object(first).position());
    let Some((place, distance)) = host.place_of(object.vertex()) else { return Ok(()) };
    object.set_place(place);
    way.distance_to_point = distance;
    way.next_graph_id = place;
    let graph = host.graph();
    let edges = graph.edges(graph.vertex(place.into()));
    let came_from = host.number(Need::Random, face, edges.len() as u32)?;
    if let Some(edge) = edges.get(came_from as usize) {
        way.prev_graph_id = edge.vertex_id as u16;
    }
    Ok(())
}

/// `CSE_ALifeGroupAbstract::synchronize_location`: it is where its first member is.
pub unsafe fn synchronize(life: *mut Life, face: Face, host: Host) -> Result<()> {
    each(life, face, |_, _, there| host.act(Need::Synchronize, there))?;
    let first = member(life, face, 0).map_or(core::ptr::null_mut(), |id| (*life).objects.face(id));
    if first.is_null() {
        return Ok(());
    }
    let (object, first) = ((*life).object(face), (*life).object(first));
    object.set_position(first.position());
    object.set_vertex(first.vertex());
    if object.place() != first.place() {
        if object.is_online() {
            object.set_place(first.place());
        } else {
            switching::change_place(life, face, object.place(), first.place(), host)?;
        }
    }
    object.set_distance(first.distance());
    Ok(())
}

/// `CSE_ALifeGroupAbstract::try_switch_online`. The C++ called itself here without an end.
pub unsafe fn try_online(life: *mut Life, face: Face, host: Host) -> Result<()> {
    if member(life, face, 0).is_none() { Ok(()) } else { switching::try_online(life, face, host) }
}

/// `CSE_ALifeGroupAbstract::try_switch_offline`: all who live have to be ready. The dead are no part of it any more.
pub unsafe fn try_offline(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let object = (*life).object(face);
    let Some(group) = (*life).entity(object.id()) else { return Ok(()) };
    let pack = || group.of::<ALifeGroupAbstractFields>();
    if pack().members.all().is_empty() {
        return Ok(());
    }
    let mut at = 0;
    let mut all_ready = true;
    while let Some(id) = member(life, face, at) {
        let there = (*life).objects.face(id);
        let Some(monster) = (*life).entity(id).filter(|e| e.is(Kind::ALifeMonsterAbstract)) else {
            at += 1;
            continue;
        };
        if monster.of::<ALifeCreatureAbstractFields>().health > 0.0 {
            if host.is(Need::CanOffline, there)?
                && (!host.is(Need::CanOnline, there)? || switching::distance(life, there) <= (*life).settings.offline_distance)
            {
                all_ready = false;
                break;
            }
            at += 1;
            continue;
        }
        // An object of its own from now on, at no place of the game graph while it is online
        monster.of::<ALifeCreatureAbstractFields>().health = 0.0;
        let member = (*life).object(there);
        monster.of::<ALifeObjectFields>().direct_control = true;
        let members = &mut pack().members;
        let last = members.all().len() - 1;
        members.all_mut().swap(at, last);
        members.resize(last);
        member.set_online(false);
        coming::register(life, there, false, !(*life).world.is_loading, host)?;
        switching::leave(life, there, member.place(), false, host)?;
        member.set_online(true);
        pack().count = pack().count.wrapping_sub(1);
    }
    if pack().members.all().is_empty() || !host.is(Need::CanOffline, face)? {
        return Ok(());
    }
    if host.is(Need::CanOnline, face)? || all_ready { host.act(Need::SwitchOffline, face) } else { Ok(()) }
}

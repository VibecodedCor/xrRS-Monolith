//! When an object goes online or offline, from `alife_switch_manager`, `alife_dynamic_object` and
//! `alife_update_manager`.
//!
//! Every function takes the lists by their address: while the game answers, it may change them.

use super::coming;
use super::host::{Host, Need, Result};
use super::life::{Face, Life};
use crate::entities::fields::MovementFields;
use crate::math::Vec3;

/// `CALifeUpdateManager::update`. `min` and `max` are the milliseconds between two updates.
///
/// # Safety
/// `life` and the objects in it are valid. That goes for all functions here.
pub unsafe fn update(life: *mut Life, now: u32, min: u32, max: u32, next_is_free: bool, host: Host) -> Result<()> {
    if (*life).is_level_due(now, min, max) {
        update_level(life, next_is_free, host)?;
    } else {
        host.act(Need::RateOffline, core::ptr::null_mut())?;
    }
    Life::scheduled_round(life, host)
}

/// `CALifeUpdateManager::update_switch`
pub unsafe fn update_level(life: *mut Life, next_is_free: bool, host: Host) -> Result<()> {
    host.act(Need::RateOffline, core::ptr::null_mut())?;
    Life::level_round(life, next_is_free, host, |face| switch_object(life, face, host))
}

/// `CALifeSwitchManager::switch_object`: one object's turn.
unsafe fn switch_object(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let object = (*life).object(face);
    if host.is(Need::IsRedundant, face)? {
        return coming::release(life, face, true, host);
    }
    let has_location = !host.is(Need::UsesAiMap, face)?
        || object.is_attached()
        || (!object.is_online() && host.number(Need::IsVertex, face, object.vertex())? == 0)
        || host.is(Need::Synchronize, face)?;
    if !has_location {
        return Ok(());
    }
    // What is inside another object goes with that one.
    if object.is_online() {
        if !object.is_attached() {
            host.act(Need::TryOffline, face)?;
        }
    } else if !object.is_attached() {
        host.act(Need::TryOnline, face)?;
        if !object.is_online() && !host.is(Need::KeepsData, face)? {
            host.act(Need::ClearData, face)?;
        }
    }
    if host.is(Need::IsRedundant, face)? {
        coming::release(life, face, true, host)?;
    }
    Ok(())
}

/// `CSE_ALifeDynamicObject::synchronize_location`: finds the vertex and the place for the position.
/// No if the object cannot be on this level.
pub unsafe fn synchronize(life: *mut Life, face: Face, host: Host) -> Result<bool> {
    let object = (*life).object(face);
    let position: Vec3 = object.position();
    let is_inside = |vertex| Ok(host.map(Need::IsInside, vertex, &position)? != 0);
    if host.number(Need::IsVertex, face, object.vertex())? == 0 {
        host.number(Need::NoSuchVertex, face, object.vertex())?;
        if host.map(Need::IsPosition, 0, &position)? == 0 {
            return Ok(false);
        }
        let vertex = host.map(Need::VertexAt, 0, &position)?;
        if host.number(Need::IsVertex, face, vertex)? == 0 || host.place_of(vertex).is_none() {
            return Ok(false);
        }
        // It may belong to another place now, which is seen to below.
        object.set_vertex(vertex);
    } else if host.map(Need::IsPosition, 0, &position)? == 0 || is_inside(object.vertex())? {
        return Ok(true);
    }
    let vertex = host.map(Need::FindVertex, object.vertex(), &position)?;
    if !object.is_online() && !is_inside(vertex)? {
        return Ok(true);
    }
    object.set_vertex(vertex);
    let Some((place, _)) = host.place_of(vertex) else { return Ok(true) };
    if place != object.place() {
        if object.is_online() {
            object.set_place(place);
        } else {
            change_place(life, face, object.place(), place, host)?;
            if is_inside(vertex)? {
                object.set_vertex(vertex);
                object.set_position(position);
            }
        }
    }
    if let Some((_, distance)) = host.place_of(object.vertex()) {
        object.set_distance(distance);
    }
    Ok(true)
}

/// `CALifeGraphRegistry::assign`: the way of a monster begins at its place, for as far as it is from there.
pub unsafe fn assign(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let object = (*life).object(face);
    let Some(monster) = (*life).entity(object.id()) else { return Ok(()) };
    let (way, distance) = (monster.of::<MovementFields>(), object.distance());
    (way.next_graph_id, way.prev_graph_id, way.distance_to_point) = (object.place(), object.place(), distance);
    let graph = host.graph();
    if let Some(edge) = graph.edges(graph.vertex(object.place().into())).iter().find(|edge| edge.distance > distance) {
        way.distance_from_point = edge.distance - distance;
    }
    Ok(())
}

/// `CSE_ALifeDynamicObject::try_switch_online`
pub unsafe fn try_online(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let object = (*life).object(face);
    match host.number(Need::NeedsUpdate, face, 0)? {
        0 => {}
        // A monster that has just died
        1 => {
            if (*life).is_scheduled(object.id()) {
                host.act(Need::Unschedule, face)?;
            }
        }
        _ => {
            if !(*life).is_scheduled(object.id()) {
                host.act(Need::Schedule, face)?;
            }
        }
    }
    let stays = !host.is(Need::CanOnline, face)?
        || (host.is(Need::CanOffline, face)? && distance(life, face) > (*life).settings.online_distance);
    host.act(if stays { Need::FailedOnline } else { Need::SwitchOnline }, face)
}

/// `CSE_ALifeDynamicObject::try_switch_offline`
pub unsafe fn try_offline(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let stays = !host.is(Need::CanOffline, face)?
        || (host.is(Need::CanOnline, face)? && distance(life, face) <= (*life).settings.offline_distance);
    if stays {
        return Ok(());
    }
    host.act(Need::SwitchOffline, face)
}

/// How far the player is. There always is one while there is a level.
pub unsafe fn distance(life: *mut Life, face: Face) -> f32 {
    let object = (*life).object(face);
    (*life).actor.map_or(0.0, |actor| (*life).object(actor).position().distance_to(object.position()))
}

/// `CALifeGraphRegistry::update`: a new object, or one that is on its own again.
pub unsafe fn place(life: *mut Life, face: Face, host: Host) -> Result<()> {
    let object = (*life).object(face);
    if !object.is_controlled() {
        return Ok(());
    }
    if object.is_actor() {
        host.act(Need::TakeActor, face)?;
    }
    if (*life).actor.is_some() && !(*life).has_level() {
        host.act(Need::StartLevel, face)?;
    }
    if !host.is(Need::IsCarried, face)? {
        enter(life, face, object.place(), true, host)?;
    }
    Ok(())
}

/// `CALifeGraphRegistry::add`
pub unsafe fn enter(life: *mut Life, face: Face, place: u16, update_level: bool, host: Host) -> Result<()> {
    let stays = !(*life).object(face).is_online() && host.is(Need::UsesAiMap, face)?;
    if !(*life).enter(face, place, stays, update_level) {
        host.number(Need::NoSuchPlace, face, place as u32)?;
    }
    Ok(())
}

/// `CALifeGraphRegistry::remove`
pub unsafe fn leave(life: *mut Life, face: Face, place: u16, update_level: bool, host: Host) -> Result<()> {
    let has_place = host.is(Need::UsesAiMap, face)?;
    let id = (*life).object(face).id();
    (*life).leave(id, place, has_place, update_level);
    Ok(())
}

/// `CALifeGraphRegistry::change`: the object goes to the place's own vertex and position.
pub unsafe fn change_place(life: *mut Life, face: Face, from: u16, to: u16, host: Host) -> Result<()> {
    leave(life, face, from, true, host)?;
    enter(life, face, to, true, host)?;
    let (object, graph) = ((*life).object(face), host.graph());
    let place = graph.vertex(to as u32);
    object.set_place(to);
    object.set_position(place.level_point);
    object.set_vertex(place.level_vertex_id());
    Ok(())
}

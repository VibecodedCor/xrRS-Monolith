//! What the game asks of server objects when they come into the level, by their record or by their number, declared in
//! `src/xrServerEntities/xr_rs_records.h`. A record is an [`AbstractFields`] with all that lies behind it.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::body::destroy;
use super::fields::*;
use super::kinds::Kind;
use crate::alife::game::life;
use crate::collide_form::{add_shape, of_zone};
use crate::crash;
use crate::items::owner::Owner;
use crate::navigation::here;
use crate::net_packet::NetPacket;
use crate::object::Object;
use crate::scripts::server_classes::on_level;
use crate::whole::everybody;
use core::ffi::{c_char, c_void};
use core::mem::offset_of;
use core::ptr::{null, null_mut};

type E = *mut AbstractFields;

// `CSE_Abstract` of C++ has the beginning of the fields.
const _: () = assert!(
    offset_of!(AbstractFields, name_replace) == 0
        && offset_of!(AbstractFields, script) == 16
        && offset_of!(AbstractFields, id) == 38
        && offset_of!(AbstractFields, id_parent) == 40
        && offset_of!(AbstractFields, name) == 56
);

/// Asks the server to make it in the level. The record is still there.
unsafe fn tell(e: Entity) {
    let mut packet = NetPacket::new();
    e.spawn_write(&mut *packet, true);
    everybody().send(&mut packet);
}

/// The server is to make it in the level. The record is gone then.
///
/// # Safety
/// It is a record of the caller's own, and there is a level.
pub unsafe fn send(record: E) {
    tell(Entity::new(record));
    destroy(record.cast());
}

/// What can touch this zone from now on
///
/// # Safety
/// `record` is the one that it comes with.
pub unsafe fn take_shape(zone: Object, record: *mut c_void) {
    let e = Entity::new(record.cast());
    needed(e, Kind::Shape);
    let form = of_zone(zone.address());
    for part in e.of::<ShapeFields>().shapes.all() {
        add_shape(&mut *form, part.kind != 0, (&raw const part.data).cast());
    }
    zone.set_shape(form);
}

/// Everybody's name in the language that is spoken now
pub unsafe fn translate_names() {
    let mut next = 0;
    while let Some((id, _)) = life().as_ref().and_then(|life| life.objects.from(next)) {
        next = u32::from(id) + 1;
        let Some(e) = known_as(id, Kind::ALifeTraderAbstract) else { continue };
        e.of::<ALifeTraderAbstractFields>().translate_name();
        if let Some(owner) = on_level(id) {
            Owner::is_called(owner, null_mut());
        }
    }
}

/// Of the world, by its number
unsafe fn known<'a>(id: u16) -> Option<Entity<'a>> {
    let life = life();
    if life.is_null() {
        None
    } else {
        (*life).entity(id)
    }
}

unsafe fn known_as<'a>(id: u16, kind: Kind) -> Option<Entity<'a>> {
    known(id).filter(|e| e.is(kind))
}

/// The own name of an object that is on the level that is played, or null
pub unsafe fn name_here(id: u16) -> *const c_char {
    let Some(e) = known(id) else { return null() };
    let level = here::map().map(|map| u32::from(map.graph().vertex(e.of::<ALifeObjectFields>().graph_id.into()).level_id()));
    let is_here = level.is_some() && level == here::level(|_, id| id);
    if is_here { e.of::<AbstractFields>().name_replace } else { null() }
}

fn needed(e: Entity, kind: Kind) {
    if !e.is(kind) {
        crash::fatal([b"An object of the server is no ", kind.name().to_bytes(), b": ", e.label()].concat());
    }
}

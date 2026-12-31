//! How entities come and go.

use super::*;
use crate::server_entity::{M_SPAWN_OBJECT_ASPLAYER as AS_PLAYER, M_SPAWN_OBJECT_PHANTOM as PHANTOM, M_SPAWN_UPDATE as WITH_UPDATE};

/// `eGameIDSingle`
const SINGLE: u16 = 1;
/// `NET_Latency`, twice: reasons for a deed at the end of the level lie that far back, in milliseconds.
const BEFORE: u32 = 100;

impl Server {
    pub(crate) fn new_number(&self, wanted: u16) -> u16 {
        let why = if wanted == NOBODY { "Not enough IDs" } else { "Requesting ID has already been used!" };
        self.table.take_number(wanted).unwrap_or_else(|| self.stop(why.into()))
    }

    /// `Process_spawn`. `exists`: A-Life has the entity already, so the packet is not read. Nothing if it does not belong in this game.
    pub(crate) fn spawn(&self, p: &mut NetPacket, exists: Option<Entity<'_>>) -> Option<*mut AbstractFields> {
        let e = exists.unwrap_or_else(|| {
            let section = CString::new(self.ok(p.r_string_z())).unwrap_or_default();
            let e = self.make(&section);
            self.read(e, p);
            e
        });
        let all = || e.of::<AbstractFields>();
        let is_new = exists.is_none();
        let discard = || {
            self.must(is_new, "An object of A-Life is with somebody who is not there");
            unsafe { delete(e) };
            None
        };
        if is_new && !(all().game_type & SINGLE != 0 && unsafe { e.fits_renderer() }) {
            return discard();
        }
        let parent = all().id_parent;
        if parent != NOBODY && self.entity(parent).is_none() {
            return discard();
        }

        // Something that comes back leaves a phantom, from which the next one is made.
        if all().respawn_time != 0 && all().id_phantom == NOBODY {
            let phantom = self.make(&CString::new(all().name.text()).unwrap_or_default());
            self.read(phantom, p);
            let its = phantom.of::<AbstractFields>();
            its.id = self.new_number(NOBODY);
            its.id_phantom = its.id; // so that no phantom leaves another one
            its.owner = null_mut();
            its.flags |= PHANTOM;
            self.table.add(its.id, phantom.address());
            all().id = self.new_number(all().id);
            all().id_phantom = its.id;
        } else if all().flags & PHANTOM != 0 {
            all().id = self.new_number(NOBODY);
            all().flags &= !PHANTOM;
        } else {
            all().id = self.new_number(all().id);
        }
        let is_client_here = self.client.is_here.load(Relaxed);
        all().owner = if is_client_here { self.as_owner() } else { null_mut() };
        self.table.add(all().id, e.address());
        if is_client_here && all().flags & AS_PLAYER != 0 {
            self.client.plays.store(e.address(), Relaxed);
        }
        all().rp = 0xfe; // where it says it is

        if is_new {
            self.created(e);
            if let Some(parent) = (all().id_parent != NOBODY).then(|| self.entity(all().id_parent)) {
                let Some(parent) = parent else { self.stop("Something new is with somebody who is not there".into()) };
                self.touched(parent, e);
                add_child(parent, all().id);
            }
        }

        // All of it for the client that has it.
        let mut packet = NetPacket::new();
        if is_client_here {
            self.write_spawned(e, &mut packet, true);
            self.send(&packet);
        }
        // There are no others to tell. A script may take part in this, and those that do have always been asked again.
        self.write_spawned(e, &mut packet, false);
        Some(e.address())
    }

    fn write_spawned(&self, e: Entity, p: &mut NetPacket, for_owner: bool) {
        self.write(e, p, for_owner);
        if e.of::<AbstractFields>().flags & WITH_UPDATE != 0 {
            self.write_update(e, p);
        }
    }

    /// Makes something anew from the phantom that it has left.
    pub(super) fn come_back(&self, phantom: u16) {
        let Some(e) = self.entity(phantom) else { return }; // it has gone meanwhile
        let mut packet = NetPacket::new();
        self.write(e, &mut packet, false);
        packet.r_begin();
        self.spawn(&mut packet, None);
    }

    /// `entity_Destroy`. True: its memory has gone too. What belongs to A-Life goes on offline.
    pub(crate) fn destroy_entity(&self, e: Entity) -> bool {
        let all = e.of::<AbstractFields>();
        self.table.remove(all.id);
        self.table.give_number(all.id, time_now());
        if self.is_owned(e) && self.is_player(e) {
            self.client.plays.store(null_mut(), Relaxed);
        }
        all.owner = null_mut();
        let goes = !all.alife_control || self.life().is_none();
        if goes {
            // SAFETY: it is in no list any more.
            unsafe { delete(e) };
        }
        goes
    }

    /// `Perform_reject`: tells everybody that he has it no more.
    fn take_away(&self, thing: Entity, from: Entity) {
        let (its, his_id) = (thing.of::<AbstractFields>(), from.of::<AbstractFields>().id);
        self.must(its.id_parent == his_id, "Something is taken away from somebody who does not have it");
        let id = its.id;
        let mut p = NetPacket::new();
        self.begin_event(&mut p, time_of_frame().wrapping_sub(BEFORE), events::REJECT, his_id);
        self.ok(p.w_u16(id).and_then(|()| p.w_u8(1)));
        self.drop_it(&mut p, his_id, id, true);
    }

    /// `Perform_destroy`: it goes with all that it has, whatever the clients think of it.
    pub(crate) fn destroy_all(&self, e: Entity) {
        let all = || e.of::<AbstractFields>();
        let id = all().id;
        if let Some(parent) = (all().id_parent != NOBODY).then(|| self.entity(all().id_parent)).flatten() {
            self.take_away(e, parent);
        }
        self.must(all().id_parent == NOBODY, "Something is destroyed that somebody has");
        while let Some(&last) = all().children.all().last() {
            let Some(child) = self.entity(last) else { self.stop(format!("child registered but not found [{last}]")) };
            self.take_away(child, e);
            self.destroy_all(child);
        }
        self.destroy_entity(e);
        let mut p = NetPacket::new();
        self.begin_event(&mut p, time_of_frame().wrapping_sub(BEFORE), events::DESTROY, id);
        self.broadcast(&p);
    }

    /// `SLS_Clear`: the end of the level
    pub(crate) fn clear(&self) {
        while self.table.count() != 0 {
            let mut is_any = false;
            // Backwards, so that the actor lives while others are removed. Those whom somebody carries go with him, so numbers have to be
            // looked up again.
            for id in self.order_of_all().into_iter().rev() {
                if let Some(e) = self.entity(id).filter(|e| e.of::<AbstractFields>().id_parent == NOBODY) {
                    is_any = true;
                    self.destroy_all(e);
                }
            }
            if !is_any {
                for id in self.order_of_all() {
                    let Some(e) = self.entity(id) else { continue };
                    let all = e.of::<AbstractFields>();
                    let section = if all.name.text().is_empty() { "unknown".into() } else { String::from_utf8_lossy(all.name.text()) };
                    self.log(format!("! ERROR: can't destroy object [{}][{section}] with parent [{}]", all.id, all.id_parent));
                }
                self.log("! ERROR: FATAL: can't delete all entities !".into());
                self.table.clear();
            }
        }
    }

    /// A new object of a script goes through a packet, as if a client had made it. Null if it does not belong in this game
    fn send_new_object(&self, e: Entity) -> *mut AbstractFields {
        let mut p = NetPacket::new();
        self.write(e, &mut p, false);
        self.table.give_number(e.of::<AbstractFields>().id, 0);
        // SAFETY: the script has given it away.
        unsafe { delete(e) };
        p.r_begin();
        self.spawn(&mut p, None).unwrap_or(null_mut())
    }
}

/// See `Server::send_new_object`.
///
/// # Safety
/// An object that nobody else has
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_server_take(object: *mut AbstractFields) -> *mut AbstractFields {
    here().send_new_object(Entity::new(object))
}

pub(super) fn add_child(parent: Entity, id: u16) {
    let children = &mut parent.of::<AbstractFields>().children;
    let count = children.all().len();
    children.resize(count + 1)[count] = id;
}

/// The others stay in their order.
pub(super) fn remove_child(parent: Entity, at: usize) {
    let children = &mut parent.of::<AbstractFields>().children;
    children.all_mut()[at..].rotate_left(1);
    children.resize(children.all().len() - 1);
}

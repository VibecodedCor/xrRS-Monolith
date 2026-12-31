//! Events: what happens to one entity, who takes and drops what, and who dies.

use super::clients::{EVENT, EVENT_PACK};
use super::spawning::{add_child, remove_child};
use super::*;
use crate::entities::fields::*;
use crate::entities::kinds::Kind;
use crate::net_packet::NET_PACKET_SIZE_LIMIT;
use crate::packet_queue::Tag;
use crate::server_entity::M_SPAWN_OBJECT_PHANTOM as PHANTOM;

/// `GE_...` and `GEG_PLAYER_...` in `xrMessages.h`
pub(crate) mod ev {
    pub const RESPAWN: u16 = 0;
    pub const TAKE: u16 = 1;
    pub const TAKE_FORCED: u16 = 2;
    pub const REJECT: u16 = 3;
    pub const TRANSFER_AMMO: u16 = 4;
    pub const HIT: u16 = 5;
    pub const DIE: u16 = 6;
    pub const ASSIGN_KILLER: u16 = 7;
    pub const DESTROY: u16 = 8;
    pub const TELEPORT_OBJECT: u16 = 10;
    pub const ADD_RESTRICTION: u16 = 11;
    pub const REMOVE_RESTRICTION: u16 = 12;
    pub const REMOVE_ALL_RESTRICTIONS: u16 = 13;
    pub const INFO_TRANSFER: u16 = 15;
    pub const TRADE_SELL: u16 = 16;
    pub const TRADE_BUY: u16 = 17;
    pub const WPN_STATE_CHANGE: u16 = 19;
    pub const ADDON_ATTACH: u16 = 20;
    pub const ADDON_DETACH: u16 = 21;
    pub const INSTALL_UPGRADE: u16 = 23;
    pub const GRENADE_EXPLODE: u16 = 24;
    pub const INV_ACTION: u16 = 25;
    pub const INV_BOX_STATUS: u16 = 26;
    pub const INV_OWNER_STATUS: u16 = 27;
    pub const ZONE_STATE_CHANGE: u16 = 28;
    pub const ACTOR_JUMPING: u16 = 30;
    pub const KILL_SOMEONE: u16 = 50;
    pub const CHANGE_POS: u16 = 33;
    pub const GAME_EVENT: u16 = 34;
    pub const CHANGE_VISUAL: u16 = 35;
    pub const MONEY: u16 = 36;
    pub const ACTIVATE_SLOT: u16 = 37;
    pub const ITEM_TO_SLOT: u16 = 38;
    pub const ITEM_TO_BELT: u16 = 39;
    pub const ITEM_TO_RUCK: u16 = 40;
    pub const ITEM_EAT: u16 = 41;
    pub const ITEM_SELL: u16 = 42;
    pub const ACTIVATE_ARTEFACT: u16 = 43;
    pub const WEAPON_HIDE_STATE: u16 = 44;
    pub const DISABLE_SPRINT: u16 = 45;
    pub const ATTACH_HOLDER: u16 = 46;
    pub const DETACH_HOLDER: u16 = 47;
    pub const HEADSHOT_PARTICLE: u16 = 48;
    pub const HIT_STATISTIC: u16 = 49;
    pub const FREEZE_OBJECT: u16 = 51;
    pub const LAUNCH_ROCKET: u16 = 52;
    pub const USE_BOOSTER: u16 = 53;
    pub const REQUEST_PLAYERS_INFO: u16 = 54;
    pub const TRADER_FLAGS: u16 = 55;
}
pub(super) use ev::{DESTROY, REJECT};

/// `GAME_EVENT_...` in `xrMessages.h`
const PLAYER_KILLED: u32 = 11;
const ON_HIT: u32 = 27;

/// Where the kind of an event is in its packet
const KIND: u32 = 6;

/// The event of which others are told
struct Event {
    time: u32,
    kind: u16,
    /// For whom it is
    to: u16,
}

impl Server {
    pub(super) fn begin_event(&self, p: &mut NetPacket, time: u32, kind: u16, to: u16) {
        self.ok((|| {
            p.w_begin(EVENT)?;
            p.w_u32(time)?;
            p.w_u16(kind)?;
            p.w_u16(to)
        })());
    }

    /// It waits for the next frame. What was read of it stays read.
    fn later(&self, p: &NetPacket, kind: u32) {
        self.later.push(Tag::new(p, kind), p.bytes());
    }

    /// `Process_event`
    pub(super) fn event(&self, p: &mut NetPacket) {
        let time = self.ok(p.r_u32());
        let kind = self.ok(p.r_u16());
        let to = self.ok(p.r_u16());
        let e = self.entity(to);
        let as_a = |kind| e.filter(|e| e.is(kind));
        if let Some(e) = e {
            self.must(self.is_owned(e), "An event is for something that no client has");
            self.done(e, packets::event(e, p, kind));
        }
        let number = |p: &mut NetPacket| self.ok(p.r_u16());
        let yes = |p: &mut NetPacket| self.ok(p.r_u8()) == 1;
        let words = |p: &mut NetPacket| CString::new(self.ok(p.r_string_z())).unwrap_or_default();
        match kind {
            ev::GAME_EVENT => {
                let own = number(p);
                self.later(p, own.into());
            }
            ev::INFO_TRANSFER
            | ev::WPN_STATE_CHANGE
            | ev::ZONE_STATE_CHANGE
            | ev::ACTOR_JUMPING
            | ev::HEADSHOT_PARTICLE
            | ev::ATTACH_HOLDER
            | ev::DETACH_HOLDER
            | ev::ITEM_TO_SLOT
            | ev::ITEM_TO_BELT
            | ev::ITEM_TO_RUCK
            | ev::GRENADE_EXPLODE
            | ev::ADDON_ATTACH
            | ev::ADDON_DETACH => self.broadcast(p),
            ev::ACTIVATE_ARTEFACT => {
                let id = number(p);
                let (Some(_), Some(artefact)) = (e, self.entity(id)) else {
                    self.stop(format!("parent or entity not found. id_parent={to} id_entity={id} frame={}", frame_number()))
                };
                if artefact.of::<AbstractFields>().id_parent != NOBODY {
                    self.broadcast(p);
                }
            }
            ev::INV_ACTION => {
                self.send(p);
            }
            ev::RESPAWN => {
                if let Some(e) = e {
                    let all = e.of::<AbstractFields>();
                    self.must(all.flags & PHANTOM != 0, "Something is to come back that is no phantom");
                    self.table.come_back(time.wrapping_add(u32::from(all.respawn_time) * 1000), to);
                }
            }
            ev::TRADE_BUY | ev::TAKE => self.take(p, to, false),
            ev::TAKE_FORCED => self.take(p, to, true),
            ev::TRADE_SELL | ev::REJECT | ev::LAUNCH_ROCKET => {
                let id = number(p);
                self.drop_it(p, to, id, true);
            }
            ev::DESTROY => self.destroy(p, to, &mut Pack::default(), false),
            ev::TRANSFER_AMMO => {
                // He takes a box of ammo for himself, all of it, so the box is gone.
                let id = number(p);
                if let Some(ammo) = self.entity(id).filter(|ammo| ammo.of::<AbstractFields>().id_parent == NOBODY) {
                    self.broadcast(p);
                    self.destroy_entity(ammo);
                }
            }
            ev::HIT | ev::HIT_STATISTIC => {
                p.r_pos -= 2; // whom it hits is read again
                if kind == ev::HIT_STATISTIC {
                    p.count = p.count.wrapping_sub(4);
                    self.ok(p.w_u32(PLAYER));
                }
                self.later(p, ON_HIT);
            }
            ev::ASSIGN_KILLER => {
                let killer = number(p);
                if let Some(e) = as_a(Kind::ALifeCreatureAbstract) {
                    e.of::<ALifeCreatureAbstractFields>().killer_id = killer;
                }
            }
            ev::CHANGE_VISUAL => {
                let name = words(p);
                if let Some(e) = as_a(Kind::Visual) {
                    e.of::<VisualFields>().set(&name);
                }
            }
            ev::DIE => {
                let killer = number(p);
                // a hit can come before the event that destroys him
                if let Some(e) = e {
                    self.die(p, &Event { time, kind, to }, e, killer);
                }
            }
            ev::CHANGE_POS | ev::DISABLE_SPRINT | ev::WEAPON_HIDE_STATE | ev::ACTIVATE_SLOT | ev::ITEM_EAT => self.send(p),
            ev::INSTALL_UPGRADE => {
                let name = words(p);
                if let Some(e) = as_a(Kind::ALifeInventoryItem) {
                    let upgrades = &mut e.of::<ALifeInventoryItemFields>().upgrades;
                    if upgrades.all().iter().any(|has| has.text() == name.as_bytes()) {
                        self.stop(format!("Can`t add existent upgrade ({})!", name.to_string_lossy()));
                    }
                    upgrades.push(name.as_ptr());
                }
            }
            ev::INV_BOX_STATUS => {
                let (can_take, closed) = (yes(p), yes(p));
                let tip = words(p);
                if let Some(e) = as_a(Kind::ALifeInventoryBox) {
                    let its = e.of::<ALifeInventoryBoxFields>();
                    (its.can_take, its.closed) = (can_take, closed);
                    set_text(&mut its.tip_text, tip.as_ptr());
                }
            }
            ev::INV_OWNER_STATUS => {
                let (can_take, closed) = (yes(p), yes(p));
                if let Some(e) = as_a(Kind::ALifeTraderAbstract) {
                    let his = e.of::<ALifeTraderAbstractFields>();
                    (his.deadbody_can_take, his.deadbody_closed) = (can_take, closed);
                }
            }
            ev::MONEY => {
                let money = self.ok(p.r_u32());
                if let Some(e) = as_a(Kind::ALifeTraderAbstract) {
                    e.of::<ALifeTraderAbstractFields>().money = money;
                }
            }
            ev::TRADER_FLAGS => {
                if let Some(e) = as_a(Kind::ALifeTraderAbstract) {
                    e.of::<ALifeTraderAbstractFields>().flags = self.ok(p.r_u32());
                }
            }
            ev::TELEPORT_OBJECT => self.teleport(p, to),
            ev::ADD_RESTRICTION => self.restrict(p, to, true),
            ev::REMOVE_RESTRICTION => self.restrict(p, to, false),
            ev::REMOVE_ALL_RESTRICTIONS => self.remove_restrictions(p, to),
            // These were for games of several players, the last one for the remote control of a server.
            ev::ITEM_SELL | ev::USE_BOOSTER | ev::FREEZE_OBJECT | ev::REQUEST_PLAYERS_INFO => {}
            _ => self.stop("Game Event not implemented!!!".into()),
        }
    }

    fn die(&self, p: &mut NetPacket, event: &Event, e: Entity, killer_id: u16) {
        let Some(killer) = self.entity(killer_id) else {
            return self.log("! ERROR: SV: src killer not exist.".into());
        };
        if e.is(Kind::ALifeCreatureAbstract) {
            e.of::<ALifeCreatureAbstractFields>().killer_id = killer.of::<AbstractFields>().id;
        }
        if self.life().is_some() {
            unsafe { e.has_died(killer.address()) };
        }
        // Whoever kills as a player is named with his client.
        let is_owned = self.is_owned(killer);
        if is_owned && self.is_player(killer) {
            self.begin_event(p, event.time, event.kind, event.to);
            self.ok(p.w_u16(killer_id).and_then(|()| p.w_client_id(PLAYER)));
        }
        self.broadcast(p);
        if is_owned {
            self.begin_event(p, event.time, ev::KILL_SOMEONE, killer_id);
            self.ok(p.w_u16(event.to));
            self.send(p);
        }
    }

    /// `Process_event_ownership`: `is_forced`: he is made to.
    fn take(&self, p: &mut NetPacket, his_id: u16, is_forced: bool) {
        let id = self.ok(p.r_u16());
        let warn = |what: &str| {
            let frame = frame_number();
            self.log(format!("! ERROR on ownership: {what}. parent_id = [{his_id}], entity_id = [{id}], frame = [{frame}]"));
        };
        let Some(he) = self.entity(his_id) else { return warn("parent not found") };
        let Some(thing) = self.entity(id) else { return };
        // SAFETY: see `Server`
        let is_there = |id| unsafe { crate::alife::game::is_on_level(id) };
        if !is_there(his_id) {
            return warn("parent object is not valid on sv client");
        }
        if !is_there(id) {
            return warn("entity object is not valid on sv client");
        }
        if thing.of::<AbstractFields>().id_parent != NOBODY {
            return;
        }
        self.touched(he, thing);
        thing.of::<AbstractFields>().id_parent = his_id;
        add_child(he, id);
        if is_forced {
            self.ok(p.w_seek(KIND, &ev::TAKE.to_le_bytes())); // Clients know only one kind.
        }
        self.broadcast(p);
    }

    /// `Process_event_reject`: does he drop it? `is_told`: everybody gets the packet.
    pub(super) fn drop_it(&self, p: &mut NetPacket, his_id: u16, id: u16, is_told: bool) -> bool {
        let warn = |what: &str| {
            let frame = frame_number();
            self.log(format!("! ERROR on rejecting: {what}. parent_id = [{his_id}], entity_id = [{id}], frame = [{frame}]."));
            false
        };
        let Some(thing) = self.entity(id) else { return warn("entity not found") };
        let Some(he) = self.entity(his_id) else { return warn("parent not found") };
        let children = || he.of::<AbstractFields>().children.all();
        if !children().contains(&id) {
            let names: String = children().iter().map(|&id| format!("! {}\n", self.entity(id).map_or("nobody".into(), name_of))).collect();
            self.log(format!("! WARNING: SV: can't find child [{}] of parent [{}]! Children list:\n{names}", name_of(thing), name_of(he)));
            return false;
        }
        let parent = thing.of::<AbstractFields>().id_parent;
        if parent == NOBODY {
            return false;
        }
        if parent != his_id {
            let frame = frame_number();
            self.log(format!(
                "! ERROR: e_entity->ID_Parent = [{parent}]  parent = [{his_id}][{}]  entity_id = [{id}]  frame = [{frame}]",
                name_of(he)
            ));
        }
        self.dropped(he, thing);
        thing.of::<AbstractFields>().id_parent = NOBODY;
        if let Some(at) = children().iter().position(|&child| child == id) {
            remove_child(he, at);
        }
        if is_told {
            self.broadcast(p);
        }
        true
    }

    /// `Process_event_destroy`: what it carries goes with it, all in one pack. `is_carried`: it goes with something that carries it.
    fn destroy(&self, p: &mut NetPacket, id: u16, pack: &mut Pack, is_carried: bool) {
        let Some(e) = self.entity(id) else { return };
        let all = || e.of::<AbstractFields>();
        self.must(self.client.is_here.load(Relaxed) && self.is_owned(e), "Something is destroyed by a client that does not have it");
        let parent = all().id_parent;
        while let Some(&child) = all().children.all().first() {
            pack.open(self);
            if self.entity(child).is_some() {
                self.destroy(p, child, pack, true);
            } else {
                remove_child(e, 0); // it has gone without him
            }
        }
        if parent == NOBODY && pack.0.is_none() {
            self.broadcast(p);
        } else {
            if parent != NOBODY && self.drop_it(p, parent, id, false) {
                pack.add(self, ev::REJECT, parent, Some(id));
            }
            pack.add(self, ev::DESTROY, id, None);
        }
        if !is_carried {
            pack.send(self);
        }
        if all().alife_control && self.life().is_some_and(|life| !life.objects.face(id).is_null()) {
            unsafe { world::xr_rs_world_release(e.address(), false) };
        }
        self.destroy_entity(e);
    }

    /// The server's own events, which have waited for this frame
    pub(super) fn own_event(&self, kind: u32, p: &mut NetPacket) {
        match kind {
            PLAYER_KILLED => {}
            ON_HIT => {
                self.ok(p.r_u16()); // whom
                let from = self.ok(p.r_u16());
                // a phantom can hit, which the server does not have
                if self.entity(from).is_some() {
                    self.broadcast(p);
                }
            }
            _ => self.stop(format!("Game Event not implemented!!! {kind}")),
        }
    }
}

/// Events that go out together, none if there was nothing to put in yet
#[derive(Default)]
struct Pack(Option<Box<NetPacket>>);

impl Pack {
    fn open(&mut self, server: &Server) -> &mut NetPacket {
        self.0.get_or_insert_with(|| {
            let mut pack = NetPacket::new();
            server.ok(pack.w_begin(EVENT_PACK));
            pack
        })
    }

    fn send(&mut self, server: &Server) {
        if let Some(pack) = self.0.take() {
            server.broadcast(&pack);
        }
    }

    /// An event for `to`, about a thing that it does not have any more
    fn add(&mut self, server: &Server, kind: u16, to: u16, thing: Option<u16>) {
        let mut one = NetPacket::new();
        server.begin_event(&mut one, time_now(), kind, to);
        if let Some(thing) = thing {
            server.ok(one.w_u16(thing).and_then(|()| one.w_u8(1)));
        }
        let size = one.bytes().len();
        if self.open(server).bytes().len() + 1 + size > NET_PACKET_SIZE_LIMIT {
            self.send(server); // The C++ ended the game when somebody had that many things.
        }
        let pack = self.open(server);
        server.ok(pack.w_u8(size as u8).and_then(|()| pack.w(one.bytes())));
    }
}

//! Messages of the level, what it gets when it has joined, and the server's turn in each frame.

use super::*;
use crate::alife::game::ScriptsOf;
use crate::entities::answers::Question;
use crate::entities::fields::set_own_text;
use crate::entities::kinds::Kind;
use crate::server_entity::{M_SPAWN_OBJECT_ASPLAYER as AS_PLAYER, M_SPAWN_OBJECT_PHANTOM as PHANTOM, M_SPAWN_UPDATE as WITH_UPDATE};
use crate::the_game;

/// `M_...` in `xrMessages.h`
mod msg {
    pub const UPDATE: u16 = 0;
    pub const SPAWN: u16 = 1;
    pub const NEW_CLIENT: u16 = 2;
    pub const GAME_STATE: u16 = 3;
    pub const CONFIG_FINISHED: u16 = 4;
    pub const EVENT: u16 = 8;
    pub const CHANGE_LEVEL: u16 = 13;
    pub const LOAD_GAME: u16 = 14;
    pub const RELOAD_GAME: u16 = 15;
    pub const SAVE_GAME: u16 = 16;
    pub const SAVE_PACKET: u16 = 17;
    pub const SWITCH_DISTANCE: u16 = 18;
    pub const EVENT_PACK: u16 = 20;
    pub const CONNECTION_DATA: u16 = 24;
}
pub(super) use msg::{EVENT, EVENT_PACK};

impl Server {
    /// `OnMessage`
    pub(crate) fn message(&self, p: &mut NetPacket) {
        match p.r_begin().0 {
            msg::UPDATE => self.read_updates(p),
            msg::SAVE_PACKET => self.read_saved(p),
            msg::SPAWN => _ = self.spawn(p, None),
            msg::EVENT => self.event(p),
            msg::EVENT_PACK => {
                let mut one = NetPacket::new();
                while !p.r_eof() {
                    let size = self.ok(p.r_u8());
                    self.ok(p.r(&mut one.data[..size as usize]));
                    one.count = size.into();
                    self.message(&mut one);
                }
            }
            msg::RELOAD_GAME => self.broadcast(p),
            msg::SWITCH_DISTANCE => self.set_switch_distance(p),
            msg::CHANGE_LEVEL => {
                if self.change_level(p) {
                    self.broadcast(p);
                }
            }
            msg::SAVE_GAME => self.save_game(p),
            msg::LOAD_GAME => {
                self.load_game(p);
                self.broadcast(p);
            }
            msg::CONNECTION_DATA => self.wants_everything.store(true, Relaxed),
            _ => {}
        }
    }

    /// `Process_update`: each entity reads its own part, which has to be as long as it says.
    fn read_updates(&self, p: &mut NetPacket) {
        self.must(self.client.is_here.load(Relaxed), "Process_update client not found");
        while !p.r_eof() {
            let id = self.ok(p.r_u16());
            let size = u32::from(self.ok(p.r_u8()));
            let start = p.r_tell();
            let Some(e) = self.entity(id) else {
                p.r_advance(size);
                continue;
            };
            e.of::<AbstractFields>().net_ready = 1;
            self.done(e, packets::update_read(e.kind(), e, p, time_of_frame()));
            if p.r_tell().wrapping_sub(start) != size {
                let section = String::from_utf8_lossy(e.of::<AbstractFields>().name.text());
                self.stop(format!(
                    "Beer from the creator of '{section}'; initiator: 0x{PLAYER:08x}, r_tell() = {}, pos = {start}, objectID = {id}, size = {size}",
                    p.r_tell()
                ));
            }
        }
    }

    /// `Process_save`: the same for what is only in saved games. What reads too much or too little does not harm the others.
    fn read_saved(&self, p: &mut NetPacket) {
        self.must(self.client.is_here.load(Relaxed), "Process_save client not found");
        while !p.r_eof() {
            let id = self.ok(p.r_u16());
            let size = u32::from(self.ok(p.r_u16()));
            let start = p.r_tell();
            let e = self.entity(id);
            match e {
                Some(e) => {
                    e.of::<AbstractFields>().net_ready = 1;
                    self.done(e, packets::load(e, p));
                }
                None => p.r_advance(size),
            }
            if p.r_tell().wrapping_sub(start) != size {
                self.log(format!("! load/save mismatch, object: '{}'", e.map_or("unknown".into(), name_of)));
                p.r_seek(start.wrapping_add(size));
            }
        }
    }

    /// `OnCL_Connected`: the level has come and gets everything there is.
    fn connected(&self) {
        self.client.accepted.store(true, Relaxed);
        let mut p = NetPacket::new();
        self.ok(p.w_begin(msg::NEW_CLIENT));
        self.send(&p);
        self.export(&mut p);
        self.send_all(&mut p);
        self.ok(p.w_begin(msg::CONFIG_FINISHED)); // The level waits for it at the end of the loading screen.
        self.send(&p);
        self.must_export.store(true, Relaxed);
    }

    /// The state of the game
    fn export(&self, p: &mut NetPacket) {
        if self.client.accepted.load(Relaxed) {
            self.ok(p.w_begin(msg::GAME_STATE).and_then(|()| the_game::write(p)));
            self.send(p);
        }
        self.must_export.store(false, Relaxed);
    }

    /// `SendConnectionData`. Whoever carries something comes before it.
    fn send_all(&self, p: &mut NetPacket) {
        self.table.none_is_sent();
        let order = self.order_of_all();
        let all = || order.iter().filter_map(|&id| self.entity(id));
        all().for_each(|e| e.of::<AbstractFields>().net_processed = 0);
        all().for_each(|e| self.send_new(e, p));
    }

    /// `Perform_connect_spawn`
    fn send_new(&self, e: Entity, p: &mut NetPacket) {
        let all = || e.of::<AbstractFields>();
        if self.table.mark_sent(all().id) || all().net_processed != 0 || all().flags & PHANTOM != 0 {
            return;
        }
        if let Some(parent) = self.entity(all().id_parent) {
            self.send_new(parent, p);
        }
        let flags = all().flags;
        all().flags |= WITH_UPDATE;
        let is_free = all().owner.is_null();
        if is_free {
            if flags & AS_PLAYER != 0 {
                self.client.plays.store(e.address(), Relaxed);
                set_own_text(&mut all().name_replace, c"".as_ptr()); // the player of a game for one has no name
            }
            all().owner = self.as_owner();
        }
        self.write(e, p, is_free);
        self.write_update(e, p);
        if is_free && e.is(Kind::ALifeObject) && !unsafe { e.answer(Question::KeepSavedDataAnyway) } {
            all().client_data.resize(0);
        }
        all().flags = flags;
        self.send(p);
        all().net_processed = 1;
    }

    /// `Update`
    pub(crate) fn frame(&self) {
        if self.wants_everything.swap(false, Relaxed) && self.client.is_here.load(Relaxed) {
            self.connected();
        }
        let mut p = NetPacket::new();
        while let Some(kind) = self.later.pop_into(&mut p) {
            self.own_event(kind, &mut p);
        }
        if the_game::has_begun() {
            // SAFETY: the main thread
            unsafe { world::scripts(ScriptsOf::Update) };
        }
        let now = time_now();
        while let Some(phantom) = self.table.due(now) {
            self.come_back(phantom);
        }
        if self.must_export.load(Relaxed) {
            self.export(&mut p);
        }
    }
}

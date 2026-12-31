//! The server that a single player's game has inside it: which entities there are and who carries what, how they are made, sent, saved and
//! destroyed, what messages and events do, and what of it A-Life gets to know. It starts the game that it is for, with its scripts and with
//! A-Life, and starts it anew with a saved one. From `xrServer*.cpp`, `game_sv_single.cpp` and `game_sv_base.cpp` in `src/xrGame`.
//!
//! The level is its only client. Its messages come here at once ([`Server::message`]), those for it wait until it takes them
//! ([`Server::next_for_level`]).
//!
//! The entities' fields are used where they lie ([`crate::entities::fields`]). Scripts run in much of this and can come back here, so nothing is
//! borrowed while they do.
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

mod clients;
pub(crate) mod events;
pub(crate) mod ffi;
mod single;
pub(crate) mod spawning;
pub(crate) mod start;

pub(crate) use ffi::xr_rs_server_message;
pub(crate) use start::{begin, end, join, start};

use crate::scripts::class_makers::xr_rs_make_server_object;
use crate::alife::game as world;
use crate::alife::life::Life;
use crate::configs;
use crate::configs::SharedStr;
use crate::engine_cpp::{time, Which};
use crate::engine_device::data;
use crate::entities::body;
use crate::entities::fields::{AbstractFields, Entity};
use crate::entities::packets;
use crate::net_packet::{self, NetPacket};
use crate::packet_queue::{PacketQueue, Tag};
use crate::server_entity::{err_code, SpawnError};
use crate::server_table::Table;
use core::cell::UnsafeCell;
use core::ffi::{c_void, CStr};
use core::ptr::{self, null_mut};
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed};
use std::ffi::CString;

/// No parent, no phantom, or any number
const NOBODY: u16 = u16::MAX;
/// The number of the client. Packets that name who has sent something have it.
const PLAYER: u32 = 1;

/// What is the server's of its client. Entities that the client has point here.
struct Client {
    /// The level has joined.
    is_here: AtomicBool,
    /// It gets what everybody gets.
    accepted: AtomicBool,
    /// The entity that it plays, null for none
    plays: AtomicPtr<AbstractFields>,
}

pub struct Server {
    table: Table,
    client: Client,
    /// The client gets all objects in the next frame.
    wants_everything: AtomicBool,
    /// Does it get the state of the game in this frame?
    must_export: AtomicBool,
    /// The server's own events, until the next frame
    later: PacketQueue,
    /// What the level has not taken yet
    for_level: PacketQueue,
    /// It was started with them. The first one is the level or the saved game that is played.
    options: UnsafeCell<SharedStr>,
}

static NOW: AtomicPtr<Server> = AtomicPtr::new(null_mut());

/// The one there is, from the start of a level until it ends
pub(crate) fn now() -> Option<&'static Server> {
    // SAFETY: only the end of a level takes it away.
    unsafe { NOW.load(Relaxed).as_ref() }
}

/// A-Life has a server.
/// `u_EventSend`: the server reads it at once, if there is one.
pub(crate) fn send(packet: &mut NetPacket) {
    if let Some(server) = now() {
        server.message(packet);
    }
}

pub(crate) fn here() -> &'static Server {
    now().expect("the game has no server")
}

/// `Device.TimerAsync`, which is also `Level().timeServer`
pub(crate) fn time_now() -> u32 {
    time(Which::Game)
}

/// `Device.dwTimeGlobal`
pub(crate) fn time_of_frame() -> u32 {
    // SAFETY: a number that changes between frames
    unsafe { (*data()).time.global_ms }
}

fn frame_number() -> u32 {
    // SAFETY: as above
    unsafe { (*data()).frame }
}

// ---- objects of their own, which the level makes too ----

/// A new object, which belongs to the caller. Null if there is no such thing
pub(crate) fn make_one(section: &CStr) -> *mut AbstractFields {
    // SAFETY: the game takes any name.
    unsafe { xr_rs_make_server_object(section.as_ptr()) }
}

/// # Safety
/// Nobody uses it any more.
pub(crate) unsafe fn delete(e: Entity) {
    body::destroy(e.address().cast())
}

/// The level says that an object goes, and so everybody hears of it.
pub(crate) fn destroy(id: u16) {
    if let Some(server) = now() {
        let mut p = NetPacket::new();
        server.begin_event(&mut p, time_now(), events::DESTROY, id);
        server.message(&mut p);
    }
}

fn name_of(e: Entity) -> String {
    let all = e.of::<AbstractFields>();
    // SAFETY: a text of its own
    let own = (!all.name_replace.is_null()).then(|| unsafe { CStr::from_ptr(all.name_replace) });
    String::from_utf8_lossy(own.map_or(b"", CStr::to_bytes)).into_owned()
}

// SAFETY of all unsafe calls here: the entities are in the table or have just been made.
impl Server {
    fn new() -> Self {
        let client = Client { is_here: AtomicBool::new(false), accepted: AtomicBool::new(false), plays: AtomicPtr::new(null_mut()) };
        Self {
            table: Table::default(),
            client,
            wants_everything: AtomicBool::new(false),
            must_export: AtomicBool::new(false),
            later: PacketQueue::default(),
            for_level: PacketQueue::default(),
            options: UnsafeCell::new(SharedStr::NULL),
        }
    }

    fn stop(&self, why: String) -> ! {
        configs::stop(why.as_bytes());
        std::process::abort()
    }

    /// The game ends if this is not so.
    fn must(&self, is_so: bool, why: &str) {
        if !is_so {
            self.stop(why.into());
        }
    }

    fn log(&self, what: String) {
        configs::log(what.as_bytes());
    }

    /// What was read or written, if there was enough room
    fn ok<T>(&self, result: net_packet::Result<T>) -> T {
        result.unwrap_or_else(|error| self.stop(error.to_string()))
    }

    /// Null if there is none
    pub(crate) fn object(&self, id: u16) -> *mut AbstractFields {
        self.table.object(id)
    }

    fn entity(&self, id: u16) -> Option<Entity<'_>> {
        let object = self.table.object(id);
        (!object.is_null()).then(|| unsafe { Entity::new(object) })
    }

    /// All numbers in use. Whoever carries something comes before it.
    fn order_of_all(&self) -> Vec<u16> {
        unsafe { self.table.order() }
    }

    /// How many numbers are free
    pub(crate) fn free_numbers(&self) -> u32 {
        self.table.free_numbers()
    }

    /// Before another saved game, and when one begins
    pub(crate) fn all_numbers_free(&self) {
        self.table.all_numbers_free()
    }

    // ---- the client ----

    /// Nobody gets it while the level has not joined.
    fn send(&self, p: &NetPacket) {
        if self.client.is_here.load(Relaxed) {
            self.for_level.push(Tag::received(time_now()), p.bytes());
        }
    }

    /// To every client that has been accepted
    fn broadcast(&self, p: &NetPacket) {
        if self.client.accepted.load(Relaxed) {
            self.send(p);
        }
    }

    /// The oldest message that the level has not taken yet. False if there is none
    pub(crate) fn next_for_level(&self, to: &mut NetPacket) -> bool {
        self.for_level.pop_into(to).is_some()
    }

    /// As an entity has it
    fn as_owner(&self) -> *mut c_void {
        ptr::from_ref(&self.client).cast_mut().cast()
    }

    fn is_owned(&self, e: Entity) -> bool {
        !e.of::<AbstractFields>().owner.is_null()
    }

    fn is_player(&self, e: Entity) -> bool {
        self.client.plays.load(Relaxed) == e.address()
    }

    // ---- entities ----

    fn make(&self, section: &CStr) -> Entity<'_> {
        let made = make_one(section);
        if made.is_null() {
            self.stop(format!("Can't create entity. {}", section.to_string_lossy()));
        }
        unsafe { Entity::new(made) }
    }

    /// A script may take part in this.
    fn read(&self, e: Entity, p: &mut NetPacket) {
        unsafe { e.spawn_read(p) };
    }

    /// Everything about it as a new packet. A script may take part in this.
    fn write(&self, e: Entity, p: &mut NetPacket, for_owner: bool) {
        unsafe { e.spawn_write(p, for_owner) };
    }

    fn done(&self, e: Entity, result: Result<(), SpawnError>) {
        if let Err(error) = result {
            self.stop(format!("The packet of an object is wrong: {error} ({}), {}", err_code(error), name_of(e)));
        }
    }

    fn write_update(&self, e: Entity, p: &mut NetPacket) {
        self.done(e, packets::update_write(e.kind(), e, p, time_of_frame()));
    }

    fn life(&self) -> Option<&Life> {
        unsafe { world::life().as_ref() }
    }
}

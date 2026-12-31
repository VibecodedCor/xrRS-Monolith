//! Creatures that are Rust as a whole ([`crate::whole`]): [`crow`]s, [`phantom`]s and [`trader`]s, and what they and others ask of the game.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // As in `whole`

pub mod crow;
pub mod phantom;
pub mod trader;

use crate::crews;
use crate::engine_device::data;
use crate::math::random::Shared;
use crate::math::Vec3;
use crate::net_packet::NetPacket;
use crate::object::Object;
use crate::things::owner;
use crate::whole::everybody;
use core::ffi::c_void;
use core::ptr::null_mut;

variables_for_cpp! {
    /// The player, from `net_Spawn` to `net_Destroy`. [`crate::player`] says who it is.
    "?g_actor@@3PEAVCActor@@EA" ACTOR: *mut c_void = null_mut();
}

/// `STYPE_VISIBLEFORAI` and `STYPE_REACTTOSOUND`
const SEEN_BY_NPCS: u32 = 1 << 3;
const HEARS: u32 = 1 << 4;

/// The kind of packet that an event is
const M_EVENT: u16 = 8;
/// `BI_NONE`
const NO_BONE: u16 = u16::MAX;

/// `u_EventGen`: the start of a packet for `to`
pub(crate) unsafe fn event(kind: u16, to: u16) -> Box<NetPacket> {
    let mut packet = NetPacket::new();
    put(packet.w_begin(M_EVENT).and_then(|()| packet.w_u32(everybody().server_time())));
    put(packet.w_u16(kind).and_then(|()| packet.w_u16(to)));
    packet
}

/// A packet is too short for this only if there is a mistake.
pub(crate) fn put(written: crate::net_packet::Result<()>) {
    written.expect("a packet of a creature is too long")
}

/// `u_EventSend`
pub(crate) unsafe fn send(mut packet: Box<NetPacket>) {
    everybody().send(&mut packet)
}

/// The dice of the engine
pub(crate) fn random() -> &'static Shared {
    everybody().random()
}

/// `Device.dwTimeGlobal`
pub(crate) fn time() -> u32 {
    // SAFETY: it stays, and only a number is read.
    unsafe { (&raw const (*data()).time.global_ms).read_volatile() }
}
pub(crate) fn frame() -> u32 {
    // SAFETY: as above
    unsafe { (&raw const (*data()).frame).read_volatile() }
}

/// They are the player from now on.
pub(crate) unsafe fn become_player(who: Object) {
    (&raw mut ACTOR).write_volatile(who.address());
}
/// They are not, if they were.
pub(crate) unsafe fn is_player_no_more(who: Object) {
    if player() == Some(who) {
        (&raw mut ACTOR).write_volatile(null_mut());
    }
}

/// `g_actor`: the player, if there is one
pub(crate) fn player() -> Option<Object> {
    // SAFETY: it is written on the main thread, when a player comes or goes.
    Object::new(unsafe { (&raw const ACTOR).read_volatile() })
}
/// `Actor()`
pub(crate) fn actor() -> Object {
    player().expect("there is no actor")
}
/// Whoever is played, `CurrentEntity`
pub(crate) fn played() -> Object {
    owner().expect("nobody is played")
}

/// Of an entity
pub(crate) fn health(who: Object) -> f32 {
    crews::condition(who).health
}
pub(crate) fn set_health(who: Object, to: f32) {
    crews::condition(who).health = to
}

/// Its center and how large it is, as its class says
pub(crate) unsafe fn ball(who: Object) -> (Vec3, f32) {
    let ball = who.bounds_now();
    (ball.p, ball.r)
}

/// Team, squad and group, as packets have them
fn put_group(who: Object, packet: &mut NetPacket) {
    let being = crews::being(who);
    for number in [being.team, being.squad, being.group] {
        put(packet.w_u8(number as u8));
    }
}

//! The level's side of the game's messages: what each does and which are refused, which object of a queue
//! comes into the world and which waits, whose models are loaded first, the
//! options that the game connects with, and the number of a save after a crash. Port of the single-player
//! rules of `src/xrGame/Level.cpp`, `Level_order.cpp` and `Level_network*.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use std::ffi::{CStr, c_char};


// ---- messages ----

/// The messages that have rules here: `xrMessages.h`, which Level_rust.cpp compares
pub(crate) mod message {
    pub const SPAWN: u32 = 1;
    pub const NEW_CLIENT: u32 = 2;
    pub const GAME_STATE: u32 = 3;
    pub const CONFIGURED: u32 = 4;
    pub const EVENT: u32 = 8;
    pub const CHANGE_LEVEL: u32 = 13;
    pub const LOAD_GAME: u32 = 14;
    pub const RELOAD_GAME: u32 = 15;
    pub const SAVE_GAME: u32 = 16;
    pub const EVENT_PACK: u32 = 20;
}

/// The events of a pack: each is a byte with its length, and then itself. One that is cut off ends with the pack.
pub(crate) fn unpack(mut pack: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let (&length, rest) = pack.split_first()?;
        let (event, rest) = rest.split_at(rest.len().min(length as usize));
        pack = rest;
        Some(event)
    })
}

// ---- objects that come into the world ----

pub(crate) const NOBODY: u16 = 0xffff;

/// Whose spawn a packet is
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpawnInfo {
    pub id: u16,
    pub parent: u16,
}

/// Where the name of the section begins
pub(crate) const SECTION: usize = 2;

/// `GetSpawnInfo`. Nothing for a packet that ends too early.
pub(crate) fn spawn_info(packet: &[u8]) -> Option<SpawnInfo> {
    let end_of_text = |at: usize| Some(at + packet.get(at..)?.iter().position(|&c| c == 0)? + 1);
    let name = end_of_text(SECTION)?;
    // the kind of game, the place of birth, where it is and how it is turned, and when it comes back
    let id = end_of_text(name)? + 1 + 1 + 12 + 12 + 2;
    let word = |at: usize| Some(u16::from_le_bytes(packet.get(at..at + 2)?.try_into().ok()?));
    Some(SpawnInfo { id: word(id)?, parent: word(id + 2)? })
}

// What is known of a waiting object
pub(crate) const HAS_PARENT: u32 = 1;
pub(crate) const PARENT_HERE: u32 = 2; // on the level, and stays
pub(crate) const HERE: u32 = 4; // the object itself is
pub(crate) const LEAVES: u32 = 8; // and is about to go
pub(crate) const BOLT: u32 = 16;
pub(crate) const KNOWN: u32 = 32; // the simulation knew it when it was asked for
pub(crate) const ASKED: u32 = 64; // the simulation was asked; the next two are its answers
pub(crate) const ONLINE: u32 = 128;
pub(crate) const PARENT_ONLINE: u32 = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Waiting {
    Spawn,
    Skip,
    /// The same object still has to go
    WaitMore,
    AlreadyHere,
    /// Ask the simulation, and then again
    Ask,
}

/// `CLevel::ProcessSpawnEvents`: whether an object whose models are loaded still comes
pub(crate) fn waiting(facts: u32) -> Waiting {
    let is = |f: u32| facts & f != 0;
    if is(HAS_PARENT) && !is(PARENT_HERE) {
        Waiting::Skip
    } else if is(HERE) {
        if is(LEAVES) { Waiting::WaitMore } else { Waiting::AlreadyHere }
    } else if is(BOLT) || !is(KNOWN | HAS_PARENT) {
        Waiting::Spawn
    } else if !is(ASKED) {
        Waiting::Ask
    } else if is(KNOWN) && !is(ONLINE) || is(HAS_PARENT) && !is(PARENT_ONLINE) {
        Waiting::Skip
    } else {
        Waiting::Spawn
    }
}

// What a class of the configs means
pub(crate) const CLASS_BOLT: u32 = 1;
pub(crate) const CLASS_AT_ONCE: u32 = 2; // its models are not loaded ahead: missiles in a weapon, helicopters

pub(crate) fn class_is(name: &[u8]) -> u32 {
    let has = |part: &[u8]| find(name, part).is_some();
    let mut is = 0;
    if has(b"II_BOLT") {
        is |= CLASS_BOLT;
    }
    if has(b"G_RPG7") || has(b"G_FAKE") || has(b"C_HLCP") {
        is |= CLASS_AT_ONCE;
    }
    is
}

/// `M_SPAWN_OBJECT_LOCAL` and `M_SPAWN_OBJECT_ASPLAYER`: the player is this one from now on.
pub(crate) fn is_player(flags: u16) -> bool {
    const LOCAL: u16 = 1;
    const AS_PLAYER: u16 = 8;
    flags & (LOCAL | AS_PLAYER) == LOCAL | AS_PLAYER
}

// ---- names and options ----

fn find(text: &[u8], what: &[u8]) -> Option<usize> {
    text.windows(what.len()).position(|w| w == what)
}

/// The text from its first slash on, or nothing
fn from_slash(text: &[u8]) -> &[u8] {
    text.iter().position(|&c| c == b'/').map_or(b"", |at| &text[at..])
}

/// The name of a sound or a model in small letters and without what follows the last dot
pub(crate) fn bare_name(name: &[u8]) -> Vec<u8> {
    let end = name.iter().rposition(|&c| c == b'.').unwrap_or(name.len());
    name[..end].to_ascii_lowercase()
}

/// The name of a model as the list of models has it. Nothing if it names none
pub(crate) fn model_name(name: &[u8]) -> Option<Vec<u8>> {
    Some(bare_name(name)).filter(|name| !name.is_empty() && name != b".ogf")
}

/// `/name=` in the options of a client: another name, or one if there is none
pub(crate) fn with_name(options: &[u8], name: &[u8]) -> Vec<u8> {
    const NAME: &[u8] = b"name=";
    if find(options, b"/name=").is_none() {
        return [options, b"/name=", name].concat();
    }
    let at = find(options, NAME).map_or(options.len(), |at| at + NAME.len());
    [&options[..at], name, from_slash(&options[at..])].concat()
}

/// `CLevel::net_Start`: the name of the player for a client that says none
pub(crate) fn with_players_name(options: &[u8], player: &[u8]) -> Vec<u8> {
    const NAME: &[u8] = b"/name=";
    match find(options, NAME).and_then(|at| options.get(at + NAME.len())) {
        Some(&c) if c != b'/' => options.to_vec(),
        _ => with_name(options, player),
    }
}

/// `CLevel::net_Start`: the port, which a game of one player does not have, and the password of a server in the same program
pub(crate) fn with_server(client: &[u8], server: &[u8]) -> Vec<u8> {
    const PASSWORD: &[u8] = b"psw=";
    let mut all = client.to_vec();
    if find(client, b"port=").is_none() {
        all.extend_from_slice(b"/port=0");
    }
    if let (Some(at), None) = (find(server, PASSWORD), find(&all, PASSWORD)) {
        let password = &server[at + PASSWORD.len()..];
        all.extend_from_slice(b"/psw=");
        all.extend_from_slice(&password[..password.len() - from_slash(password).len()]);
    }
    all
}

/// The version of the level in the server's options: what is after `ver=`, or 1.0
pub(crate) fn level_version(options: &[u8]) -> &[u8] {
    const NAME: &[u8] = b"ver=";
    match options.windows(NAME.len()).position(|w| w == NAME) {
        Some(at) => options[at + NAME.len()..].split(|c| *c == b'/').next().unwrap_or(b""),
        None => b"1.0",
    }
}

/// `std::stoi`
fn leading_number(text: &[u8]) -> Option<i32> {
    let start = text.iter().position(|c| !matches!(c, b' ' | 9..=13))?;
    let text = &text[start..];
    let sign = matches!(text[0], b'+' | b'-') as usize;
    let end = sign + text[sign..].iter().take_while(|c| c.is_ascii_digit()).count();
    std::str::from_utf8(&text[..end]).ok()?.parse().ok()
}

/// Names of games that are saved because the engine crashes begin with this
const CRASH_SAVE: &[u8] = b"fatal_ctd_save_";

/// The number of the next save after a crash, from that of the last one
fn next_save(last: i32, most: i32) -> i32 {
    let next = last.wrapping_add(1);
    if next >= most { 0 } else { next }
}

/// The name for a game that is saved because the engine crashes: `most` of them stay, and the oldest is written over.
/// `unknown` hears of files whose names have no number.
pub(crate) fn crash_save_name(saves: &[CrashSave], most: i32, unknown: impl Fn(&[u8])) -> Vec<u8> {
    let mut last_first: Vec<&CrashSave> = saves.iter().collect();
    last_first.sort_by_key(|save| core::cmp::Reverse(save.written));
    let last = last_first.iter().find_map(|save| {
        let file = &save.file[..];
        let number = file.get(CRASH_SAVE.len()..).and_then(leading_number);
        if number.is_none() {
            unknown(file);
        }
        number
    });
    [CRASH_SAVE, next_save(last.unwrap_or(-1), most).to_string().as_bytes()].concat()
}

const DAY: u64 = 24 * 60 * 60 * 1000;

// ---- for C++ ----

/// A text of C++. None is an empty one.
pub(crate) unsafe fn text<'a>(s: *const c_char) -> &'a [u8] {
    if s.is_null() { b"" } else { unsafe { CStr::from_ptr(s) }.to_bytes() }
}

/// A game that was saved after a crash
pub struct CrashSave {
    pub file: Vec<u8>,
    pub written: u32,
}

/// The time of the day in milliseconds
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_time_of_day(time: u64) -> u32 {
    (time % DAY) as u32
}

/// and in seconds
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_time_of_day_seconds(time: u64) -> f32 {
    (time % DAY) as f32 / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_crash_save_counts() {
        let save = |file: &[u8], written| CrashSave { file: file.to_vec(), written };
        let saves = [save(b"fatal_ctd_save_3.scop", 5), save(b"fatal_ctd_save_1.scop", 9), save(b"fatal_ctd_save_x.scop", 10)];
        let odd = core::cell::Cell::new(0);
        assert_eq!(crash_save_name(&saves, 10, |_| odd.set(odd.get() + 1)), b"fatal_ctd_save_2");
        assert_eq!((odd.get(), crash_save_name(&saves, 2, |_| ()), crash_save_name(&[], 2, |_| ())), (1, b"fatal_ctd_save_0".into(), b"fatal_ctd_save_0".into()));
    }

    #[test]
    fn a_pack_is_taken_apart() {
        let all: Vec<&[u8]> = unpack(&[2, 5, 6, 0, 1, 7, 3, 8]).collect();
        assert_eq!(all, [&[5u8, 6][..], &[], &[7], &[8]]);
    }

    #[test]
    fn reads_whose_spawn_it_is() {
        let mut p = b"\x01\0wpn_ak\0name\0".to_vec();
        p.extend([0u8; 28]);
        p.extend([0x34, 0x12, 0xff, 0xff]);
        assert_eq!(spawn_info(&p), Some(SpawnInfo { id: 0x1234, parent: NOBODY }));
        assert_eq!(spawn_info(&p[..p.len() - 1]), None);
    }

    #[test]
    fn a_waiting_object() {
        assert_eq!(waiting(0), Waiting::Spawn);
        assert_eq!(waiting(HAS_PARENT), Waiting::Skip);
        assert_eq!(waiting(HERE), Waiting::AlreadyHere);
        assert_eq!(waiting(HERE | LEAVES), Waiting::WaitMore);
        assert_eq!(waiting(KNOWN), Waiting::Ask);
        assert_eq!(waiting(KNOWN | BOLT), Waiting::Spawn);
        assert_eq!(waiting(KNOWN | ASKED), Waiting::Skip);
        assert_eq!(waiting(KNOWN | ASKED | ONLINE), Waiting::Spawn);
        assert_eq!(waiting(KNOWN | ASKED | ONLINE | HAS_PARENT | PARENT_HERE), Waiting::Skip);
    }

    #[test]
    fn options() {
        assert_eq!(with_players_name(b"localhost", b"Me"), b"localhost/name=Me");
        assert_eq!(with_players_name(b"localhost/name=/port=1", b"Me"), b"localhost/name=Me/port=1");
        assert_eq!(with_players_name(b"localhost/name=You", b"Me"), b"localhost/name=You");
        assert_eq!(with_name(b"localhost/name=You/port=1", b"Me"), b"localhost/name=Me/port=1");
        assert_eq!(with_server(b"localhost", b"all/single/psw=x/new"), b"localhost/port=0/psw=x");
        assert_eq!((level_version(b"a/single/ver=2.0/alife"), level_version(b"a/single")), (&b"2.0"[..], &b"1.0"[..]));
        assert_eq!(bare_name(b"Actors\\A.B\\Body.ogf"), b"actors\\a.b\\body");
    }

    #[test]
    fn numbers_of_saves() {
        assert_eq!(leading_number(b" 12.x"), Some(12));
        assert_eq!(leading_number(b"-3"), Some(-3));
        assert_eq!(leading_number(b"x3"), None);
        assert_eq!(leading_number(b"99999999999"), None);
        assert_eq!((next_save(8, 10), next_save(9, 10), next_save(-1, 10)), (9, 0, 0));
    }
}

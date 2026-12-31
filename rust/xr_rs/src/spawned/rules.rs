//! Reading the lines, telling the keys apart, what becomes of each level of a pack, and other small rules.

use crate::math::Vec3;
use crate::num::strtof;

/// Names and their buffers in C++: one byte more than a name may have
const NAME_LIMIT: usize = 256;
/// The file that a line is from if it does not say so
pub(super) const OVERLAY_FILE: &[u8] = b"spawn_overlays.ltx";
/// Farther out a place does not count as one.
pub(crate) const POSITION_LIMIT: f32 = 100_000.0;

// ---- numbers and names ----

/// White space for `isspace`
fn is_space(c: u8) -> bool {
    c == b' ' || (9..=13).contains(&c)
}

/// White space for `_Trim`
pub(crate) fn trim(text: &[u8]) -> &[u8] {
    let start = text.iter().position(|&c| c > b' ').unwrap_or(text.len());
    let end = text.iter().rposition(|&c| c > b' ').map_or(start, |i| i + 1);
    &text[start..end]
}

/// As many numbers as `out` has room for with commas between them, none beyond `limit`, and nothing else
pub(crate) fn floats(text: &[u8], limit: f32, out: &mut [f32]) -> bool {
    let mut rest = text;
    let count = out.len();
    for (i, to) in out.iter_mut().enumerate() {
        let Some((v, len)) = strtof(rest) else { return false };
        if !v.is_finite() || v.abs() > limit {
            return false;
        }
        *to = v;
        rest = &rest[len..];
        rest = &rest[rest.iter().take_while(|&&c| is_space(c)).count()..];
        let last = i + 1 == count;
        match rest.first() {
            None if last => return true,
            Some(b',') if !last => rest = &rest[1..],
            _ => return false,
        }
    }
    true
}

/// Three numbers within the limit
pub(super) fn vector(text: &[u8]) -> Option<Vec3> {
    let mut v = [0.0; 3];
    floats(text, POSITION_LIMIT, &mut v).then(|| Vec3::new(v[0], v[1], v[2]))
}

/// A whole number between `min` and `max`. `any_base`: 0x and 0 in front mean base 16 and 8. A minus is only good
/// if `min` is below zero.
pub(crate) fn integer(text: &[u8], any_base: bool, min: i64, max: i64) -> Option<i64> {
    let digits = &text[text.iter().take_while(|&&c| is_space(c)).count()..];
    let (negative, digits) = match digits.first() {
        Some(b'-') => (true, &digits[1..]),
        Some(b'+') => (false, &digits[1..]),
        _ => (false, digits),
    };
    let (base, digits) = match digits {
        [b'0', b'x' | b'X', hex @ ..] if any_base => (16, hex),
        [b'0', ..] if any_base => (8, digits),
        _ => (10, digits),
    };
    if digits.is_empty() || (negative && min >= 0) {
        return None;
    }
    let mut v = 0_i64;
    for &c in digits {
        let d = (c as char).to_digit(base)?;
        v = v.saturating_mul(base as i64).saturating_add(d as i64);
    }
    let v = if negative { -v } else { v };
    (min..=max).contains(&v).then_some(v)
}

/// "level" or "level:x,y,z"
pub(crate) fn endpoint(text: &[u8]) -> Option<(&[u8], Option<[f32; 3]>)> {
    if text.len() >= NAME_LIMIT {
        return None;
    }
    let text = trim(text);
    let (name, point) = match text.iter().position(|&c| c == b':') {
        Some(colon) => {
            let mut point = [0.0; 3];
            if !floats(&text[colon + 1..], POSITION_LIMIT, &mut point) {
                return None;
            }
            (trim(&text[..colon]), Some(point))
        }
        None => (text, None),
    };
    (!name.is_empty()).then_some((name, point))
}

/// The level of a file "level\file" and nothing deeper
pub(super) fn level_of_file(file: &[u8]) -> Option<&[u8]> {
    let mut parts = file.split(|&c| c == b'\\');
    let level = parts.next()?;
    parts.next()?;
    parts.next().is_none().then_some(level)
}

/// Whether a section is `name` or `name@anything`
pub(super) fn section_is(section: &[u8], name: &[u8]) -> bool {
    section.strip_prefix(name).is_some_and(|rest| matches!(rest.first(), None | Some(b'@')))
}

/// The next character of a text in which `\n` and `\\` stand for others, and how many bytes stood for it
pub(crate) fn unescape(text: &[u8]) -> (u8, usize) {
    match text {
        [b'\\', b'n', ..] => (b'\n', 2),
        [b'\\', b'\\', ..] => (b'\\', 2),
        [c, ..] => (*c, 1),
        [] => (0, 0),
    }
}

pub(crate) fn is_switch(text: &[u8]) -> bool {
    [&b"true"[..], b"false", b"yes", b"no", b"on", b"off", b"1", b"0"].iter().any(|word| text.eq_ignore_ascii_case(word))
}

/// `CInifile::r_bool`
pub(super) fn is_on(text: &[u8]) -> bool {
    [&b"true"[..], b"yes", b"on", b"1"].iter().any(|on| text.eq_ignore_ascii_case(on))
}

// ---- keys ----

// What a key is
/// Known to `[spawn_patch@]`, but read apart from the others
pub(crate) const PATCH_APART: u32 = 1;
/// Only for smart covers
pub(crate) const COVER: u32 = 2;
/// Known to `[spawn_add@]`, but read apart from the others
pub(crate) const ADD_APART: u32 = 4;
/// These are what an object of either has: direction, custom_data, custom_data_cfg, story_id, spawn_story_id,
/// object_flags
const OBJECT_KEYS: [&[u8]; 6] = [b"direction", b"custom_data", b"custom_data_cfg", b"story_id", b"spawn_story_id", b"object_flags"];

/// Some of the flags above and, times 8, the number of the object's key, from 1
pub(crate) fn key_kind(key: &[u8]) -> u32 {
    let own = OBJECT_KEYS.iter().position(|&k| k == key).map_or(0, |i| i as u32 + 1);
    own * 8
        + match key {
            b"match_position" => PATCH_APART,
            b"level" | b"dest_level" | b"dest_position" | b"dest_direction" | b"box" | b"sphere" | b"restrictor_type" => PATCH_APART | ADD_APART,
            b"section" | b"position" | b"silent_mode" | b"hint" => ADD_APART,
            b"description"
            | b"loopholes"
            | b"hold_position_time"
            | b"enter_min_enemy_distance"
            | b"exit_min_enemy_distance"
            | b"is_combat_cover"
            | b"can_fire" => COVER,
            _ => 0,
        }
}

/// `RestrictionSpace::ERestrictorTypes`
pub(crate) fn restrictor_type(text: &[u8]) -> Option<u32> {
    let names: [&[u8]; 6] = [b"default_none", b"default_out", b"default_in", b"none", b"in", b"out"];
    names.iter().position(|&n| n == text).map(|i| i as u32)
}

/// The loophole that item number `index` of the list names, -1 if there is none like it and -2 for an empty item
pub(crate) fn loophole<'a>(list: &[u8], index: usize, mut known: impl Iterator<Item = &'a [u8]>) -> i32 {
    match list.split(|&c| c == b',').nth(index).map(trim) {
        None | Some(b"") => -2,
        Some(name) => known.position(|k| k == name).map_or(-1, |i| i as i32),
    }
}

// ---- places ----

/// How far a level changer reaches, one shape after the other
pub(super) fn reach(so_far: f32, shape: f32) -> f32 {
    // as _max: the first if they cannot be compared
    if so_far < shape {
        shape
    } else {
        so_far
    }
}

pub(super) fn box_reach(sides: [Vec3; 3]) -> f32 {
    let [i, j, k] = sides.map(|v| v.magnitude());
    0.5 * reach(i, reach(j, k))
}

// ---- packs ----

/// The highest number for a level that is free, not above `from`. 0: none
pub(crate) fn free_level_id(taken: &[bool; 256], from: u32) -> u32 {
    (1..=from.min(255)).rev().find(|&i| !taken[i as usize]).unwrap_or(0)
}

/// What becomes of a level of a pack
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PackLevel {
    /// The graph has the same build.
    Same,
    /// `level_cut` names it: not added, not rebuilt
    Cut,
    NotInstalled,
    /// The engine cannot load the level's map for characters.
    BadVersion,
    OtherBuild,
    /// The graph has the level already, and the installed one is no better.
    Kept,
    CutKept,
    Rebuild,
    Add,
}

/// `ours`: the build in the pack is the installed one
pub(crate) fn pack_level(present: bool, same: bool, cut: bool, installed: bool, loadable: bool, ours: bool) -> PackLevel {
    match present {
        true if same => PackLevel::Same,
        true if !installed || !loadable || !ours => PackLevel::Kept,
        true if cut => PackLevel::CutKept,
        true => PackLevel::Rebuild,
        _ if cut => PackLevel::Cut,
        _ if !installed => PackLevel::NotInstalled,
        _ if !loadable => PackLevel::BadVersion,
        _ if !ours => PackLevel::OtherBuild,
        _ => PackLevel::Add,
    }
}

/// Where an object of a pack stands, a vertex of the pack's graph, from what follows the place in its packet.
/// Only for the current version of packets
pub(super) fn packet_vertex(rest: &[u8]) -> Option<u16> {
    const VERSION: u16 = 128;
    const HAS_VERSION: u16 = 1 << 5; // M_SPAWN_VERSION
    let word = |at: usize| Some(u16::from_le_bytes([*rest.get(at)?, *rest.get(at + 1)?]));
    // the angle, the time to come back and three numbers of objects
    let flags = word(20)?;
    if flags & HAS_VERSION == 0 || word(22)? != VERSION {
        return None;
    }
    // the kinds of games and the version of the script
    let client_data = word(28)? as usize;
    // the number of the object and the size of its state
    word(30 + client_data + 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        let mut v = [0.0; 3];
        assert!(floats(b" 1 , -2.5,3e1 ", POSITION_LIMIT, &mut v));
        assert_eq!(v, [1.0, -2.5, 30.0]);
        for bad in [&b"1,2"[..], b"1,2,3,", b"1,2,3 4", b"1,,3", b"1,2,nan", b"1,2,200000", b""] {
            assert!(!floats(bad, POSITION_LIMIT, &mut v), "{}", String::from_utf8_lossy(bad));
        }
        assert_eq!(integer(b"0x1F", true, 0, 99), Some(31));
        assert_eq!(integer(b"010", true, 0, 99), Some(8));
        assert_eq!(integer(b"010", false, 0, 99), Some(10));
        assert_eq!(integer(b"-0", true, 0, 99), None);
        assert_eq!(integer(b"-1", false, -1, 99), Some(-1));
        assert_eq!(integer(b"99999999999999999999", false, -1, 0xffff_ffff), None);
        assert_eq!(integer(b"5 ", false, -1, 99), None);
    }

    #[test]
    fn places_and_files() {
        assert_eq!(endpoint(b" l01_escape : 1,2,3 "), Some((&b"l01_escape"[..], Some([1.0, 2.0, 3.0]))));
        assert_eq!(endpoint(b"l01"), Some((&b"l01"[..], None)));
        assert_eq!(endpoint(b":1,2,3"), None);
        assert_eq!(level_of_file(b"l01\\a.spawn"), Some(&b"l01"[..]));
        assert_eq!(level_of_file(b"a.spawn"), None);
        assert_eq!(level_of_file(b"a\\b\\c.spawn"), None);
    }

    #[test]
    fn keys() {
        assert_eq!(key_kind(b"story_id"), 4 * 8);
        assert_eq!(key_kind(b"level"), PATCH_APART | ADD_APART);
        assert_eq!(key_kind(b"position"), ADD_APART);
        assert_eq!(key_kind(b"Level"), 0);
        assert!(section_is(b"graph_links@mine", b"graph_links"));
        assert!(!section_is(b"graph_links_2", b"graph_links"));
        assert_eq!(loophole(b"a, b ,,c", 1, [&b"b"[..], b"a"].into_iter()), 0);
        assert_eq!(loophole(b"a, b ,,c", 2, [&b"b"[..]].into_iter()), -2);
        assert_eq!(loophole(b"a, b ,,c", 3, [&b"b"[..]].into_iter()), -1);
    }

    #[test]
    fn packs() {
        let mut taken = [false; 256];
        taken[254] = true;
        assert_eq!(free_level_id(&taken, 254), 253);
        assert_eq!(free_level_id(&[true; 256], 254), 0);
        assert_eq!(pack_level(true, false, true, true, true, true), PackLevel::CutKept);
        assert_eq!(pack_level(false, false, false, true, true, true), PackLevel::Add);
        let mut packet = vec![0; 40];
        packet[20] = 1 << 5;
        packet[22] = 128;
        packet[28] = 3;
        packet[37] = 7;
        assert_eq!(packet_vertex(&packet), Some(7));
        assert_eq!(packet_vertex(&packet[..38]), None);
    }
}

//! What NPCs remember of what they have seen, heard and been hit by, whom they fight, which things they want
//! and what they are afraid of: `CMemoryManager` and its parts in `src/xrGame`, for stalkers and mutants, and
//! what the player has in view.
//!
//! - this file: what is remembered of an object, and the lists of it.
//! - [`mind`]: all that one NPC knows, and the three lists that the members of a squad share.
//! - [`eyes`], [`ears`] and [`foes`]: how it comes to know it, and what it makes of it.
//! - [`sight`], [`sounds`], [`dangers`]: the numbers behind that.
//! - [`watcher`]: the eyes of the player and of a gun on a car, who are no NPCs.
//! - [`ffi`]: the C interface, declared for C++ in `src/xrGame/xr_rs_npc_memory.h`.
//!
//! Objects of the game are only addresses here. Who they are, the game is asked, but for their id, whether
//! they are being destroyed, and whether somebody carries them.

pub mod dangers;
pub mod ears;
pub mod eyes;
pub mod ffi;
pub mod foes;
pub(crate) mod game;
pub mod mind;
pub(crate) mod settings;
pub mod sight;
pub mod sounds;
pub(crate) mod watcher;

use crate::math::scalar::max;
use crate::math::Vec3;
use std::sync::OnceLock;

/// Address of a game object, 0 for none.
pub type Object = usize;

/// The id that stands for no object.
pub const NO_ID: u16 = 0xffff;

/// Where the fields of a `CObject` are, in bytes, and which bit of `Props` is `bDestroy`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Fields {
    pub props: u32,
    pub parent: u32,
    pub destroy_bit: u32,
    /// Where it is
    pub place: u32,
    /// `PositionStack`
    pub moments: u32,
}

/// `CObject::SavedPosition`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moment {
    pub time: u32,
    pub place: Vec3,
}

/// `CObject::PositionStack`: the newest is the last
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Moments {
    places: [Moment; 4],
    count: u32,
}

impl Moments {
    pub fn all(&self) -> &[Moment] {
        &self.places[..(self.count as usize).min(4)]
    }
    /// 0 is the last one.
    pub fn back(&self, by: u32) -> Moment {
        self.all().iter().rev().nth(by as usize).copied().unwrap_or_default()
    }
}

// SAFETY of all these: only objects that exist are in the lists, and C++ has measured the fields. The
// engine packs CObject to 4 bytes, so its pointers may lie across an 8-byte boundary.
impl Fields {
    /// Where they are in the game
    pub fn of_game() -> &'static Fields {
        static MEASURED: OnceLock<Fields> = OnceLock::new();
        MEASURED.get_or_init(crate::object::fields)
    }

    fn props(&self, object: Object) -> u32 {
        unsafe { ((object + self.props as usize) as *const u32).read_unaligned() }
    }
    /// `object_id`
    pub fn id(&self, object: Object) -> u16 {
        if object == 0 {
            NO_ID
        } else {
            self.props(object) as u16
        }
    }
    pub fn place(&self, object: Object) -> Vec3 {
        unsafe { ((object + self.place as usize) as *const Vec3).read_unaligned() }
    }
    pub fn moments(&self, object: Object) -> Moments {
        unsafe { ((object + self.moments as usize) as *const Moments).read_unaligned() }
    }
    pub fn is_destroyed(&self, object: Object) -> bool {
        self.props(object) & self.destroy_bit != 0
    }
    pub fn is_carried(&self, object: Object) -> bool {
        unsafe { ((object + self.parent as usize) as *const usize).read_unaligned() != 0 }
    }
    /// Is about to be destroyed, or somebody carries it. No object at all is gone too.
    fn is_gone(&self, object: Object) -> bool {
        object == 0 || self.is_destroyed(object) || self.is_carried(object)
    }
}

/// `SObjectParams`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub level_vertex_id: u32,
    pub position: Vec3,
}

/// `CMemoryObject`: what all that is remembered begins with.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Memory {
    pub time: u32,
    pub previous_time: u32,
    pub enabled: bool,
    pub object: Object,
    pub object_place: Place,
    /// Where the NPC was itself.
    pub own_place: Place,
    /// Who of the squad knows about it, one bit each.
    pub squad: u64,
}

/// `CVisibleObject`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub memory: Memory,
    /// Who of the squad sees it now.
    pub visible: u64,
}

/// `CHitObject`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub memory: Memory,
    pub direction: Vec3,
    pub bone: u16,
    pub amount: f32,
}

/// Something in a list that is about an object.
pub trait About {
    fn object(&self) -> Object;
}
impl About for Memory {
    fn object(&self) -> Object {
        self.object
    }
}

/// Something remembered.
pub trait Remembered: About + Copy {
    fn memory(&self) -> &Memory;
    fn memory_mut(&mut self) -> &mut Memory;
}

macro_rules! remembered {
    ($($what:ty),*) => {
        $(impl About for $what {
            fn object(&self) -> Object {
                self.memory.object
            }
        }
        impl Remembered for $what {
            fn memory(&self) -> &Memory {
                &self.memory
            }
            fn memory_mut(&mut self) -> &mut Memory {
                &mut self.memory
            }
        })*
    };
}
remembered!(Seen, Hit, sounds::Heard);

/// `std::find` with the id of an object, [`NO_ID`] for none.
pub fn find<T: About>(list: &[T], id: u16, fields: &Fields) -> Option<usize> {
    list.iter().position(|m| fields.id(m.object()) == id)
}

/// `CVisibleObjectPredicateEx`: the one about this object. Without an object, the one about none.
pub fn find_linked<T: About>(list: &[T], object: Object, fields: &Fields) -> Option<usize> {
    if object == 0 {
        return list.iter().position(|m| m.object() == 0);
    }
    let id = fields.id(object);
    list.iter().position(|m| m.object() != 0 && fields.id(m.object()) == id)
}

/// Adds something new. A full list loses the first of its oldest.
pub fn put<T: Remembered>(list: &mut Vec<T>, max_count: u32, what: T) {
    let oldest = if max_count as usize > list.len() { None } else { list.iter_mut().min_by_key(|m| m.memory().time) };
    match oldest {
        Some(oldest) => *oldest = what,
        // Also if there may be none at all: C++ wrote outside of the empty list then.
        None => list.push(what),
    }
}

/// Drops what is not on the level any more or is carried by somebody.
pub fn drop_gone<T: About>(list: &mut Vec<T>, fields: &Fields) {
    list.retain(|m| !fields.is_gone(m.object()));
}

/// What was last seen before `now - still_visible` is not visible any more to those in `mask`.
pub fn fade(list: &mut [Seen], mask: u64, still_visible: u32, now: u32) {
    for seen in list {
        if seen.memory.time.wrapping_add(still_visible) < now {
            seen.visible &= !mask;
        }
    }
}

impl Seen {
    /// Those in `mask` see it again. `now` is None if they were only told about it.
    pub fn again(&mut self, now: Option<&Memory>, mask: u64) {
        let squad = self.memory.squad | mask;
        if let Some(now) = now {
            self.memory = Memory { previous_time: self.memory.time, ..*now };
        }
        self.memory.squad = squad;
        self.memory.enabled = true;
        self.visible |= mask;
    }
}

impl Hit {
    /// The same one hits again. `mask` has the bit of the NPC in its squad, if it has one.
    pub fn again(&mut self, now: &Memory, mask: u64, amount: f32) {
        self.memory = Memory { previous_time: self.memory.time, squad: self.memory.squad | mask, ..*now };
        self.amount = max(amount, self.amount);
    }
}

/// The newest that an NPC knows of an object.
#[derive(Default)]
pub struct Recalled<'a> {
    pub last: Option<&'a Memory>,
    /// Did it see it, and is what it heard, and then what it felt, newer than that?
    pub seen: Option<usize>,
    pub is_heard: bool,
    pub is_hit: bool,
}

/// The three searches of `CMemoryManager::memory`, `memory_time` and `memory_position`. What was seen counts at
/// any time.
pub fn recall<'a>(seen: &'a [Seen], heard: &'a [sounds::Heard], hits: &'a [Hit], id: u16, fields: &Fields) -> Recalled<'a> {
    let seen_at = find(seen, id, fields);
    let mut last = seen_at.map(|i| &seen[i].memory);
    let mut is_newer = |other: Option<&'a Memory>| {
        let is_newer = other.is_some_and(|m| m.time > last.map_or(0, |last| last.time));
        if is_newer {
            last = other;
        }
        is_newer
    };
    let is_heard = is_newer(find(heard, id, fields).map(|i| &heard[i].memory));
    let is_hit = is_newer(find(hits, id, fields).map(|i| &hits[i].memory));
    Recalled { last, seen: seen_at, is_heard, is_hit }
}

/// `CAgentMemoryManager::object_information`: the same with the times before the last ones. If it was never
/// seen, the others only count if they are newer than `time`.
pub fn recall_previous<'a>(
    seen: &'a [Seen], heard: &'a [sounds::Heard], hits: &'a [Hit], id: u16, time: u32, fields: &Fields,
) -> Option<&'a Memory> {
    let mut last = find(seen, id, fields).map(|i| &seen[i].memory);
    for other in [find(heard, id, fields).map(|i| &heard[i].memory), find(hits, id, fields).map(|i| &hits[i].memory)] {
        if other.is_some_and(|m| m.previous_time > last.map_or(time, |last| last.previous_time)) {
            last = other;
        }
    }
    last
}

/// `CAgentMemoryManager::reset_memory_masks`: what one member in combat knows, all in combat know.
pub fn share_among(squad: &mut u64, in_combat: u64) {
    if *squad & in_combat != 0 {
        *squad |= in_combat;
    }
}

/// `CAgentMemoryManager::update_memory_mask`: a member has left the squad, and the ones after it move
/// up. `gone` is the bit of the one that left.
pub fn drop_member(mask: &mut u64, gone: u64) {
    let before = gone.wrapping_sub(1);
    *mask = (((gone ^ u64::MAX ^ before) & *mask) >> 1) | (*mask & before);
}

// ---- saved games ----

/// Bytes of what every memory has in a saved game, with the id of the object.
const SAVED_MEMORY: usize = 42;

/// Reads a saved game. What is missing at its end is 0.
pub struct Bytes<'a>(pub &'a [u8]);
impl Bytes<'_> {
    pub fn take<const N: usize>(&mut self) -> [u8; N] {
        let mut out = [0; N];
        let (now, later) = self.0.split_at(N.min(self.0.len()));
        out[..now.len()].copy_from_slice(now);
        self.0 = later;
        out
    }
    pub fn word(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }
    pub fn float(&mut self) -> f32 {
        f32::from_bits(self.word())
    }
    fn vector(&mut self) -> Vec3 {
        Vec3 { x: self.float(), y: self.float(), z: self.float() }
    }
    fn place(&mut self) -> Place {
        Place { level_vertex_id: self.word(), position: self.vector() }
    }
    /// The id of the object, and the rest without it: only the game knows the objects.
    fn memory(&mut self, now: u32) -> (u16, Memory) {
        let id = u16::from_le_bytes(self.take());
        let object_place = self.place();
        let own_place = self.place();
        let mut time = || now.wrapping_sub(self.word()).min(now);
        let (time, previous_time) = (time(), time());
        (id, Memory { time, previous_time, enabled: true, object: 0, object_place, own_place, squad: u64::MAX })
    }
}

fn save_vector(out: &mut Vec<u8>, v: Vec3) {
    for x in [v.x, v.y, v.z] {
        out.extend(x.to_le_bytes());
    }
}

fn save_memory(out: &mut Vec<u8>, m: &Memory, now: u32, fields: &Fields) {
    // The earlier time too is only kept if the last one is over.
    let ago = |time| if now > m.time { now.wrapping_sub(time) } else { 0 };
    out.extend(fields.id(m.object).to_le_bytes());
    for place in [m.object_place, m.own_place] {
        out.extend(place.level_vertex_id.to_le_bytes());
        save_vector(out, place.position);
    }
    out.extend(ago(m.time).to_le_bytes());
    out.extend(ago(m.previous_time).to_le_bytes());
}

/// Something remembered as it is in a saved game.
pub trait Saved: Sized {
    /// How many bytes it takes.
    const SIZE: usize;
    fn save(&self, out: &mut Vec<u8>, now: u32, fields: &Fields);
    fn load(data: &mut Bytes, now: u32) -> (u16, Self);
}

impl Saved for Seen {
    const SIZE: usize = SAVED_MEMORY + 8;

    fn save(&self, out: &mut Vec<u8>, now: u32, fields: &Fields) {
        save_memory(out, &self.memory, now, fields);
        out.extend(self.visible.to_le_bytes());
    }
    fn load(data: &mut Bytes, now: u32) -> (u16, Self) {
        let (id, memory) = data.memory(now);
        (id, Seen { memory, visible: u64::from_le_bytes(data.take()) })
    }
}

impl Saved for Hit {
    const SIZE: usize = SAVED_MEMORY + 18;

    fn save(&self, out: &mut Vec<u8>, now: u32, fields: &Fields) {
        save_memory(out, &self.memory, now, fields);
        save_vector(out, self.direction);
        out.extend(self.bone.to_le_bytes());
        out.extend(self.amount.to_le_bytes());
    }
    fn load(data: &mut Bytes, now: u32) -> (u16, Self) {
        let (id, memory) = data.memory(now);
        let direction = data.vector();
        let bone = u16::from_le_bytes(data.take());
        (id, Hit { memory, direction, bone, amount: data.float() })
    }
}

#[cfg(test)]
mod tests {
    use super::sounds::Heard;
    use super::*;

    const FIELDS: Fields = Fields { props: 0, parent: 8, destroy_bit: 1 << 26, place: 0, moments: 0 };

    fn object(id: u16, destroyed: bool, parent: usize) -> [usize; 2] {
        [id as usize | (destroyed as usize) << 26, parent]
    }
    fn memory(object: &[usize; 2], time: u32) -> Memory {
        Memory { time, enabled: true, object: object.as_ptr() as usize, squad: 1, ..Memory::default() }
    }

    #[test]
    fn lists() {
        let objects = [object(5, false, 0), object(6, true, 0), object(7, false, 1), object(8, false, 0)];
        let mut seen: Vec<Seen> =
            objects.iter().zip([30, 10, 10, 20]).map(|(o, time)| Seen { memory: memory(o, time), visible: 3 }).collect();
        assert_eq!(find(&seen, 7, &FIELDS), Some(2));
        assert_eq!(find(&seen, 9, &FIELDS), None);
        let mut full = seen.clone();
        put(&mut full, 4, seen[0]);
        assert_eq!((full.len(), full[1]), (4, seen[0]));
        put(&mut full, 5, seen[0]);
        assert_eq!(full.len(), 5);
        fade(&mut seen, 1, 5, 25);
        assert_eq!(seen.iter().map(|s| s.visible).collect::<Vec<_>>(), [3, 2, 2, 3]);
        drop_gone(&mut seen, &FIELDS);
        assert_eq!(seen.iter().map(|s| FIELDS.id(s.object())).collect::<Vec<_>>(), [5, 8]);
    }

    #[test]
    fn what_was_seen_counts_at_any_time() {
        let o = object(5, false, 0);
        let at = |time| Memory { previous_time: time, ..memory(&o, time) };
        let seen = |time| [Seen { memory: at(time), visible: 0 }];
        let heard = |time| [Heard { memory: at(time), sound_type: 1, power: 1.0 }];
        let hit = |time| [Hit { memory: at(time), direction: Vec3::default(), bone: 0, amount: 1.0 }];
        let (never, early, late) = (0, 10, 20);
        let last = |s, h, b| recall(&seen(s), &heard(h), &hit(b), 5, &FIELDS).last.map(|m| m.time);
        assert_eq!(last(never, never, never), Some(never));
        assert_eq!(last(never, early, late), Some(late));
        assert_eq!(last(late, early, early), Some(late));
        let before = |s, h, b, id, time| recall_previous(&seen(s), &heard(h), &hit(b), id, time, &FIELDS).map(|m| m.time);
        assert_eq!(before(early, late, early, 5, 30), Some(late));
        assert_eq!(before(never, early, late, 6, 0), None);
        assert_eq!(recall_previous(&[], &heard(early), &hit(early), 5, 30, &FIELDS), None);
    }

    #[test]
    fn saved_games() {
        let o = object(5, false, 0);
        let hit = Hit { memory: memory(&o, 90), direction: Vec3::new(1.0, 2.0, 3.0), bone: 4, amount: 0.5 };
        let mut bytes = vec![];
        hit.save(&mut bytes, 100, &FIELDS);
        assert_eq!(bytes.len(), Hit::SIZE);
        let (id, loaded) = Hit::load(&mut Bytes(&bytes), 200);
        let expected = Memory { time: 190, previous_time: 100, object: 0, squad: u64::MAX, ..hit.memory };
        assert_eq!((id, loaded), (5, Hit { memory: expected, ..hit }));
    }
}

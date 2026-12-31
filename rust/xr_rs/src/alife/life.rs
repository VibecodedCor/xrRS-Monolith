//! Who is where in the offline world, and whose turn it is: the lists of `alife_*_registry` and
//! `safe_map_iterator`. Only the addresses of the objects are here.

use super::host::{Host, Need, Result};
use super::spawns::Spawns;
use super::world::World;
use crate::entities::fields::{AbstractFields, Entity};
use crate::math::Vec3;
use crate::navigation::engine::{Engine, GameQuery};
use crate::navigation::game_graph::GameGraph;
use core::ffi::c_void;
use std::collections::btree_map::{BTreeMap, Entry};
use std::ops::Bound;

/// The address of an object, or of the base class of it that a list is about.
pub type Face = *mut c_void;

/// How many numbers there are for objects.
pub const NUMBERS: usize = 1 << 16;

/// All objects by number. C++ looks them up in `faces` itself.
pub struct Objects {
    faces: Box<[Face]>,
    /// Bit `n % 64` of word `n / 64`: is there an object `n`? Its address may be null while everything
    /// is being deleted.
    known: Box<[u64]>,
    count: usize,
}

impl Objects {
    fn new() -> Objects {
        Objects {
            faces: vec![core::ptr::null_mut(); NUMBERS].into(),
            known: vec![0; NUMBERS / 64].into(),
            count: 0,
        }
    }

    fn clear(&mut self) {
        self.faces.fill(core::ptr::null_mut());
        self.known.fill(0);
        self.count = 0;
    }

    pub fn addresses(&self) -> *const Face {
        self.faces.as_ptr()
    }

    pub fn has(&self, id: u16) -> bool {
        self.known[id as usize / 64] >> (id % 64) & 1 != 0
    }

    /// No if the number is taken. Then the old object stays.
    pub fn add(&mut self, id: u16, face: Face) -> bool {
        if self.has(id) {
            return false;
        }
        self.known[id as usize / 64] |= 1 << (id % 64);
        self.faces[id as usize] = face;
        self.count += 1;
        true
    }

    pub fn remove(&mut self, id: u16) -> bool {
        if !self.has(id) {
            return false;
        }
        self.known[id as usize / 64] &= !(1 << (id % 64));
        self.faces[id as usize] = core::ptr::null_mut();
        self.count -= 1;
        true
    }

    /// The object with this number, null if there is none.
    pub fn face(&self, id: u16) -> Face {
        self.faces[id as usize]
    }

    /// The object has been deleted, its number is still taken.
    pub fn deleted(&mut self, id: u16) {
        self.faces[id as usize] = core::ptr::null_mut();
    }

    /// The first object with this number or a higher one.
    pub fn from(&self, id: u32) -> Option<(u16, Face)> {
        let mut word = id as usize / 64;
        let mut bits = self.known.get(word)? & u64::MAX << (id % 64);
        while bits == 0 {
            word += 1;
            bits = *self.known.get(word)?;
        }
        let id = word * 64 + bits.trailing_zeros() as usize;
        Some((id as u16, self.faces[id]))
    }
}

/// Where the fields of a `CSE_ALifeDynamicObject` are, in bytes from its start.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Layout {
    pub id: u32,
    pub parent: u32,
    pub flags: u32,
    pub position: u32,
    pub place: u32,
    pub vertex: u32,
    pub distance: u32,
    pub online: u32,
    pub controlled: u32,
    pub alive_offline: u32,
    pub story: u32,
    pub turn: u32,
    pub spawn: u32,
}

/// `M_SPAWN_OBJECT_ASPLAYER`
const IS_ACTOR: u16 = 1 << 3;

/// An object and its fields. Every function here needs an object that exists.
#[derive(Clone, Copy)]
pub struct Object {
    pub face: Face,
    layout: Layout,
}

impl Object {
    unsafe fn at<T>(&self, offset: u32) -> *mut T {
        self.face.cast::<u8>().add(offset as usize).cast()
    }

    pub unsafe fn id(&self) -> u16 {
        self.at::<u16>(self.layout.id).read()
    }

    /// The number of the object that it is inside of.
    pub unsafe fn parent(&self) -> u16 {
        self.at::<u16>(self.layout.parent).read()
    }

    /// Is it inside another object?
    pub unsafe fn is_attached(&self) -> bool {
        self.parent() != u16::MAX
    }

    pub unsafe fn is_actor(&self) -> bool {
        self.at::<u16>(self.layout.flags).read() & IS_ACTOR != 0
    }

    pub unsafe fn is_online(&self) -> bool {
        self.at::<u8>(self.layout.online).read() != 0
    }

    pub unsafe fn set_online(&self, online: bool) {
        self.at::<u8>(self.layout.online).write(online as u8);
    }

    /// Does A-Life look after it?
    pub unsafe fn set_alive_offline(&self, is_alive: bool) {
        self.at::<u8>(self.layout.alive_offline).write(is_alive as u8);
    }

    /// Its number in the story.
    pub unsafe fn story(&self) -> u32 {
        self.at::<u32>(self.layout.story).read_unaligned()
    }

    /// The number of the template that it was made from.
    pub unsafe fn spawn(&self) -> u16 {
        self.at::<u16>(self.layout.spawn).read()
    }

    /// Does it live by itself?
    pub unsafe fn is_controlled(&self) -> bool {
        self.at::<u8>(self.layout.controlled).read() != 0
    }

    pub unsafe fn position(&self) -> Vec3 {
        self.at::<Vec3>(self.layout.position).read_unaligned()
    }

    pub unsafe fn set_position(&self, position: Vec3) {
        self.at::<Vec3>(self.layout.position).write_unaligned(position);
    }

    pub unsafe fn place(&self) -> u16 {
        self.at::<u16>(self.layout.place).read()
    }

    pub unsafe fn set_place(&self, place: u16) {
        self.at::<u16>(self.layout.place).write(place);
    }

    pub unsafe fn vertex(&self) -> u32 {
        self.at::<u32>(self.layout.vertex).read_unaligned()
    }

    pub unsafe fn set_vertex(&self, vertex: u32) {
        self.at::<u32>(self.layout.vertex).write_unaligned(vertex);
    }

    /// How far it is from the point of its place.
    pub unsafe fn distance(&self) -> f32 {
        self.at::<f32>(self.layout.distance).read_unaligned()
    }

    pub unsafe fn set_distance(&self, distance: f32) {
        self.at::<f32>(self.layout.distance).write_unaligned(distance);
    }

    /// The last round of the level in which it had its turn.
    unsafe fn turn(&self) -> *mut u64 {
        self.at(self.layout.turn)
    }
}

#[derive(Clone, Copy)]
struct Turn {
    face: Face,
    last: *mut u64,
}

/// How far one round may go.
struct Limits {
    /// Seconds from the start. None: no limit.
    whole: Option<f32>,
    /// How many objects.
    count: u32,
    /// Seconds, but only after the first object.
    after_first: Option<f32>,
}

/// A list whose objects have their turns one after the other, by number, `CSafeMapIterator`. It may
/// change while they have them.
pub struct Turns {
    all: BTreeMap<u16, Turn>,
    /// Whose turn is next. None if the list is empty.
    next: Option<u16>,
    round: u64,
}

impl Turns {
    fn new() -> Turns {
        Turns { all: BTreeMap::new(), next: None, round: 0 }
    }

    fn go_on(&mut self) {
        let after = self.next.and_then(|id| self.all.range((Bound::Excluded(id), Bound::Unbounded)).next());
        self.next = after.or_else(|| self.all.first_key_value()).map(|(id, _)| *id);
    }

    fn add(&mut self, id: u16, face: Face, last: *mut u64) -> bool {
        let Entry::Vacant(entry) = self.all.entry(id) else { return false };
        entry.insert(Turn { face, last });
        if self.next.is_none() {
            self.next = Some(id);
        }
        true
    }

    fn remove(&mut self, id: u16) -> bool {
        if !self.all.contains_key(&id) {
            return false;
        }
        if self.next == Some(id) {
            self.go_on();
        }
        self.all.remove(&id);
        if self.all.is_empty() {
            self.next = None;
        }
        true
    }

    /// Gives the objects their turns, from where the last round ended.
    ///
    /// # Safety
    /// `this` is valid and stays so. Nothing is borrowed from it while an object has its turn, which
    /// may change the list or begin a round of its own.
    unsafe fn go_round(this: *mut Turns, limits: Limits, host: Host, mut turn: impl FnMut(Face) -> Result<()>) -> Result<()> {
        if (*this).all.is_empty() {
            return Ok(());
        }
        let timer = host.start_timer();
        (*this).round += 1;
        let mut count = 0;
        while let Some(id) = (*this).next {
            if limits.whole.is_some_and(|limit| timer.seconds() >= limit) {
                break;
            }
            let Turn { face, last } = (&(*this).all)[&id];
            if last.read_unaligned() == (*this).round || count >= limits.count {
                break;
            }
            if count != 0 && limits.after_first.is_some_and(|limit| timer.seconds() >= limit) {
                break;
            }
            last.write_unaligned((*this).round);
            (*this).go_on();
            turn(face)?;
            count += 1;
        }
        Ok(())
    }

    fn from(&self, id: u32) -> Option<(u16, Face)> {
        from(&self.all, id).map(|(id, turn)| (id, turn.face))
    }
}

/// The first of a list with this number or a higher one.
fn from<T: Copy>(list: &BTreeMap<u16, T>, id: u32) -> Option<(u16, T)> {
    let id = u16::try_from(id).ok()?;
    list.range(id..).next().map(|(id, value)| (*id, *value))
}

fn add<K: Ord>(list: &mut BTreeMap<K, Face>, id: K, face: Face) -> bool {
    match list.entry(id) {
        Entry::Vacant(entry) => {
            entry.insert(face);
            true
        }
        Entry::Occupied(_) => false,
    }
}

struct Place {
    level: u8,
    objects: BTreeMap<u16, Face>,
}

struct Level {
    id: u8,
    turns: Turns,
    /// Is there no limit of time in the next round?
    free: bool,
}

/// Which list C++ goes through or changes.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum List {
    Objects,
    Terrains,
    Squads,
    /// Those who are updated while they are offline.
    Scheduled,
    /// On the level where the player is.
    Level,
    /// At a place of the game graph.
    Place,
}

/// `XrRsLifeSettings`: C++ reads them where they are.
#[repr(C)]
#[derive(Default)]
pub struct Settings {
    pub switch_distance: f32,
    pub switch_factor: f32,
    /// Nearer than this an object goes online, and offline when it is farther away than the next.
    pub online_distance: f32,
    pub offline_distance: f32,
    /// How many scheduled objects have their turn in one round.
    pub objects_per_update: u32,
    /// How long that may take, 0: no limit.
    pub scheduled_microseconds: u32,
    /// The share of the monsters in the time for a round of the level.
    pub monster_factor: f32,
}

pub struct Life {
    layout: Layout,
    pub settings: Settings,
    pub objects: Objects,
    terrains: BTreeMap<u16, Face>,
    squads: BTreeMap<u16, Face>,
    stories: BTreeMap<u32, Face>,
    scheduled: Turns,
    places: Vec<Place>,
    level: Option<Level>,
    /// For the level, once there is one: those who are not at a place.
    waiting: Vec<Face>,
    /// The player.
    pub actor: Option<Face>,
    /// The time for a round of the level.
    level_seconds: f32,
    /// When there was the last one, in milliseconds.
    level_round_at: u32,
    /// Finds ways over a game graph of so many places.
    engine: Option<(u32, Engine)>,
    /// What a new game begins with.
    pub spawns: Spawns,
    pub world: World,
}

impl Life {
    pub fn new(layout: Layout) -> Life {
        Life {
            layout,
            settings: Settings::default(),
            objects: Objects::new(),
            terrains: BTreeMap::new(),
            squads: BTreeMap::new(),
            stories: BTreeMap::new(),
            scheduled: Turns::new(),
            places: Vec::new(),
            level: None,
            waiting: Vec::new(),
            actor: None,
            level_seconds: 0.0,
            level_round_at: 0,
            engine: None,
            spawns: Spawns::default(),
            world: World::default(),
        }
    }

    /// Before another game. The settings stay, and the address of the objects by number.
    pub fn clear(&mut self) {
        self.objects.clear();
        self.terrains.clear();
        self.squads.clear();
        self.stories.clear();
        self.scheduled = Turns::new();
        self.places.clear();
        self.level = None;
        self.waiting.clear();
        self.actor = None;
        self.spawns = Spawns::default();
    }

    /// Its fields can be used while it exists.
    pub fn object(&self, face: Face) -> Object {
        Object { face, layout: self.layout }
    }

    /// The object with this number as [`crate::entities`] knows it.
    ///
    /// # Safety
    /// Its fields are used only while it exists.
    pub unsafe fn entity<'a>(&self, id: u16) -> Option<Entity<'a>> {
        let face = self.objects.face(id);
        // Both know where its number is
        let fields = self.layout.id as isize - core::mem::offset_of!(AbstractFields, id) as isize;
        (!face.is_null()).then(|| Entity::new(face.byte_offset(fields).cast()))
    }

    /// Is it in the list of what lies on the level?
    pub fn is_on_level(&self, id: u16) -> bool {
        self.level.as_ref().is_some_and(|level| level.turns.all.contains_key(&id))
    }

    pub fn has_level(&self) -> bool {
        self.level.is_some()
    }

    /// The level where the player is.
    pub fn level_id(&self) -> Option<u8> {
        self.level.as_ref().map(|level| level.id)
    }

    /// A way over some kinds of terrain, with the last place first. No if there is none.
    pub fn find_way(&mut self, graph: &GameGraph, from: u32, to: u32, terrains: &[[u8; 4]], way: &mut Vec<u32>) -> bool {
        let count = graph.vertices().len() as u32;
        if self.engine.as_ref().is_none_or(|(size, _)| *size != count) {
            self.engine = Some((count, Engine::new(count)));
        }
        let Some((_, engine)) = &mut self.engine else { return false };
        let found = engine.search_game(graph, from, GameQuery::Terrain(to, terrains));
        if found {
            way.clear();
            way.extend(engine.path.iter().rev());
        }
        found
    }

    pub fn add(&mut self, list: List, id: u16, face: Face) -> bool {
        match list {
            List::Objects => self.objects.add(id, face),
            List::Terrains => add(&mut self.terrains, id, face),
            List::Squads => add(&mut self.squads, id, face),
            _ => false,
        }
    }

    pub fn remove(&mut self, list: List, id: u16) -> bool {
        match list {
            List::Objects => self.objects.remove(id),
            List::Terrains => self.terrains.remove(&id).is_some(),
            List::Squads => self.squads.remove(&id).is_some(),
            List::Scheduled => self.scheduled.remove(id),
            List::Level => self.level.as_mut().is_some_and(|level| level.turns.remove(id)),
            List::Place => false,
        }
    }

    /// No if the number is taken.
    pub fn add_story(&mut self, id: u32, face: Face) -> bool {
        add(&mut self.stories, id, face)
    }

    pub fn remove_story(&mut self, id: u32) -> bool {
        self.stories.remove(&id).is_some()
    }

    pub fn story(&self, id: u32) -> Option<Face> {
        self.stories.get(&id).copied()
    }

    /// `last` is where the object keeps the last round in which it had its turn.
    pub fn schedule(&mut self, id: u16, face: Face, last: *mut u64) -> bool {
        self.scheduled.add(id, face, last)
    }

    pub fn is_scheduled(&self, id: u16) -> bool {
        self.scheduled.all.contains_key(&id)
    }

    /// The first of a list with this number or a higher one. `place` is for `List::Place`.
    pub fn from(&self, list: List, place: u32, id: u32) -> Option<(u16, Face)> {
        match list {
            List::Objects => self.objects.from(id),
            List::Terrains => from(&self.terrains, id),
            List::Squads => from(&self.squads, id),
            List::Scheduled => self.scheduled.from(id),
            List::Level => self.level.as_ref()?.turns.from(id),
            List::Place => from(&self.places.get(place as usize)?.objects, id),
        }
    }

    pub fn size(&self, list: List, place: u32) -> usize {
        match list {
            List::Objects => self.objects.count,
            List::Terrains => self.terrains.len(),
            List::Squads => self.squads.len(),
            List::Scheduled => self.scheduled.all.len(),
            List::Level => self.level.as_ref().map_or(0, |level| level.turns.all.len()),
            List::Place => self.places.get(place as usize).map_or(0, |place| place.objects.len()),
        }
    }

    /// Takes the places of the game graph, by the levels they are on. Nobody is at any of them yet.
    pub fn set_places(&mut self, levels: &[u8]) {
        self.places = levels.iter().map(|&level| Place { level, objects: BTreeMap::new() }).collect();
    }

    /// The level where the player is, with everybody who is there.
    ///
    /// # Safety
    /// The objects in the lists exist.
    pub unsafe fn start_level(&mut self, id: u8) {
        self.level = Some(Level { id, turns: Turns::new(), free: true });
        let there = self.places.iter().filter(|place| place.level == id);
        let faces: Vec<Face> = there.flat_map(|place| place.objects.values().copied()).collect();
        for face in faces.into_iter().chain(core::mem::take(&mut self.waiting)) {
            self.enter_level(face);
        }
    }

    /// Adds an object to the level, if that is where it is.
    ///
    /// # Safety
    /// The object exists.
    pub unsafe fn enter_level(&mut self, face: Face) {
        let object = self.object(face);
        let Some(level) = &mut self.level else { return };
        if self.places.get(object.place() as usize).is_some_and(|place| place.level == level.id) {
            level.turns.add(object.id(), face, object.turn());
        }
    }

    /// `CALifeGraphRegistry::add`. `stays`: is the object offline, and does it use the AI map? No if
    /// it should get a place that there is not.
    ///
    /// # Safety
    /// The object exists.
    pub unsafe fn enter(&mut self, face: Face, place: u16, stays: bool, update_level: bool) -> bool {
        let object = self.object(face);
        let mut is_place = true;
        if stays {
            match self.places.get_mut(place as usize) {
                Some(there) => {
                    add(&mut there.objects, object.id(), face);
                }
                None => is_place = false,
            }
            object.set_place(place);
        } else if self.level.is_none() && update_level {
            self.waiting.push(face);
            object.set_place(place);
        }
        if update_level && (place as usize) < self.places.len() {
            self.enter_level(face);
        }
        is_place
    }

    /// `CALifeGraphRegistry::remove`. `has_place`: does the object use the AI map?
    pub fn leave(&mut self, id: u16, place: u16, has_place: bool, update_level: bool) {
        if has_place {
            if let Some(there) = self.places.get_mut(place as usize) {
                there.objects.remove(&id);
            }
        }
        if update_level {
            self.remove(List::Level, id);
        }
    }

    pub fn set_switch_distance(&mut self, distance: f32) {
        let factor = self.settings.switch_factor;
        self.settings.switch_distance = distance;
        self.settings.online_distance = distance * (1.0 - factor);
        self.settings.offline_distance = distance * (1.0 + factor);
    }

    /// The time for a round of the level. The rest is for the monsters.
    pub fn set_process_time(&mut self, microseconds: i32, monster_factor: f32) {
        self.level_seconds = microseconds as f32 * (1.0 - monster_factor) / 1000000.0;
    }

    /// Is it time for a round of the level? With a time limit for the scheduled objects, that happens
    /// only now and then, by the least and the most milliseconds between two updates.
    pub fn is_level_due(&mut self, now: u32, min: u32, max: u32) -> bool {
        let interval = (min.max(30) + (1000 + max) / 2) / 2;
        let due = self.settings.scheduled_microseconds == 0 || now.wrapping_sub(self.level_round_at) >= interval;
        if due {
            self.level_round_at = now;
        }
        due
    }

    /// Gives the objects on the level their turns. `next_is_free`: without a limit of time in the next
    /// round.
    ///
    /// # Safety
    /// `this` is valid until the round has ended. So is every object in the list.
    pub unsafe fn level_round(this: *mut Life, next_is_free: bool, host: Host, turn: impl FnMut(Face) -> Result<()>) -> Result<()> {
        let Some(level) = &mut (*this).level else { return Ok(()) };
        if level.turns.all.is_empty() {
            return Ok(());
        }
        let whole = (!level.free).then_some((*this).level_seconds);
        let turns = &raw mut level.turns;
        Turns::go_round(turns, Limits { whole, count: u32::MAX, after_first: None }, host, turn)?;
        if let Some(level) = &mut (*this).level {
            level.free = next_is_free;
        }
        Ok(())
    }

    /// Updates some of those who are offline.
    ///
    /// # Safety
    /// As for `level_round`.
    pub unsafe fn scheduled_round(this: *mut Life, host: Host) -> Result<()> {
        let count = (*this).settings.objects_per_update;
        let seconds = (*this).settings.scheduled_microseconds as f32 / 1000000.0;
        let after_first = ((count as usize) < (*this).scheduled.all.len() && seconds > 0.0).then_some(seconds);
        let limits = Limits { whole: None, count, after_first };
        Turns::go_round(&raw mut (*this).scheduled, limits, host, |face| host.act(Need::Update, face))
    }

    /// For the test rig: the number of rounds of a list, and whose turn is next.
    pub fn turns(&self, list: List) -> (u64, Option<u16>) {
        let turns = match list {
            List::Level => self.level.as_ref().map(|level| &level.turns),
            _ => Some(&self.scheduled),
        };
        turns.map_or((0, None), |turns| (turns.round, turns.next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objects_by_number() {
        let mut objects = Objects::new();
        let face = |n: usize| n as Face;
        for id in [0, 63, 64, 40000, 65535] {
            assert!(objects.add(id, face(id as usize + 1)));
        }
        assert!(!objects.add(64, face(7)));
        assert_eq!(objects.from(0), Some((0, face(1))));
        assert_eq!(objects.from(1), Some((63, face(64))));
        assert_eq!(objects.from(64), Some((64, face(65))));
        assert_eq!(objects.from(65), Some((40000, face(40001))));
        assert_eq!(objects.from(65535), Some((65535, face(65536))));
        assert_eq!(objects.from(65536), None);
        objects.deleted(63);
        assert_eq!(objects.from(1), Some((63, face(0))));
        assert!(objects.remove(63) && !objects.remove(63));
        assert_eq!(objects.count, 4);
    }
}

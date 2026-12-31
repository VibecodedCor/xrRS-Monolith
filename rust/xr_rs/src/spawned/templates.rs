//! The list of all objects that a new game starts with, as mods change it: which there are, by which names, whose
//! story ids are taken, and which file each came from.

use super::host::{show, Spawns, Thing, ALIFE};
use crate::math::Vec3;
use crate::navigation::whole_map::Map;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(super) type Id = u16;
/// No object, and for a story id: none
pub(super) const NO_ID: Id = Id::MAX;
pub(super) const NO_STORY: u32 = u32::MAX;
/// How far from the place that a line names an object may be
const MATCH_TOLERANCE: f32 = 0.5;
/// The same name on the same level within this distance is the same object
const SAME_OBJECT_TOLERANCE: f32 = 1.0;

/// The same name without regard to case, because the reader of configs makes the names of sections small
fn key(name: &[u8]) -> Vec<u8> {
    name.to_ascii_lowercase()
}

/// Whether this one is nearer than the best so far, or as near if `or_same`
fn nearer(a: Vec3, b: Vec3, or_same: bool, best: &mut f32) -> bool {
    let distance = a.distance_to(b);
    if if or_same { distance > *best } else { distance >= *best } {
        return false;
    }
    *best = distance;
    true
}

/// Which story ids are taken
#[derive(Default)]
struct Taken(HashSet<u32>);

impl Taken {
    fn claim(&mut self, id: u32) -> bool {
        id == NO_STORY || self.0.insert(id)
    }

    /// Whether an object that has `old` may have `new`
    fn change(&mut self, old: u32, new: u32) -> bool {
        if old == new {
            return true;
        }
        let good = self.claim(new);
        if good {
            self.0.remove(&old);
        }
        good
    }
}

/// A place is known to be like one that was there before
#[derive(Debug, PartialEq)]
pub(super) struct Drift {
    /// The nearest object of the same section on the level, within a metre
    pub(super) renamed: Id,
    /// The first of the same name on another level
    pub(super) moved: Id,
    pub(super) distance: f32,
}

pub(super) struct Template {
    pub(super) thing: Thing,
    /// The file that added it. Those of the game itself have none.
    source: Option<String>,
}

#[derive(Default)]
pub(super) struct Templates {
    /// Names are not unique. The ids of each are in rising order.
    names: HashMap<Vec<u8>, Vec<Id>>,
    pub(super) all: BTreeMap<Id, Template>,
    /// Those of the scripts and those of the spawns
    stories: [Taken; 2],
    /// The id that the next object gets. That of a removed one is never used again.
    pub(super) next: Id,
}

fn stories(thing: &Thing) -> [u32; 2] {
    if thing.look.is(ALIFE) {
        [thing.look.story, thing.look.spawn_story]
    } else {
        [NO_STORY; 2]
    }
}

impl Templates {
    pub(super) fn load(spawns: Spawns) -> Self {
        let mut templates = Templates::default();
        for (id, thing) in spawns.all() {
            templates.load_one(id, thing);
        }
        templates
    }

    /// One of the game's own
    fn load_one(&mut self, id: Id, thing: Thing) {
        self.names.entry(key(thing.look.name())).or_default().push(id);
        for (taken, story) in self.stories.iter_mut().zip(stories(&thing)) {
            taken.claim(story);
        }
        self.all.insert(id, Template { thing, source: None });
        if id >= self.next {
            self.next = id.wrapping_add(1);
        }
    }

    /// Whether each story id of an object that comes now is still free, which then is taken
    pub(super) fn claim_stories(&mut self, thing: &Thing) -> [bool; 2] {
        let [a, b] = &mut self.stories;
        let ids = stories(thing);
        [a.claim(ids[0]), b.claim(ids[1])]
    }

    /// One more. Its id
    pub(super) fn add(&mut self, thing: Thing, source: &str) -> Id {
        let id = self.next;
        self.names.entry(key(thing.look.name())).or_default().push(id);
        self.all.insert(id, Template { thing, source: Some(source.into()) });
        self.next = id.wrapping_add(1);
        id
    }

    /// Out of the list and out of the game
    pub(super) fn remove(&mut self, spawns: Spawns, id: Id) {
        self.forget(id);
        spawns.remove(id);
    }

    fn forget(&mut self, id: Id) {
        let Some(gone) = self.all.remove(&id) else { return };
        for (taken, story) in self.stories.iter_mut().zip(stories(&gone.thing)) {
            taken.0.remove(&story);
        }
        if let Some(ids) = self.names.get_mut(&key(gone.thing.look.name())) {
            ids.retain(|&i| i != id);
        }
    }

    /// Whether an object that has `old` may have `new`, which it then has
    pub(super) fn change_story(&mut self, spawn: bool, old: u32, new: u32) -> bool {
        self.stories[spawn as usize].change(old, new)
    }
    /// `spawn`: the ids of the spawns, not those of the scripts
    pub(super) fn story_taken(&self, spawn: bool, id: u32) -> bool {
        self.stories[spawn as usize].0.contains(&id)
    }

    pub(super) fn get(&self, id: Id) -> &Thing {
        &self.all[&id].thing
    }
    /// The file that has added an object
    pub(super) fn source(&self, id: Id) -> &str {
        self.all.get(&id).and_then(|t| t.source.as_deref()).unwrap_or("base")
    }

    pub(super) fn named(&self, name: &[u8]) -> &[Id] {
        self.names.get(&key(name)).map_or(&[], |ids| ids)
    }

    /// The object that a line means, by its name and, if several have it, its place
    pub(super) fn find(&self, name: &[u8], place: Option<Vec3>) -> Result<Id, String> {
        let ids = self.named(name);
        let Some(&first) = ids.first() else { return Err("no spawn template with that name".into()) };
        let first_name = self.get(first).look.name();
        if let Some(other) = ids.iter().map(|&id| self.get(id).look.name()).find(|n| *n != first_name) {
            let cut = |n: &[u8]| show(&n[..n.len().min(96)]);
            return Err(format!("templates {} and {} differ only in case, rename one", cut(first_name), cut(other)));
        }
        let Some(place) = place else {
            return match ids.len() {
                1 => Ok(first),
                n => Err(format!("{n} templates share this name, add match_position = x,y,z")),
            };
        };
        let (mut best, mut found) = (f32::MAX, first);
        for &id in ids {
            if nearer(self.get(id).look.position, place, false, &mut best) {
                found = id;
            }
        }
        if best > MATCH_TOLERANCE {
            return Err(format!("no template with that name within {MATCH_TOLERANCE:.1} m of match_position (nearest {best:.1} m)"));
        }
        Ok(found)
    }

    /// The level that an object of the list is on
    fn level(&self, id: Id, graph: &Map) -> Option<u32> {
        level_of(self.get(id), graph)
    }

    /// The same object if it is there already, among those with an id below `end`
    pub(super) fn same(&self, graph: &Map, name: &[u8], level: u32, place: Vec3, end: u32) -> Option<Id> {
        self.named(name)
            .iter()
            .copied()
            .filter(|&id| u32::from(id) < end)
            .find(|&id| self.level(id, graph) == Some(level) && self.get(id).look.position.distance_to(place) <= SAME_OBJECT_TOLERANCE)
    }

    /// Whether an object that a pack has added looks like one from before it, with an id below `end`, that the pack's
    /// author has renamed or moved. `rebuilt`: the pack has built its level anew, so only the first is asked.
    pub(super) fn drift(&self, graph: &Map, object: &Thing, end: Id, rebuilt: bool) -> Drift {
        let mut drift = Drift { renamed: NO_ID, moved: NO_ID, distance: SAME_OBJECT_TOLERANCE };
        let level = level_of(object, graph);
        for (&id, other) in self.all.range(..end) {
            // The same section has the same address.
            if other.thing.look.section == object.look.section
                && level_of(&other.thing, graph) == level
                && nearer(other.thing.look.position, object.look.position, true, &mut drift.distance)
            {
                drift.renamed = id;
            }
        }
        if !rebuilt {
            let elsewhere = |id: &Id| self.level(*id, graph).is_some_and(|l| Some(l) != level);
            drift.moved = self.named(object.look.name()).iter().copied().filter(|&id| id < end).find(elsewhere).unwrap_or(NO_ID);
        }
        drift
    }
}

pub(super) fn level_of(thing: &Thing, graph: &Map) -> Option<u32> {
    if thing.look.is(ALIFE) {
        graph.level_of(thing.look.vertex)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::host::Look;
    use super::*;
    use std::ffi::CStr;

    fn thing(name: &'static CStr, x: f32, stories: [u32; 2]) -> Thing {
        let mut look = Look::example(name, Vec3::new(x, 0.0, 0.0));
        (look.kind, look.story, look.spawn_story) = (ALIFE, stories[0], stories[1]);
        Thing { at: std::ptr::null_mut(), look }
    }

    #[test]
    fn ids_and_stories() {
        let mut t = Templates::default();
        t.load_one(3, thing(c"Box", 0.0, [7, NO_STORY]));
        let second = thing(c"box", 0.0, [7, 7]);
        assert_eq!((t.claim_stories(&second), t.add(second, "a.ltx")), ([false, true], 4));
        assert_eq!((t.named(b"BOX"), t.source(3), t.source(4)), (&[3, 4][..], "base", "a.ltx"));
        assert!(!t.change_story(true, 1, 7) && t.change_story(true, 7, 8) && t.change_story(true, 5, 7));
        t.forget(3);
        assert_eq!((t.named(b"box"), t.next), (&[4][..], 5));
        assert_eq!(t.claim_stories(&thing(c"c", 0.0, [7, NO_STORY])), [true, true]);
    }

    #[test]
    fn finds_by_place() {
        let mut t = Templates::default();
        for id in 0..3 {
            t.load_one(id, thing(c"a", id as f32, [NO_STORY; 2]));
        }
        assert_eq!(t.find(b"A", Some(Vec3::new(1.9, 0.0, 0.0))), Ok(2));
        assert_eq!(t.find(b"a", None), Err("3 templates share this name, add match_position = x,y,z".into()));
        let far = t.find(b"a", Some(Vec3::new(4.0, 0.0, 0.0))).unwrap_err();
        assert!(far.ends_with("within 0.5 m of match_position (nearest 2.0 m)"));
    }
}

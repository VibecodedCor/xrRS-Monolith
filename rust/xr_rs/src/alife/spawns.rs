//! What a new game begins with, from `alife_spawn_registry` and `alife_surge_manager`: the templates of
//! the spawn file, and which of them become objects. The templates themselves are C++ objects, and here
//! is only what the choice needs.

use super::host::{Host, Need, Result};
use super::life::Life;
use crate::math::random::Random;
use std::collections::{BTreeMap, BTreeSet};

/// `CSE_Abstract::ESpawnFlags`
mod flag {
    pub const ENABLED: u32 = 1;
    pub const ON_SURGE_ONLY: u32 = 2;
    pub const SINGLE_ITEM_ONLY: u32 = 4;
    pub const IF_DESTROYED_ONLY: u32 = 8;
    pub const INFINITE_COUNT: u32 = 16;
}

/// `INVALID_SPAWN_STORY_ID`
const NO_STORY: u32 = u32::MAX;

/// `XrRsLifeTemplate`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Template {
    pub flags: u32,
    /// Its number in the story, `NO_STORY` if it has none.
    pub story: u32,
    /// The number in the list of templates.
    pub id: u16,
    /// The number of the template that its object is made from.
    pub spawn: u16,
}

/// `XrRsLifeTemplateEdge`: a template that may come out of another one.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Edge {
    pub from: u16,
    pub to: u16,
    pub weight: f32,
}

struct Vertex {
    flags: u32,
    spawn: u16,
    edges: Vec<(u16, f32)>,
}

/// The templates are a graph. Those without edges are real ones, the others say which of their edges
/// are taken: every one with its own chance, or one of them by weight.
#[derive(Default)]
pub struct Spawns {
    all: BTreeMap<u16, Vertex>,
    stories: BTreeMap<u32, u16>,
    /// Those that do not come out of others, by number.
    roots: Vec<u16>,
    random: Random,
}

impl Spawns {
    pub fn new(templates: &[Template], edges: &[Edge], seed: i32) -> Spawns {
        let mut spawns = Spawns { random: Random::new(seed), ..Spawns::default() };
        for t in templates {
            spawns.all.insert(t.id, Vertex { flags: t.flags, spawn: t.spawn, edges: Vec::new() });
            if t.story != NO_STORY {
                spawns.stories.insert(t.story, t.id); // the last one counts
            }
        }
        for edge in edges {
            if let Some(from) = spawns.all.get_mut(&edge.from) {
                from.edges.push((edge.to, edge.weight));
            }
        }
        let targets: BTreeSet<u16> = edges.iter().map(|edge| edge.to).collect();
        spawns.roots = spawns.all.keys().filter(|id| !targets.contains(id)).copied().collect();
        spawns
    }

    pub fn has(&self, id: u16) -> bool {
        self.all.contains_key(&id)
    }

    /// The numbers of all templates, in rising order.
    pub fn ids(&self) -> impl Iterator<Item = u16> + '_ {
        self.all.keys().copied()
    }

    pub fn story(&self, id: u32) -> Option<u16> {
        self.stories.get(&id).copied()
    }

    /// The templates that become objects now. `there` are those that objects have been made from.
    fn choose(&mut self, there: &BTreeSet<u16>) -> BTreeSet<u16> {
        let Spawns { all, roots, random, .. } = self;
        let mut choice = Choice { all, there, random, chosen: BTreeSet::new() };
        for &root in &*roots {
            choice.take(root);
        }
        choice.chosen
    }
}

struct Choice<'a> {
    all: &'a BTreeMap<u16, Vertex>,
    there: &'a BTreeSet<u16>,
    random: &'a mut Random,
    chosen: BTreeSet<u16>,
}

impl<'a> Choice<'a> {
    fn take(&mut self, id: u16) {
        let Some(vertex) = self.all.get(&id) else { return };
        if !self.can_spawn(vertex) {
            return;
        }
        if vertex.edges.is_empty() {
            self.chosen.insert(vertex.spawn);
        } else if vertex.flags & flag::SINGLE_ITEM_ONLY != 0 {
            self.take_one(vertex);
        } else {
            for &(to, weight) in &vertex.edges {
                if self.random.rand_f_max(1.0) < weight {
                    self.take(to);
                }
            }
        }
    }

    /// One of the edges, by weight.
    fn take_one(&mut self, vertex: &'a Vertex) {
        if vertex.flags & flag::IF_DESTROYED_ONLY != 0 && self.is_there(vertex) {
            return;
        }
        let all = vertex.edges.iter().fold(0.0, |sum, edge| sum + edge.1);
        let dice = self.random.rand_f_max(all);
        if dice >= all {
            return;
        }
        let mut sum = 0.0;
        let chosen = vertex.edges.iter().find(|edge| {
            sum += edge.1;
            sum > dice
        });
        if let Some(&(to, _)) = chosen {
            self.take(to);
        }
    }

    /// The engine has no spawns with a limited count or at a certain time any more.
    fn can_spawn(&self, vertex: &Vertex) -> bool {
        const NEEDED: u32 = flag::ENABLED | flag::INFINITE_COUNT | flag::ON_SURGE_ONLY;
        vertex.flags & NEEDED == NEEDED && (vertex.flags & flag::IF_DESTROYED_ONLY == 0 || !self.there.contains(&vertex.spawn))
    }

    /// Is it there already, or anything that comes out of it?
    fn is_there(&self, vertex: &Vertex) -> bool {
        if vertex.edges.is_empty() {
            return self.there.contains(&vertex.spawn);
        }
        vertex.edges.iter().any(|(to, _)| self.all.get(to).is_some_and(|vertex| self.is_there(vertex)))
    }
}

/// `CALifeSurgeManager::spawn_new_objects`
///
/// # Safety
/// `life` and the objects in it are valid.
pub unsafe fn spawn_new(life: *mut Life, host: Host) -> Result<()> {
    let mut there = BTreeSet::new();
    let mut next = 0;
    while let Some((id, face)) = (*life).objects.from(next) {
        let spawn = (*life).object(face).spawn();
        if (*life).spawns.has(spawn) {
            there.insert(spawn);
        }
        next = id as u32 + 1;
    }
    for id in (*life).spawns.choose(&there) {
        // some have no number of an object, or one that is not there
        if (*life).spawns.has(id) {
            host.number(Need::CreateFrom, core::ptr::null_mut(), id as u32)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots_and_stories() {
        let template = |id, story| Template { flags: 1 | 2 | 16, story, id, spawn: id };
        let edges = [Edge { from: 3, to: 5, weight: 2.0 }, Edge { from: 3, to: 9, weight: 0.0 }];
        let mut spawns = Spawns::new(&[template(3, 8), template(5, NO_STORY), template(7, 8), template(9, NO_STORY)], &edges, 1);
        assert_eq!(spawns.roots, [3, 7]);
        assert_eq!((spawns.story(8), spawns.story(NO_STORY)), (Some(7), None));
        assert_eq!(spawns.choose(&BTreeSet::new()).into_iter().collect::<Vec<_>>(), [5, 7]);
        assert_eq!(spawns.ids().collect::<Vec<_>>(), [3, 5, 7, 9]);
    }
}

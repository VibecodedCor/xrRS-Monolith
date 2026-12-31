//! Which zones a level has, and in which of them each NPC has to stay or may not go. Ported from
//! `CSpaceRestrictionManager` and what it was made of (`src/xrGame/space_restriction*.cpp`,
//! `restrictor_volume.cpp`). `restrictions.rs` has the geometry.
//!
//! Zones have names, and an NPC has two lists of them with commas in between. A list is an area here, and so
//! is each single zone. An area can be asked for before its zones are there, and a zone can leave the level
//! while NPCs still have it: then every place counts as inside.

use super::level_graph::LevelGraph;
use super::restrictions::{self, Area, Limits, Member, Near, Part, Sides, Touched, Volume, Zones};
use crate::collide_form::ZoneShape;
use crate::math::{Matrix, Sphere, Vec3, EPS_L};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// `time_to_delete`: how long an area is kept that no one has, in ms.
const KEPT_FOR: u32 = 300_000;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- one zone ----------------------------------------------------------------------------------

/// Hands over where a zone is now, the sphere around it and its shapes.
pub type Look = dyn Fn(&mut dyn FnMut(&Matrix, Sphere, &[ZoneShape])) + Send;

/// The shapes of a zone at their place on the level.
#[derive(Default)]
struct Placed {
    bounds: Sphere,
    spheres: Vec<Sphere>,
    boxes: Vec<Sides>,
}

impl Placed {
    fn volume(&self) -> Volume<'_> {
        Volume { bounds: self.bounds, spheres: &self.spheres, boxes: &self.boxes }
    }
}

struct Seen {
    /// None once the object of the game is gone. Its last place stays.
    look: Option<Box<Look>>,
    /// `Zone::moves` when it was looked at
    moves: u32,
    placed: Arc<Placed>,
}

/// `CSpaceRestrictor`, which tells when it has moved and is looked at when that matters.
pub struct Zone {
    moves: AtomicU32,
    seen: Mutex<Seen>,
}

impl Zone {
    pub fn new(look: Box<Look>) -> Zone {
        Zone { moves: AtomicU32::new(1), seen: Mutex::new(Seen { look: Some(look), moves: 0, placed: Arc::default() }) }
    }

    pub fn moved(&self) {
        self.moves.fetch_add(1, Ordering::Release);
    }

    /// From here on `look` is not called any more.
    pub fn close(&self) {
        lock(&self.seen).look = None;
    }

    /// `CSpaceRestrictor::inside`
    pub fn touches(&self, s: &Sphere) -> bool {
        self.placed().1.volume().touches(s)
    }

    /// `CSpaceRestrictor::volume`, with the number of moves it belongs to
    fn placed(&self) -> (u32, Arc<Placed>) {
        let mut seen = lock(&self.seen);
        let moves = self.moves.load(Ordering::Acquire);
        if seen.moves != moves {
            let mut placed = None;
            if let Some(look) = &seen.look {
                look(&mut |place, bounds, shapes| {
                    let (mut spheres, mut boxes) = (Vec::new(), Vec::new());
                    restrictions::place_shapes(place, shapes, |s| spheres.push(s), |b| boxes.push(b));
                    placed = Some(Placed { bounds, spheres, boxes });
                });
            }
            seen.moves = moves;
            if let Some(placed) = placed {
                seen.placed = Arc::new(placed);
            }
        }
        (moves, seen.placed.clone())
    }

    /// The sphere around it as it is now, whether it has told of a move or not.
    fn bounds(&self) -> Sphere {
        let seen = lock(&self.seen);
        let mut result = seen.placed.bounds;
        if let Some(look) = &seen.look {
            look(&mut |_, bounds, _| result = bounds);
        }
        result
    }

    /// `CSpaceRestrictionShape::build_border`
    fn border(&self, level: &LevelGraph) -> Vec<u32> {
        let placed = self.placed().1;
        let mut border = Vec::new();
        if let Some(look) = &lock(&self.seen).look {
            let zone = [Member::Zone(placed.volume())];
            look(&mut |place, _, shapes| border = restrictions::border_of_zone(level, &Area { zones: &zone[..] }, place, shapes));
        }
        border
    }
}

// ---- areas -------------------------------------------------------------------------------------

type Names = Box<[u8]>;
type Id = usize;

/// Things with a number that stays the same, so that others can have it.
struct Shelf<T> {
    items: Vec<Option<T>>,
    free: Vec<Id>,
}

impl<T> Default for Shelf<T> {
    fn default() -> Self {
        Shelf { items: Vec::new(), free: Vec::new() }
    }
}

impl<T> Shelf<T> {
    fn add(&mut self, item: T) -> Id {
        let id = self.free.pop().unwrap_or_else(|| {
            self.items.push(None);
            self.items.len() - 1
        });
        self.items[id] = Some(item);
        id
    }
    fn ids(&self) -> impl Iterator<Item = Id> {
        0..self.items.len()
    }
    /// Takes the thing with this number away if `is_old` says so.
    fn take_if(&mut self, id: Id, is_old: impl FnOnce(&T) -> bool) -> Option<T> {
        let item = self.items[id].take_if(|item| is_old(item));
        if item.is_some() {
            self.free.push(id);
        }
        item
    }
}

impl<T> std::ops::Index<Id> for Shelf<T> {
    type Output = T;
    fn index(&self, id: Id) -> &T {
        self.items[id].as_ref().expect("a number of something that is there")
    }
}

impl<T> std::ops::IndexMut<Id> for Shelf<T> {
    fn index_mut(&mut self, id: Id) -> &mut T {
        self.items[id].as_mut().expect("a number of something that is there")
    }
}

/// `CTimeIntrusiveBase`: how many have a thing, and since when no one has.
#[derive(Default)]
struct Uses {
    count: u32,
    unused_since: u32,
}

impl Uses {
    fn add(&mut self) {
        self.count += 1;
    }
    fn remove(&mut self, now: u32) {
        self.count -= 1;
        if self.count == 0 {
            self.unused_since = now;
        }
    }
    fn touch(&mut self, now: u32) {
        if self.count == 0 {
            self.unused_since = now;
        }
    }
    fn is_old(&self, now: u32) -> bool {
        self.count == 0 && now >= self.unused_since.wrapping_add(KEPT_FOR)
    }
}

enum What {
    /// Zones that are not on the level, or not all of them, or that no one has looked at yet. A single zone that
    /// is missing stays so until it comes.
    Waiting,
    Zone {
        zone: Arc<Zone>,
        /// Of the zone, which only has to be asked again once it has moved
        placed: RefCell<(u32, Arc<Placed>)>,
    },
    Several {
        zones: Vec<Id>,
        /// Around all of them
        bounds: Sphere,
    },
}

/// `CSpaceRestrictionBridge` with its `CSpaceRestrictionShape` or `CSpaceRestrictionComposition`
struct Region {
    names: Names,
    what: What,
    border: Vec<u32>,
    /// `m_accessible_neighbour_border`
    exits: Option<Vec<u32>>,
    uses: Uses,
}

impl Region {
    fn waiting(names: &[u8]) -> Region {
        Region { names: names.into(), what: What::Waiting, border: Vec::new(), exits: None, uses: Uses::default() }
    }
    fn is_ready(&self) -> bool {
        !matches!(self.what, What::Waiting)
    }
    /// Asks a single zone, if it is near.
    fn with_volume<R>(&self, near: Near, ask: impl FnOnce(Member) -> R) -> Option<R> {
        let What::Zone { zone, placed } = &self.what else { return Some(ask(Member::Missing)) };
        let mut placed = placed.borrow_mut();
        if placed.0 != zone.moves.load(Ordering::Acquire) {
            *placed = zone.placed();
        }
        let volume = placed.1.volume();
        near.may_touch(&volume.bounds).then(|| ask(Member::Zone(volume)))
    }
}

/// An area as the geometry asks for it.
#[derive(Clone, Copy)]
struct Asked<'a> {
    regions: &'a Shelf<Region>,
    region: &'a Region,
}

impl Zones for Asked<'_> {
    fn any_touches(&self, s: &Sphere) -> bool {
        self.any_touches_part(Near::new(s.p, s.r), || [*s], Part::Any)
    }

    fn any_touches_part<const N: usize>(&self, near: Near, spheres: impl FnOnce() -> [Sphere; N], part: Part) -> bool {
        let (zones, bounds) = match &self.region.what {
            What::Waiting => return true,
            What::Zone { .. } => {
                let ask = |zone: Member| Touched::new(spheres(), part, None).is_ok_and(|mut touched| touched.add(&zone));
                return self.region.with_volume(near, ask).unwrap_or(false);
            }
            What::Several { zones, bounds } => (zones, bounds),
        };
        if !near.may_touch(bounds) {
            return false;
        }
        let (mut spheres, mut touched) = (Some(spheres), None);
        for &zone in zones {
            // Some(answer) once there is one
            let answer = self.regions[zone].with_volume(near, |zone| {
                if let Some(spheres) = spheres.take() {
                    match Touched::new(spheres(), part, Some(bounds)) {
                        Ok(new) => touched = Some(new),
                        Err(answer) => return Some(answer),
                    }
                }
                touched.as_mut().is_some_and(|t| t.add(&zone)).then_some(true)
            });
            if let Some(answer) = answer.flatten() {
                return answer;
            }
        }
        false
    }
}

// ---- who may go where --------------------------------------------------------------------------

/// `CSpaceRestriction`: a pair of lists, for all NPCs that have the same.
struct Rule {
    /// The names of zones to stay in and of those to keep out of, in order
    names: [Names; 2],
    /// Their areas, from the first time that someone asks. None if there are no names.
    areas: [Option<Id>; 2],
    is_ready: bool,
    border: Vec<u32>,
    exits: Option<Vec<u32>>,
    uses: Uses,
}

/// `CClientRestriction`
#[derive(Default)]
struct Npc {
    rule: Option<Id>,
    /// What it has without the zones that all have, as it was given
    base: [Names; 2],
}

/// `ERestrictorTypes`, as far as it matters here
#[derive(Clone, Copy, PartialEq)]
pub enum Everyone {
    /// All NPCs have to stay in this zone but those that must not go in there.
    StaysIn = 0,
    /// All NPCs have to keep out of this zone but those that must stay in there.
    KeepsOut = 1,
}

/// `CSpaceRestrictionManager`. Everywhere the first list is of the zones to stay in ("out restrictions" in C++) and the
/// second one of those to keep out of ("in restrictions"). `now` is the time of the game in ms.
#[derive(Default)]
pub struct Restrictions {
    regions: Shelf<Region>,
    region_of: HashMap<Names, Id>,
    rules: Shelf<Rule>,
    rule_of: HashMap<[Names; 2], Id>,
    npcs: BTreeMap<u16, Npc>,
    /// The zones that all NPCs have
    defaults: [Names; 2],
    /// Whose border is closed to searches now
    closed: HashSet<u16>,
}

impl Restrictions {
    /// `CSpaceRestrictionHolder::restriction`
    fn region(&mut self, names: &[u8], now: u32) -> Option<Id> {
        if names.is_empty() {
            return None;
        }
        let names: Names = restrictions::normalize(names).into();
        let id = match self.region_of.get(&names) {
            Some(&id) => id,
            None => {
                self.forget_old_regions(now);
                let id = self.regions.add(Region::waiting(&names));
                self.region_of.insert(names, id);
                id
            }
        };
        // As in C++, looking an area up has it for a moment, which counts as use. Otherwise an area of a zone that never
        // comes would be made again each time, and each time all old ones would be looked for and thrown away.
        self.regions[id].uses.touch(now);
        Some(id)
    }

    /// `CSpaceRestrictionHolder::collect_garbage`. Zones that are on the level stay.
    fn forget_old_regions(&mut self, now: u32) {
        for id in self.regions.ids() {
            let is_old = |r: &Region| !matches!(r.what, What::Zone { .. }) && r.uses.is_old(now);
            if let Some(region) = self.regions.take_if(id, is_old) {
                self.region_of.remove(&region.names);
                self.leave(region.what, now);
            }
        }
    }

    /// The zones of an area that is gone have one user less.
    fn leave(&mut self, what: What, now: u32) {
        if let What::Several { zones, .. } = what {
            zones.into_iter().for_each(|zone| self.regions[zone].uses.remove(now));
        }
    }

    /// `CSpaceRestrictionManager::collect_garbage`
    fn forget_old_rules(&mut self, now: u32) {
        for id in self.rules.ids() {
            if let Some(rule) = self.rules.take_if(id, |rule| rule.uses.is_old(now)) {
                self.rule_of.remove(&rule.names);
                rule.areas.into_iter().flatten().for_each(|area| self.regions[area].uses.remove(now));
            }
        }
    }

    fn asked(&self, area: Id) -> Area<Asked<'_>> {
        Area { zones: Asked { regions: &self.regions, region: &self.regions[area] } }
    }

    fn limits(&self, rule: &Rule) -> Limits<Asked<'_>> {
        let [within, without] = rule.areas.map(|area| area.map(|area| self.asked(area)));
        Limits { within, without }
    }

    fn border_of(&self, area: Option<Id>) -> &[u32] {
        area.map_or(&[], |area| &self.regions[area].border)
    }

    /// `CSpaceRestrictionComposition::initialize`: several zones become an area once all of them are there.
    fn make_region_ready(&mut self, id: Id, level: &LevelGraph, now: u32) -> bool {
        if self.regions[id].is_ready() {
            return true;
        }
        let names = self.regions[id].names.clone();
        let names: Vec<&[u8]> = restrictions::items(&names).collect();
        if names.len() <= 1 {
            return false;
        }
        let mut zones = Vec::with_capacity(names.len());
        for name in names {
            match self.region(name, now) {
                Some(zone) if self.regions[zone].is_ready() => zones.push(zone),
                _ => return false,
            }
        }
        let spheres: Vec<Sphere> = zones.iter().filter_map(|&zone| match &self.regions[zone].what {
            What::Zone { zone, .. } => Some(zone.bounds()),
            _ => None,
        }).collect();
        let borders: Vec<u32> = zones.iter().flat_map(|&zone| self.regions[zone].border.iter().copied()).collect();
        zones.iter().for_each(|&zone| self.regions[zone].uses.add());
        self.regions[id].what = What::Several { zones, bounds: restrictions::around(&spheres) };
        self.regions[id].border = restrictions::border_of_union(level, &self.asked(id), &borders);
        true
    }

    /// `CSpaceRestriction::initialize`
    fn make_rule_ready(&mut self, id: Id, level: &LevelGraph, now: u32) -> bool {
        if self.rules[id].is_ready {
            return true;
        }
        for i in 0..2 {
            if self.rules[id].areas[i].is_none() {
                let names = self.rules[id].names[i].clone();
                let area = self.region(&names, now);
                area.into_iter().for_each(|area| self.regions[area].uses.add());
                self.rules[id].areas[i] = area;
            }
        }
        let areas = self.rules[id].areas;
        let ready = areas.map(|area| area.is_none_or(|area| self.make_region_ready(area, level, now)));
        if ready != [true; 2] {
            return false;
        }
        if areas[0].is_some() {
            let border = self.limits(&self.rules[id]).border(level, || self.border_of(areas[0]), || self.border_of(areas[1]));
            self.rules[id].border = border;
        }
        self.rules[id].is_ready = true;
        true
    }

    /// `CSpaceRestrictionManager::restriction`
    fn rule(&mut self, names: [&[u8]; 2]) -> Option<Id> {
        if names.iter().all(|names| names.is_empty()) {
            return None;
        }
        let names: [Names; 2] = names.map(|names| restrictions::normalize(names).into());
        if let Some(&id) = self.rule_of.get(&names) {
            return Some(id);
        }
        let new = Rule { names: names.clone(), areas: [None; 2], is_ready: false, border: Vec::new(), exits: None, uses: Uses::default() };
        let id = self.rules.add(new);
        self.rule_of.insert(names, id);
        Some(id)
    }

    fn rule_of_npc(&self, npc: u16) -> Option<Id> {
        self.npcs.get(&npc)?.rule
    }

    /// Gives an NPC zones to stay in and zones to keep out of, in place of those it had.
    pub fn restrict(&mut self, npc: u16, names: [&[u8]; 2], now: u32) {
        let [within, without] = names;
        // What everyone has does not count for an NPC with other orders.
        let all = |i: usize, own: &[u8], other: &[u8]| restrictions::join(own, &restrictions::without(&self.defaults[i], other));
        let merged = [all(0, within, without), all(1, without, within)];
        let rule = self.rule([&merged[0], &merged[1]]);
        rule.into_iter().for_each(|rule| self.rules[rule].uses.add());
        let old = self.npcs.insert(npc, Npc { rule, base: names.map(Names::from) });
        self.release(old, now);
        self.forget_old_rules(now);
    }

    fn release(&mut self, npc: Option<Npc>, now: u32) {
        if let Some(rule) = npc.and_then(|npc| npc.rule) {
            self.rules[rule].uses.remove(now);
        }
    }

    /// `unrestrict`: the NPC is gone.
    pub fn forget(&mut self, npc: u16, now: u32) {
        self.closed.remove(&npc);
        if self.npcs.is_empty() {
            return;
        }
        let old = self.npcs.remove(&npc);
        self.release(old, now);
        self.forget_old_rules(now);
    }

    /// `change_restrictions`, `add_restrictions` and `remove_restrictions`: takes zones from both lists of an NPC and then adds
    /// some.
    pub fn change(&mut self, npc: u16, add: Option<[&[u8]; 2]>, remove: Option<[&[u8]; 2]>, now: u32) {
        if self.rule_of_npc(npc).is_none() {
            if let Some(add) = add {
                self.restrict(npc, add, now);
            }
            return;
        }
        let mut lists = self.npcs[&npc].base.clone().map(Vec::from);
        for (i, list) in lists.iter_mut().enumerate() {
            if let Some(remove) = remove {
                *list = restrictions::without(list, remove[i]);
            }
            if let Some(add) = add {
                *list = restrictions::join(list, add[i]);
            }
        }
        self.restrict(npc, [&lists[0], &lists[1]], now);
    }

    fn on_defaults_changed(&mut self, now: u32) {
        let all: Vec<u16> = self.npcs.keys().copied().collect();
        for npc in all {
            let base = self.npcs[&npc].base.clone();
            self.restrict(npc, [&base[0], &base[1]], now);
        }
    }

    /// `register_restrictor`: a zone has come. Whoever has its name in a list has the zone from now on; borders that were made
    /// before stay as they are.
    pub fn add(&mut self, name: &[u8], zone: Arc<Zone>, everyone: Option<Everyone>, level: &LevelGraph, now: u32) {
        if let Some(everyone) = everyone {
            let list = &mut self.defaults[everyone as usize];
            let both = [&list[..], name].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(&b',');
            let new = restrictions::normalize(&both).into();
            if std::mem::replace(list, new) != self.defaults[everyone as usize] {
                self.on_defaults_changed(now);
            }
        }
        let placed = RefCell::new(zone.placed());
        let border = zone.border(level);
        self.replace(name, What::Zone { zone, placed }, border, now);
    }

    /// `change_implementation`: whoever has this area has something else from now on.
    fn replace(&mut self, name: &[u8], what: What, border: Vec<u32>, now: u32) {
        let id = *self.region_of.entry(name.into()).or_insert_with(|| self.regions.add(Region::waiting(name)));
        let region = &mut self.regions[id];
        region.border = border;
        region.exits = None;
        let old = std::mem::replace(&mut region.what, what);
        self.leave(old, now);
    }

    /// `unregister_restrictor`: a zone has gone.
    pub fn remove(&mut self, name: &[u8], now: u32) {
        if !self.region_of.contains_key(name) {
            return;
        }
        for i in 0..2 {
            if let Some(rest) = restrictions::remove(&self.defaults[i], name) {
                self.defaults[i] = rest.into();
                self.on_defaults_changed(now);
                break;
            }
        }
        self.replace(name, What::Waiting, Vec::new(), now);
        self.forget_old_regions(now);
    }

    /// `accessible(sphere)`
    pub fn allows(&mut self, npc: u16, s: &Sphere, level: &LevelGraph, now: u32) -> bool {
        let Some(rule) = self.rule_of_npc(npc).filter(|&rule| self.make_rule_ready(rule, level, now)) else { return true };
        let rule = &self.rules[rule];
        self.limits(rule).allows(level, s, || self.border_of(rule.areas[0]), || self.border_of(rule.areas[1]))
    }

    /// `accessible(level_vertex_id, radius)`
    pub fn allows_cell(&mut self, npc: u16, cell: u32, radius: f32, level: &LevelGraph, now: u32) -> bool {
        if cell == u32::MAX {
            return false;
        }
        let Some(rule) = self.rule_of_npc(npc).filter(|&rule| self.make_rule_ready(rule, level, now)) else { return true };
        self.limits(&self.rules[rule]).allows_cell(level, cell, radius)
    }

    /// `accessible_nearest`: see `Limits::nearest`.
    pub fn nearest(&mut self, npc: u16, position: Vec3, level: &LevelGraph, now: u32) -> Option<(u32, Option<Vec3>)> {
        let id = self.rule_of_npc(npc)?;
        if self.rules[id].areas == [None; 2] {
            self.make_rule_ready(id, level, now); // no one has asked yet where the NPC may go
        }
        match self.rules[id].areas {
            [Some(_), _] => {
                if self.rules[id].exits.is_none() {
                    self.make_rule_ready(id, level, now);
                    let rule = &self.rules[id];
                    let exits = self.limits(rule).exits(level, &rule.border, true);
                    self.rules[id].exits = Some(exits);
                }
                let rule = &self.rules[id];
                self.limits(rule).nearest(level, rule.exits.as_deref()?, position, true)
            }
            [None, Some(area)] => {
                let make_exits = self.regions[area].exits.is_none();
                if make_exits {
                    self.make_region_ready(area, level, now);
                }
                let limits = Limits { within: Some(self.asked(area)), without: None };
                if make_exits {
                    let exits = limits.exits(level, &self.regions[area].border, false);
                    self.regions[area].exits = Some(exits);
                }
                let limits = Limits { within: Some(self.asked(area)), without: None };
                limits.nearest(level, self.regions[area].exits.as_deref()?, position, false)
            }
            [None, None] => None,
        }
    }

    /// The cells that are closed while a way of the NPC is looked for: `add_border` and `remove_border`.
    pub fn border(&self, npc: u16) -> &[u32] {
        self.rule_of_npc(npc).map_or(&[], |rule| self.border_of_rule(&self.rules[rule]))
    }

    /// `CRestrictedObject::add_border`: a way of the NPC is about to be looked for. Gives what that closes: nothing for one who is
    /// outside of where it may go already.
    pub fn close_border(&mut self, npc: u16, from: From, level: &LevelGraph, now: u32) -> &[u32] {
        let is_allowed = match from {
            From::Cell(cell) => self.allows_cell(npc, cell, EPS_L, level, now),
            From::Place(place) => self.allows(npc, &Sphere { p: place, r: EPS_L }, level, now),
        };
        if !is_allowed {
            return &[];
        }
        self.closed.insert(npc);
        self.border(npc)
    }

    /// `CRestrictedObject::remove_border`: gives what that opens again.
    pub fn open_border(&mut self, npc: u16) -> &[u32] {
        if self.closed.remove(&npc) { self.border(npc) } else { &[] }
    }

    /// `CRestrictedObject::add_restrictions` and `remove_restrictions` with zones by number: those that the NPC only now starts to
    /// mind, or stops to mind. The server has to know of them.
    pub fn changes<'a>(&self, npc: u16, lists: [&[Named<'a>]; 2], starts: bool) -> [Vec<Named<'a>>; 2] {
        let minded = self.names(npc);
        // As in C++, a part of another name counts too.
        let is_in = |names: &[u8], name: &[u8]| name.is_empty() || names.windows(name.len()).any(|part| part == name);
        std::array::from_fn(|i| lists[i].iter().copied().filter(|zone| is_in(minded[i], zone.name) != starts).collect())
    }

    fn border_of_rule<'a>(&'a self, rule: &'a Rule) -> &'a [u32] {
        match rule.areas {
            _ if !rule.is_ready => &[],
            [Some(_), _] => &rule.border,
            [None, area] => self.border_of(area),
        }
    }

    /// The borders of all pairs of lists that an NPC has, to draw them.
    pub fn borders(&self) -> impl Iterator<Item = &[u32]> {
        self.rules.items.iter().flatten().filter(|rule| rule.uses.count > 0).map(|rule| self.border_of_rule(rule))
    }

    /// `out_restrictions` and `in_restrictions`: all that an NPC has.
    pub fn names(&self, npc: u16) -> [&[u8]; 2] {
        self.rule_of_npc(npc).map_or([&[]; 2], |rule| self.rules[rule].names.each_ref().map(|names| &names[..]))
    }

    /// `base_out_restrictions` and `base_in_restrictions`
    pub fn base_names(&self, npc: u16) -> [&[u8]; 2] {
        self.npcs.get(&npc).map_or([&[]; 2], |npc| npc.base.each_ref().map(|names| &names[..]))
    }

    /// `default_out_restrictions` and `default_in_restrictions`
    pub fn default_names(&self) -> [&[u8]; 2] {
        self.defaults.each_ref().map(|names| &names[..])
    }
}

/// Where a way starts
#[derive(Clone, Copy)]
pub enum From {
    Cell(u32),
    Place(Vec3),
}

/// A zone with its number in the game
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Named<'a> {
    pub id: u16,
    pub name: &'a [u8],
}

/// Puts the names of zones behind a list.
pub fn joined(names: &[u8], more: &[Named]) -> Vec<u8> {
    let mut all = names.to_vec();
    for zone in more {
        if !all.is_empty() {
            all.push(b',');
        }
        all.extend_from_slice(zone.name);
    }
    all
}

/// One for the level, which any thread may ask.
pub struct Shared(Mutex<Restrictions>);

impl Shared {
    pub fn new() -> Shared {
        Shared(Mutex::default())
    }
    pub fn lock(&self) -> MutexGuard<'_, Restrictions> {
        lock(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(zones: &Restrictions, npc: u16) -> [String; 2] {
        zones.names(npc).map(|names| String::from_utf8(names.to_vec()).unwrap())
    }

    #[test]
    fn zones_by_number() {
        let mut zones = Restrictions::default();
        zones.restrict(7, [b"camp_1,gate", b""], 0);
        let zone = |id, name: &'static str| Named { id, name: name.as_bytes() };
        let all = [zone(1, "camp_1"), zone(2, "tower"), zone(3, "camp")]; // the last one is a part of the first one
        assert_eq!(zones.changes(7, [&all, &all], true), [vec![all[1]], all.to_vec()]);
        assert_eq!(zones.changes(7, [&all, &all], false), [vec![all[0], all[2]], vec![]]);
        assert_eq!(joined(b"", &all[..2]), b"camp_1,tower");
        assert_eq!(joined(b"gate", &all[..2]), b"gate,camp_1,tower");
    }

    #[test]
    fn lists_of_npcs() {
        let mut zones = Restrictions { defaults: [b"all"[..].into(), b"camp"[..].into()], ..Default::default() };
        zones.restrict(7, [b"b,a", b""], 0);
        assert_eq!(names(&zones, 7), ["a,all,b", "camp"]);
        // Who has to stay in the camp is not kept out of it
        zones.change(7, Some([b"camp", b""]), Some([b"b", b""]), 0);
        assert_eq!(names(&zones, 7), ["a,all,camp", ""]);
        assert_eq!(zones.base_names(7), [&b"a,camp"[..], b""]);
        assert_eq!(names(&zones, 8), ["", ""]);
        zones.forget(7, 0);
        assert_eq!(names(&zones, 7), ["", ""]);
    }

    #[test]
    fn npcs_share_what_they_have_until_it_is_old() {
        let mut zones = Restrictions::default();
        zones.restrict(1, [b"a,b", b""], 0);
        zones.restrict(2, [b"b,a", b""], 0);
        assert_eq!(zones.rule_of_npc(1), zones.rule_of_npc(2));
        zones.forget(1, 10);
        zones.forget(2, 20);
        zones.restrict(3, [b"c", b""], KEPT_FOR + 19);
        assert_eq!(zones.rule_of.len(), 2);
        zones.restrict(3, [b"c", b""], KEPT_FOR + 20);
        assert_eq!(zones.rule_of.len(), 1);
    }

    #[test]
    fn looking_an_area_up_keeps_it() {
        let mut zones = Restrictions::default();
        let missing = zones.region(b"missing", KEPT_FOR);
        zones.region(b"other", 2 * KEPT_FOR - 1);
        assert_eq!((zones.region(b"missing", 2 * KEPT_FOR - 1), zones.region_of.len()), (missing, 2));
        zones.region(b"third", 3 * KEPT_FOR - 1);
        assert_eq!(zones.region_of.len(), 1);
    }

    #[test]
    fn a_zone_that_is_closed_stays_where_it_was() {
        let at = Arc::new(Mutex::new(0.0));
        let its = at.clone();
        let zone = Zone::new(Box::new(move |out| {
            let bounds = Sphere { p: Vec3::new(*its.lock().unwrap(), 0.0, 0.0), r: 1.0 };
            out(&Matrix::rotate_y(0.0), bounds, &[]);
        }));
        let place = |zone: &Zone| zone.placed().1.bounds.p.x;
        assert_eq!(place(&zone), 0.0);
        *at.lock().unwrap() = 5.0;
        assert_eq!((place(&zone), zone.bounds().p.x), (0.0, 5.0));
        zone.moved();
        assert_eq!(place(&zone), 5.0);
        *at.lock().unwrap() = 9.0;
        zone.close();
        zone.moved();
        assert_eq!((place(&zone), zone.bounds().p.x), (5.0, 5.0));
    }
}

//! The marks on the maps and their list, which were `CMapLocation`, `CRelationMapLocation` and `CMapManager`: what a mark remembers, where
//! it is, when it is shown, and what it puts on a map. Its windows are in [`super::map_spot`], the maps in [`super::map_view`].
//!
//! The list is updated by the game's second thread while the main thread draws, so nothing is held while the game is asked.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)]

use crate::scripts::listeners::Event;
use crate::things;
use crate::scripts::owners::Carrier;
use core::ffi::c_void;
use super::map::pointer_alpha;
use crate::creatures;
use crate::alife::known;
use crate::core_code::stream::{Reader, Writer};
use crate::rules::relations;
use super::map_doors::{self, MarkFace, OnServer, ServerState};
use super::map_spot::{Kind, Spot};
use super::native::map_face;
use crate::engine_device;
use crate::scripts::{ask, bind::offer::Text};
use super::map_view::View;
use super::map_window;
use super::page::{clock, joined, said, translated, Element, Layout, Name};
use super::shared::{Rc, RefCell};
use super::xml::Node;
use crate::quests;
use crate::math::{Vec2, Vec3};
use crate::num::atoi;
use crate::save_game::{self, MapMark, Saved, MAP_MARK_IS_SAVED};
use core::cell::Cell;
use core::ffi::CStr;
use core::ptr::null;
use core::sync::atomic::{AtomicU64, Ordering};
use std::collections::{BTreeMap, HashSet};
use std::ffi::CString;
use std::sync::Mutex;

/// What scripts do when marks are gone
const LOST: &CStr = c"_G.COnMapLocationRemoved";

/// Of saved games: the lowest eight
mod flag {
    pub const SAVED: u32 = super::MAP_MARK_IS_SAVED;
    pub const NOT_OFFLINE: u32 = 1 << 1;
    pub const ENDS: u32 = 1 << 2;
    pub const AT_PLAYER: u32 = 1 << 3;
    pub const POINTS: u32 = 1 << 4;
    pub const SHOWN: u32 = 1 << 5;
    pub const COLLIDES: u32 = 1 << 6;
    pub const HINT: u32 = 1 << 7;
}

/// No object, or no place on the graph of levels
const NONE: u16 = u16::MAX;
/// The mark of somebody who is dead
const DEAD: &CStr = c"deadbody_location";

/// Names of types, levels and tasks. There are few of them, and they stay.
pub type Word = &'static CStr;

pub fn word(text: &CStr) -> Word {
    static WORDS: Mutex<Option<HashSet<Word>>> = Mutex::new(None);
    let mut words = WORDS.lock().unwrap_or_else(|e| e.into_inner());
    let words = words.get_or_insert_default();
    words.get(text).copied().unwrap_or_else(|| {
        let word: Word = Box::leak(text.into());
        words.insert(word);
        word
    })
}

/// Keeps a name as long as it is the same.
fn follow(kept: &Cell<Word>, now: &CStr) {
    if kept.get() != now {
        kept.set(word(now));
    }
}

/// `map_spots.xml`, which says how the types of marks look
static FILE: Shared<RefCell<Option<Rc<Layout>>>> = Shared(RefCell::new(None));

/// For the rig `oracle/save_game`, which has no windows
#[cfg(not(windows))]
#[doc(hidden)]
pub static WITHOUT_LOOKS: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// What both threads use, with nothing in it that would mind
struct Shared<T>(T);
unsafe impl<T> Send for Shared<T> {}
unsafe impl<T> Sync for Shared<T> {}

/// The file with the looks of all marks
pub unsafe fn looks() -> Rc<Layout> {
    let known = FILE.0.borrow().clone();
    known.unwrap_or_else(|| {
        let file = Rc::new(Layout::open(c"map_spots.xml"));
        *FILE.0.borrow_mut() = Some(file.clone());
        file
    })
}

/// The element of a type for one of the maps
pub(super) unsafe fn look(file: &Layout, kind: &CStr, map: &[u8]) -> Element {
    file.element(&joined(&[kind.to_bytes(), b":", map], 512))
}

/// How a mark looks on the minimap: the paths of its spot and its arrow, which may be empty. None: it has no spot there
pub unsafe fn minimap_look(file: &Layout, kind: &CStr) -> Option<(CString, CString)> {
    let look = look(file, kind, b"mini_map");
    let path = |name| joined(&[look.text(name)], 512);
    Some((path(c"spot"), path(c"pointer"))).filter(|paths| !paths.0.is_empty())
}

/// What a mark shows on one of the maps
#[derive(Default)]
struct Looks {
    spot: RefCell<Option<Rc<Spot>>>,
    arrow: RefCell<Option<Rc<Spot>>>,
    /// Around it, with an arrow and without
    borders: [RefCell<Option<Rc<Spot>>>; 2],
    border_paths: RefCell<[CString; 2]>,
}

/// The map of the level, the minimap, and the large mark of a task on the first
const MAPS: [(&[u8], &CStr, Kind); 3] = [
    (b"level_map", c"level_map_spot_border", Kind::Plain),
    (b"mini_map", c"mini_map_spot_border", Kind::Minimap),
    (b"complex_spot", c"complex_map_spot_border", Kind::Task),
];
const LEVEL: usize = 0;
const MINIMAP: usize = 1;
const TASK: usize = 2;

/// `CMapLocation`, of which C++ and scripts only know the address
pub struct Mark {
    /// Counted up from mark to mark, never the same again
    pub number: u64,
    pub object: u16,
    pub kind: Word,
    server: OnServer,
    /// Of somebody whose mark follows how they stand to this player
    player: Option<u16>,
    /// The type that it looks like now
    looks_like: Cell<Word>,
    flags: Cell<u32>,
    /// When it ends, in ms
    until: Cell<u32>,
    /// The frame it was last updated in
    updated: Cell<u32>,
    in_world: Cell<Vec3>,
    /// The same from above
    place: Cell<Vec2>,
    on_map: Cell<Vec2>,
    level: Cell<Word>,
    /// Where on the graph the name of its level comes from
    named_at: Cell<u16>,
    /// The ends of the way to another level, and where that leaves this one
    way: Cell<(u16, u16)>,
    exit: Cell<u16>,
    is_actual: Cell<bool>,
    /// These are of marks for people. The object is seen, and no other mark is there for it.
    seen: Cell<bool>,
    on_minimap: Cell<bool>,
    on_level_map: Cell<bool>,
    hint: RefCell<CString>,
    /// The task that has made it, or empty
    task: Cell<Word>,
    maps: [Looks; 3],
    /// Windows from before the screen was changed. Scripts may still know them.
    old: RefCell<Vec<Rc<Spot>>>,
}

unsafe impl Send for Mark {}
unsafe impl Sync for Mark {}

impl Mark {
    /// `player`: for people. The game stops if there is no such type.
    unsafe fn new(kind: &CStr, object: u16, player: Option<u16>) -> Rc<Mark> {
        let kind = word(kind);
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let mark = Rc::new(Mark {
            number: NUMBER.fetch_add(1, Ordering::Relaxed),
            object,
            kind,
            server: map_doors::on_server(object),
            player,
            looks_like: Cell::new(kind),
            flags: Cell::new(flag::HINT | flag::SHOWN),
            until: Cell::new(0),
            updated: Cell::new(u32::MAX),
            in_world: Cell::new(Vec3::ZERO),
            place: Cell::new(Vec2::new(10000.0, 10000.0)),
            on_map: Cell::default(),
            level: Cell::new(c""),
            named_at: Cell::new(NONE),
            way: Cell::new((NONE, NONE)),
            exit: Cell::new(NONE),
            is_actual: Cell::new(true),
            seen: Cell::new(false),
            on_minimap: Cell::new(true),
            on_level_map: Cell::new(true),
            hint: RefCell::default(),
            task: Cell::new(c""),
            maps: Default::default(),
            old: RefCell::default(),
        });
        #[cfg(not(windows))]
        if WITHOUT_LOOKS.load(Ordering::Relaxed) {
            return mark;
        }
        mark.load(kind, false);
        mark.set(flag::SHOWN, true);
        mark
    }

    // ---- what it remembers ----

    fn has(&self, flag: u32) -> bool {
        self.flags.get() & flag != 0
    }
    fn set(&self, flag: u32, on: bool) {
        self.flags.set(if on { self.flags.get() | flag } else { self.flags.get() & !flag });
    }
    pub fn is_shown(&self) -> bool {
        self.has(flag::SHOWN)
    }
    pub fn show(&self, on: bool) {
        self.set(flag::SHOWN, on);
    }
    /// An arrow points to it.
    pub fn points(&self) -> bool {
        self.is_shown() && self.has(flag::POINTS)
    }
    pub fn point(&self, on: bool) {
        self.set(flag::POINTS, on);
    }
    pub fn collides(&self) -> bool {
        self.has(flag::COLLIDES)
    }
    pub fn save_it(&self) {
        self.set(flag::SAVED, true);
    }
    pub fn has_hint(&self) -> bool {
        self.has(flag::HINT)
    }
    /// Lives as long as the table of texts. Null: it has none
    pub unsafe fn hint(&self) -> Name {
        if !self.has_hint() {
            return null();
        }
        let hint = self.hint.borrow().clone();
        translated(&hint).as_ptr()
    }
    pub fn set_hint(&self, hint: &CStr) {
        let is_off = hint == c"disable_hint";
        if is_off {
            self.set(flag::HINT, false);
        }
        *self.hint.borrow_mut() = if is_off { CString::default() } else { hint.into() };
    }
    /// The type that it looks like now
    pub fn looks_like(&self) -> Word {
        self.looks_like.get()
    }
    /// The same for a script, which sees it change
    pub fn place_there(&self) -> *const Vec2 {
        self.place.as_ptr()
    }
    /// On that level, from above
    pub fn place(&self) -> Vec2 {
        self.place.get()
    }
    pub fn in_world(&self) -> Vec3 {
        self.in_world.get()
    }
    /// It was not over when it was looked at last.
    pub fn is_actual(&self) -> bool {
        self.is_actual.get()
    }
    /// Empty until it was updated
    pub fn level(&self) -> Word {
        self.level.get()
    }
    pub fn face(&self) -> MarkFace {
        core::ptr::from_ref(self).cast()
    }
    fn window(&self, map: usize) -> Option<Rc<Spot>> {
        self.maps[map].spot.borrow().clone()
    }
    pub fn level_spot(&self) -> Option<Rc<Spot>> {
        self.window(LEVEL)
    }
    pub fn minimap_spot(&self) -> Option<Rc<Spot>> {
        self.window(MINIMAP)
    }
    /// The number of the task that has made it, or empty
    pub fn task(&self) -> Word {
        self.task.get()
    }
    /// It belongs to a task, and is saved.
    pub fn give_to(&self, task: &CStr) {
        self.task.set(word(task));
        self.point(false);
        self.save_it();
    }
    pub fn task_spot(&self) -> Option<Rc<Spot>> {
        self.window(TASK)
    }

    // ---- how it looks ----

    /// `LoadSpot`: the windows of a type. With `again` those that are there get another look.
    unsafe fn load(self: &Rc<Self>, kind: &CStr, again: bool) {
        let file = looks();
        let look_of = file.element(&joined(&[kind.to_bytes()], 512));
        assert!(!look_of.is_none(), "there is no such mark in map_spots.xml: {kind:?}");
        for (name, flag) in [(c"store", flag::SAVED), (c"no_offline", flag::NOT_OFFLINE), (c"pos_to_actor", flag::AT_PLAYER)] {
            if look_of.attribute(name).is_some() {
                self.set(flag, true);
            }
        }
        let seconds = look_of.attribute(c"ttl").map_or(0, atoi);
        if seconds > 0 {
            self.set(flag::ENDS, true);
            self.until.set(clock().now.wrapping_add((seconds as u32).wrapping_mul(1000)));
        }
        self.set_hint(&joined(&[look_of.attribute(c"hint").unwrap_or(b"no hint")], 4096));

        let mut has_spot = false;
        for (map, (name, border, spot)) in self.maps.iter().zip(MAPS) {
            let look = look(&file, kind, name);
            for (window, name, kind) in [(&map.spot, c"spot", spot), (&map.arrow, c"pointer", Kind::Arrow)] {
                let path = joined(&[look.text(name)], 512);
                if path.is_empty() {
                    continue;
                }
                let now = window.borrow().clone();
                let now = now.filter(|_| again).unwrap_or_else(|| {
                    let new = Spot::new(self, kind);
                    if let Some(old) = window.replace(Some(new.clone())) {
                        self.old.borrow_mut().push(old);
                    }
                    new
                });
                now.read(&file, &path);
            }
            if !look.is_none() {
                let path = |name, missing| joined(&[look.attribute(name).unwrap_or(missing)], 512);
                *map.border_paths.borrow_mut() = [path(c"spot_a", border.to_bytes()), path(c"spot_na", b"")];
            }
            has_spot |= map.spot.borrow().is_some();
        }
        if !has_spot {
            self.show(false);
        }
    }

    /// What is around one of its windows, by whether it has an arrow now. None for the window of somebody else
    unsafe fn border(self: &Rc<Self>, of: &Rc<Spot>) -> Option<Rc<Spot>> {
        let map = self.maps.iter().find(|map| map.spot.borrow().as_ref().is_some_and(|spot| Rc::ptr_eq(spot, of)))?;
        let which = usize::from(!self.points());
        let known = map.borders[which].borrow().clone();
        known.or_else(|| {
            let path = map.border_paths.borrow()[which].clone();
            (which == 0 || !path.is_empty()).then(|| {
                let border = Spot::new(self, Kind::Plain);
                border.read(&looks(), &path);
                *map.borders[which].borrow_mut() = Some(border.clone());
                border
            })
        })
    }

    // ---- where it is ----

    /// `CalcPosition`
    pub(super) unsafe fn look_where(&self) {
        let who = if self.has(flag::AT_PLAYER) { map_doors::entity() } else { None };
        if let Some(who) = who.or_else(|| map_doors::object(self.object)) {
            self.in_world.set(who.at);
        } else if let Some(entity) = self.server {
            self.in_world.set(entity.place_on_map());
        } else {
            return;
        }
        self.place.set(from_above(self.in_world.get()));
    }

    /// `CalcDirection`: where the object looks, or the player at it
    unsafe fn way(&self) -> Vec2 {
        let object = map_doors::object(self.object);
        let camera = &(*engine_device::data()).numbers;
        if let (true, Some(object)) = (self.has(flag::AT_PLAYER), object) {
            return from_above(object.at).sub(from_above(camera.position)).normalize_safe();
        }
        if map_doors::eyes().is_some_and(|eyes| eyes.object == self.object) {
            return from_above(camera.direction);
        }
        object.map_or(Vec2::default(), |object| from_above(object.way))
    }

    unsafe fn vertex(&self) -> u16 {
        self.state().vertex
    }
    unsafe fn state(&self) -> ServerState {
        map_doors::server_state(self.server.expect("a mark without an object is gone"))
    }

    unsafe fn look_for_level(&self) {
        let vertex = self.vertex();
        if self.named_at.get() == vertex && vertex != NONE {
            return;
        }
        if let Some(level) = map_doors::level_of(vertex) {
            follow(&self.level, level);
            self.named_at.set(vertex);
        } else {
            follow(&self.level, map_doors::level());
        }
    }

    /// Returns if it stays.
    unsafe fn update(self: &Rc<Self>) -> bool {
        let clock = clock();
        if self.updated.replace(clock.frame) != clock.frame {
            let is_over = self.has(flag::ENDS) && self.until.get() < clock.now;
            if is_over || self.server.is_none() {
                return false;
            }
            self.look_for_level();
            self.look_where();
        }
        match self.player {
            Some(player) => self.look_at_person(player),
            None => true,
        }
    }

    /// The mark of somebody shows how they stand to the player, and only if the player knows where they are.
    unsafe fn look_at_person(self: &Rc<Self>, player: u16) -> bool {
        let Some(of) = self.server.and_then(|who| map_doors::relation(who, player)) else { return false };
        let relation = relations::relation(&of.who, &of.player);
        let kind = mark_of(relation, of.alive);
        if self.looks_like.get() != kind {
            let kind = word(kind);
            self.load(kind, true);
            self.looks_like.set(kind);
        }

        let matters = !of.alive || relation == relations::ENEMY || relation == relations::WORST_ENEMY;
        let near = if matters { map_doors::sight(self.object, player, of.alive) } else { None };
        if self.see(!matters || near.is_some_and(|sight| is_seen(of.alive, &sight))) {
            if let Some(spot) = self.minimap_spot() {
                spot.swing_again();
            }
        }
        if self.seen.get() {
            // Another mark of the same object goes before.
            for other in all_of(self.object) {
                if other.is_actual() && !Rc::ptr_eq(&other, self) {
                    self.on_minimap.set(self.on_minimap.get() && other.minimap_spot().is_none());
                    self.on_level_map.set(self.on_level_map.get() && other.level_spot().is_none());
                }
            }
        }
        true
    }

    /// Returns if it was not seen until now.
    fn see(&self, seen: bool) -> bool {
        if seen {
            self.on_minimap.set(true);
            self.on_level_map.set(true);
        }
        !self.seen.replace(seen) && seen
    }

    // ---- on the maps ----

    fn is_known(&self, on_this_map: &Cell<bool>) -> bool {
        self.is_shown() && (self.player.is_none() || self.seen.get() && on_this_map.get())
    }
    fn arrow(&self, map: usize) -> Option<Rc<Spot>> {
        if self.points() {
            self.maps[map].arrow.borrow().clone()
        } else {
            None
        }
    }

    /// Onto the minimap
    pub(super) unsafe fn put_on_minimap(self: &Rc<Self>, view: &View) {
        if let Some(spot) = self.minimap_spot() {
            self.put_there(view, &spot, self.arrow(MINIMAP).as_ref());
        }
    }
    /// The same with windows of somebody else
    pub(super) unsafe fn put_there(self: &Rc<Self>, view: &View, spot: &Rc<Spot>, arrow: Option<&Rc<Spot>>) {
        if self.is_known(&self.on_minimap) {
            self.put(view, spot, arrow);
        }
    }
    /// Onto the map of a level
    pub(super) unsafe fn put_on_level(self: &Rc<Self>, view: &View) {
        let map = if self.task_spot().is_some() { TASK } else { LEVEL };
        if let (Some(spot), true) = (self.window(map), self.is_known(&self.on_level_map)) {
            self.put(view, &spot, self.arrow(map).as_ref());
        }
    }

    /// `UpdateSpot`. The minimap shows the level where the player is, and the other maps only ask marks of their level.
    unsafe fn put(self: &Rc<Self>, view: &View, spot: &Rc<Spot>, arrow: Option<&Rc<Spot>>) {
        if *view.name() != *self.level.get() {
            if let Some(arrow) = arrow {
                self.point_to_exit(view, arrow);
            }
            return;
        }
        if !known::marks().is_null() && self.server.is_some() {
            let state = self.state();
            if self.has(flag::NOT_OFFLINE) && !state.online || !state.shows_on_maps {
                return;
            }
        }
        if let Some(task) = quests::of_mark(self.face(), true) {
            let is_active = quests::active() == Some(task);
            for map in &self.maps {
                let spot = map.spot.borrow().clone();
                if let Some(spot) = spot {
                    spot.show_border(is_active);
                }
            }
        }

        // Where it is seen, and whether an arrow has to point to it, is counted without the shape of the screen on a map that turns.
        let turns = view.turns();
        self.on_map.set(view.place(self.place.get(), !turns));
        let window = spot.control();
        window.place(self.on_map.get());
        let rect = window.face().rect();
        if view.sees(&rect) {
            if map_face::is_free_to_turn(window.face()) {
                window.turn(view.heading() + self.way().h());
            }
            view.control().attach(window);
        }
        if let Some(border) = self.border(spot) {
            border.control().place(window.pos());
            view.control().attach(border.control());
        }
        let points = arrow.filter(|_| view.needs_arrow(&rect));
        if turns {
            self.on_map.set(view.place(self.place.get(), true));
            window.place(self.on_map.get());
        }
        if let Some(arrow) = points {
            self.put_arrow(view, arrow);
        }
    }

    /// `UpdateSpotPointer`
    unsafe fn put_arrow(&self, view: &View, arrow: &Spot) {
        let window = arrow.control();
        if window.parent().is_some() {
            return;
        }
        let Some((at, heading)) = view.arrow_to(self.on_map.get(), window.size().x / 2.0) else { return };
        window.place(at);
        window.turn(heading);
        view.control().attach(window);

        let on_ground = view.real(self.on_map.get());
        let player = map_doors::entity().map_or(Vec3::ZERO, |who| who.at);
        let dist = player.distance_to(Vec3::new(on_ground.x, 0.0, on_ground.y));
        window.tint(map_face::tint(window.face()) & 0x00ff_ffff | pointer_alpha(dist) << 24);
    }

    /// It is on another level: the arrow points to where the way there leaves this one, unless the player is almost there.
    unsafe fn point_to_exit(&self, view: &View, arrow: &Spot) {
        const NEAR: f32 = 45.0;
        if self.server.is_none() {
            return;
        }
        let Some(player) = creatures::player().map(|who| who.position()) else { return };
        let ends = (map_doors::player_vertex(), self.vertex());
        // The way only changes when one of its ends does.
        if self.way.replace(ends) != ends {
            self.exit.set(NONE);
            let level = map_doors::level();
            if let Some(&exit) = map_doors::way(ends.0, ends.1).iter().rev().find(|&&v| map_doors::level_of(v) == Some(level)) {
                self.exit.set(exit);
            }
        }
        if self.exit.get() == NONE {
            return;
        }
        let exit = map_doors::vertex_place(self.exit.get());
        if player.distance_to_sqr(exit) > NEAR * NEAR {
            self.on_map.set(view.place(from_above(exit), false));
            self.put_arrow(view, arrow);
        }
    }
}

fn from_above(at: Vec3) -> Vec2 {
    Vec2::new(at.x, at.z)
}

fn is_seen(alive: bool, s: &map_doors::Sight) -> bool {
    if alive {
        s.dead || s.helmet != 0.0 && s.distance < s.helmet || s.visible
    } else {
        s.above.abs() < 3.0
    }
}

// ---- their list ----

type List = Rc<RefCell<Vec<Rc<Mark>>>>;

/// `CMapLocationRegistry`: the marks of a game, for saved games by the number of the player, who is always 1
#[derive(Default)]
pub struct Registry(RefCell<BTreeMap<u16, List>>);

const PLAYER: u16 = 1;

impl Registry {
    fn list(&self, of: u16) -> List {
        self.0.borrow_mut().entry(of).or_default().clone()
    }
}

impl Drop for Registry {
    /// Somebody may still know a list. The marks go with the game.
    fn drop(&mut self) {
        for list in self.0.take().into_values() {
            drop(list.take());
        }
    }
}

/// `CMapManager`. There is one, as there is one level.
#[derive(Default)]
struct Manager {
    list: RefCell<Option<List>>,
    /// For a level without a simulation
    own: Registry,
    /// Their windows may still be drawn in this frame, so they are deleted in the next one.
    gone: RefCell<Vec<Rc<Mark>>>,
    /// Scripts have to hear of these.
    lost: RefCell<Vec<(Word, u16)>>,
}

static MANAGER: Shared<RefCell<Option<Rc<Manager>>>> = Shared(RefCell::new(None));

fn manager() -> Rc<Manager> {
    MANAGER.0.borrow().clone().expect("marks are on the maps of a level")
}

/// There is a level.
pub fn are_there() -> bool {
    MANAGER.0.borrow().is_some()
}

unsafe fn list() -> List {
    let manager = manager();
    let known = manager.list.borrow().clone();
    known.unwrap_or_else(|| {
        let of_game = known::marks().as_ref();
        let list = of_game.unwrap_or(&manager.own).list(PLAYER);
        *manager.list.borrow_mut() = Some(list.clone());
        list
    })
}

/// All marks as they are now, in the order in which they were made
pub unsafe fn all() -> Vec<Rc<Mark>> {
    list().borrow().clone()
}

unsafe fn all_of(object: u16) -> Vec<Rc<Mark>> {
    list().borrow().iter().filter(|m| m.object == object).cloned().collect()
}

pub unsafe fn find(kind: &CStr, object: u16) -> Option<Rc<Mark>> {
    list().borrow().iter().find(|m| m.object == object && m.kind == kind).cloned()
}

unsafe fn put(mark: Rc<Mark>) -> Rc<Mark> {
    list().borrow_mut().push(mark.clone());
    if let Some(player) = creatures::player() {
        player.tell(Event::MarkAdded, (Text(mark.kind.as_ptr()), f64::from(mark.object)));
        ask::tell(c"_G.COnMapLocationAdded", (Text(mark.kind.as_ptr()), f64::from(mark.object)));
    }
    mark
}

pub unsafe fn add(kind: &CStr, object: u16) -> Rc<Mark> {
    put(Mark::new(kind, object, None))
}

unsafe fn take_away(mark: &Rc<Mark>) {
    map_window::forget(mark);
    quests::forget_mark(mark.face());
    let manager = manager();
    manager.lost.borrow_mut().push((mark.kind, mark.object));
    manager.gone.borrow_mut().push(mark.clone());
    list().borrow_mut().retain(|m| !Rc::ptr_eq(m, mark));
}

pub unsafe fn remove(kind: &CStr, object: u16) {
    if let Some(mark) = find(kind, object) {
        take_away(&mark);
    }
}

pub unsafe fn remove_all_of(object: u16) {
    for mark in all_of(object) {
        take_away(&mark);
    }
}

pub unsafe fn remove_mark(mark: MarkFace) {
    let mark = list().borrow().iter().find(|m| m.face() == mark).cloned();
    if let Some(mark) = mark {
        take_away(&mark);
    }
}

pub unsafe fn point_to_none() {
    for mark in list().borrow().iter() {
        mark.point(false);
    }
}

/// Once a frame
unsafe fn update() {
    let gone = manager().gone.take();
    drop(gone);
    let marks = all();
    let frame = clock().frame as usize;
    for (i, mark) in marks.iter().enumerate() {
        mark.is_actual.set(mark.update());
        if mark.is_actual() && frame % 3 == i % 3 {
            mark.look_where();
        }
    }
    for mark in marks.iter().rev().filter(|m| !m.is_actual()) {
        take_away(mark);
    }
}

/// Scripts hear on the main thread of the marks that are gone. They may put and take marks from there, which they hear of the next time.
unsafe fn tell_lost() {
    let manager = manager();
    if manager.lost.borrow().is_empty() {
        return;
    }
    let lost = manager.lost.take();
    if creatures::player().is_some() && ask::exists(LOST) {
        for (kind, object) in lost {
            ask::tell(LOST, (Text(kind.as_ptr()), f64::from(object)));
        }
    }
}

// ---- for C++: `xr_rs_maps.h` ----

/// A level begins.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_map_marks_start() {
    let old = MANAGER.0.replace(Some(Rc::default()));
    drop(old);
}
/// It is over.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_map_marks_end() {
    let old = MANAGER.0.take();
    drop(old);
}
/// Another game is loaded: the list is another one from now on.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_map_marks_forget_list() {
    let manager = manager();
    drop(manager.list.take());
    manager.lost.borrow_mut().clear();
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_map_marks_update() {
    update();
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_map_marks_tell_lost() {
    tell_lost();
}
/// The screen has another size: all windows are made anew.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_map_marks_reload() {
    for mark in all() {
        mark.load(mark.kind, false);
    }
}
/// The file with the looks is read again when it is needed next.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_map_marks_close_file() {
    let file = FILE.0.take();
    drop(file);
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_map_marks_add(kind: Name, object: u16) -> MarkFace {
    add(said(kind), object).face()
}
fn mark_of(relation: u32, is_alive: bool) -> &'static CStr {
    if is_alive { relations::mark(relation) } else { DEAD }
}
/// Of a `CInventoryOwner`, by how it stands to the player
pub(crate) unsafe fn xr_rs_map_marks_add_person(who: *mut c_void) {
    let (Some(player), who) = (things::viewer().and_then(|who| Carrier::of(who)), Carrier::of_class(who)) else { return };
    let kind = mark_of(who.relation(&player), who.is_alive());
    // A script may have given a mark already.
    if find(kind, who.number()).is_some() {
        return;
    }
    put(Mark::new(kind, who.number(), Some(player.number())));
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_map_marks_remove_person(who: u16) {
    for relation in relations::FRIEND..=relations::WORST_ENEMY {
        remove(mark_of(relation, true), who);
    }
    remove(DEAD, who);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_map_marks_remove(kind: Name, object: u16) {
    remove(said(kind), object);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_map_marks_remove_all_of(object: u16) {
    remove_all_of(object);
}
/// `mark` is one that is there.
pub unsafe fn of<'a>(mark: MarkFace) -> &'a Mark {
    &*mark.cast::<Mark>()
}

// ---- in saved games ----

pub unsafe fn save(all: &Registry, w: &mut Writer) -> save_game::Result<()> {
    let lists: Vec<(u16, List)> = all.0.borrow().iter().map(|(id, list)| (*id, list.clone())).collect();
    w.w_u32(lists.len() as u32)?;
    for (id, list) in &lists {
        let marks: Vec<Rc<Mark>> = list.borrow().iter().filter(|m| m.has(flag::SAVED)).cloned().collect();
        id.save(w)?;
        w.w_u32(marks.len() as u32)?;
        for m in &marks {
            let hint = m.hint.borrow().clone();
            let (object_id, flags) = (m.object, m.flags.get());
            let mark = MapMark { object_id, spot_type: m.kind.to_bytes(), hint: hint.as_bytes(), flags, owner_task_id: m.task.get().to_bytes() };
            mark.save(w)?;
        }
    }
    Ok(())
}
/// The marks that there were go away.
pub unsafe fn load(all: &Registry, r: &mut Reader) -> save_game::Result<()> {
    let read: BTreeMap<u16, Vec<MapMark>> = Saved::load(r, 0)?;
    for list in all.0.take().into_values() {
        drop(list.take());
    }
    for (id, saved) in read {
        let list = all.list(id);
        for m in saved {
            let text = |t: &[u8]| joined(&[t], 4096);
            let mark = Mark::new(&text(m.spot_type), m.object_id, None);
            *mark.hint.borrow_mut() = text(m.hint);
            mark.flags.set(m.flags);
            mark.task.set(word(&text(m.owner_task_id)));
            list.borrow_mut().push(mark);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::map_doors::Sight;
    use super::*;

    #[test]
    fn enemies_have_to_be_seen() {
        let enemy = Sight { distance: 20.0, ..Default::default() };
        assert!(!is_seen(true, &enemy));
        assert!(is_seen(true, &Sight { visible: true, ..enemy }));
        assert!(is_seen(true, &Sight { helmet: 30.0, ..enemy }));
        assert!(!is_seen(true, &Sight { helmet: 10.0, ..enemy }));
        assert!(is_seen(true, &Sight { dead: true, ..enemy }));
        assert!(is_seen(false, &Sight { above: -2.0, ..enemy }));
        assert!(!is_seen(false, &Sight { above: 3.0, ..enemy }));
    }

    #[test]
    fn names_stay() {
        let (a, b) = (word(c"a_level"), word(&CString::from(c"a_level")));
        assert!(core::ptr::eq(a, b));
    }
}

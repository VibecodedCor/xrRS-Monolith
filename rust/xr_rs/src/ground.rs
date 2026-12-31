//! The place of an object on the map: the cell of the level that it stands on and the point of the simulation that
//! this belongs to. An object gets both when it comes into the world and keeps them right while it moves, is
//! carried or is let go. Port of `CGameObject::net_Spawn`, `validate_ai_locations`, `setup_parent_ai_locations`
//! and `OnH_B_Independent` of `src/xrGame/GameObject.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::configs::log;
use crate::entities::fields::{ALifeObjectFields, Entity, TemporaryFields};
use crate::entities::kinds::Kind;
use crate::game_settings::g_item_spawn_placement;
use crate::math::{Vec3, EPS_L};
use crate::navigation::here::{level, map};
use crate::navigation::level_graph::LevelGraph;
use crate::object::{Kind as Is, Object};

/// What happened to the object
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Comes,
    /// It comes, and somebody has it.
    ComesWithParent,
    Moves,
    MovesWithParent,
    LetGo,
}

/// `CAI_ObjectLocation`: where an object stands. All ones: nowhere yet
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub cell: u32,
    pub point: u16,
}

impl Object {
    /// Everything of the game has one.
    pub fn stands_on(self) -> *mut Place {
        // SAFETY: as for the other fields
        unsafe { (*self.life()).ground.cast() }
    }
}

/// Is there such a cell in the level that is played?
fn is_cell(cell: u32) -> bool {
    level(|level, _| level.valid(cell)).unwrap_or(false)
}

fn is_point(point: u16) -> bool {
    map().is_some_and(|map| usize::from(point) < map.graph().vertices().len())
}

/// The point that a cell belongs to, if there is a map of the simulation too
pub(crate) fn point_of(cell: u32) -> Option<u16> {
    let cells = map()?.game().cross_table();
    (!cells.is_empty()).then(|| cells.get(cell as usize).map_or(u16::MAX, |cell| { cell.vertex_id }))
}

fn has_cells() -> bool {
    level(|_, _| ()).is_some()
}

unsafe fn stand_on(it: Object, cell: u32) {
    (*it.stands_on()).cell = cell;
    if let Some(point) = point_of(cell) {
        (*it.stands_on()).point = point;
    }
}

/// The middle of an object by height, over or under its origin
pub(crate) unsafe fn middle(it: Object) -> Vec3 {
    let place = it.position();
    Vec3::new(place.x, it.bounds_now().p.y, place.z)
}

/// `validate_ai_locations`: finds the cell that it stands on now, the next one to where it is, going from the one it has. `anyway` finds its
/// point even if that is the old one.
unsafe fn look(it: Object, anyway: bool) {
    if !has_cells() || !it.uses_cells() {
        return;
    }
    let (place, now) = (middle(it), (*it.stands_on()).cell);
    let found = level(|level: &LevelGraph, _| level.find_vertex(now, place)).unwrap_or(now);
    if anyway || now != found {
        stand_on(it, found);
    }
}

/// `setup_parent_ai_locations`: takes the place of whoever carries it.
unsafe fn follow(it: Object, parent: Object) {
    if !it.uses_cells() || !has_cells() {
        return;
    }
    let of_parent = *parent.stands_on();
    if is_cell(of_parent.cell) && parent.uses_cells() {
        (*it.stands_on()).cell = of_parent.cell;
    } else {
        look(it, true);
    }
    let point = Some(of_parent.point).filter(|&point| is_point(point)).or_else(|| point_of((*it.stands_on()).cell));
    if let Some(point) = point {
        (*it.stands_on()).point = point;
    }
}

/// The simulation knows its cell and point, or a record that is gone with the object has its cell.
unsafe fn come(it: Object, record: &Entity) {
    let known = record.is(Kind::ALifeObject).then(|| record.of::<ALifeObjectFields>());
    let temporary = record.is(Kind::Temporary).then(|| record.of::<TemporaryFields>().node_id);
    let cell = known.as_ref().map(|known| known.node_id).filter(|&cell| is_cell(cell));
    if let Some(cell) = cell.or(temporary.filter(|&cell| is_cell(cell))) {
        (*it.stands_on()).cell = cell;
    }
    if let Some(point) = known.as_ref().map(|known| known.graph_id).filter(|&point| is_point(point)) {
        (*it.stands_on()).point = point;
    }
    let now = it.position();
    if !(now.x.is_finite() && now.y.is_finite() && now.z.is_finite()) {
        go_to_cell(it, now, known.is_some().then_some(record));
    }
    look(it, true);
    if !it.uses_cells() || !it.may_be_moved() {
        return;
    }
    if g_item_spawn_placement.get() != 0 && it.is(Is::InventoryItem) {
        let is_put = crate::game_object::place_loose(it);
        // The closest cell is the old one whenever the item is above or below it, so it can belong to another storey
        // (a buried cell, the roof of a tunnel). The height tells the right one.
        let place = middle(it);
        let by_height = level(|level, _| level.valid_position(place).then(|| level.vertex_id(place))).flatten();
        match by_height.filter(|&cell| is_cell(cell)) {
            Some(cell) => stand_on(it, cell),
            None => look(it, true),
        }
        if is_put {
            return;
        }
    }
    lie_on_cell(it);
}

/// Its position is not made of numbers.
unsafe fn go_to_cell(it: Object, now: Vec3, known: Option<&Entity>) {
    let cell = (*it.stands_on()).cell;
    let Some(place) = level(|level, _| level.valid(cell).then(|| level.position(cell))).flatten() else { return };
    let says = format!(
        "has invalid Position[{:.6},{:.6},{:.6}] level_vertex_id[{cell}][{:.6},{:.6},{:.6}]",
        now.x, now.y, now.z, place.x, place.y, place.z
    );
    log(&[b"! [CGameObject::net_Spawn]: ", it.name().text(), b" ", says.as_bytes()].concat());
    it.set_position(place);
    if let Some(known) = known {
        (*known.address()).position = place;
    }
}

/// If it is within its cell, it lies a little above the ground of that.
unsafe fn lie_on_cell(it: Object) {
    let (mut place, cell) = (it.position(), (*it.stands_on()).cell);
    let ground = level(|level, _| (level.valid(cell) && level.inside(cell, place)).then(|| level.plane_y(&level.vertex(cell), place.x, place.z)));
    if let Some(ground) = ground.flatten() {
        place.y = EPS_L + ground;
        it.set_position(place);
    }
}

/// # Safety
/// The object is there, and `record` belongs to it if it comes.
pub unsafe fn happens(it: Object, event: Event, record: Option<&Entity>) {
    match event {
        Event::Comes | Event::ComesWithParent => {
            let (Some(record), true) = (record, has_cells()) else { return };
            if event == Event::Comes {
                come(it, record);
            } else if let Some(known) = record.is(Kind::ALifeObject).then(|| record.of::<ALifeObjectFields>()).filter(|known| is_cell(known.node_id)) {
                *it.stands_on() = Place { cell: known.node_id, point: known.graph_id };
            }
        }
        Event::Moves => look(it, false),
        Event::MovesWithParent => {
            let Some(parent) = it.parent() else { return };
            if it.goes_with_parent() {
                it.set_position(parent.position());
            }
            follow(it, parent);
        }
        Event::LetGo => {
            let Some(parent) = it.parent() else { return };
            follow(it, parent);
            if is_cell((*parent.stands_on()).cell) {
                look(it, true);
            }
        }
    }
}

//! Everything that the game has in a level, `CGameObject`: it gets its name and model from what the server knows of it, comes into the
//! world with what it has with it, and leaves again; and where a loose item is put. Port of `src/xrGame/GameObject.cpp`. Its place on the map is
//! in [`crate::ground`], creatures are in [`crate::alive`], and what C++ does for an object in [`crate::whole`].
//!
//! # What an object is, and how it can be one without a class in C++
//!
//! All its fields are named in [`crate::object`]: `Form`, shape and `State` of a `CObject`, then `Life` of a `CGameObject`, `Solid` of one with a
//! body, and a being with its condition of somebody who lives. Each level does its own deeds in Rust, and calls the level below it:
//!
//! | C++ face, only names | its deeds |
//! |---|---|
//! | `CObject` | [`crate::things`] |
//! | `CGameObject` | here and [`life`] |
//! | `CPhysicsShellHolder`, `CPhysicItem` | [`body`] |
//! | `CEntity`, `CEntityAlive`, `CEntityCondition` | [`crate::alive::deeds`], [`crate::condition`] |
//!
//! A kind of object is a [`Whole`](crate::whole::Whole). What it does before or after the levels it says with `Me::usual`, which goes through the C++
//! face (`XrRsUsualDeed`), because classes between the two may still override something. A kind that has no such class left can call the
//! function of its level instead of `usual`: one Rust function for each deed, with the same names in all levels (`comes`, `goes`, `is_hit` ...).
//! What C++ still has to do for all of them is in `Act` and `BodyAct` of [`crate::whole`]: an entry goes when no class overrides its function.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::area;
use crate::configs::{log, shared, Config, SharedStr};
use crate::entities::fields::{ALifeInventoryItemFields, ALifeItemWeaponFields, ALifeObjectFields, Entity, VisualFields};
use crate::engine_device::data;
use crate::engine_core::configs::{self, Ini};
use crate::engine_core::streams::GameReader;
use crate::entities::for_game;
use crate::file_system::game as game_files;
use crate::graphics::model_pool::xr_rs_pool_exists;
use crate::entities::kinds::Kind;
use crate::scripts::listeners::xr_rs_listeners_load;
use crate::ground::{self, Event};
use crate::math::scalar::{is_zero, max, min, similar};
use crate::math::{Box3, EPS, EPS_S, Matrix, Vec3};
use crate::num::{atof, atoi};
use crate::object::{Kind as Is, Object};
use crate::physics::contacts::is_passable;
use crate::physics::hands as bodies;
use crate::things::bits;
use crate::weather_config::Section;
use crate::whole::{config, everybody, game, Deed, What};
use core::ffi::{c_void, CStr};

pub mod body;
pub mod life;
pub(crate) mod questions;

// ---- loose items ----

/// How far an item reaches below and above its origin
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reach {
    low: f32,
    high: f32,
}

/// Where a vertical line goes through the level
#[derive(Clone, Copy, Debug, PartialEq)]
struct Crossing {
    y: f32,
    /// Something can lie on it. Else it is a ceiling.
    floor: bool,
}

/// The reach of a turned item. One without a size gets a small one.
fn reach(size: Option<&Box3>, place: &Matrix) -> Reach {
    const HALF: f32 = 0.5 * 0.5;
    let Some(b) = size.filter(|b| b.max.x > b.min.x && b.max.y > b.min.y && b.max.z > b.min.z) else {
        return Reach { low: -HALF, high: HALF };
    };
    let start = Reach { low: f32::MAX, high: -f32::MAX };
    b.corners().iter().fold(start, |r, &corner| {
        let y = place.transform_tiny(corner).y - place.c.y;
        Reach { low: min(r.low, y), high: max(r.high, y) }
    })
}

/// None for a triangle that stands along the line
fn crossing(triangle: [Vec3; 3], from: f32, way: f32) -> Option<Crossing> {
    let n = Vec3::normal_non_normalized(triangle[0], triangle[1], triangle[2]);
    (!is_zero(n.y, EPS_S)).then(|| Crossing { y: from - way, floor: n.y > 0.0 })
}

/// The height of an item in the closest space that it fits in. A space begins at a floor and ends at whatever
/// is above it. Sorts the crossings.
fn free_height(crossings: &mut [Crossing], now: f32, item: Reach) -> Option<f32> {
    const PAD: f32 = 0.02;
    crossings.sort_by(|a, b| (a.y + 0.0).total_cmp(&(b.y + 0.0)));
    let need = item.high - item.low + PAD;
    let bottom_now = now + item.low;
    let (mut best, mut best_way) = (0.0, f32::MAX);
    for (i, c) in crossings.iter().enumerate().filter(|(_, c)| c.floor) {
        let top = crossings.get(i + 1).map_or(f32::MAX, |above| above.y);
        if top - c.y < need {
            continue;
        }
        let y = max(c.y, min(bottom_now, top - need));
        let way = (y - bottom_now).abs();
        if way < best_way || way == best_way && y < best {
            (best, best_way) = (y, way);
        }
    }
    (best_way != f32::MAX).then_some(best - item.low)
}

// ---- what an object has with it ----

/// A line of the section `spawn` in the settings of an object: how many of an item it has with it, how likely
/// each one is, and what is on a weapon
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Supply {
    pub(crate) count: u32,
    pub(crate) chance: f32,
    pub(crate) condition: f32,
    pub(crate) scope: bool,
    pub(crate) silencer: bool,
    pub(crate) launcher: bool,
}

/// What follows the first `key` in a text
fn after<'a>(text: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    text.windows(key.len()).position(|w| w == key).map(|at| &text[at + key.len()..])
}

impl Supply {
    /// Reads `2, prob=0.5, cond=0.8, scope`. A line without a value keeps the parts of the weapon before it.
    pub(crate) fn read(&mut self, text: &[u8]) {
        (self.count, self.chance, self.condition) = (1, 1.0, 1.0);
        if text.is_empty() {
            return;
        }
        let number = |key| after(text, key).map(|t| atof(t) as f32);
        self.count = match atoi(text) {
            0 => 1,
            count => count as u32,
        };
        self.chance = number(b"prob=").filter(|&p| !is_zero(p, EPS_S)).unwrap_or(1.0);
        self.condition = number(b"cond=").unwrap_or(1.0);
        [self.scope, self.silencer, self.launcher] = [&b"scope"[..], b"silencer", b"launcher"].map(|part| after(text, part).is_some());
    }
}

/// Everything that a line down goes through, from 500 above to 500 below
fn crossings(place: Vec3) -> Vec<Crossing> {
    const FAR: f32 = 500.0;
    let above = Vec3::new(place.x, place.y + FAR, place.z);
    let hits = area::level_hits_on(above, Vec3::new(0.0, -1.0, 0.0), 2.0 * FAR);
    let solid = hits.into_iter().filter_map(|hit| area::triangle(hit.element).filter(|&(_, material)| !unsafe { is_passable(material) }).map(|(corners, _)| (corners, hit.range)));
    solid.flat_map(|(corners, way)| crossing(corners, above.y, way)).collect()
}

/// Puts a loose item into free space. If the place that it was saved at already lies in a space high enough for it, it stays there. Otherwise its
/// bottom is put on the floor of the closest such space: cells of the map can be buried, or on the roof of a tunnel that has none of its own.
///
/// An item that was in the level when the game was saved already has a body here, with its saved place and turn. The body leads it from the first
/// frame on, so the body is what gets placed. Any other item gets its body from its place later. False if its cell may still move it.
pub unsafe fn place_loose(item: Object) -> bool {
    let shell = if item.is(Is::PhysicsShellHolder) { item.body() } else { None };
    let mut place = item.place();
    if let Some(shell) = shell {
        bodies::place(shell, &mut place);
    }
    let size = item.bounds();
    let height = free_height(&mut crossings(place.c), place.c.y, reach(size.as_ref(), &place));
    if let Some(height) = height {
        let has_moved = !similar(height, place.c.y, EPS);
        place.c.y = height;
        if let Some(shell) = shell.filter(|_| has_moved) {
            bodies::put(shell, &place);
        }
    }
    let is_put = shell.is_some() || height.is_some();
    if is_put {
        item.set_place(place);
    }
    is_put
}

// ---- its life ----

/// `STYPE_...`
mod tree {
    pub const VISIBLE_FOR_MINDS: u32 = 1 << 3;
    pub const OBSTACLE: u32 = 1 << 6;
}

/// `CSE_Visual::flObstacle`
const IS_OBSTACLE: u8 = 1 << 0;
/// `CSE_ALifeObject::flVisibleForAI`
const VISIBLE_FOR_MINDS: u32 = 1 << 4;
/// `M_SPAWN_OBJECT_LOCAL`
const SPAWNS_LOCAL: u16 = 1 << 0;
/// `ALife::eAddonAttachable`
const CAN_BE_PUT_ON: u32 = 2;
const NOBODY: u16 = u16::MAX;

/// Takes the model that the server says, or that of its section if there is no such one. Without a model of either name the game stops here.
unsafe fn take_look(it: Object, look: &VisualFields) {
    let mut name = look.visual_name.c_text();
    if !xr_rs_pool_exists(name, false) {
        let (config, section) = (config(), it.section());
        if let Some(other) = Section::new(&config, section.c_str().unwrap_or_default()).ask_text(c"visual", false) {
            log(&[b"~WARNING : Failed to load '", look.visual_name.text(), b"', falling back to '", other.to_bytes(), b"'"].concat());
            name = other.as_ptr();
        }
    }
    crate::things::change_model(it, shared(CStr::from_ptr(name).to_bytes()));
    if look.flags & IS_OBSTACLE != 0 {
        it.set_in_tree(tree::OBSTACLE, true);
    }
}

/// `net_Spawn`: `record` is the `CSE_Abstract` that the server has for it. False if it can't come into the world.
pub unsafe fn comes(it: Object, record: *mut c_void) -> bool {
    let known = Entity::new(record.cast());
    let life = it.life();
    (*life).is_spawned = true;
    (*life).spawned_at = (*data()).frame;
    (*life).obstacle = crate::stalkers::detours::ffi::xr_rs_footprint_new().cast();
    if known.is(Kind::Visual) {
        take_look(it, known.of::<VisualFields>());
    }
    let section = (*known.address()).name;
    it.set_section(section);
    it.set_name(life::name_of(section, (*known.address()).name_replace));

    let id = (*known.address()).id;
    if let Some(other) = game().find_any(id) {
        let id = id.to_string();
        log(&[b"ERROR: CGameObject:net_spawn() Object with ID already exists! ID=", id.as_bytes(), b" self=", it.name().text(), b" other=", other.name().text()].concat());
        return false;
    }
    it.set_id(id);
    let mut place = Matrix::from_xyz((*known.address()).angle);
    place.c = (*known.address()).position;
    it.set_place(place);

    // A thing of the offline world has more to say.
    let of_world = known.is(Kind::ALifeObject).then(|| &*(&raw const *known.of::<ALifeObjectFields>()));
    if of_world.is_some() && !(*known.address()).ini_string.text().is_empty() {
        let settings: *const SharedStr = &raw const (*known.address()).ini_string;
        let folder = game_files::files().path_in(c"$game_config$", b"");
        (*life).ini = Box::into_raw(Box::new(configs::ini_of_text((*settings).text(), &folder))).cast();
    }
    (*life).story = of_world.map_or(u32::MAX, |known| known.story_id);
    it.set_bit(bits::LOCAL, (*known.address()).flags & SPAWNS_LOCAL != 0);
    it.set_bit(bits::READY, true);
    lists().number(it, true);
    (*life).server_flags = of_world.map_or(u32::MAX, |known| known.flags);
    if let Some(known) = of_world {
        it.set_in_tree(tree::VISIBLE_FOR_MINDS, known.flags & VISIBLE_FOR_MINDS != 0);
    }

    it.begins_anew();
    let saved = (*known.address()).client_data.all();
    if !saved.is_empty() {
        let mut reader = GameReader::of_bytes(saved);
        it.is_told(Deed::of(What::Load, 0, &raw mut reader));
        xr_rs_listeners_load(it.listeners(), (&raw mut reader).cast());
    }
    ground::happens(it, if (*known.address()).id_parent == NOBODY { Event::Comes } else { Event::ComesWithParent }, Some(&known));
    crate::things::comes(it);
    (*life).is_removed = false;
    it.is_supplied();
    it.tell_scripts(c"_G.CGameObject_NetSpawn");
    it.comes_for_scripts(&known)
}
fn lists() -> &'static crate::object_lists::ObjectLists {
    crate::object_lists::of_level().expect("an object without a level")
}

/// `net_Destroy`
pub unsafe fn goes(it: Object) {
    it.tell_scripts(c"_G.CGameObject_NetDestroy");
    it.stop_leading();
    if !(*it.life()).ini.is_null() {
        drop(Box::from_raw((*it.life()).ini.cast::<Ini>()));
        (*it.life()).ini = core::ptr::null_mut();
    }
    (*it.life()).script_class = -1;
    it.leaves_model();
    crate::things::goes(it);
    it.set_bit(bits::READY, false);
    lists().number(it, false);
    if crate::things::owner() == Some(it) {
        crate::things::xr_rs_level_belongs_to(None); // do not switch !!!
    }
    it.goes_for_scripts();
    (*it.life()).is_spawned = false;
}

/// `spawn_supplies`: what the settings of an object say that it has with it
///
/// # Safety
/// Nobody changes the settings meanwhile.
unsafe fn get_supplies(it: Object, settings: &Config) {
    let Some(section) = settings.section(b"spawn") else { return };
    let random = everybody().random();
    let mut supply = Supply::default();
    for item in section.lines() {
        let Some(name) = item.first.c_str().filter(|name| game().has_section(name)) else { continue };
        supply.read(item.second.text());
        for _ in 0..supply.count {
            let has_it = random.rand_f_max(1.0) < supply.chance;
            if !has_it {
                continue;
            }
            let Some(record) = it.make_supply(name) else { continue };
            if record.is(Kind::ALifeInventoryItem) {
                record.of::<ALifeInventoryItemFields>().condition = supply.condition;
            }
            if record.is(Kind::ALifeItemWeapon) {
                let weapon = record.of::<ALifeItemWeaponFields>();
                let parts = [(weapon.scope_status, supply.scope), (weapon.silencer_status, supply.silencer), (weapon.grenade_launcher_status, supply.launcher)];
                for (bit, (status, on)) in [ADDON_SCOPE, ADDON_SILENCER, ADDON_LAUNCHER].into_iter().zip(parts) {
                    if status == CAN_BE_PUT_ON {
                        weapon.addon_flags = if on { weapon.addon_flags | bit } else { weapon.addon_flags & !bit };
                    }
                }
            }
            for_game::send(record.address());
        }
    }
}

/// `CSE_ALifeItemWeapon::EWeaponAddonState`
const ADDON_SCOPE: u8 = 1;
const ADDON_LAUNCHER: u8 = 2;
const ADDON_SILENCER: u8 = 4;

/// `GE_DESTROY`: one that somebody has goes with him, or when he lets go of it.
unsafe fn is_told_to_go(it: Object) {
    let Some(parent) = it.parent() else { return crate::things::doom(it, true) };
    let frame = (*data()).frame;
    log(&[
        format!("! ERROR (GameObject): GE_DESTROY arrived to object[{}][", it.id()).as_bytes(),
        it.section().text(),
        format!("], that has parent[{}][", parent.id()).as_bytes(),
        parent.name().text(),
        format!("], frame[{frame}]").as_bytes(),
    ]
    .concat());
}

/// `DestroyObject`: tells everybody that it goes.
pub(crate) unsafe fn wants_to_go(it: Object) {
    const GE_DESTROY: u16 = 8;
    let life = it.life();
    if (*life).is_removed {
        return;
    }
    (*life).is_removed = true;
    if !it.goes() && it.is_local() {
        it.send_event(GE_DESTROY, |_| {});
    }
}

/// `spatial_move`: one that is hidden goes with whoever has it, one that is seen looks for its own place on the map.
unsafe fn moves(it: Object) {
    if it.parent().is_some() && !it.is_visible() && !it.is_enabled() {
        ground::happens(it, Event::MovesWithParent, None);
    } else if !it.visual().is_null() {
        ground::happens(it, Event::Moves, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: f32) -> Matrix {
        let mut m = Matrix::from_xyz(Vec3::new(0.0, 0.0, 0.0));
        m.c.y = y;
        m
    }

    #[test]
    fn an_item_lies_on_the_closest_floor_with_room() {
        let item = Reach { low: -0.25, high: 0.25 };
        let c = |y, floor| Crossing { y, floor };
        // a floor, a low space under a table, and the table
        let level = [c(2.0, true), c(0.0, true), c(0.4, false), c(1.0, false)];
        assert_eq!(free_height(&mut level.clone(), 0.0, item), Some(2.25));
        assert_eq!(free_height(&mut level.clone(), 9.0, item), Some(9.0));
        assert_eq!(free_height(&mut [c(0.0, true), c(3.0, false)], -5.0, item), Some(0.25));
        assert_eq!(free_height(&mut [c(0.0, false)], 0.0, item), None);
        assert_eq!(free_height(&mut [], 0.0, item), None);
    }

    #[test]
    fn the_reach_of_an_item() {
        let b = Box3 { min: Vec3::new(-1.0, -0.5, -1.0), max: Vec3::new(1.0, 1.5, 1.0) };
        assert_eq!(reach(Some(&b), &at(8.0)), Reach { low: -0.5, high: 1.5 });
        assert_eq!(reach(None, &at(8.0)), Reach { low: -0.25, high: 0.25 });
    }

    #[test]
    fn floors_and_ceilings() {
        let (a, b, c) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(crossing([a, b, c], 5.0, 2.0), Some(Crossing { y: 3.0, floor: true }));
        assert_eq!(crossing([a, c, b], 5.0, 2.0), Some(Crossing { y: 3.0, floor: false }));
        assert_eq!(crossing([a, b, Vec3::new(0.0, 1.0, 0.0)], 5.0, 2.0), None);
    }

    #[test]
    fn what_an_object_has_with_it() {
        let mut s = Supply::default();
        s.read(b"2, prob=0.5, cond=0.25, scope");
        assert_eq!(s, Supply { count: 2, chance: 0.5, condition: 0.25, scope: true, silencer: false, launcher: false });
        s.read(b"");
        assert_eq!(s, Supply { count: 1, chance: 1.0, condition: 1.0, scope: true, silencer: false, launcher: false });
        s.read(b"silencer, prob=0");
        assert_eq!(s, Supply { count: 1, chance: 1.0, condition: 1.0, scope: false, silencer: true, launcher: false });
    }
}

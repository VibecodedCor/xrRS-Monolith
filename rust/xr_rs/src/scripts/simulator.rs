//! What scripts tell the offline world to do, `alife():create(...)` and the like, and the numbers that they know objects of the story
//! by. What is only asked is in [`super::offline`]. The objects are C++, their fields and the lists of them are Rust's.

use super::bind::class::{register, Description, Named};
use super::bind::registry::TypeInfo;
use super::bind::offer::{Known, known, offer, overload, Answer, Choice, LuaFunction, Nothing, Pointer, Text};
use super::lua::{lua, State, GLOBALS};
use super::offline::{life, Seen};
use super::server_classes::shown;
use crate::alife::game::{
    xr_rs_world_make, xr_rs_world_make_dead, xr_rs_world_make_from, xr_rs_world_release, xr_rs_world_teleport, xr_rs_world_update_scheduled,
};
use crate::alife::known::with_infos;
use crate::alife::life::List;
use crate::alife::making;
use crate::alife::restrictions::{self, Zones};
use crate::alife::simulator::{xr_rs_alife_set_process_time, Simulator};
use crate::alife::templates::xr_rs_world_template;
use crate::configs::{self, Sect, SharedStr};
use crate::entities::fields::{
    set_text, ALifeInventoryItemFields, ALifeItemAmmoFields, ALifeItemWeaponFields, ALifeObjectFields, AbstractFields, Entity,
};
use crate::entities::kinds::Kind;
use crate::game_server::{self, spawning::xr_rs_server_take};
use crate::math::Vec3;
use crate::navigation::here;
use crate::num::atoi;
use core::ffi::{c_char, c_int, CStr};
use core::ptr::{null, null_mut};
use std::collections::HashSet;
use std::ffi::CString;

/// `CSE_Abstract`, `CSE_ALifeMonsterAbstract` and `CSE_ALifeSchedulable`, of which Rust has the fields only
pub struct Object([u8; 0]);
pub struct Monster([u8; 0]);
pub struct Schedulable([u8; 0]);
/// These only have numbers.
struct Stories;
struct SpawnStories;
known!(Stories, SpawnStories, Object = "CSE_Abstract@", Monster = "CSE_ALifeMonsterAbstract@", Schedulable = "CSE_ALifeSchedulable@");

type World = *mut Simulator;
type Item = Pointer<Object>;

const NOBODY: u16 = u16::MAX;
const NO_VERTEX: u32 = u32::MAX;

fn log(line: impl AsRef<[u8]>) {
    configs::log(line.as_ref());
}

unsafe extern "C" fn log_line(line: *const c_char) {
    log(CStr::from_ptr(line).to_bytes());
}

fn bytes<'a>(text: Text) -> &'a [u8] {
    // SAFETY: a text of Lua, which stays while the function runs
    if text.0.is_null() {
        b"(null)"
    } else {
        unsafe { CStr::from_ptr(text.0) }.to_bytes()
    }
}

type Told<T> = Result<T, &'static str>;

/// The fields of an object that a script gave
unsafe fn given<'a>(object: Item) -> Told<Entity<'a>> {
    if object.0.is_null() {
        return Err("there is no object, but nil");
    }
    Ok(Entity::new(object.0.cast()))
}

/// The server takes the object as if a player had sent it. The one that was there goes, and another comes back.
unsafe fn take(object: *mut Object) -> *mut Object {
    // A new one is known already if whoever has it is offline or not there. Another would leave a pointer to the deleted one behind.
    let it = Entity::new(object.cast());
    if let Some(known) = (*crate::alife::game::life()).entity(it.id()).filter(|known| known.address() == it.address()) {
        return known.address().cast();
    }
    xr_rs_server_take(object.cast()).cast()
}

/// An object for scripts, nil for none
struct Made(*mut Object);

impl Answer for Made {
    unsafe fn give(self, l: *mut State) -> c_int {
        shown(self.0.cast(), Kind::Abstract).give(l)
    }
}

// ---- objects come and go ----

/// Where a new object is to be
#[derive(Clone, Copy)]
struct Place {
    at: Vec3,
    vertex: u32,
    place: u16,
}

unsafe fn make(section: Text, to: Place, parent: u16, registers: bool) -> Told<*mut Object> {
    if section.0.is_null() {
        return Err("there is no section, but nil");
    }
    let to = making::Place { position: to.at, vertex: to.vertex, graph: to.place };
    Ok(xr_rs_world_make(section.0, &to, parent, registers).cast())
}

/// Whether the one who gets something is online. Nobody is not.
/// None, and a line in the log, if there is nobody of that number.
unsafe fn is_with_somebody_online(world: World, parent: u16) -> Option<bool> {
    if parent == NOBODY {
        return Some(false);
    }
    let owner = (*life(world)).entity(parent);
    if owner.is_none() {
        log(format!("! invalid parent id [{parent}] specified"));
    }
    owner.map(|owner| owner.of::<ALifeObjectFields>().online)
}

/// What somebody online gets goes through the server, unless the script does that itself later (`registers`).
unsafe fn create(world: World, section: Text, to: Place, parent: u16, registers: bool) -> Told<Made> {
    let Some(online) = is_with_somebody_online(world, parent) else { return Ok(Made(null_mut())) };
    let item = make(section, to, parent, !online)?;
    Ok(Made(if online && registers { take(item) } else { item }))
}

unsafe fn create_ammo(world: World, section: Text, to: Place, parent: u16, rounds: i32) -> Told<Made> {
    let Some(online) = is_with_somebody_online(world, parent) else { return Ok(Made(null_mut())) };
    let item = make(section, to, parent, !online)?;
    let box_of_ammo = given(Pointer(item))?;
    if !box_of_ammo.is(Kind::ALifeItemAmmo) {
        return Err("create_ammo: this section is not ammunition");
    }
    box_of_ammo.of::<ALifeItemAmmoFields>().elapsed = rounds as u16;
    Ok(Made(if online { take(item) } else { item }))
}

/// The place is worked out from the name of the level. On the one where the player is both numbers come from its cells. Elsewhere it
/// is the nearest place of the game graph, with `vertex` or, for `NO_VERTEX`, the cell of that place, until the level loads and the object finds
/// the right one itself.
unsafe fn create_on_level(section: Text, name: Text, at: Vec3, vertex: u32) -> Told<Made> {
    let not_created = |why: &str| {
        log([&b"! alife():create_on_level: level '"[..], bytes(name), b"' ", why.as_bytes(), b", ", bytes(section), b" not created"].concat());
        Ok(Made(null_mut()))
    };
    let map = here::map();
    let level = map.filter(|_| !name.0.is_null()).and_then(|map| map.level(bytes(name)));
    let (Some(map), Some(level)) = (map, level) else { return not_created("is not in the game graph") };
    let level = u32::from(level.id);
    // On the loaded one: the cell, and the place of the game graph that it belongs to
    let own = here::level(|graph, id| (id == level).then(|| graph.find_vertex(NO_VERTEX, at))).flatten();
    let to = if let Some(vertex) = own {
        let place = here::place_of(vertex).unwrap_or(NOBODY);
        Place { at, vertex, place }
    } else {
        let Some((place, ..)) = map.nearest(level, at) else { return not_created("has no game vertices") };
        let own = || map.graph().vertex(place).level_vertex_id();
        Place { at, vertex: if vertex == NO_VERTEX { own() } else { vertex }, place: place as u16 }
    };
    make(section, to, NOBODY, true).map(Made)
}

unsafe fn from_template(number: u16) -> Seen {
    let template = xr_rs_world_template(number);
    if template.is_null() {
        log(format!("! alife():create: spawn id {number} not found"));
        return Seen(null_mut());
    }
    Seen(Entity::new(xr_rs_world_make_from(template, number)).face())
}

/// Another weapon with the condition, rounds, upgrades and attachments of this one, nil if it is no such weapon
unsafe fn clone_weapon(from: Item, section: Text, to: Place, parent: u16, registers: bool) -> Told<Made> {
    let is_weapon = |object: &Entity| object.is(Kind::ALifeItemWeaponMagazined);
    let Some(weapon) = given(from).ok().filter(is_weapon) else { return Ok(Made(null_mut())) };
    let item = make(section, to, parent, false)?;
    let Some(clone) = given(Pointer(item)).ok().filter(is_weapon) else { return Ok(Made(null_mut())) };
    let (theirs, own) = (weapon.of::<ALifeItemWeaponFields>(), clone.of::<ALifeItemWeaponFields>());
    own.flags = theirs.flags;
    own.addon_flags = theirs.addon_flags;
    own.ammo_type = theirs.ammo_type;
    own.ammo_elapsed = theirs.ammo_elapsed;
    let (theirs, own) = (weapon.of::<ALifeInventoryItemFields>(), clone.of::<ALifeInventoryItemFields>());
    own.condition = theirs.condition;
    let upgrades = theirs.upgrades.all();
    for (to, from) in own.upgrades.resize(upgrades.len()).iter_mut().zip(upgrades) {
        set_text(to, SharedStr::c_text(from));
    }
    Ok(Made(if registers { take(item) } else { item }))
}

unsafe fn send(object: Item) -> Told<Made> {
    given(object)?;
    Ok(Made(take(object.0)))
}

/// Something online goes when everybody has heard of it.
unsafe fn release(object: Item) -> Nothing {
    if let Some(it) = given(object).ok().filter(|it| it.is(Kind::ALifeObject)) {
        if it.of::<ALifeObjectFields>().online {
            game_server::destroy(it.of::<AbstractFields>().id);
        } else {
            xr_rs_world_release(it.address(), true);
        }
    }
    Nothing
}

/// `kill_entity`. It could name an anomaly that did it, but no anomaly is a schedulable, so nobody dies in one.
unsafe fn kill(monster: Pointer<Monster>, place: Option<u16>) -> Told<Nothing> {
    let fields = monster_fields(monster)?;
    xr_rs_world_make_dead(fields.address(), place.unwrap_or_else(|| fields.of::<ALifeObjectFields>().graph_id));
    Ok(Nothing)
}

unsafe fn monster_fields<'a>(monster: Pointer<Monster>) -> Told<Entity<'a>> {
    if monster.0.is_null() {
        return Err("there is no creature, but nil");
    }
    Ok(Entity::new(monster.0.cast()))
}

unsafe fn restrict(world: World, monster: Pointer<Monster>, zone: u16, zones: Zones, adds: bool) -> Told<Nothing> {
    let id = monster_fields(monster)?.of::<AbstractFields>().id;
    restrictions::change(&*life(world), log_line, adds, id, zone, Some(zones));
    Ok(Nothing)
}

/// `CSE_ALifeObject::flSwitchOnline` and so on
mod flag {
    pub const SWITCH_ONLINE: u32 = 1 << 1;
    pub const SWITCH_OFFLINE: u32 = 1 << 2;
    pub const INTERACTIVE: u32 = 1 << 3;
}

unsafe fn set_flag(world: World, id: u16, flag: u32, value: bool) -> Nothing {
    match (*life(world)).entity(id) {
        Some(object) => {
            let flags = &mut object.of::<ALifeObjectFields>().flags;
            *flags = if value { *flags | flag } else { *flags & !flag };
        }
        None => {}
    }
    Nothing
}

// ---- lists ----

/// The numbers of what is inside of an object, one with each call of the function that comes back. They are those of the moment when
/// the script asked, so it may let go of them on the way.
struct Children(Item);

impl Answer for Children {
    unsafe fn give(self, l: *mut State) -> c_int {
        /// What the function keeps: the place, the count, and the numbers
        type Kept = [u32; 2];
        unsafe extern "C-unwind" fn next(l: *mut State) -> c_int {
            let lua = lua();
            let kept = (lua.touserdata)(l, lua.outer(1)).cast::<Kept>();
            let [at, count] = &mut *kept;
            if *at == *count {
                (lua.pushnil)(l);
            } else {
                (lua.pushnumber)(l, f64::from(kept.add(1).cast::<u16>().add(*at as usize).read()));
                *at += 1;
            }
            1
        }
        let object = match given(self.0) {
            Ok(object) => object,
            Err(why) => return Told::<Nothing>::Err(why).give(l),
        };
        let all = object.of::<AbstractFields>().children.all();
        let kept = (lua().newuserdata)(l, size_of::<Kept>() + size_of_val(all)).cast::<Kept>();
        kept.write([0, all.len() as u32]);
        kept.add(1).cast::<u16>().copy_from_nonoverlapping(all.as_ptr(), all.len());
        (lua().pushcclosure)(l, next, 1);
        1
    }
}

/// Shows a script all objects of a list by their number, until it says that it is enough. Objects may come and go meanwhile.
unsafe fn each(world: World, list: List, ask: LuaFunction, wanted: impl Fn(&Entity) -> bool) -> Nothing {
    // If something goes wrong in the function, the reason stays there
    let top = (lua().gettop)(ask.l);
    let mut next = 0;
    while let Some((id, face)) = (*life(world)).from(list, 0, next) {
        next = u32::from(id) + 1;
        let is_wanted = list == List::Objects || (*life(world)).entity(id).is_some_and(|object| wanted(&object));
        let enough = is_wanted && ask.ask((Seen(face),));
        (lua().settop)(ask.l, top);
        if enough {
            break;
        }
    }
    Nothing
}

// ---- what somebody knows ----

fn named(info: &Text) -> &CStr {
    // SAFETY: a text of Lua, which stays while the function runs
    if info.0.is_null() {
        c""
    } else {
        unsafe { CStr::from_ptr(info.0) }
    }
}

fn has_info(id: u16, info: &CStr) -> bool {
    with_infos(id, |infos| infos.has(info)).unwrap_or(false)
}

fn give_info(id: u16, info: &CStr) -> Nothing {
    with_infos(id, |infos| infos.add(info));
    Nothing
}

/// This also takes all that came later.
fn remove_info(id: u16, info: &CStr) -> Nothing {
    with_infos(id, |infos| infos.forget_from(info));
    Nothing
}

unsafe fn each_info(id: u16, tell: LuaFunction) -> Nothing {
    let top = (lua().gettop)(tell.l);
    // The function may change the list
    for at in 0.. {
        let Some(info) = with_infos(id, |infos| infos.at(at).map(CStr::to_owned)).flatten() else { break };
        tell.call((f64::from(id), Text(info.as_ptr())));
        (lua().settop)(tell.l, top);
    }
    Nothing
}

// ---- numbers of the story ----

/// A list of the settings as `name = number`, where the lines say it the other way round: `number = "name"`
fn read_stories(game: &[Sect], section: &str, nothing: &str, what: &str) -> Result<Vec<(CString, i32)>, String> {
    let section = game.iter().find(|s| s.name.text() == section.as_bytes()).ok_or(format!("There is no section {section} in the game's settings"))?;
    let mut all = vec![(CString::new(nothing).unwrap_or_default(), -1)];
    let mut names = HashSet::new();
    for line in section.lines() {
        let name = line.second.text();
        let name = name.strip_suffix(b"\"").unwrap_or(name);
        let name = name.strip_prefix(b"\"").unwrap_or(name);
        let shown = String::from_utf8_lossy(name);
        if name.contains(&b' ') {
            return Err(format!("Invalid {what} id description (contains spaces)! {shown}"));
        }
        if name == nothing.as_bytes() {
            return Err(format!("{nothing} redifinition!"));
        }
        if !names.insert(name) {
            return Err(format!("Duplicated {what} id description! {shown}"));
        }
        all.push((CString::new(name).map_err(|_| format!("Invalid {what} id"))?, atoi(line.first.text())));
    }
    Ok(all)
}

/// A class with nothing but these numbers in it: `story_ids.Escape_Trader`
unsafe fn offer_stories(l: *mut State, type_info: TypeInfo, name: &'static CStr, nothing: &str, what: &str) {
    #[cfg(test)]
    if l.is_null() {
        return super::roll::class(&name.to_string_lossy(), &[], std::iter::empty(), std::iter::empty());
        // the numbers are in the configs
    }
    let numbers = match read_stories(crate::engine_core::configs::of_game().sections(), &name.to_string_lossy(), nothing, what) {
        Ok(numbers) => numbers,
        Err(why) => {
            return configs::stop(why.as_bytes());
        }
    };
    let constants: Vec<_> = numbers.iter().map(|(name, value)| Named { name: name.as_ptr(), value: *value }).collect();
    (lua().pushstring)(l, name.as_ptr());
    register(
        l,
        &Description {
            name: name.as_ptr(),
            type_info,
            destructor: None,
            adopt: None,
            bases: null(),
            base_count: 0,
            constructors: null(),
            constructor_count: 0,
            methods: null(),
            method_count: 0,
            getters: null(),
            getter_count: 0,
            setters: null(),
            setter_count: 0,
            constants: constants.as_ptr(),
            constant_count: constants.len(),
        },
    );
    (lua().settable)(l, GLOBALS);
}

/// # Safety
/// `simulator` is the type of `CALifeSimulator`, which is registered, and [`super::offline`] is offered already.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_offer_simulator(l: *mut State) {
    type W = World;
    type M = Pointer<Monster>;
    offer::<Simulator>(
        l,
        vec![
            (c"level_id", vec![overload(|w: W| unsafe { (*life(w)).level_id().map(f64::from).ok_or("level_id: there is no level") })]),
            (
                c"level_name",
                vec![overload(|_: *const Simulator, level: i32| {
                    Text(here::map().and_then(|map| map.level_of_id((level as u8).into())).map_or(null(), |level| level.name.as_ptr()))
                })],
            ),
            (c"set_switch_online", vec![overload(|w: W, id: u16, on: bool| unsafe { set_flag(w, id, flag::SWITCH_ONLINE, on) })]),
            (c"set_switch_offline", vec![overload(|w: W, id: u16, on: bool| unsafe { set_flag(w, id, flag::SWITCH_OFFLINE, on) })]),
            (c"set_interactive", vec![overload(|w: W, id: u16, on: bool| unsafe { set_flag(w, id, flag::INTERACTIVE, on) })]),
            (
                c"kill_entity",
                vec![
                    overload(|_: W, who: M, place: u16, _: Pointer<Schedulable>| unsafe { kill(who, Some(place)) }),
                    overload(|_: W, who: M, place: u16| unsafe { kill(who, Some(place)) }),
                    overload(|_: W, who: M| unsafe { kill(who, None) }),
                ],
            ),
            (c"add_in_restriction", vec![overload(|w: W, who: M, zone: u16| unsafe { restrict(w, who, zone, Zones::Stay, true) })]),
            (c"add_out_restriction", vec![overload(|w: W, who: M, zone: u16| unsafe { restrict(w, who, zone, Zones::KeepOut, true) })]),
            (c"remove_in_restriction", vec![overload(|w: W, who: M, zone: u16| unsafe { restrict(w, who, zone, Zones::Stay, false) })]),
            (c"remove_out_restriction", vec![overload(|w: W, who: M, zone: u16| unsafe { restrict(w, who, zone, Zones::KeepOut, false) })]),
            (
                c"remove_all_restrictions",
                vec![overload(|w: W, id: u16, kind: Choice| unsafe {
                    restrictions::remove_all(&*life(w), log_line, id, kind.0);
                    Nothing
                })],
            ),
            (
                c"create",
                vec![
                    overload(|_: W, number: u16| unsafe { from_template(number) }),
                    overload(|w: W, section: Text, at: Vec3, vertex: u32, place: u16, parent: u16| unsafe {
                        create(w, section, Place { at, vertex, place }, parent, true)
                    }),
                    overload(|_: W, section: Text, at: Vec3, vertex: u32, place: u16| unsafe {
                        make(section, Place { at, vertex, place }, NOBODY, true).map(Made)
                    }),
                    overload(|w: W, section: Text, at: Vec3, vertex: u32, place: u16, parent: u16, registers: bool| unsafe {
                        create(w, section, Place { at, vertex, place }, parent, registers)
                    }),
                ],
            ),
            (
                c"create_ammo",
                vec![overload(|w: W, section: Text, at: Vec3, vertex: u32, place: u16, parent: u16, rounds: i32| unsafe {
                    create_ammo(w, section, Place { at, vertex, place }, parent, rounds)
                })],
            ),
            (
                c"create_on_level",
                vec![
                    overload(|_: W, section: Text, level: Text, at: Vec3| unsafe { create_on_level(section, level, at, NO_VERTEX) }),
                    overload(|_: W, section: Text, level: Text, at: Vec3, vertex: u32| unsafe { create_on_level(section, level, at, vertex) }),
                ],
            ),
            (c"release", vec![overload(|_: W, object: Item, _: bool| unsafe { release(object) })]),
            (
                c"spawn_id",
                vec![overload(|w: W, story: u32| unsafe {
                    let number = (*life(w)).spawns.story(story).unwrap_or(NOBODY);
                    if number == NOBODY {
                        log(format!("! alife():spawn_id: spawn story id {story} not found"));
                    }
                    f64::from(number)
                })],
            ),
            (c"has_info", vec![overload(|_: *const Simulator, id: u16, info: Text| has_info(id, named(&info)))]),
            (c"dont_has_info", vec![overload(|_: *const Simulator, id: u16, info: Text| !has_info(id, named(&info)))]),
            (c"give_info", vec![overload(|_: *const Simulator, id: u16, info: Text| give_info(id, named(&info)))]),
            (c"disable_info", vec![overload(|_: *const Simulator, id: u16, info: Text| remove_info(id, named(&info)))]),
            (c"iterate_info", vec![overload(|_: *const Simulator, id: u16, tell: LuaFunction| unsafe { each_info(id, tell) })]),
            (c"switch_distance", vec![overload(|w: *const Simulator| unsafe { (*life(w)).settings.switch_distance })]),
            (
                c"set_switch_distance",
                vec![overload(|w: W, distance: f32| unsafe {
                    (*life(w).cast_mut()).set_switch_distance(distance);
                    Nothing
                })],
            ),
            (
                c"teleport_object",
                vec![overload(|_: W, id: u16, place: u16, vertex: u32, at: Vec3| unsafe {
                    xr_rs_world_teleport(id, place, vertex, &at);
                    Nothing
                })],
            ),
            (
                c"clone_weapon",
                vec![overload(|_: W, from: Item, section: Text, at: Vec3, vertex: u32, place: u16, parent: u16, registers: bool| unsafe {
                    clone_weapon(from, section, Place { at, vertex, place }, parent, registers)
                })],
            ),
            (c"register", vec![overload(|_: W, object: Item| unsafe { send(object) })]),
            (
                c"set_objects_per_update",
                vec![overload(|w: W, count: u32| unsafe {
                    (*life(w).cast_mut()).settings.objects_per_update = count;
                    Nothing
                })],
            ),
            (c"objects_per_update", vec![overload(|w: W| unsafe { f64::from((*life(w)).settings.objects_per_update) })]),
            (
                c"set_scheduled_time_limit",
                vec![overload(|w: W, microseconds: u32| unsafe {
                    (*life(w).cast_mut()).settings.scheduled_microseconds = microseconds;
                    Nothing
                })],
            ),
            (c"scheduled_time_limit", vec![overload(|w: W| unsafe { f64::from((*life(w)).settings.scheduled_microseconds) })]),
            (
                c"set_process_time",
                vec![overload(|_: W, microseconds: i32| unsafe {
                    xr_rs_alife_set_process_time(microseconds);
                    Nothing
                })],
            ),
            (
                c"force_update",
                vec![overload(|_: W| unsafe {
                    xr_rs_world_update_scheduled();
                    Nothing
                })],
            ),
            (c"get_children", vec![overload(|_: *const Simulator, object: Item| Children(object))]),
            (c"iterate_objects", vec![overload(|w: *const Simulator, ask: LuaFunction| unsafe { each(w.cast_mut(), List::Objects, ask, |_| true) })]),
            (
                c"iterate_level_objects_of_clsid",
                vec![overload(|w: *const Simulator, class: i32, ask: LuaFunction| unsafe {
                    each(w.cast_mut(), List::Level, ask, |object| object.of::<AbstractFields>().script_clsid == class)
                })],
            ),
            // No object has a higher number than this one, which is nobody's
            (c"max_id", vec![overload(|_: *const Simulator| f64::from(NOBODY))]),
        ],
    );
    offer_stories(l, Stories::type_info(), c"story_ids", "INVALID_STORY_ID", "story");
    offer_stories(l, SpawnStories::type_info(), c"spawn_story_ids", "INVALID_SPAWN_STORY_ID", "spawn story");
}

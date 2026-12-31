//! The C interface of `zones.rs`, declared for C++ in `src/xrGame/xr_rs_ways.h`.

use super::ffi::{give_cells, list, with, CList};
use super::level_graph::LevelGraph;
use super::restrictions;
use super::ways_ffi::OwnedLevel;
use super::zones::{joined, Everyone, From, Named, Restrictions, Shared, Zone};
use crate::collide_form::ZoneShape;
use crate::math::{Matrix, Sphere, Vec3};
use core::ffi::{c_char, c_void, CStr};
use std::sync::Arc;

/// `xr_rs_zone_now`: a zone as the game has it at the moment.
#[repr(C)]
pub struct CZoneNow {
    place: Matrix,
    bounds: Sphere,
    shapes: *const ZoneShape,
    count: u32,
}

#[cfg(not(windows))] // only the rigs
type CLook = extern "C" fn(*const c_void, *mut CZoneNow);

/// Whom only `look` knows
#[cfg(not(windows))]
struct Owner(*const c_void);
// SAFETY: Rust only hands the address back.
#[cfg(not(windows))]
unsafe impl Send for Owner {}

#[cfg(not(windows))]
impl Owner {
    fn look(&self, look: CLook) -> CZoneNow {
        let mut now = std::mem::MaybeUninit::uninit();
        look(self.0, now.as_mut_ptr());
        // SAFETY: `look` fills it in, see `xr_rs_zone_open`.
        unsafe { now.assume_init() }
    }
}

/// A zone of the level. `look` is called when its place matters for the first time after it was opened or has moved.
///
/// # Safety
/// `look` must fill in what it gets, with shapes that stay as they are until it is called again, and must not call
/// anything here. `owner` must be good for it until `xr_rs_zone_close`.
#[cfg(not(windows))] // only the rigs
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zone_open(owner: *const c_void, look: CLook) -> *const Zone {
    let owner = Owner(owner);
    let zone = Zone::new(Box::new(move |found| {
        let now = owner.look(look);
        // Safety: see above.
        found(&now.place, now.bounds, unsafe { list(now.shapes, now.count) });
    }));
    Arc::into_raw(Arc::new(zone))
}

/// # Safety
/// `zone` must come from `xr_rs_zone_open` and not be used again. Restrictions that still have it keep its last place.
#[cfg(not(windows))] // only the rigs
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zone_close(zone: *const Zone) {
    Arc::from_raw(zone).close();
}

/// # Safety
/// `zone` must come from `xr_rs_zone_open`.
#[cfg(not(windows))] // only the rigs
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zone_moved(zone: *const Zone) {
    (*zone).moved();
}

/// Does a sphere touch the zone?
///
/// # Safety
/// `zone` must come from `xr_rs_zone_open`.
#[cfg(not(windows))] // only the rigs
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zone_holds(zone: *const Zone, sphere: &Sphere) -> i32 {
    (*zone).touches(sphere) as i32
}

unsafe fn text<'a>(names: *const c_char) -> &'a [u8] {
    if names.is_null() { &[] } else { CStr::from_ptr(names).to_bytes() }
}

/// Is a name in a list?
///
/// # Safety
/// Both must be null or C strings.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zone_is_listed(names: *const c_char, name: *const c_char) -> i32 {
    restrictions::has_item(text(names), text(name)) as i32
}

#[cfg(not(windows))] // only the rigs
#[no_mangle]
pub extern "C" fn xr_rs_zones_open() -> *mut Shared {
    Box::into_raw(Box::new(Shared::new()))
}

/// # Safety
/// `zones` must come from `xr_rs_zones_open` and not be used again.
#[cfg(not(windows))] // only the rigs
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zones_close(zones: *mut Shared) {
    drop(Box::from_raw(zones));
}

/// Those of the level that is played
#[no_mangle]
pub extern "C" fn xr_rs_zones_here() -> &'static Shared {
    super::here::restrictions()
}

/// Forgets all zones and NPCs.
#[no_mangle]
pub extern "C" fn xr_rs_zones_clear(zones: &Shared) {
    *zones.lock() = Restrictions::default();
}

/// `everyone`: `eDefaultRestrictorTypeOut` or `In` if the zone is for all NPCs, any other number if not.
///
/// # Safety
/// For this and the functions below: `level` and `zone` must be open, and names must be null or C strings.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zones_add(zones: &Shared, level: *const OwnedLevel, now: u32, name: *const c_char, zone: *const Zone, everyone: u32) {
    let everyone = match everyone {
        1 => Some(Everyone::StaysIn),
        2 => Some(Everyone::KeepsOut),
        _ => None,
    };
    Arc::increment_strong_count(zone);
    let zone = Arc::from_raw(zone);
    with(&raw const (*level).view, |level| zones.lock().add(text(name), zone, everyone, level, now));
}

/// # Safety
/// See `xr_rs_zones_add`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zones_remove(zones: &Shared, now: u32, name: *const c_char) {
    zones.lock().remove(text(name), now);
}

/// Gives an NPC lists of zones to stay in and to keep out of.
///
/// # Safety
/// See `xr_rs_zones_add`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zones_restrict(zones: &Shared, now: u32, npc: u16, within: *const c_char, without: *const c_char) {
    zones.lock().restrict(npc, [text(within), text(without)], now);
}

/// `xr_rs_zone_named`
#[repr(C)]
pub struct CNamed {
    name: *const c_char,
    id: u16,
}

impl CNamed {
    pub(super) fn new(name: *const c_char, id: u16) -> CNamed {
        CNamed { name, id }
    }
    pub(super) fn is_none(&self) -> bool {
        self.name.is_null()
    }
}

/// `xr_rs_zone_list`
#[repr(C)]
pub struct CNamedList {
    zones: *const CNamed,
    count: u32,
}

impl CNamedList {
    pub(super) fn of(zones: &[CNamed]) -> CNamedList {
        CNamedList { zones: zones.as_ptr(), count: zones.len() as u32 }
    }
    unsafe fn read(&self) -> Vec<Named<'_>> {
        list(self.zones, self.count).iter().map(|zone| Named { id: zone.id, name: text(zone.name) }).collect()
    }
}

/// The NPC has come: gives it lists of zones, with more of them behind.
///
/// # Safety
/// See `xr_rs_zones_add`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zones_welcome(zones: &Shared, now: u32, npc: u16, names: &[*const c_char; 2], more: &[CNamedList; 2]) {
    let lists: [Vec<u8>; 2] = std::array::from_fn(|i| joined(text(names[i]), &more[i].read()));
    zones.lock().restrict(npc, [&lists[0], &lists[1]], now);
}

/// The NPC starts to mind zones, or stops. `tell` hears of each for which that is new: its number, and 1 if it is one to keep out of.
///
/// # Safety
/// See `xr_rs_zones_add`. `tell` may do anything with the zones but close them.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_zones_mind(
    zones: &Shared,
    now: u32,
    npc: u16,
    lists: &[CNamedList; 2],
    starts: bool,
    who: *mut c_void,
    tell: extern "C-unwind" fn(*mut c_void, u16, u32),
) {
    let lists = [lists[0].read(), lists[1].read()];
    let changes = zones.lock().changes(npc, [&lists[0], &lists[1]], starts);
    for (which, list) in (0..).zip(&changes) {
        list.iter().for_each(|zone| tell(who, zone.id, which));
    }
    let names = changes.map(|list| joined(&[], &list));
    let names = Some([&names[0][..], &names[1]]);
    let (add, remove) = if starts { (names, None) } else { (None, names) };
    zones.lock().change(npc, add, remove, now);
}

/// The NPC is gone.
#[no_mangle]
pub extern "C" fn xr_rs_zones_forget(zones: &Shared, now: u32, npc: u16) {
    zones.lock().forget(npc, now);
}

/// Changes the lists of an NPC. `add` and `remove` are null or two lists each: zones to stay in and to keep out of.
///
/// # Safety
/// See `xr_rs_zones_add`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zones_change(zones: &Shared, now: u32, npc: u16, add: Option<&[*const c_char; 2]>, remove: Option<&[*const c_char; 2]>) {
    let texts = |names: &[*const c_char; 2]| names.map(|names| unsafe { text(names) });
    zones.lock().change(npc, add.map(texts), remove.map(texts), now);
}

/// `xr_rs_zones_which`: the zones to stay in and, with one more, those to keep out of
const ALL: u32 = 0;
const OWN: u32 = 2;
const EVERYONES: u32 = 4;

/// Writes a list of names and returns its length. If `size` is not more than that, nothing is written.
///
/// # Safety
/// `out` must have room for `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zones_names(zones: &Shared, which: u32, npc: u16, out: *mut u8, size: u32) -> u32 {
    let zones = zones.lock();
    let lists = match which & !1 {
        ALL => zones.names(npc),
        OWN => zones.base_names(npc),
        EVERYONES => zones.default_names(),
        _ => [&[][..]; 2],
    };
    let names = lists[(which & 1) as usize];
    if names.len() < size as usize {
        out.copy_from_nonoverlapping(names.as_ptr(), names.len());
        out.add(names.len()).write(0);
    }
    names.len() as u32
}

unsafe fn ask<R>(zones: &Shared, level: *const OwnedLevel, f: impl FnOnce(&mut Restrictions, &LevelGraph) -> R) -> R {
    with(&raw const (*level).view, |level| f(&mut zones.lock(), level))
}

/// May the NPC be here?
///
/// # Safety
/// See `xr_rs_zones_add`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zones_allow(zones: &Shared, level: *const OwnedLevel, now: u32, npc: u16, sphere: &Sphere) -> i32 {
    ask(zones, level, |zones, level| zones.allows(npc, sphere, level, now)) as i32
}

/// May the NPC be in all of this cell?
///
/// # Safety
/// See `xr_rs_zones_add`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zones_allow_cell(zones: &Shared, level: *const OwnedLevel, now: u32, npc: u16, cell: u32, radius: f32) -> i32 {
    ask(zones, level, |zones, level| zones.allows_cell(npc, cell, radius, level, now)) as i32
}

/// The nearest cell and place where the NPC may be, or `u32::MAX`. `result` stays as it is if no place is found.
///
/// # Safety
/// See `xr_rs_zones_add`. `position` must be readable and `result` writable.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zones_nearest(zones: &Shared, level: *const OwnedLevel, now: u32, npc: u16, position: *const Vec3, result: *mut Vec3) -> u32 {
    // Both may be the same variable of C++.
    let position = *position;
    let Some((cell, place)) = ask(zones, level, |zones, level| zones.nearest(npc, position, level, now)) else { return u32::MAX };
    if let Some(place) = place {
        *result = place;
    }
    cell
}

/// Closes the border that the NPC must not cross to searches, before a way is looked for. It starts at `place`, or in `cell` if that
/// is null.
///
/// # Safety
/// See `xr_rs_zones_add`. No search may run meanwhile.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zones_close_border(zones: &Shared, level: *const OwnedLevel, now: u32, npc: u16, cell: u32, place: Option<&Vec3>) {
    let from = place.map_or(From::Cell(cell), |&place| From::Place(place));
    ask(zones, level, |zones, graph| (*level).set_open(zones.close_border(npc, from, graph, now), false));
}

/// Opens it again.
///
/// # Safety
/// See `xr_rs_zones_close_border`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zones_open_border(zones: &Shared, level: *const OwnedLevel, npc: u16) {
    (*level).set_open(zones.lock().open_border(npc), true);
}

/// Closes cells to searches, but not those where the way starts and ends.
///
/// # Safety
/// `level` must be open, and there must be `count` cells. No search may run meanwhile.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_level_close_cells(level: *const OwnedLevel, cells: *const u32, count: u32, from: u32, to: u32) {
    let cells: Vec<u32> = list(cells, count).iter().copied().filter(|&cell| cell != from && cell != to).collect();
    (*level).set_open(&cells, false);
}

/// The same for a way between two places.
///
/// # Safety
/// See `xr_rs_level_close_cells`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_level_close_cells_between(level: *const OwnedLevel, cells: *const u32, count: u32, from: &Vec3, to: &Vec3) {
    let is_end = |graph: &LevelGraph, cell| graph.inside(cell, *from) || graph.inside(cell, *to);
    let cells: Vec<u32> = with(&raw const (*level).view, |graph| list(cells, count).iter().copied().filter(|&cell| !is_end(graph, cell)).collect());
    (*level).set_open(&cells, false);
}

/// # Safety
/// See `xr_rs_level_close_cells`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_level_open_cells(level: *const OwnedLevel, cells: *const u32, count: u32) {
    (*level).set_open(list(cells, count), true);
}

/// The border number `i` of those that NPCs have at the moment, to draw them. 0 if there are fewer.
///
/// # Safety
/// The list stays as it is until the next call that gives one on this thread.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_zones_border(zones: &Shared, i: u32, out: *mut CList<u32>) -> i32 {
    let border = zones.lock().borders().nth(i as usize).map(<[u32]>::to_vec);
    let there = border.is_some();
    give_cells(border.unwrap_or_default(), out);
    there as i32
}

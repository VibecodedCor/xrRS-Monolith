//! The memory of server objects: which fields an object of a [`Kind`] has and where they lie, how it is made, and how it goes.
//!
//! All of an object is one piece of memory. What every object has is at its beginning, so the address of the object is that of its
//! [`AbstractFields`], for C++ and for scripts too. Then come the fields of each class that it is made from.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::fields::*;
use super::kinds::Kind;
use super::{made, terrain};
use crate::alife::game::{line_in, settings};
use crate::alife::simulator::xr_rs_alife_config;
use crate::configs::Config;
use crate::crash;
use crate::engine_core::configs::{ini_of_text, Ini};
use crate::engine_core::{clocks, memory};
use crate::engine_device;
use crate::file_system::game::files;
use crate::math::random::Random;
use crate::scripts::bind::weak::Weak;
use crate::scripts::calls::{state, Kept, Script};
use crate::scripts::class_makers::{id_of, number_of};
use crate::weather_config::{Config as Lines, Section};
use core::ffi::{c_void, CStr};
use core::mem::{align_of, size_of};
use core::ptr;

/// Columns of [`PLACES`] behind those of the kinds
pub mod column {
    use super::Kind;
    pub const MOVEMENT: usize = Kind::ALL.len();
    pub const RANDOM: usize = MOVEMENT + 1;
    pub const LOOPHOLES: usize = RANDOM + 1;
    pub const SCRIPT: usize = LOOPHOLES + 1;
    pub const COUNT: usize = SCRIPT + 1;
}

/// Its own random numbers, of everything in A-Life
#[repr(transparent)]
pub struct OwnRandom(pub Random);
impl Fields for OwnRandom {
    const KIND: Kind = Kind::ALifeObject;
    const COLUMN: usize = column::RANDOM;
}

/// Which loopholes of a smart cover may be used, a table of a script. None: all
pub struct Loopholes(Option<Kept>);
impl Fields for Loopholes {
    const KIND: Kind = Kind::SmartCover;
    const COLUMN: usize = column::LOOPHOLES;
}

/// What a script has for an object that it made
struct OfScript {
    /// [`AbstractFields::script`] points here.
    me: *const Weak,
    script: Script,
}
impl Fields for OfScript {
    const KIND: Kind = Kind::Abstract;
    const COLUMN: usize = column::SCRIPT;
}

/// The fields of [`Kind::ALifeTraderAbstract`]. Scripts give them alone to functions, which need all of the object.
#[repr(C)]
struct Trader {
    fields: ALifeTraderAbstractFields,
    whole: *mut AbstractFields,
}

const KINDS: usize = Kind::ALL.len();
/// There is no such part.
const NONE: u16 = u16::MAX;

/// What a column takes: the size, and what its place is a multiple of
const TAKES: [(usize, usize); column::COUNT] = {
    let mut takes = [(0, 1); column::COUNT];
    let mut i = 0;
    while i < SIZES.len() {
        let (kind, size, align) = SIZES[i];
        takes[kind as usize] = (size, align);
        i += 1;
    }
    takes[Kind::ALifeTraderAbstract as usize] = (size_of::<Trader>(), align_of::<Trader>());
    takes[column::MOVEMENT] = (size_of::<MovementFields>(), align_of::<MovementFields>());
    takes[column::RANDOM] = (size_of::<OwnRandom>(), align_of::<OwnRandom>());
    takes[column::LOOPHOLES] = (size_of::<Loopholes>(), align_of::<Loopholes>());
    takes[column::SCRIPT] = (size_of::<OfScript>(), align_of::<OfScript>());
    takes
};

const fn has(kind: Kind, column: usize) -> bool {
    match column {
        column::MOVEMENT => kind.is(Kind::ALifeMonsterAbstract) || kind.is(Kind::ALifeOnlineOfflineGroup),
        column::RANDOM => kind.is(Kind::ALifeObject),
        column::LOOPHOLES => kind.is(Kind::SmartCover),
        column::SCRIPT => kind.is(Kind::Abstract),
        _ => kind.is(Kind::ALL[column]),
    }
}

/// These come first, so that they are at the same place in everything that A-Life has.
const FIRST: [usize; 4] = [Kind::Abstract as usize, Kind::ALifeObject as usize, Kind::ALifeDynamicObject as usize, column::RANDOM];

/// The class that an object of this kind begins as. Scripts take one for the other, so all that it has stays where it is.
const fn begins_as(kind: Kind) -> Option<Kind> {
    let bases = kind.bases();
    let mut i = 0;
    while i < bases.len() {
        if !bases[i].is_part() {
            return Some(bases[i]);
        }
        i += 1;
    }
    None
}

/// Where the fields of each kind are, and behind them the size of the object
const LAID_OUT: ([[u16; column::COUNT]; KINDS], [usize; KINDS]) = {
    let mut places = [[NONE; column::COUNT]; KINDS];
    let mut sizes = [0; KINDS];
    let mut k = 0;
    while k < KINDS {
        let kind = Kind::ALL[k];
        let mut end = 0;
        if let Some(base) = begins_as(kind) {
            places[k] = places[base as usize];
            end = sizes[base as usize];
        }
        let mut i = 0;
        while i < FIRST.len() + column::COUNT {
            let column = if i < FIRST.len() { FIRST[i] } else { i - FIRST.len() };
            if has(kind, column) && places[k][column] == NONE {
                let (size, align) = TAKES[column];
                let at = (end + align - 1) / align * align;
                places[k][column] = at as u16;
                end = at + size;
            }
            i += 1;
        }
        sizes[k] = end;
        k += 1;
    }
    (places, sizes)
};
static PLACES: [[u16; column::COUNT]; KINDS] = LAID_OUT.0;

/// How far the fields of a part are from the beginning of an object
pub fn place_in(object: Kind, column: usize) -> usize {
    PLACES[object as usize][column].into()
}

/// The same for what each object of A-Life has
pub const fn place_in_all(column: usize) -> usize {
    LAID_OUT.0[Kind::ALifeDynamicObject as usize][column] as usize
}

type E = *mut AbstractFields;

impl Entity<'_> {
    pub fn random(&self) -> &mut Random {
        &mut self.of::<OwnRandom>().0
    }

    /// The settings that it has for itself. They are read when somebody asks first.
    pub unsafe fn own_ini(&self) -> *mut Ini {
        let all = self.of::<AbstractFields>();
        if all.ini_file.is_null() {
            all.ini_file = memory::new(ini_of_text(all.ini_string.text(), &files().path_in(c"$game_config$", b"")));
        }
        all.ini_file
    }

    pub unsafe fn ini(&self) -> &Config {
        (*self.own_ini()).get()
    }

    pub fn loopholes(&self) -> Option<&Kept> {
        self.of::<Loopholes>().0.as_ref()
    }

    pub fn set_loopholes(&self, to: Kept) {
        self.of::<Loopholes>().0 = Some(to);
    }
}

/// The object whose fields these are
///
/// # Safety
/// They are a part of one.
pub unsafe fn whose(trader: *const ALifeTraderAbstractFields) -> E {
    (*trader.cast::<Trader>()).whole
}

/// What the constructors of its class and of all its bases do, one after the other
unsafe fn construct(class: Kind, e: Entity, section: &CStr) {
    let bytes = section.to_bytes();
    let of_one;
    // A pack is made as one of those in it.
    let mut of_base = section;
    if class == Kind::ALifeGroupTemplate {
        if let Some(one) = line_in(bytes, b"monster_section") {
            of_one = c_text(one);
            of_base = &of_one;
        }
    }
    for &base in class.bases().iter().filter(|base| !base.is_part()) {
        construct(base, e, of_base);
    }
    let config = Lines::over(settings());
    let now = (*engine_device::data()).time.global_ms;
    if made::made(class, e, &Section::new(&config, section), now).is_err() {
        crash::fatal([b"Unsupported hit type! ", bytes].concat());
    }
    match class {
        Kind::Abstract => {
            let all = e.of::<AbstractFields>();
            all.class_id = id_of(needed(bytes, b"class"));
            if let Some(file) = line_in(bytes, b"custom_data") {
                xr_rs_alife_config(c_text(file).as_ptr(), &mut all.ini_string);
            }
            all.script_clsid = number_of(all.class_id);
        }
        Kind::ALifeObject => *e.random() = Random::new(clocks::now() as i32),
        Kind::ALifeMonsterAbstract => terrain::read(&mut e.of::<MovementFields>().terrains, settings(), needed(bytes, b"terrain")),
        _ => {}
    }
}

fn needed(section: &[u8], line: &[u8]) -> &'static [u8] {
    line_in(section, line).unwrap_or_else(|| crash::fatal([b"Can't find variable ", line, b" in [", section, b"]"].concat()))
}

/// A new object, before its `init`. `me`: what a script has for it, null if no script makes it
///
/// # Safety
/// The game has its settings. There is such a section.
pub unsafe fn make(kind: Kind, section: &CStr, me: *mut Weak) -> E {
    let at: E = memory::alloc(LAID_OUT.1[kind as usize]).cast();
    if at.is_null() {
        crash::fatal("no memory for a server object");
    }
    (*at).kind = kind as u8;
    let e = Entity::new(at);
    ptr::write(e.of::<OfScript>(), OfScript { me, script: if me.is_null() { Script::NONE } else { Script::new(me) } });
    if kind.is(Kind::SmartCover) {
        ptr::write(e.of::<Loopholes>(), Loopholes(None));
    }
    construct(kind, e, section);
    if kind.is(Kind::ALifeTraderAbstract) {
        (*ptr::from_mut(e.of::<ALifeTraderAbstractFields>()).cast::<Trader>()).whole = at;
    }
    // From now on the script is asked.
    if !me.is_null() {
        (*at).script = &raw const e.of::<OfScript>().me as *const *const Weak;
    }
    at
}

/// The engine has the object of a script from now on, which stays as long as the engine wants.
///
/// # Safety
/// An object that a script made
pub unsafe extern "C-unwind" fn adopt(at: *mut c_void) {
    Entity::new(at.cast()).of::<OfScript>().script.adopt();
}

/// Nobody needs it any more.
///
/// # Safety
/// It is one, or null, and in no list.
pub unsafe extern "C-unwind" fn destroy(at: *mut c_void) {
    if at.is_null() {
        return;
    }
    let e = Entity::new(at.cast());
    // Its script is not asked any more.
    e.of::<AbstractFields>().script = ptr::null();
    drop(core::mem::replace(&mut e.of::<OfScript>().script, Script::NONE));
    if has(e.kind(), column::MOVEMENT) {
        e.is_gone();
    }
    if e.is(Kind::SmartCover) {
        if let Some(loopholes) = e.of::<Loopholes>().0.take() {
            // A Lua that is closed has nothing to give back.
            if loopholes.state() == state() { drop(loopholes) } else { core::mem::forget(loopholes) }
        }
    }
    free_lists(e);
    let all = e.of::<AbstractFields>();
    set_own_text(&mut all.name_replace, ptr::null());
    drop_ini(&mut all.ini_file);
    memory::free(at.cast());
}

fn free_lists(e: Entity) {
    /// Each `Fields.list` of what the object is
    macro_rules! free {
        ($($fields:ident: $($list:ident).+;)*) => {$(
            if has(e.kind(), $fields::COLUMN) {
                e.of::<$fields>().$($list).+.free();
            }
        )*};
    }
    free! {
        AbstractFields: children;
        AbstractFields: client_data;
        ShapeFields: shapes;
        PHSkeletonFields: bones.bones;
        ALifeInventoryItemFields: upgrades;
        ALifeItemWeaponShotGunFields: ammo_ids;
        ALifeCarFields: doors;
        ALifeCarFields: wheels;
        ALifeStationaryMgunFields: barrels;
        ALifeGroupAbstractFields: members;
        ALifeCreatureAbstractFields: out_restrictions;
        ALifeCreatureAbstractFields: in_restrictions;
        MovementFields: terrains;
    }
}

fn c_text(text: &[u8]) -> std::ffi::CString {
    std::ffi::CString::new(text).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_lie_side_by_side() {
        for &kind in Kind::ALL {
            let places = PLACES[kind as usize];
            let mut parts: Vec<_> = (0..column::COUNT).filter(|&c| places[c] != NONE).map(|c| (usize::from(places[c]), TAKES[c])).collect();
            parts.sort();
            assert!(parts.iter().all(|(at, (_, align))| at % align == 0), "{kind:?}");
            let mut end = 0;
            for (at, (size, _)) in parts {
                assert!(at >= end, "{kind:?}");
                end = at + size;
            }
            assert!(end <= LAID_OUT.1[kind as usize], "{kind:?}");
            // Scripts take an object for one of its base class.
            if let Some(base) = begins_as(kind) {
                let of_base = PLACES[base as usize];
                assert!((0..column::COUNT).all(|c| of_base[c] == NONE || of_base[c] == places[c]), "{kind:?}");
            }
            for part in Kind::ALL {
                assert_eq!(places[*part as usize] != NONE, kind.is(*part), "{kind:?} {part:?}");
            }
            if kind.is(Kind::Abstract) {
                assert_eq!(places[Kind::Abstract as usize], 0);
            }
            if kind.is(Kind::ALifeDynamicObject) {
                assert!(FIRST.iter().all(|&column| usize::from(places[column]) == place_in_all(column)), "{kind:?}");
            }
        }
    }
}

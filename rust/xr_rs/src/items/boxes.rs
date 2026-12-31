//! Boxes of cartridges in the inventory of whoever shoots: which there are, what is taken out of them and put back, and new ones. What
//! `CWeaponMagazined` and `CWeaponStatMgun` asked `CInventory` and `CWeaponAmmo`, and `CCartridge::Load`.

use super::bag::{BagKept, Carried, TO_DROP};
use super::carried::{self, Cartridges};
use super::magazine::{AmmoBox, Cartridge};
use super::{owner::Owner, small};
use crate::configs::shared;
use crate::entities::fields::{ALifeItemAmmoFields, AbstractFields};
use crate::materials::xr_rs_materials_index_of;
use crate::mutants::settings::needed;
use crate::object::{Kind, Object};
use crate::text_and_console::string_table::translated;
use crate::weather_config::Section;
use crate::whole::config;
use core::ffi::{c_char, CStr};

/// What bullets are made of if their section does not say it
pub const MATERIAL: &CStr = c"objects\\bullet";

/// One of this section, of whose name the game keeps the text. `kind`: which of the weapon's it is, `piercing`: what the weapon makes of it
///
/// # Safety
/// Of all here: only the main thread asks, inventories and boxes are there, and names are those of sections.
pub unsafe fn cartridge(section: *const c_char, kind: u8, piercing: f32) -> Cartridge {
    let config = config();
    let usual = Cartridge::NONE;
    let mut read = carried::Cartridge::from(usual.numbers);
    read.read(&Section::new(&config, CStr::from_ptr(section)), piercing);
    let short_name = CStr::from_ptr(read.short_name);
    Cartridge {
        section,
        short_name: shared(translated(short_name).to_bytes()).c_text(),
        numbers: read.numbers,
        material: xr_rs_materials_index_of(if read.material.is_null() { MATERIAL.as_ptr() } else { read.material }),
        kind,
        one_tracer_in_five: read.one_tracer_in_five.into(),
        flags: read.flags,
    }
}

/// What somebody carries. None for one who carries nothing at all
pub unsafe fn bag_of<'a>(who: Object) -> Option<&'a BagKept> {
    Owner::of(who).map(|owner| Owner::bag(owner))
}

fn rounds<'a>(b: AmmoBox) -> &'a mut Cartridges {
    // SAFETY: it came from `find`, and nobody else holds a reference to what is in there.
    unsafe { &mut *small::rounds(object(b)).expect("a box of cartridges") }
}

fn object(b: AmmoBox) -> Object {
    Object::new(b).expect("a box was found")
}

/// The first box of this name that is not empty, on the belt before those in the bag. Null if there is none
pub unsafe fn find(bag: &BagKept, name: *const c_char) -> AmmoBox {
    let there = name.as_ref().map(|name| bag.useful(CStr::from_ptr(name))).filter(|it| it.is_there() && it.is_a(Kind::WeaponAmmo));
    there.map_or(core::ptr::null_mut(), |it| it.object().address())
}

/// The same with its size, and how many are in it
pub unsafe fn find_with_size(bag: Option<&BagKept>, name: *const c_char) -> Option<(AmmoBox, u16, u16)> {
    let found = find(bag?, name);
    (!found.is_null()).then(|| {
        let all = rounds(found);
        (found, all.size, all.left)
    })
}

/// How many cartridges of this name there are
pub unsafe fn count(things: impl Iterator<Item = Carried>, name: *const c_char) -> u32 {
    let Some(name) = name.as_ref().map(|name| CStr::from_ptr(name)) else { return 0 };
    let boxes = things.filter(|it| it.section() == name).filter_map(|it| small::rounds(it.object()));
    boxes.map(|all| u32::from((*all).left)).sum()
}

/// `GetAmmoCount_forType`: on the belt and in the bag
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bag_cartridges(bag: Option<&BagKept>, name: *const c_char) -> u32 {
    bag.map_or(0, |bag| count(bag.belt.iter().chain(bag.bag.iter()), name))
}

pub fn left(b: AmmoBox) -> u16 {
    rounds(b).left
}

/// The name of its section, as the game keeps it
pub fn section(b: AmmoBox) -> *const c_char {
    object(b).section().c_text()
}

/// `CWeaponAmmo::Get`: takes one out. False if there is none; then nothing of `one` changes.
pub unsafe fn take(b: AmmoBox, one: &mut Cartridge) -> bool {
    small::take(object(b), one)
}

pub fn put_back(b: AmmoBox, count: u16) {
    rounds(b).left = count;
}

/// An empty one goes away.
pub unsafe fn throw_away(b: AmmoBox) {
    Carried::of(object(b)).thing().set(TO_DROP, true);
}

/// `SpawnAmmo`: he gets so many, in as many boxes as it takes. `u32::MAX`: one full box
pub unsafe fn give(whom: Object, section: *const c_char, count: u32) {
    let name = CStr::from_ptr(section);
    let config = config();
    let size = needed::<i32>(&Section::new(&config, name), c"box_size") as u16;
    let mut left = if count == u32::MAX { size.into() } else { count };
    while left != 0 {
        let record = whom.make_supply(name).expect("cartridges are things");
        let now = left.min(size.into());
        record.of::<ALifeItemAmmoFields>().elapsed = now as u16;
        *record.of::<AbstractFields>().name_replace = 0; // the server names it
        crate::entities::for_game::send(record.address());
        left -= now;
    }
}

//! `inventory::upgrade::Manager` with its `Upgrade`s and `Property`s: all upgrades of weapons and armour, what the player reads about them,
//! the scripts that say whether one can be had, and putting one into an item.
//!
//! Which one an item may get is in [`crate::gear::upgrades`], the reading of the configs in [`super::upgrade_tree`]. The page and the cards
//! about them ([`crate::interface::upgrade_page`], [`crate::interface::item_card`]) use this directly.
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

#![allow(clippy::missing_safety_doc)]

use super::carried::Text as Name;
use super::guns::{Addon, Gun};
use super::upgrade_tree::{Upgrades, PROPERTIES};
use super::item::Item as Thing;
use crate::configs::{self, Sect, SharedStr};
use crate::gear::upgrades::{self, state, NONE};
use crate::interface::native;
use crate::interface::page::{joined, said};
use crate::mutants::settings::needed;
use crate::scripts::ask::{self, Function};
use crate::scripts::bind::offer::Text;
use crate::stop::until_thrown;
use crate::text_and_console::string_table::translated;
use crate::weather_config::{Config, Section};
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use std::ffi::CString;

/// `CInventoryItem`
pub type Item = *mut c_void;
/// A function of a script with what the settings write behind it
struct Script {
    function: Function,
    parameter: CString,
}

impl Script {
    /// The game ends without it. `of`: the section that names it, `what`: what for
    unsafe fn new(what: &str, name: &CStr, parameter: &CStr, of: &CStr) -> Script {
        let function = Function::named(name).unwrap_or_else(|| {
            fatal(&[b"Failed to get ", what.as_bytes(), b" functor in section[", of.to_bytes(), b"], functor[", name.to_bytes(), b"]"].concat())
        });
        Script { function, parameter: parameter.to_owned() }
    }
    unsafe fn number(&self, section: &CStr) -> i32 {
        self.function.ask((Text(self.parameter.as_ptr()), Text(section.as_ptr())))
    }
    unsafe fn does(&self, section: &CStr, loading: bool) {
        self.function.tell((Text(self.parameter.as_ptr()), Text(section.as_ptr()), f64::from(i32::from(loading))));
    }
    unsafe fn words(&self, section: &CStr) -> CString {
        words(&self.function, &self.parameter, section)
    }
}

unsafe fn words(function: &Function, a: &CStr, b: &CStr) -> CString {
    function.ask_text((Text(a.as_ptr()), Text(b.as_ptr()))).unwrap_or_default()
}

fn fatal(why: &[u8]) -> ! {
    configs::stop(why);
    std::process::abort()
}

/// `Upgrade`, but for its place in the tree
pub struct Upgrade {
    pub id: CString,
    /// The section with what it changes in an item
    pub section: CString,
    pub title: CString,
    pub story: CString,
    pub icon: CString,
    /// What it changes, for the player
    pub qualities: [Option<CString>; PROPERTIES],
    precondition: Script,
    effect: Script,
    prerequisite: Script,
}

/// `Property`: something about an item that upgrades change
pub struct Quality {
    id: CString,
    pub icon: CString,
    script: Function,
}

pub struct Workshop {
    all: Upgrades,
    /// By their numbers. Items have numbers too, but nothing here.
    upgrades: Vec<Option<Upgrade>>,
    qualities: Vec<Quality>,
}

/// That of the simulation that goes on, or null
static CURRENT: AtomicPtr<Workshop> = AtomicPtr::new(null_mut());

/// None: this game has no upgrades.
pub fn current<'a>() -> Option<&'a Workshop> {
    // SAFETY: windows and scripts that ask for it are gone or silent before the simulation is.
    unsafe { CURRENT.load(Relaxed).as_ref() }
}

fn own(name: SharedStr) -> CString {
    name.c_str().unwrap_or_default().to_owned()
}
/// The names of the lines of a section, and of all sections, in the settings of the game
fn lines(game: &[Sect], section: &[u8]) -> Vec<CString> {
    let found = game.iter().find(|found| found.name.text() == section);
    let Some(found) = found else { fatal(&[b"Can't open section '", section, b"'"].concat()) };
    found.lines().iter().map(|line| own(line.first)).collect()
}
fn names(game: &[Sect]) -> Vec<CString> {
    game.iter().map(|section| own(section.name)).collect()
}

/// The game ends: an item cannot get an upgrade that it has to.
unsafe fn cannot_be_installed(item: *mut Thing, upgrade: &CStr, why: &CStr) -> ! {
    let (section, id) = ((*item).section.c_str().unwrap_or_default(), (*item).object.id().to_string());
    let line: [&[u8]; 9] = [b"Upgrade <", upgrade.to_bytes(), b"> of inventory item [", section.to_bytes(), b"] (id = ", id.as_bytes(), b") can`t be installed: ", why.to_bytes(), b""];
    fatal(&line.concat())
}

/// `pre_install_upgrade`: what is on it and in it goes back to the player.
unsafe fn item_is_emptied(item: *mut Thing) {
    let Some(gun) = Gun::of((*item).object) else { return };
    if gun.has_magazine() {
        gun.unload(true);
        if gun.has_launcher_on() {
            gun.switch_barrel();
            gun.unload(true);
            gun.switch_barrel();
        }
    }
    for addon in [Addon::Scope, Addon::Silencer, Addon::Launcher] {
        if gun.has(addon) {
            gun.take_off(addon);
        }
    }
}

impl Workshop {
    unsafe fn new(config: &Config) -> Workshop {
        let game = native::settings().sections();
        let mut qualities = Vec::new();
        for id in lines(game, b"upgrades_properties") {
            if qualities.iter().any(|known: &Quality| known.id == id) {
                continue;
            }
            let mut read = None;
            until_thrown(|| {
                let from = Section::new(config, &id);
                let _: Name = needed(&from, c"name"); // nobody shows it, but it has to be there
                read = Some((said(needed(&from, c"icon")).to_owned(), said(needed(&from, c"functor")).to_owned()));
                let _: Name = needed(&from, c"params");
            });
            let Some((icon, function)) = read else { continue };
            let script = Script::new("upgrade property", &function, c"", &id).function;
            words(&script, c"", &id); // each script is tried once
            qualities.push(Quality { id, icon, script });
        }

        let mut all = Upgrades::default();
        for section in names(game) {
            until_thrown(|| all.add_item(&Section::new(config, &section)));
        }
        let mut upgrades = Vec::new();
        for (number, from) in core::mem::take(&mut all.read) {
            let id = from.id;
            let translated = |name: &CStr| translated(name).to_owned();
            let (title, story) = (translated(&from.name), translated(&from.description));
            let script = |what, [function, parameter]: &[CString; 2]| Script::new(what, function, parameter, &id);
            let precondition = script("precondition", &from.precondition);
            precondition.number(&from.section);
            let effect = script("effect", &from.effect);
            effect.does(&from.section, true);
            let prerequisite = script("prerequisites", &from.prerequisite);
            prerequisite.words(&from.section);
            upgrades.resize_with(number as usize, || None);
            let (section, icon, qualities) = (from.section, from.icon, from.properties);
            upgrades.push(Some(Upgrade { id, section, title, story, icon, qualities, precondition, effect, prerequisite }));
        }
        Workshop { all, upgrades, qualities }
    }

    /// The number of the upgrade with this name
    pub fn find(&self, name: &CStr) -> Option<u32> {
        let number = self.all.by_name(name);
        (number != NONE).then_some(number)
    }
    /// One that has been found
    pub fn upgrade(&self, number: u32) -> &Upgrade {
        self.upgrades[number as usize].as_ref().expect("it has the number of an upgrade")
    }
    pub fn quality(&self, name: &CStr) -> Option<&Quality> {
        self.qualities.iter().find(|quality| quality.id.as_c_str() == name)
    }

    unsafe fn item(&self, item: Item) -> Option<&super::upgrade_tree::Item> {
        self.kind(Thing::of_class(item))
    }
    unsafe fn kind(&self, thing: *mut Thing) -> Option<&super::upgrade_tree::Item> {
        self.all.items.get((*thing).section.c_str().unwrap_or_default())
    }
    /// Which window it has, if there are upgrades for it
    pub unsafe fn scheme(&self, item: Item) -> Option<&CStr> {
        self.item(item).map(|item| item.scheme.as_c_str())
    }
    /// The upgrade at this place in its window
    pub unsafe fn at(&self, item: Item, column: i32, row: i32) -> Option<&Upgrade> {
        let number = self.all.tree.find(self.item(item)?.number, column, row);
        (number != NONE).then(|| self.upgrade(number))
    }

    pub fn is_known(&self, upgrade: u32) -> bool {
        self.all.tree.is_known(upgrade)
    }
    pub fn is_lit(&self, upgrade: u32) -> bool {
        self.all.tree.is_shown(upgrade)
    }
    /// Lights an upgrade and those that it needs.
    pub unsafe fn light(&self, item: Item, upgrade: &CStr) {
        if let (Some(item), Some(upgrade)) = (self.item(item), self.find(upgrade)) {
            self.all.tree.show_way(item.number, upgrade);
        }
    }
    pub unsafe fn darken(&self, item: Item) {
        if let Some(item) = self.item(item) {
            self.all.tree.show_none(item.number);
        }
    }

    /// `can_install`, one of [`state`]. `loading`: the script is asked later.
    pub unsafe fn can_install(&self, upgrade: u32, item: Item, loading: bool) -> u32 {
        self.can_have(upgrade, Thing::of_class(item), loading)
    }
    unsafe fn can_have(&self, upgrade: u32, item: *mut Thing, loading: bool) -> u32 {
        let installed: Vec<u32> = Thing::upgrades(item).iter().filter_map(|name| self.find(name.c_str()?)).collect();
        let itself = self.all.by_name((*item).section.c_str().unwrap_or_default());
        let result = self.all.tree.can_install(upgrade, &installed, itself, loading);
        if loading && (result == state::PARENTS || result == state::GROUP) {
            let why = if result == state::PARENTS { c"result_e_parents" } else { c"result_e_group" };
            cannot_be_installed(item, &self.upgrade(upgrade).id, why);
        }
        if result != state::OK || loading { result } else { self.may_be_had(upgrade) }
    }
    /// `get_preconditions`: what the script says
    pub unsafe fn may_be_had(&self, upgrade: u32) -> u32 {
        let Upgrade { precondition, section, .. } = self.upgrade(upgrade);
        upgrades::after_script(precondition.number(section))
    }
    /// `get_prerequisites`: what the player lacks
    pub unsafe fn lacks(&self, upgrade: u32) -> CString {
        let Upgrade { prerequisite, section, .. } = self.upgrade(upgrade);
        prerequisite.words(section)
    }
    pub unsafe fn cost(&self, upgrade: u32) -> CString {
        const COST: &CStr = c"inventory_upgrades.get_upgrade_cost";
        let section = Text(self.upgrade(upgrade).section.as_ptr());
        if !ask::exists(COST) {
            fatal(b"Failed to get cost");
        }
        ask::ask_text(COST, (section,)).unwrap_or_default()
    }

    /// `upgrade_install`: false if it cannot be done
    pub unsafe fn install(&self, item: Item, name: &CStr, loading: bool) -> bool {
        self.put_in(Thing::of_class(item), name, loading)
    }
    unsafe fn put_in(&self, item: *mut Thing, name: &CStr, loading: bool) -> bool {
        let Some(number) = self.find(name) else { return false };
        if self.can_have(number, item, loading) != state::OK {
            return false;
        }
        let Upgrade { effect, section, .. } = self.upgrade(number);
        if !loading {
            item_is_emptied(item);
        }
        if !Thing::takes_upgrade(item, section) {
            cannot_be_installed(item, name, c"it is empty or failed");
        }
        effect.does(section, loading);
        Thing::add_upgrade(item, name, loading);
        true
    }
}

impl Quality {
    /// `run_functor`: what these upgrades change about it. None: nothing
    pub unsafe fn changes(&self, upgrades: &CStr) -> Option<CString> {
        let text = words(&self.script, upgrades, &self.id);
        (!text.is_empty()).then(|| joined(&[text.to_bytes()], 256))
    }
}

// ---- what a thing asks ----

/// `init_install`: what it has from the start
pub unsafe fn begin(item: *mut Thing) {
    let Some(workshop) = current() else { return };
    for name in workshop.kind(item).map_or(&[][..], |item| &item.installed) {
        workshop.put_in(item, name, true);
    }
}
/// False if that cannot be done
pub unsafe fn install(item: *mut Thing, name: &CStr, loading: bool) -> bool {
    current().is_some_and(|workshop| workshop.put_in(item, name, loading))
}
/// The section with what an upgrade changes
pub fn section(name: &CStr) -> Option<&CStr> {
    let workshop = current()?;
    Some(&workshop.upgrade(workshop.find(name)?).section)
}

// ---- of a game ----

/// Those of a simulation that begins
pub(crate) unsafe fn xr_rs_upgrades_new(config: &Config) -> *mut Workshop {
    let workshop = Box::into_raw(Box::new(Workshop::new(config)));
    CURRENT.store(workshop, Relaxed);
    workshop
}
pub(crate) unsafe fn xr_rs_upgrades_delete(workshop: *mut Workshop) {
    if !workshop.is_null() {
        _ = CURRENT.compare_exchange(workshop, null_mut(), Relaxed, Relaxed);
        drop(Box::from_raw(workshop));
    }
}

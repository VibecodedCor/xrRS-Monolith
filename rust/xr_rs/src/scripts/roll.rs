//! What Rust offers to scripts, for `oracle/script_names`, which compares it and what C++ offers with an earlier version. In this test build
//! `bind::whole` and `bind::offer` tell this list instead of Lua.
//!
//! Whoever adds a function that offers something adds it to `everybody`, and a type that stands for a class of C++ to `CLASSES`. The rig says so
//! if one is missing.

use super::bind::{call::Overload, offer::Shown};
use super::lua::State;
use super::*;
use crate::items::{gun::scripts as guns, stand::scripts as stands};
use core::ffi::{c_int, CStr};
use core::ptr::null_mut;
use std::fmt::Write;
use std::sync::Mutex;

static ROLL: Mutex<String> = Mutex::new(String::new());

fn line(kind: &str, owner: &str, name: &str, detail: impl core::fmt::Display) {
    writeln!(ROLL.lock().unwrap(), "{kind}\t{owner}\t{name}\t{detail}").unwrap();
}

/// What scripts call the classes that C++ registers and Rust adds to. The names of the types are without `xr_rs::`.
const CLASSES: &[(&str, &str)] = &[
    ("attached::host::Face", "ScriptAttachment"),
    ("npc_memory::Hit", "hit_memory_object"),
    ("npc_memory::Memory", "game_memory_object"),
    ("npc_memory::Seen", "visible_memory_object"),
    ("scripts::condition::Entity", "CEntityCondition"),
    ("scripts::condition::ThePlayer", "CActor"),
    ("scripts::controls::Button", "CUIButton"),
    ("scripts::controls::List", "CUIScrollView"),
    ("scripts::controls::Row", "CUIListBoxItem"),
    ("scripts::controls::Spin", "CUICustomSpin"),
    ("scripts::controls::ThreeLooks", "CUI3tButton"),
    ("scripts::controls::Typing", "CUICustomEdit"),
    ("scripts::markers::Shape", "DBG_ScriptObject"),
    ("scripts::remembered::OfSomebody", "entity_memory_object"),
    ("scripts::remembered::Times", "memory_object"),
    ("entities::brain::Brain", "CALifeMonsterBrain"),
    ("scripts::lights::Lamp", "script_light"),
    ("alife::simulator::Simulator", "alife_simulator"),
    ("scripts::owners::InventoryBox", "CInventoryBox"),
    ("scripts::owners::InventoryOwner", "CInventoryOwner"),
    ("stalkers::thinking::Action", "action_base"),
    ("stalkers::thinking::Evaluator", "property_evaluator"),
    ("stalkers::thinking::Planner", "action_planner"),
    ("scripts::records::GameObject", "game_object"),
    ("cars::scripts::ForCar", "CCar"),
    ("helicopter::scripts::ForHeli", "CHelicopter"),
    ("lamps::hanging::ForLamp", "hanging_lamp"),
    ("lamps::projector::ForProjector", "CProjector"),
    ("zones::ForCampfire", "CZoneCampfire"),
    ("solids::loose::ForLoose", "CPhysicObject"),
    ("vehicles::seats::ForRide", "holder"),
    ("scripts::solid_bodies::When", "phcondition_callonstep"),
    ("items::gun::scripts::Weapon", "CWeapon"),
    ("items::gun::scripts::Magazined", "CWeaponMagazined"),
    ("items::gun::scripts::Blade", "CWeaponKnife"),
    ("items::gun::scripts::WithLauncher", "CWeaponMagazinedWGrenade"),
    ("items::missile::ForScripts", "CMissile"),
    ("items::stand::scripts::OnStand", "CWeaponStatMgun"),
    ("items::missile::ForScripts", "CMissile"),
    ("scripts::worn::Bottle", "CBottleItem"),
    ("scripts::worn::Cartons", "CWeaponAmmo"),
    ("scripts::worn::Eaten", "CEatableItem"),
    ("scripts::worn::Found", "CArtefact"),
    ("scripts::worn::Helmet", "CHelmet"),
    ("scripts::worn::Outfit", "CCustomOutfit"),
    ("scripts::windows::Dialog", "CUIDialogWnd"),
    ("scripts::windows::Holder", "CDialogHolder"),
    ("scripts::windows::Frame", "CUIFrameWindow"),
    ("scripts::windows::Line", "CUIFrameLineWnd"),
    ("scripts::windows::Picture", "CUIStatic"),
    ("scripts::windows::Plain", "CUIWindow"),
    ("scripts::windows::Words", "CUITextWnd"),
    ("scripts::windows::Pure", "DLL_Pure"),
];

fn text(name: &CStr) -> &str {
    name.to_str().unwrap()
}

fn class_name(of: &str) -> String {
    let of = of.strip_prefix("xr_rs::").unwrap_or(of);
    CLASSES.iter().find(|(t, _)| *t == of).map_or_else(|| format!("?{of}"), |(_, name)| name.to_string())
}

pub fn class(name: &str, bases: &[&str], constructors: impl Iterator<Item = c_int>, constants: impl Iterator<Item = (&'static CStr, c_int)>) {
    let bases: Vec<String> = bases.iter().map(|b| class_name(b)).collect();
    class_named(name, &bases, constructors, constants);
}

/// The same with the names that scripts know
pub fn class_named(
    name: &str,
    bases: &[impl AsRef<str>],
    constructors: impl Iterator<Item = c_int>,
    constants: impl Iterator<Item = (&'static CStr, c_int)>,
) {
    let mut bases: Vec<&str> = bases.iter().map(|b| b.as_ref()).collect();
    bases.sort(); // as cpp.py does
    line("class", name, "", bases.join(" "));
    constructors.for_each(|arity| line("constructor", name, "", arity));
    constants.for_each(|(constant, value)| line("constant", name, text(constant), value));
}

pub fn statics(class: &str, all: &[(&'static CStr, Overload)]) {
    all.iter().for_each(|(name, overload)| line("static", class, text(name), overload.arity));
}

pub fn methods(class: &str, all: &[(&'static CStr, Vec<Overload>)]) {
    for (name, overloads) in all {
        overloads.iter().for_each(|overload| line("method", class, text(name), overload.arity));
    }
}

pub fn methods_of<T>(all: &[(&'static CStr, Vec<Overload>)]) {
    methods(&class_name(core::any::type_name::<T>()), all);
}

pub fn field(class: &str, name: &CStr, changes: bool) {
    line("property", class, text(name), changes);
}

pub fn fields(class: &str, all: &[Shown]) {
    all.iter().for_each(|it| field(class, it.name(), it.changes()));
}

pub fn fields_of<T>(all: &[Shown]) {
    fields(&class_name(core::any::type_name::<T>()), all);
}

pub fn functions(space: &str, all: &[(&'static CStr, Overload)]) {
    all.iter().for_each(|(name, overload)| line("function", space, text(name), overload.arity));
}

extern "C" fn nothing() -> usize {
    0
}

/// Something of the engine that is only looked at when a script calls
fn some<T>() -> &'static T {
    let words = vec![nothing as extern "C" fn() -> usize as usize; size_of::<T>() / 8 + 1].leak();
    // SAFETY: types, functions and places, which nobody uses.
    unsafe { &*words.as_ptr().cast() }
}

fn everybody(l: *mut State) {
    unsafe {
        basics::xr_rs_scripts_basics(l);
        bound::xr_rs_scripts_bound(l);
        commands::offer_commands(l);
        condition::xr_rs_scripts_condition(l);
        covers::xr_rs_scripts_offer_covers(l);
        controls::xr_rs_scripts_controls(l);
        creatures::xr_rs_scripts_offer_creatures(l);
        bodies::offer_bodies(l);
        player::xr_rs_scripts_offer_player(l);
        player_windows::xr_rs_scripts_player_windows(l);
        zones::xr_rs_scripts_offer_zones(l);
        configs::xr_rs_scripts_configs(l);
        console::xr_rs_scripts_console(l);
        crossroads::xr_rs_scripts_crossroads(l);
        journeys::xr_rs_scripts_journeys(l);
        device::xr_rs_scripts_device(l);
        files::xr_rs_scripts_files(l);
        gear::xr_rs_scripts_offer_gear(l);
        imgui::offer(l);
        implot::offer(l);
        keys::xr_rs_scripts_keys(l);
        layouts::xr_rs_scripts_layouts(l);
        marks::xr_rs_scripts_marks(l);
        lights::xr_rs_scripts_lights(l);
        maps::xr_rs_scripts_map_widget(l);
        models::xr_rs_scripts_offer_models(l);
        movement::offer_movement(l);
        objects::xr_rs_scripts_game_object(l);
        objects::xr_rs_scripts_offer_objects(l);
        offline::xr_rs_scripts_offer_offline(l);
        orders::xr_rs_scripts_orders(l);
        owners::xr_rs_scripts_offer_owners(l);
        packets::xr_rs_scripts_packets(l);
        particles::xr_rs_scripts_particles(l);
        patrols::xr_rs_scripts_patrols(l);
        planners::xr_rs_scripts_planners(l);
        quests::xr_rs_scripts_quests(l);
        readers::xr_rs_scripts_readers(l);
        solid_bodies::xr_rs_scripts_solid_bodies(l);
        saved_games::xr_rs_scripts_saved_games(l);
        records::xr_rs_scripts_records(l);
        remembered::xr_rs_scripts_remembered(l);
        senses::xr_rs_scripts_offer_senses(l);
        stalker_ids::xr_rs_scripts_stalker_ids(l);
        stalkers::offer_stalkers(l);
        shader_bus::xr_rs_scripts_offer_shader_bus(l);
        shapes::xr_rs_scripts_values(l);
        level_classes::offer_numbers(l, &class_list::of_the_engine().names().collect::<Vec<_>>());
        class_makers::xr_rs_scripts_offer_object_factory(l);
        level_classes::offer_level_classes(l);
        server_classes::xr_rs_scripts_server_classes(l);
        on_level::offer_level(l);
        stage::offer_stage(l);
        simulator::xr_rs_scripts_offer_simulator(l);
        sounds::xr_rs_scripts_sounds(l);
        things::xr_rs_scripts_offer_things(l);
        times::xr_rs_scripts_timer(l);
        tokens::xr_rs_scripts_words(l);
        windows::xr_rs_scripts_windows(l);
        crate::attached::doors::xr_rs_attached_offer(l);
    }
}

#[test]
fn roll() {
    let Ok(path) = std::env::var("XR_RS_ROLL") else { return };
    everybody(null_mut());
    std::fs::write(path, &*ROLL.lock().unwrap()).unwrap();
}

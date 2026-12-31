//! All that scripts see of the engine, class by class, in the order in which they need each other. Before: `script_engine_export.cpp`.

use super::lua::State;
use super::*;
use crate::attached::doors::xr_rs_attached_offer;

/// `game_object` with all that scripts can do with one
unsafe fn game_object(l: *mut State) {
    objects::xr_rs_scripts_game_object(l);
    models::xr_rs_scripts_offer_models(l);
    owners::xr_rs_scripts_offer_owners(l);
    things::xr_rs_scripts_offer_things(l);
    objects::xr_rs_scripts_offer_objects(l);
    senses::xr_rs_scripts_offer_senses(l);
    movement::offer_movement(l);
    stalkers::offer_stalkers(l);
    creatures::xr_rs_scripts_offer_creatures(l);
    zones::xr_rs_scripts_offer_zones(l);
    bodies::offer_bodies(l);
    player::xr_rs_scripts_offer_player(l);
    covers::xr_rs_scripts_offer_covers(l);
    commands::offer_commands(l);
    gear::xr_rs_scripts_offer_gear(l);
}

/// # Safety
/// `l` is the Lua of the scripts, which is new.
pub unsafe fn xr_rs_scripts_everything(l: *mut State) {
    basics::xr_rs_scripts_basics(l);
    times::xr_rs_scripts_timer(l);
    packets::xr_rs_scripts_packets(l);
    readers::xr_rs_scripts_readers(l);
    shapes::xr_rs_scripts_values(l);
    configs::xr_rs_scripts_configs(l);
    tokens::xr_rs_scripts_words(l);
    planners::xr_rs_scripts_planners(l);
    game_object(l);
    journeys::xr_rs_scripts_journeys(l);
    offline::xr_rs_scripts_offer_offline(l);
    simulator::xr_rs_scripts_offer_simulator(l);
    class_makers::xr_rs_scripts_offer_object_factory(l);
    console::xr_rs_scripts_console(l);
    shader_bus::xr_rs_scripts_offer_shader_bus(l);
    files::xr_rs_scripts_files(l);
    crossroads::xr_rs_scripts_crossroads(l);
    condition::xr_rs_scripts_condition(l);
    level_classes::offer_level_classes(l);
    quests::xr_rs_scripts_quests(l);
    keys::xr_rs_scripts_keys(l);
    on_level::offer_level(l);
    stage::offer_stage(l);
    remembered::xr_rs_scripts_remembered(l);
    orders::xr_rs_scripts_orders(l);
    patrols::xr_rs_scripts_patrols(l);
    solid_bodies::xr_rs_scripts_solid_bodies(l);
    saved_games::xr_rs_scripts_saved_games(l);
    bound::xr_rs_scripts_bound(l);
    records::xr_rs_scripts_records(l);
    particles::xr_rs_scripts_particles(l);
    device::xr_rs_scripts_device(l);
    sounds::xr_rs_scripts_sounds(l);
    windows::xr_rs_scripts_windows(l);
    controls::xr_rs_scripts_controls(l);
    layouts::xr_rs_scripts_layouts(l);
    player_windows::xr_rs_scripts_player_windows(l);
    maps::xr_rs_scripts_map_widget(l);
    server_classes::xr_rs_scripts_server_classes(l);
    stalker_ids::xr_rs_scripts_stalker_ids(l);
    xr_rs_attached_offer(l);
    imgui::offer(l);
    implot::offer(l);
    lights::xr_rs_scripts_lights(l);
    marks::xr_rs_scripts_marks(l);
}

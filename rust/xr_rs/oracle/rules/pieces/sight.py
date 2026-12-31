"""A stalker who looks around, follows enemies, turns his bones and shoots, with a made-up skeleton, cover and things
in the way"""
import re

from rig import FIGHTER, fighter, found, gen, here, of_commit, only, put_back, read, src, with_action, write

ORIGINAL = "8b49064a"  # the last commit that had these rules in C++
JOINED = "fb8e27938"  # the last one that had these files
FILES = """
    sight_manager.cpp sight_manager.h sight_manager_inline.h sight_manager_target.cpp sight_manager_space.h
    sight_action.cpp sight_action.h sight_action_inline.h sight_control_action.h sight_control_action_inline.h
    control_action.h control_action_inline.h setup_manager.h setup_manager_inline.h xr_rs_choices.h xr_rs_choices.cpp aimers_base.cpp aimers_base.h
    aimers_base_inline.h aimers_bone.h aimers_bone_inline.h aimers_weapon.cpp aimers_weapon.h aimers_weapon_inline.h
    ai/stalker/ai_stalker_fire.cpp CustomMonster_inline.h ai_monster_space.h object_handler_space.h
    stalker_decision_space.h ai/stalker/ai_stalker_space.h xr_rs_sight.h xr_rs_sight.cpp
    xr_rs_looks.h
""" + FIGHTER
# What else Rust knows of him
TODAY = """xr_rs_journey.h xr_rs_stalker_shots.h xr_rs_stalker_himself.h xr_rs_npc_memory.h memory_space.h visual_memory_params.h xr_rs_plans.h
    xr_rs_stalker_moves.h stalker_movement_params.h xr_rs_steering.h xr_rs_navigation.h xr_rs_stalker_squad.h danger_object.h
    danger_object_inline.h movement_manager_space.h detail_path_manager_space.h"""
FILES += " " + TODAY

NEEDS = "stalkers npc_memory"  # who keeps where he looks


def change():
    for f in found:  # in the game that name is another question now
        found[f] = found[f].replace("xr_rs_stalker_line_of_fire(", "xr_rs_stalker_rig_line_of_fire(")
    if "xr_rs_stalker_himself.h" in found:
        found["xr_rs_stalker_himself.h"] = with_action(found["xr_rs_stalker_himself.h"])
    fighter()
    if "xr_rs_stalker_shots.h" in found:
        params = "stalker_movement_params.h"  # without the enums that are only announced
        found[params] = re.sub(r"(?m)^namespace \w+\n{\n(\tenum \w+;\n)+};\n", "", found[params])
        write(f"{gen}/xrCore/_known.h", read(f"{here}/stub/_known.h"))
    else:
        for f in TODAY.split():
            found.pop(f, None)
    # how open it is around a place, as it was in C++
    level = of_commit(ORIGINAL, "level_graph_vertex_inline.h").replace("\r\n", "\n")
    level = level[level.index("IC float CLevelGraph::square("):level.index("IC float CLevelGraph::compute_high_square(")]
    write(f"{gen}/xrCore/_openness.h", re.sub(r"IC float CLevelGraph::(\w+)\((.*)\) const", r"IC float \1(\2)", level).replace("square(b0, b1);", "square(b0, b1, PI_DIV_2);"))
    write(f"{gen}/xrCore/_settings.h", read(f"{here}/stub/_settings.h"))
    write(f"{gen}/xrCore/_motion_defs.h", read(f"{src}/xrEngine/SkeletonMotionDefs.h"))
    fire = """void CAI_Stalker::g_fireParams( class ray_query_param void CAI_Stalker::can_kill_entity(
        void CAI_Stalker::can_kill_entity_from( u32 CAI_Stalker::can_kill_entity( IC float CAI_Stalker::start_pick_distance( float CAI_Stalker::pick_distance(
        void CAI_Stalker::update_can_kill_info( bool CAI_Stalker::zoom_state( void CAI_Stalker::update_range_fov(
        Fvector CAI_Stalker::known_enemy_position( bool CAI_Stalker::fire_make_sense( void CAI_Stalker::compute_throw_miss(
        bool CAI_Stalker::critical_wound_external_conditions_suitable( bool CAI_Stalker::can_cry_enemy_is_wounded("""
    fire = re.split(r"(?<=\()\s+|(?<=param)\s+", fire)
    if "xr_rs_sight.h" in found:  # the plain C++ of the rules, and what comes with the class in an older engine
        fire = ["static void line_of_fire_cpp(", "static void look_who_is_there_cpp(",
                "static bool zoom_state_cpp(", "static bool fire_make_sense_cpp(", "static void throw_miss_cpp(",
                "static bool can_show_wound_cpp(", "static bool can_cry_cpp("] + fire
    if "xr_rs_stalker_shots.h" in found:
        fire.insert(0, "static float range_of(")
    if "static void meet_cpp(" in found["ai_stalker_fire.cpp"]:  # else the class reaches as far as this
        fire.insert(fire.index("class ray_query_param") + 1, "IC BOOL ray_query_callback(")
    only("ai_stalker_fire.cpp", *fire)
    found["CustomMonster_inline.h"] = found["CustomMonster_inline.h"].partition("\nIC CMemoryManager&")[0] + "\n"
    if "xr_rs_looks.h" in found:  # Rust has the rest
        found["sight_manager.h"] = put_back(found["sight_manager.h"], "class CSightManager\n", """\
{
public:
	void set_vector3d(u32 id, const Fvector& to) { xr_rs_looks_set_vector(m_rust, id, &to); }
	Fvector object_position() const;
	CSightAction current_action() const;
	bool target_reached() const;""").replace("target_reached() const;\n{", "target_reached() const;", 1)
        found["sight_manager.cpp"] += """
CSightAction CSightManager::current_action() const
{
	CSightAction action;
	xr_rs_looks_current(m_rust, &action);
	return (action);
}
bool CSightManager::target_reached() const { return (!!xr_rs_looks_is_reached(&m_object->movement().m_head)); }
Fvector CSightManager::object_position() const
{
	Fvector result = {0.f, 0.f, 0.f};
	Call call(*this);
	xr_rs_looks_object_position(m_rust, &result, &call.host);
	call.finish();
	return (result);
}
"""
        found["xr_rs_looks.h"] = found["xr_rs_looks.h"].replace('extern "C"\n{\n', 'extern "C"\n{\n\tvoid xr_rs_looks_set_vector(const xr_rs_looks* looks, u32 id, const Fvector* vector);\n', 1)
        return
    found["setup_manager_inline.h"] = re.sub(r"	setup_actions::const_iterator", "	typename setup_actions::const_iterator", found["setup_manager_inline.h"])
    # never set
    found["sight_action_inline.h"] = found["sight_action_inline.h"].replace("m_time == sight_action.m_time", "false")

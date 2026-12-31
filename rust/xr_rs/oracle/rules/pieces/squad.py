"""Squads that share their enemies, finish the wounded, react to grenades and corpses, avoid dangerous places, choose
covers and decide what is to be done. What each of them knows and whom it fights is in ../npc_memory."""
import re

from rig import found, put_back, without

ORIGINAL = "8b49064a"  # the last commit that had these rules in C++
JOINED = "faa2044b4"  # after it groups, squads and ratings were Rust as a whole: src/crews
FILES = """
    agent_manager.cpp agent_manager.h agent_manager_inline.h agent_manager_planner.cpp agent_manager_planner.h
    agent_manager_actions.cpp agent_manager_actions.h agent_manager_properties.cpp agent_manager_properties.h
    agent_manager_properties_inline.h agent_manager_space.h xr_rs_stalker_squad.h agent_enemy_manager.cpp agent_enemy_manager.h
    agent_enemy_manager_inline.h agent_corpse_manager.cpp agent_corpse_manager.h agent_corpse_manager_inline.h
    agent_explosive_manager.cpp agent_explosive_manager.h agent_explosive_manager_inline.h
    agent_location_manager.cpp agent_location_manager.h agent_location_manager_inline.h agent_member_manager.cpp
    agent_member_manager.h agent_member_manager_inline.h
    member_order.h member_order_inline.h member_enemy.h member_enemy_inline.h
    member_corpse.h member_corpse_inline.h danger_explosive.cpp danger_explosive.h danger_explosive_inline.h
    danger_location.cpp danger_location.h danger_location_inline.h danger_object_location.cpp
    danger_object_location.h danger_object_location_inline.h danger_cover_location.cpp danger_cover_location.h
    danger_cover_location_inline.h cover_point.h cover_point_inline.h
    danger_object.cpp danger_object.h danger_object_inline.h
    memory_space.h memory_space_impl.h ai_sounds.h xr_rs_objects.h xr_rs_groups.h xr_rs_groups.cpp
    xr_rs_squad.h xr_rs_squad.cpp xr_rs_voices.h xr_rs_dangers.h xr_rs_dangers.cpp
"""
STUBS = ["people.h"]
NEEDS = "stalkers npc_memory"  # who keeps the squads


def change():
    if "member_enemy_inline.h" not in found:  # what only this rig still asks
        found["agent_manager.h"] = put_back(found["agent_manager.h"], "const CCoverPoint* cover(const CAI_Stalker* member) const;", """\
	bool suitable(const CAI_Stalker* member, const CCoverPoint* cover, bool use_enemy_info) const;
	float danger(const CCoverPoint* cover, const CAI_Stalker* member) const;""")
        found["agent_manager.cpp"] += """
bool CAgentManager::suitable(const CAI_Stalker* member, const CCoverPoint* cover, bool use_enemy_info) const
{
	return !!xr_rs_stalker_squad_is_cover_free(m_squad, &member->Position(), member, &cover->position(), use_enemy_info);
}
float CAgentManager::danger(const CCoverPoint* cover, const CAI_Stalker* member) const
{
	return xr_rs_stalker_squad_safety(m_squad, &cover->position(), member, Device.dwTimeGlobal);
}
"""
    if "member_enemy_inline.h" in found:  # the engine leaves it as it is, and a script that fails lets that be seen
        found["member_enemy_inline.h"] = found["member_enemy_inline.h"].replace("	m_level_time = 0;\n", "	m_level_time = 0;\n	m_enemy_position.set(0, 0, 0);\n", 1)
    for f in found:  # what only Microsoft's compiler lets through
        found[f] = re.sub(r"(0x[0-9a-f]{8})ui32", r"\1u", found[f])
        found[f] = re.sub(r"(?m)^(\t+|[^\n]*[(, ])(xr_vector<T>::(?:const_)?iterator)", r"\1typename \2", found[f]).replace("typename typename", "typename")

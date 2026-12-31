"""Stalkers in squads who fight, get hit, lose friends and run from grenades: what they say to it, what they learn from
those whom they hear and see, and what they do about things on the ground"""
import re

from rig import FIGHTER, fighter, found, only

ORIGINAL = "8b49064a"  # the last commit that had these rules in C++
JOINED = "07c59358d"  # after it the order of a frame, an update and a death went to Rust
FILES = """
    stalker_combat_action_base.cpp stalker_combat_actions.cpp stalker_low_cover_actions.cpp stalker_combat_planner.cpp
    agent_member_manager.cpp stalker_sound_data_visitor.cpp
    ai/stalker/ai_stalker_misc.cpp ai/stalker/ai_stalker_cover.cpp
    ai/stalker/ai_stalker.cpp ai/stalker/ai_stalker_space.h ai_monster_space.h stalker_decision_space.h
    danger_object.cpp danger_object.h danger_object_inline.h danger_location.cpp danger_location.h danger_location_inline.h
    danger_object_location.cpp danger_object_location.h danger_object_location_inline.h danger_cover_location.cpp
    danger_cover_location.h danger_cover_location_inline.h cover_point.h cover_point_inline.h member_order.h
    member_order_inline.h memory_space.h memory_space_impl.h visual_memory_params.h ai_sounds.h xr_rs_objects.h
    xr_rs_voices.h xr_rs_voices.cpp xr_rs_dangers.h xr_rs_dangers.cpp
""" + FIGHTER
STUBS = ["people.h"]


def parts(f, *functions, between=()):
    """Of a file, some whole functions, and of others only what is between two places: (head, first, last)."""
    text = found[f]
    functions = [head for head in functions if "_cpp(" not in head or "\n" + head in text]  # only the original has those
    only(f, *functions, keep=("#include", "using ", "const u32", "const float"))
    for head, first, last in between:
        i = text.index(first, text.index("\n" + head))
        found[f] += head + "\n{\n" + text[i:text.index(last, i)] + "}\n"


def said(f, *lines):
    """The same for a file whose rules have a hook-up of their own (`-xr_rs_stalker`), where they only say when he
    talks: (head, what is done there)."""
    if f in found:
        only(f, keep=("#include", "using ", "const u32", "const float"))
    else:  # the actions themselves are in Rust, and these are the parts of them that he says
        found[f] = '#include "stdafx.h"\n#include "game.h"\n#include "xr_rs_voices.h"\n'
    found[f] += "".join(f"{head}\n{{\n	using xr_rs_voices::Occasion;\n	{line}\n}}\n" for head, line in lines)


def alarm(planner):
    """What he says when a fight begins."""
    parts(planner, between=[
        ("void CStalkerCombatPlanner::initialize()", "	//	VERIFY					(object().memory().enemy().selected());\n",
         "	object().agent_manager().member().register_in_combat")])


def combat_actions():
    """What the actions of a fight have him say."""
    say = "xr_rs_voices::say(object(), Occasion::"
    times = "u32 max_start, u32 min_start, u32 max_stop, u32 min_stop, u32 id"
    help_me = f"if ({say}NeedBackup))\n		fire();\n	else\n		aim_ready();"
    said("stalker_combat_action_base.cpp", *(
        (f"void CStalkerActionCombatBase::play_{what}_sound({times})", f"{say}{occasion}, {{}}, max_start, min_start, max_stop, min_stop, id);")
        for what, occasion in (("panic", "Panic"), ("attack", "Attack"), ("start_search", "Search"), ("enemy_lost", "EnemyLost"))),
        ("void CStalkerActionTakeCover::initialize()", f"{say}TakeCover);"),
        ("void CStalkerActionHoldPosition::execute()", help_me), ("void CStalkerActionDetourEnemy::initialize()", f"{say}Detour);"),
        ("void CStalkerActionHoldPositionLowCover::execute()", help_me))
    for f in ("stalker_combat_actions.cpp", "stalker_low_cover_actions.cpp"):
        found.pop(f, None)
    planner = "stalker_combat_planner.cpp"
    if "register_in_combat" in found[planner]:
        alarm(planner)
    else:  # what a planner does by itself is in Rust, and this is the part of it that he says
        said(planner, ("void CStalkerCombatPlanner::initialize()", f"xr_rs_voices::About about;\n	about.plans = &m_storage;\n	{say}Alarm, about);"))
        found[planner] = '#include "game.h"\n#include "xr_rs_voices.h"\n' + found[planner]


def old_combat_actions():
    """The same in an engine from before the hook-ups."""
    alarm("stalker_combat_planner.cpp")
    help_me = "	if (object().agent_manager().member().cover_detouring() && fire_make_sense())"
    parts("stalker_combat_action_base.cpp", *(f"void CStalkerActionCombatBase::play_{what}_sound(" for what in ("panic", "attack", "start_search", "enemy_lost")))
    parts("stalker_combat_actions.cpp", between=[
        ("void CStalkerActionTakeCover::initialize()", "#ifndef SILENT_COMBAT\n", "}\n\nvoid CStalkerActionTakeCover::finalize"),
        ("void CStalkerActionHoldPosition::execute()", help_me, "	//-Alundaio\n}"),
        ("void CStalkerActionDetourEnemy::initialize()", "	//#ifndef SILENT_COMBAT\n", "}\n\nvoid CStalkerActionDetourEnemy::finalize")])
    parts("stalker_low_cover_actions.cpp", between=[
        ("void CStalkerActionHoldPositionLowCover::execute()", help_me, "	if (object().memory().enemy().selected())\n")])


NEEDS = "stalkers"  # who keeps what he has chosen


def change():
    fighter()
    found["ai_sounds.h"] = re.sub(r"(0x[0-9a-f]{8})ui32", r"\1u", found["ai_sounds.h"])  # only for Microsoft's compiler
    for f in [f for f in found if f.startswith("stalker_")]:  # what they do is another piece
        found[f] = found[f].replace("using namespace xr_rs_stalker;\n", "")
    combat_actions() if "xr_rs_voices.h" in found else old_combat_actions()
    if "agent_member_manager.cpp" in found:  # today's squad is another piece
        parts("agent_member_manager.cpp", "static bool may_talk_cpp(", "bool CAgentMemberManager::can_cry_noninfo_phrase(")
    parts("ai_stalker_misc.cpp", "static bool look_at_thing_cpp(", "bool CAI_Stalker::useful(const CItemManager", "void CAI_Stalker::react_on_grenades(",
          "void CAI_Stalker::react_on_member_death(")  # what he learns from friends is in ../npc_memory
    parts("ai_stalker_cover.cpp", "void CAI_Stalker::on_danger_location_add(", "void CAI_Stalker::on_danger_location_remove(")
    hands = next(h for h in ("CObjectHandler::planner().initialized()", "is_handling_objects()") if f"if ({h})" in found["ai_stalker.cpp"])
    may_scream = next(s for s in ("m_death_sound_enabled", "death_sound_enabled()") if f"if ({s})" in found["ai_stalker.cpp"])
    parts("ai_stalker.cpp", between=[
        ("void CAI_Stalker::Die(CObject* who)", f"	if ({may_scream})\n", "	m_hammer_is_clutched"),
        ("void CAI_Stalker::UpdateCL()", f"				if ({hands})\n", "			}\n\n			{\n				inherited::UpdateCL();")])

"""An NPC who carries, sees, takes and sells weapons, ammo and other things, with estimates that are often equal"""
from rig import FIGHTER, fighter, found, only, without

ORIGINAL = "8b49064a"  # the last commit that had these rules in C++
JOINED = "3c4933eb7"  # after it his class was only a face for what Rust does
FILES = """
    ai_stalker_alife.cpp ai/stalker/ai_stalker_fire.cpp item_manager.cpp item_manager.h memory_manager.cpp memory_manager.h object_manager.h
    object_manager_inline.h xr_rs_npc_items.h xr_rs_npc_items.cpp
""" + FIGHTER


NEEDS = "stalkers"  # who keeps what he has chosen


def change():
    fighter()
    if "item_manager.cpp" not in found:  # it is in one file with the others who remember
        text, header = found.pop("memory_manager.cpp"), found.pop("memory_manager.h")
        found["item_manager.h"] = '#pragma once\n#include "xr_rs_npc_memory.h"\n' + header[header.index("class CItemManager\n"):header.index("class CDangerManager\n")]
        found["item_manager.cpp"] = '#include "game.h"\n#include "item_manager.h"\n#include "xr_rs_npc_items.h"\n' + text[text.index("static bool is_visible_for_ai("):]
        found["memory_manager.h"] = '#pragma once\n#include "item_manager.h"\n'
    else:
        found.pop("memory_manager.cpp", None)
        found.pop("memory_manager.h", None)
    only("ai_stalker_fire.cpp", "static void arm_cpp(", "void CAI_Stalker::update_best_item_info_impl(")
    if "static u32 get_rank(" in found["ai_stalker_alife.cpp"]:  # reads lists of the game's settings, so the rig has its own
        without("ai_stalker_alife.cpp", "static u32 get_rank(")
        found["ai_stalker_alife.cpp"] = found["ai_stalker_alife.cpp"].replace("using xr_rs_npc_items::Ask;", "u32 get_rank(const shared_str&);\nusing xr_rs_npc_items::Ask;", 1)
    if "object_manager_inline.h" in found:  # the original's list of what he sees, now in ../npc_memory
        found["object_manager_inline.h"] = found["object_manager_inline.h"].replace("	OBJECTS::", "	typename OBJECTS::")

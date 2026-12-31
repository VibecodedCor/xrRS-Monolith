"""What a stalker begins with and reads from the settings: how he shoots and how well, by his weapon and his rank, and
how his wounds are weighed"""
import re

from rig import FIGHTER, fighter, found

ORIGINAL = "8b49064a"  # the last commit that had this in C++
JOINED = "3c4933eb7"  # after it his class was only a face for what Rust does
FILES = "ai/stalker/ai_stalker.cpp xr_trims.cpp xr_rs_random.h " + FIGHTER
NEEDS = "stalkers"


def change():
    fighter()
    if "xr_rs_config.h" in found:
        found["xr_rs_config.h"] = found["xr_rs_config.h"].replace("RigConfig", "RigSettings")
    text = found["ai_stalker.cpp"]

    def cut(first, last):
        start = text.index("\n" + first) + 1
        return text[start:text.index("\n" + last, start) + 1]

    if "xr_rs_stalker_fighter_begin" in text:
        begin = re.search(r"\n(	xr_rs_stalker_fighter_begin.*\n)", text)[1]
        read = cut('	LPCSTR bursts = pSettings->r_string(', "}")
        rank = re.search(r"\n(	xr_rs_stalker_fighter_read_rank.*\n)", text)[1]
    else:
        begin = (cut("	m_best_item_to_kill = 0;", "	m_ce_close") + cut("	m_can_kill_enemy = false;", "	m_weapon_shot_random_seed")
                 + cut("	m_best_cover = 0;", "	brain()") + cut("		m_critical_wound_weights.clear();", "	}"))
        read = cut("	m_disp_walk_stand = pSettings", "}")
        rank = cut("	static float novice_rank_immunity", "	if (!fis_zero(SpecificCharacter().panic")
    found["ai_stalker.cpp"] = '#include "game.h"\n' + "".join(f"{head}\n{{\n{body}}}\n" for head, body in (
        ("void CAI_Stalker::reinit()", begin), ("void CAI_Stalker::reload(LPCSTR section)", read), ("void CAI_Stalker::net_Spawn()", rank)))

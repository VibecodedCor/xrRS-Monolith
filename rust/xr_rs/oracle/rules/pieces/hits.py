"""A stalker is hit: how much of it gets through his armor, what he learns of whoever did it, what he says and does
then, and what scripts have to say to it"""
from rig import only

ORIGINAL = "8b49064a"  # the last commit that had this in C++
JOINED = "3c4933eb7"  # after it his class was only a face for what Rust does
FILES = "ai/stalker/ai_stalker_fire.cpp xr_rs_rules.h xr_rs_sight.h xr_rs_dangers.h xr_rs_stalker_hits.h"
RUST = "stalkers"
NEEDS = "rules npc_memory"


def change():
    only("ai_stalker_fire.cpp", "static void through_armor_cpp(", "void CAI_Stalker::Hit(", keep=("#include", "float g_ai", "u32   g_ai", "extern float g_ai", "extern u32 g_ai"))

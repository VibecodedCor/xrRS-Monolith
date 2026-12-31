"""What NPCs keep to until they choose again: stalkers and the covers that they hold, with enemies who come close and
scripts that have a say"""
from rig import FIGHTER, fighter, found, gen, here, only, read, write

ORIGINAL = "8b49064a"  # the last commit that had these rules in C++
JOINED = "3c4933eb7"  # after it his class was only a face for what Rust does
FILES = """
    ai/stalker/ai_stalker_cover.cpp cover_evaluators.cpp
    xr_rs_choices.h xr_rs_choices.cpp
""" + FIGHTER


NEEDS = "stalkers"  # who keeps what he has chosen


def change():
    fighter()
    write(f"{gen}/xrCore/_settings.h", read(f"{here}/stub/_settings.h"))
    # some of these are only there since the hook-up
    only("ai_stalker_cover.cpp", "static void update_best_cover_actuality_cpp(", "void CAI_Stalker::update_best_cover_actuality(",
         "static void compute_enemy_distances_cpp(", "void CAI_Stalker::compute_enemy_distances(",
         "const CCoverPoint* CAI_Stalker::find_best_cover(", "float CAI_Stalker::best_cover_value(", "static void best_cover_cpp(",
         "const CCoverPoint* CAI_Stalker::best_cover(", keep=("#include", "extern const float", "extern float g_ai_", "float g_ai_"))
    if "xr_rs_cover_search_" in found["cover_evaluators.cpp"]:  # Rust alone has the search, with a rig of its own in ../navigation
        found["cover_evaluators.cpp"] = ""
        return
    only("cover_evaluators.cpp", "static bool inertia_cpp(", "bool CCoverEvaluatorBase::inertia(", "static bool evaluate_smart_cover_cpp(",
         "void CCoverEvaluatorBest::evaluate_smart_cover(", keep=("#include", "extern float g_smart_cover_factor", "float g_smart_cover_factor"))

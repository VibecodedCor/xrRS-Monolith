"""Somebody with one to four legs who walks, runs and stands still on different grounds, with steps heard and dust seen.
The Rust is in `src/reactions`"""
import re

from rig import found, gen, here, only, read, write

FILES = """
    step_manager.cpp step_manager.h step_manager_defs.h animation_utils.cpp animation_utils.h xr_rs_bones.h
    xr_rs_steps.h xr_rs_steps.cpp xr_rs_random.h xr_rs_rules_answer.h xr_trims.cpp
"""
STUBS = ("skeleton.h", "skeleton_main.h", "noise.h")
RUST = "reactions"
NEEDS = "anomalies area cdb collide_form frustum game_sound num physics"
ORIGINAL = "8974397f"  # the last commit with the C++ rules
JOINED = "fb8e27938"  # the last one whose C++ read what somebody knows of its feet


def change():
    write(f"{gen}/xrCore/_animation_motion.h", read(f"{here}/../../../../src/Include/xrRender/animation_motion.h"))
    only("animation_utils.cpp", "bool find_in_parents(")
    # The feet are always told by the model here
    found["step_manager.cpp"] = re.sub(r"load_foot_bones\(pSettings.*?;", ";", found["step_manager.cpp"])

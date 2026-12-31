"""People who follow an animation as they die, until they meet something or it is over, and objects that an
animation leads through the world, one after the other. Also `src/follow`"""
import re

from rig import found

FILES = """
    imotion_position.cpp imotion_position.h interactive_motion.cpp interactive_motion.h
    interactive_animation.cpp interactive_animation.h physics_shell_animated.cpp physics_shell_animated.h
    animation_movement_controller.cpp animation_movement_controller.h poses_blending.cpp poses_blending.h
    xr_rs_follow.h xr_rs_rules_answer.h
"""
RUST = "follow"
NEEDS = "anomalies area cdb collector collide_form core_code frustum gpu graphics intersect lzhuf physics rain rules stop text_and_console"
ORIGINAL = "8b49064a"
JOINED = "613427080"  # after it the body and the movement of somebody were Rust as a whole: src/ragdoll/support.rs


def change():
    for f in found:
        found[f] = re.sub(r"#include\s+", "#include ", found[f])
    # What it works out is used by nobody, and it asks the model twice.
    leads = found["animation_movement_controller.cpp"]
    found["animation_movement_controller.cpp"] = leads.replace("GetInitalPositionBlenSpeed();", "")

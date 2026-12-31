"""People who walk and stand on uneven ground, among things and other people: where their feet go, how the legs
bend and how far the body goes down. The angles of the joints (IKAN) have a rig of their own, `ikan`.
Also `src/feet`"""
import re

from rig import boxes, found, of_commit

FILES = """
    IKFoot.cpp IKFoot.h IKFoot_inl.h IKLimbsController.cpp IKLimbsController.h ik_anim_state.cpp ik_anim_state.h
    xr_trims.cpp ik_calculate_data.cpp ik_calculate_data.h ik_calculate_state.h ik_collide_data.h ik_foot_collider.cpp ik_foot_collider.h
    ik_limb_state.cpp ik_limb_state.h ik_limb_state_predict.h ik_object_shift.cpp ik_object_shift.h pose_extrapolation.cpp
    pose_extrapolation.h ik/IKLimb.cpp ik/IKLimb.h
    ik/limb.cxx ik/limb.h ik/aint.cxx ik/aint.h ik/eqn.cxx ik/eqn.h ik/eulersolver.cxx ik/eulersolver.h ik/jtlimits.cxx
    ik/jtlimits.h ik/Dof7control.cpp ik/Dof7control.h ik/math3d.cpp ik/math3d.h ik/mathTrig.cpp ik/mathTrig.h
    xr_rs_feet.h xr_rs_feet.cpp xr_rs_ikan.h xr_rs_ikan.cpp xr_rs_random.h xr_rs_rules_answer.h xr_rs_legs.h
"""
STUBS = ("noise.h",)
RUST = "feet"
NEEDS = "anomalies area cdb collector collide_form core_code frustum gpu graphics ikan intersect lzhuf physics rain stop text_and_console"
ORIGINAL = "8b49064a"
JOINED = "613427080"  # after it the body and the movement of somebody were Rust as a whole: src/ragdoll/support.rs


def change():
    boxes()
    if "IKFoot.cpp" not in found:  # the engine of today
        return
    found["CycleConstStorage.h"] = of_commit(ORIGINAL, "CycleConstStorage.h", "xrPhysics")
    # The differences of poses belong to the physics, which have a rig of their own: here they are the C++ alone.
    text = of_commit(ORIGINAL, "matrix_utils.h", "xrPhysics").replace('#include "xr_rs_movement.h"', '#include "game.h"')
    text = re.sub(r"IC (bool clamp_change|void get_diff_value)\(.*?\n}\n", "", text, flags=re.S)
    text = text[:text.index("IC bool cmp_matrix(const")].replace("clamp_changeCpp(", "clamp_change(").replace("get_diff_valueCpp(", "get_diff_value(")
    found["matrix_utils.h"] = text + "#define clamp_changeCpp clamp_change\n#define get_diff_valueCpp get_diff_value\n"
    for f in list(found):
        found[f] = re.sub(r"#include\s+", "#include ", found[f])
        if f.endswith(".cxx"):
            found[f[:-4] + "_ikan.cpp"] = found.pop(f)

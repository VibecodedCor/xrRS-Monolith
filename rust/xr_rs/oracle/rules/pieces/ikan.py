"""The angles of the joints of a leg (IKAN): legs of any size, with limits that make sense and some that do not, asked to
put the foot near, too near, too far and nowhere"""
import re

from rig import found

FILES = """
    ik/limb.cxx ik/limb.h ik/aint.cxx ik/aint.h ik/eqn.cxx ik/eqn.h ik/eulersolver.cxx ik/eulersolver.h ik/jtlimits.cxx
    ik/jtlimits.h ik/Dof7control.cpp ik/Dof7control.h ik/math3d.cpp ik/math3d.h ik/mathTrig.cpp ik/mathTrig.h
    xr_rs_ikan.h xr_rs_ikan.cpp xr_rs_rules_answer.h
"""
RUST = "ikan"
NEEDS = "anomalies area cdb collide_form frustum"
ORIGINAL = "8b49064a"
STUBS = ("ikan_today.h",)


def change():
    if "limb.cxx" not in found:  # the engine of today, which has only the Rust
        found["nothing.cpp"] = ""
    for f in list(found):
        found[f] = re.sub(r"#include\s+", "#include ", found[f])
        if f.endswith(".cxx"):
            found[f[:-4] + "_ikan.cpp"] = found.pop(f)

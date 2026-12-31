"""A zone of scripts, with people and things going in and out. The Rust is in `src/anomalies`"""
from rig import only

FILES = """
    script_zone.cpp script_zone.h xr_rs_changers.h xr_rs_changers.cpp xr_rs_rules_answer.h
"""
STUBS = ("zone.h",)
RUST = "anomalies"
NEEDS = "area cdb collide_form frustum"
ORIGINAL = "8974397f"  # the last commit with the C++ rules


def change():
    """Without what makes them, saves them and draws them."""
    zone = "void CScriptZone::"
    only("script_zone.cpp", zone + "shedule_Update(", zone + "feel_touch_new(", zone + "feel_touch_delete(", zone + "net_Relcase(",
         "bool CScriptZone::feel_touch_contact(")

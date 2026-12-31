"""Small rules of the game: creatures that turn. The Rust is in `src/leftovers`. What scripts ask about motions and turning is
not compared any more."""

FILES = """
    CustomMonster_VCPU.cpp
    xr_rs_leftovers.h xr_rs_leftovers.cpp xr_rs_job.h xr_rs_frame.h
"""
ORIGINAL = "1dc860c0e"  # the last commit with the C++ rules
JOINED = "89cbf4f6a"  # the last one whose C++ calls it
RUST = "leftovers"
NEEDS = "anomalies area cdb collide_form frustum physics"

"""NPCs start and stop to mind zones, and close cells while they look for a way: those out of bounds and those under
what stands in their way"""

from rig import found

ORIGINAL = "8b49064a"  # the last commit that had these rules in C++
JOINED = "fb8e27938"  # the last one that had these files
FILES = """
    restricted_object.h restricted_object_inline.h restricted_object.cpp restricted_object_obstacle.h
    restricted_object_obstacle.cpp xr_trims.cpp xr_rs_limits.h xr_rs_limits.cpp xr_rs_ways.h
"""
RUST = "navigation"
NEEDS = "area cdb collide_form frustum materials physics rules shooting stop weather_config"
PLAIN_NEEDS_RUST = True  # the lists of all NPCs are its own there too, but told by name what to add and to remove


def change():
    if "xr_rs_limits.h" in found:  # the C++ of then asks for nothing of today's
        found.pop("xr_rs_ways.h", None)

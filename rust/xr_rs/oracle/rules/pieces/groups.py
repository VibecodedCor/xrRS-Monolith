"""People, stalkers and monsters join and leave the groups of a squad: who leads and who shares what everybody
has seen"""

ORIGINAL = "8b49064a"  # the last commit that had these rules in C++
JOINED = "faa2044b4"  # after it groups, squads and ratings were Rust as a whole: src/crews
FILES = """
    group_hierarchy_holder.h group_hierarchy_holder_inline.h group_hierarchy_holder.cpp squad_hierarchy_holder.h
    squad_hierarchy_holder_inline.h squad_hierarchy_holder.cpp seniority_hierarchy_space.h xr_rs_groups.h xr_rs_groups.cpp
"""

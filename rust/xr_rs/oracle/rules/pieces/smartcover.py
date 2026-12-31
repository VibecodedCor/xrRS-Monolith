"""A stalker who goes to made-up smart covers, changes loopholes, looks out, fires, reloads and leaves, with ways that
often cost the same, enemies who move and scripts that change where he should be and what he should do there"""
import re

from rig import found, gen, here, of_commit, only, put_back, read, with_action, without, write

ORIGINAL = "8b49064a"  # the last commit that had these rules in C++
JOINED = "5f3a5fd6e"  # the last one where scripts told him through C++
FILES = """
    stalker_movement_manager_smart_cover.cpp stalker_movement_manager_smart_cover.h
    stalker_movement_manager_smart_cover_inline.h stalker_movement_manager_smart_cover_loopholes.cpp
    stalker_movement_manager_smart_cover_fov_range.cpp stalker_movement_params.cpp stalker_movement_params.h
    stalker_movement_params_inline.h smart_cover.cpp smart_cover.h smart_cover_inline.h smart_cover_description.cpp
    smart_cover_description.h smart_cover_description_inline.h smart_cover_loophole.cpp smart_cover_loophole.h
    smart_cover_loophole_inline.h smart_cover_action.cpp smart_cover_action.h smart_cover_action_inline.h
    smart_cover_detail.cpp smart_cover_detail.h smart_cover_storage.cpp smart_cover_storage.h smart_cover_transition.cpp
    smart_cover_transition.hpp smart_cover_transition_animation.cpp smart_cover_transition_animation.hpp
    smart_cover_transition_animation_inline.hpp smart_cover_animation_planner.cpp smart_cover_animation_planner.h
    smart_cover_animation_planner_inline.h smart_cover_animation_selector.cpp smart_cover_animation_selector.h
    smart_cover_animation_selector_inline.h smart_cover_loophole_planner_actions.cpp
    smart_cover_loophole_planner_actions.h smart_cover_loophole_planner_actions_inline.h
    smart_cover_planner_actions.cpp smart_cover_planner_actions.h smart_cover_planner_actions_inline.h
    smart_cover_planner_target_provider.cpp smart_cover_planner_target_provider.h smart_cover_object.cpp
    smart_cover_planner_target_selector.cpp smart_cover_planner_target_selector.h
    smart_cover_planner_target_selector_inline.h smart_cover_default_behaviour_planner.cpp
    smart_cover_default_behaviour_planner.hpp smart_cover_default_behaviour_planner_inline.hpp
    smart_cover_evaluators.cpp smart_cover_evaluators.h stalker_property_evaluators.cpp stalker_property_evaluators.h
    xr_rs_evaluators.h stalker_movement_manager_smart_cover_plans.cpp xr_rs_plans.h ai/stalker/ai_stalker_space.h
    debug_make_final.hpp ai_monster_space.h object_handler_space.h stalker_decision_space.h sight_manager_space.h
    movement_manager_space.h detail_path_manager_space.h xr_rs_smart_covers.h xr_rs_smart_covers.cpp
    xr_rs_stalker_covers.h xr_rs_navigation.h xr_rs_steering.h xr_rs_stalker_moves.h
"""
# What Rust knows of him
TODAY = """xr_rs_journey.h xr_rs_stalker_himself.h xr_rs_npc_memory.h memory_space.h visual_memory_params.h xr_rs_looks.h sight_action.h
    xr_rs_smooth_way.h stalker_movement_manager_smart_cover_route.h xr_rs_stalker_squad.h danger_object.h danger_object_inline.h"""
FILES += " " + TODAY
STUBS = ["scripts.h"]
NEEDS = "stalkers npc_memory"
PLAIN_NEEDS_RUST = True  # for the planners themselves, which ../planner compares with the C++ of before
PLANNERS = """
    action_planner action_planner_inline action_planner_script action_planner_script_inline action_planner_action
    action_planner_action_inline action_base action_base_inline property_evaluator property_evaluator_inline
    property_evaluator_const property_evaluator_const_inline property_evaluator_member property_evaluator_member_inline
    property_storage world_state wrapper_abstract wrapper_abstract_inline xr_rs_plans
"""


def change():
    """Without what has a rig of its own (evaluators), and with a line of sight that the rig makes up."""
    uses = ("#include", "using ")
    himself = "xr_rs_stalker_himself.h"
    if himself in found:  # with which weapon he fights is not asked here
        found[himself] = with_action(found[himself]).replace('#include "xr_rs_stalker_fighter.h"\n', "struct xr_rs_stalker_fighter;\n")
        # Rust reads the fields of today
        fields = re.compile(r"struct xr_rs_npc_fields .*?\n};\n", re.S)
        today = fields.search(of_commit("5e799873e", "xr_rs_npc_memory.h"))[0]  # the last one in C++
        found["xr_rs_npc_memory.h"] = fields.sub(lambda _: today, found["xr_rs_npc_memory.h"])
        write(f"{gen}/xrCore/_known.h", read(f"{here}/stub/_known.h"))
    else:
        for f in TODAY.split():
            found.pop(f, None)
    text = found["smart_cover_description.cpp"]
    i = text.find("IC void delete_data(const CGraphAbstract")
    if i >= 0:  # what only Microsoft's compiler lets through
        found["smart_cover_description.cpp"] = text[:i] + re.sub(r"(typedef |for \(|^\t+)(Graph::|Vertices::|Edges::)", r"\1typename \2", text[i:], flags=re.M)
    if "smart_cover_animation_planner.cpp" in found:
        for f in PLANNERS.split():
            found[f + ".h"] = of_commit(JOINED, f"{f}.h").replace("\r\n", "\n")
        found["action_planner.h"] = put_back(found["action_planner.h"], "	typedef CWorldState CState;",  # the old planner asks for it
            "	CWorldState target_state() const { return (CWorldState::of(xr_rs_plan_target(m_rust))); }")
        # A class that has two names in one place, and types of a base class without "typename"
        found["action_planner.h"] = found["action_planner.h"].replace("	typedef _world_operator _world_operator;\n", "")
        found["action_planner_action.h"] = found["action_planner_action.h"].replace(
            "using _world_operator = typename inherited_planner::_world_operator;", "typedef CActionBase<_object_type> _world_operator;")
        for f in ("property_evaluator_const.h", "property_evaluator_member.h"):
            if "typedef typename inherited::_value_type" not in found[f]:
                found[f] = found[f].replace("protected:\n	typedef CPropertyEvaluator<_object_type> inherited;\n", "protected:\n"
                "	typedef CPropertyEvaluator<_object_type> inherited;\n	typedef typename inherited::_condition_type _condition_type;\n"
                "	typedef typename inherited::_value_type _value_type;\n")
            f = f.replace(".h", "_inline.h")
            found[f] = re.sub(r"(?<!\w)(?<!this->)(m_evaluator_name|m_storage)\b", r"this->\1", found[f])
        found["smart_cover_animation_planner.cpp"] = found["smart_cover_animation_planner.cpp"].replace(
            "target_state().conditions().empty()", "target_state().empty()").replace("	m_initialized = false;\n", "")
        only("stalker_property_evaluators.cpp", "CStalkerPropertyEvaluatorReadyToKillSmartCover::C", "static bool is_ready_to_kill_cpp(",
             "_value_type CStalkerPropertyEvaluatorReadyToKillSmartCover::", "CStalkerPropertyEvaluatorReadyToKill::C",
             "_value_type CStalkerPropertyEvaluatorReadyToKill::", keep=("#include", "using ", "typedef "))
    else:
        found.pop("stalker_property_evaluators.cpp"), found.pop("stalker_property_evaluators.h")
    only("smart_cover_object.cpp", "static bool is_inside_cpp(", "bool object::inside(", keep=uses)
    without("stalker_movement_manager_smart_cover_loopholes.cpp", "bool stalker_movement_manager_smart_cover::test_pick(")
    if "namespace hash_fixed_vertex_manager" in found["stalker_movement_manager_smart_cover.cpp"]:  # an older engine
        without("stalker_movement_manager_smart_cover.cpp", "namespace hash_fixed_vertex_manager")
    for f in found:  # the headers need each other
        if f.endswith(".cpp"):
            found[f] = '#include "game.h"\n' + found[f]
        if f.endswith((".cpp", ".h")):  # what the C++ of JOINED calls under these names is something else now
            found[f] = re.sub(r"\b(xr_rs_smart_(loophole_named|passage_step|cover_best|cover_sees))\b", r"\1_before", found[f])

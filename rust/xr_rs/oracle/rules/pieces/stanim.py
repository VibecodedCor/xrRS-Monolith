"""A stalker who stands, walks, crouches, runs away, looks back, fights with all kinds of things in his hands, talks, gets
badly hurt and does what scripts say, while animations end, blend and are missing: which one each part of the body plays"""
import re

from rig import FIGHTER, fighter, found, gen, of_commit, only, put_back, read, src, write

ORIGINAL = "8b49064a"  # the last commit that had these rules in C++
JOINED = "3c4933eb7"  # after it his class was only a face for what Rust does
FILES = """
    stalker_animation_manager.cpp stalker_animation_manager_update.cpp stalker_animation_torso.cpp
    stalker_animation_legs.cpp stalker_animation_head.cpp stalker_animation_global.cpp stalker_animation_script.cpp
    stalker_animation_pair.cpp stalker_animation_state.cpp stalker_animation_data.cpp stalker_animation_names.cpp
    stalker_animation_manager.h stalker_animation_manager_inline.h stalker_animation_manager_impl.h
    stalker_animation_pair.h stalker_animation_pair_inline.h stalker_animation_script.h
    stalker_animation_script_inline.h stalker_animation_data.h stalker_animation_state.h
    stalker_animation_state_inline.h stalker_animation_names.h ai/ai_monsters_anims.h ai/ai_monsters_misc.cpp
    stalker_animation_data_storage.cpp stalker_animation_data_storage.h stalker_animation_data_storage_inline.h
    ai_monster_space.h object_handler_space.h ai/stalker/ai_stalker_space.h xr_rs_stanim.h xr_rs_stanim.cpp
    xr_rs_stalker_animations.h
"""
# What else Rust knows of him
TODAY = """xr_rs_stalker_moves.h stalker_movement_params.h xr_rs_steering.h xr_rs_navigation.h xr_rs_looks.h
    movement_manager_space.h detail_path_manager_space.h"""
FILES += " " + TODAY + " " + FIGHTER
NEEDS = "stalkers"
# Rust plays the animations itself now. Here the last class of the game that had it asked stands between the rig and Rust.
CLASS = "3c4933eb7"
RIG = "view set_crouch set_special take_model begin_model set_place set choose_whole on over add_script script".split()


def class_before():
    for f in ("stalker_animation_manager.cpp", "stalker_animation_manager.h", "stalker_animation_pair.cpp", "stalker_animation_pair.h", "xr_rs_stalker_animations.h"):
        text = of_commit(CLASS, f).replace("\r\n", "\n").replace('extern "C" int g_npc', "extern int g_npc")
        text = re.sub(rf"xr_rs_stalker_animations_({'|'.join(RIG)})\(", r"xr_rs_stanim_rig_\1(", text)
        # Nobody has ever set one in the game
        text = text.replace("PlayWhole, HasModifier, Modify, HasAnimation", "PlayWhole, HasAnimation")
        text = re.sub(r"\tcase Ask::HasModifier:.*?return 0;\n", "", text, flags=re.S)
        found[f] = text


def change():
    fighter()
    if "xr_rs_stalker_moves.h" in found:
        class_before()
        params = "stalker_movement_params.h"  # without the enums that are only announced
        found[params] = re.sub(r"(?m)^namespace \w+\n{\n(\tenum \w+;\n)+};\n", "", found[params])
        # What only this rig still asks
        found["stalker_animation_manager.h"] = put_back(found["stalker_animation_manager.h"], "bool non_script_need_update() const;", """\
	void add_script_animation(LPCSTR animation, bool hand_usage = false, bool use_movement_controller = false)
	{
		const MotionID motion = find(animation);
		if (!!motion) xr_rs_stanim_rig_add_script(m_animations, motion.val, hand_usage, use_movement_controller, true, 0);
	}
	void add_script_animation(LPCSTR animation, bool hand_usage, Fvector position, Fvector rotation, bool local_animation)
	{
		const MotionID motion = find(animation);
		if (!motion) return;
		Fmatrix transform;
		rotation.mul(PI / 180.f);
		transform.setXYZ(rotation);
		transform.c = position;
		xr_rs_stanim_rig_add_script(m_animations, motion.val, hand_usage, true, local_animation, &transform);
	}""")
    else:
        for f in TODAY.split():
            found.pop(f, None)
    write(f"{gen}/xrCore/_motion_defs.h", read(f"{src}/xrEngine/SkeletonMotionDefs.h"))
    write(f"{gen}/xrCore/_motion_id.h", read(f"{src}/Include/xrRender/animation_motion.h"))
    only("ai_monsters_misc.cpp", "void CAniVector::Load(")
    if "ai_monsters_anims.h" in found:  # only in the original
        found["ai_monsters_anims.h"] = found["ai_monsters_anims.h"].replace("DEFINE_VECTOR(MotionID, ANIM_VECTOR, ANIM_IT);", "")

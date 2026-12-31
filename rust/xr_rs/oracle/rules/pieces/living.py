"""People and monsters are born, get critical wounds, move between two moments and look around. What else happens to
everybody who can die is in `alive`"""
import re

from rig import boxes, cut, found, here, of_commit, only, read, src

FILES = "CustomMonster.cpp _matrix33.h _obb.h _cylinder.h xr_trims.cpp xr_rs_living.h xr_rs_config.h ai/monsters/mutant_guard.h"
ORIGINAL = "75663fd1"
JOINED = "07c59358d"  # after it the order of a frame, an update and a death went to Rust
NEEDS = "stop hit collide_form area cdb frustum core_math game_sound weather weather_config num"


def change():
    boxes()
    # NPCs at mounted guns, and where a noted one stood, which scripts ask for
    found["CustomMonster.cpp"] = re.sub(r"\n    if \(cast_stalker\(\) && cast_stalker\(\)->Holder\(\)\)\n    \{.*?\n    \}\n", "\n", found["CustomMonster.cpp"], flags=re.S).replace("	m_noted_position = Position();\n", "")
    # a parameter has the name of the template's
    found["_matrix33.h"] = re.sub(r"\n\tIC SelfRef MxMpV\(.*?\n\t}\n", "\n", found["_matrix33.h"], flags=re.S)
    found["_obb.h"] = re.sub(r"\ntemplate <class T>\nBOOL _valid.*?\n}\n", "\n", found["_obb.h"], flags=re.S)  # nobody asks for it
    found["bone_shape.h"] = cut(read(f"{src}/xrEngine/bone.h"), "struct ECORE_API SBoneShape", "struct ECORE_API SJointIKData")
    # What a config says of the bones was read by people and mutants themselves.
    monster = found["CustomMonster.cpp"]
    if "xr_rs_living_is_hit" in monster:  # of JOINED, and changed since
        at = "bool CCustomMonster::update_critical_wounded(", "void CCustomMonster::spatial_move("
        now = f"{here}/../../../../src/xrGame"
        monster = monster.replace(cut(monster, *at), cut(of_commit("4b3749add", "CustomMonster.cpp"), *at))  # the last with it
        found["xr_rs_living.h"] = read(f"{now}/xr_rs_living.h")
    if "xr_rs_living_begin" in monster:
        found["xr_rs_config.h"] = found["xr_rs_config.h"].replace("CInifile", "RigConfig")
    else:
        startup = cut(read(f"{src}/xrGame/ai/monsters/basemonster/base_monster_startup.cpp") + "\nEND", "void CBaseMonster::load_critical_wound_bones(", "END")
        stalker = cut(read(f"{src}/xrGame/ai/stalker/ai_stalker.cpp"), "void CAI_Stalker::load_critical_wound_bones(", "void CAI_Stalker::on_before_change_team(")
        for text, sort in [(startup, "Mutant"), (stalker, "Person")]:
            wounds = re.sub(r"\b(critical_wound_type_\w+)", sort + r"::\1", text)
            monster += "\n" + re.sub(r"\bC(BaseMonster|AI_Stalker)::(\w+)\(", rf"CCustomMonster::{sort}_\2(", wounds).replace("\tfill_bones", f"\t{sort}_fill_bones")
    found["CustomMonster.cpp"] = monster.replace("CInifile::", "RigConfig::")
    only("CustomMonster.cpp", "void CCustomMonster::reinit(", "void CCustomMonster::reload(", "void CCustomMonster::load_killer_clsids(",
         "bool CCustomMonster::is_special_killer(", "void CCustomMonster::Mutant_load_critical_wound_bones(", "void CCustomMonster::Mutant_fill_bones_body_parts(",
         "void CCustomMonster::Person_load_critical_wound_bones(", "void CCustomMonster::Person_fill_bones_body_parts(",
         "void CCustomMonster::net_update::lerp(", "static int find_moment_cpp(",
         "void CCustomMonster::update_sound_player(", "void CCustomMonster::UpdateCL(", "void CCustomMonster::UpdatePositionAnimation(",
         "void CCustomMonster::eye_pp_s0(", "void CCustomMonster::update_range_fov(", "void CCustomMonster::eye_pp_s1(",
         "static bool add_hit_cpp(",
         "bool CCustomMonster::update_critical_wounded(", "void CCustomMonster::destroy_anim_mov_ctrl(")

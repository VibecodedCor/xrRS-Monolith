"""Reads made-up XML files with characters and profiles, and what scripts change about them. People get a character by their
profile, a name, a rank, money and the places that they may walk on, and are met on the level"""
import re
from rig import found, gen, here, only, read, src, write

FILES = """
    character_info.cpp character_info.h character_info_defs.h specific_character.cpp specific_character.h shared_data.h
    xml_str_id_loader.cpp xml_str_id_loader.h xr_rs_profiles.h xr_rs_characters.h xrServer_Objects_ALife_Monsters.cpp
    xr_rs_entity_kinds.h terrain_place.h xr_trims.cpp
"""

# The last commit with the C++ rules
ORIGINAL = "17dce9e6"
PLAIN_NEEDS_RUST = True  # its CXml has its nodes from Rust
RUST = "entities"
NEEDS = "attached"


def change():
    # The reader of XML files is today's for both, without the files
    folder = f"{here}/../../../../src/xrXMLParser"
    for f in ("xml_node.h", "xrXMLParser.h", "xrXMLParser.cpp"):
        found[f] = read(f"{folder}/{f}")
    text = re.sub(r"\n#include.*|\n#pragma.*|\nextern bool XMLLua.*", "", "\n" + found["xrXMLParser.cpp"])
    for start in ("void CXml::Load(LPCSTR path_alias, LPCSTR path,", "void CXml::Load(LPCSTR path, LPCSTR xml_filename)"):
        i = text.index("\n" + start)
        text = text[:i] + text[text.index("\n}\n", i) + 2:]
    text = re.sub(r"\n(//)?\s*BOOL (APIENTRY )?DllMain.*", "\n", text, flags=re.S)
    found["xrXMLParser.cpp"] = '#include "game.h"\n' + text
    found["xrXMLParser.h"] = re.sub(r"\n\s*#pragma comment.*", "", found["xrXMLParser.h"])

    # Words that only Microsoft's compiler wants there
    found["xml_str_id_loader.h"] = re.sub(r"typename (T_VECTOR\*|T_ID_MAP\*|ITEM_DATA|void)", r"\1", found["xml_str_id_loader.h"])
    today = "namespace xr_rs_cast" in found["specific_character.cpp"]
    text = found["specific_character.cpp"].replace("Community().id().c_str()", "Community().id()")
    i, j = text.index("CInifile& CSpecificCharacter::SupplyIni()"), text.find("LPCSTR CSpecificCharacter::NpcConfigSect() const")
    found["specific_character.cpp"] = text[:i] + (text[j:] if j > 0 else "")

    monsters = found["xrServer_Objects_ALife_Monsters.cpp"]
    head = "\n".join(re.findall(r"#define (?:REPUTATION|RANK)_DELTA.*", monsters))
    rules = re.findall(r"\nnamespace xr_rs_profiles\n.*?\n}\n", monsters, re.S)
    if today:
        only("xrServer_Objects_ALife_Monsters.cpp", "const shared_str& CSE_ALifeTraderAbstract::specific_character(", keep="nothing")
        found["xrServer_Objects_ALife_Monsters.cpp"] = '#include "character_info.h"\n' + found["xrServer_Objects_ALife_Monsters.cpp"]
        kinds = found["xr_rs_entity_kinds.h"]
        found["xr_rs_entity_kinds.h"] = "#pragma once\n" + kinds[kinds.index("#define XR_RS_ENTITY_KINDS"):kinds.index("#define XR_RS_ENTITY_PARTS")]
        fields = read(f"{src}/xrServerEntities/xr_rs_entity_fields.h")
        own = "".join(fields[(i := fields.index(f"\tstruct {name}Fields\n")):fields.index("\n\t};\n", i) + 5] for name in ("Movement", "ALifeTraderAbstract"))
        table = read(f"{src}/xrServerEntities/xr_rs_entity_packets.h")
        i = table.index("struct XrRsEntityGame")
        write(f"{gen}/game/_fields.h", "namespace xr_rs_entity\n{\n" + own + "}\n")
        found["_cast.h"] = found.pop("specific_character.cpp")  # the rig looks into it
        write(f"{gen}/game/_entity_game.h", table[i:table.index("};\n", i) + 3])
        return
    only("xrServer_Objects_ALife_Monsters.cpp", "void setup_location_types_section(", "void setup_location_types_line(", "void setup_location_types(", "xr_string TranslateName(",
         "shared_str CSE_ALifeTraderAbstract::specific_character(", "void CSE_ALifeTraderAbstract::set_specific_character(",
         "shared_str CSE_ALifeTraderAbstract::character_profile(", keep="nothing")
    text = "\n".join(line for line in found["xrServer_Objects_ALife_Monsters.cpp"].split("\n") if not re.match(r"#\s*pragma", line))
    found["xrServer_Objects_ALife_Monsters.cpp"] = '#include "character_info.h"\n#include "xr_rs_profiles.h"\n' + head + "".join(rules) + "\n#define CInifile RigConfig\n" + text
    text = found["character_info.cpp"]
    i, j = text.index("void CCharacterInfo::load(IReader&"), text.index("void CCharacterInfo::InitXmlIdToIndex()")
    found["character_info.cpp"] = re.sub(r"\n#\s*(ifdef|ifndef|if|else|endif).*", "", text[:i] + text[j:])

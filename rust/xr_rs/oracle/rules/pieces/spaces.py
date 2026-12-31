"""Points, directions and places between the world and the picture of the hands, and how large a ball is seen. In `src/engine_device/spaces.rs`"""
import re

from rig import MATHS, found, gen, read, write

FILES = "device.h"
ORIGINAL = "aa18dd7fc"  # the last commit that had this in C++
RUST = "engine_device"
NEEDS = "rules math"


def change():
    text = found["device.h"]
    of_today = "struct XrRsHandsSpace" in text
    parts = []
    if of_today:
        i = text.index("struct XrRsHandsSpace")
        parts.append(text[i:text.index("\n}\n", i) + 3])
        first = "	XrRsHandsSpace hands_space("
    else:
        first = "	Fvector& hud_to_world(Fvector& v, const Fmatrix& p)"
    parts.append("struct Views : RigViews\n{\n")
    parts.append(text[text.index(first):text.index("	// Multi-threading\n")])
    parts.append(re.search(r"^\t[^\n]*float CalcSSADynamic\([^\n]*(\n\t\{.*?^\t\}\n|\n)", text, re.S | re.M).group(0))
    found["device.h"] = '#pragma once\n#include "game.h"\n' + "\n".join(parts) + "};\n"
    found["device.cpp"] = '#include "device.h"\n'
    write(f"{gen}/xrCore/_vector4.h", re.sub(r"typedef __declspec.*", "", read(f"{MATHS}/_vector4.h")))

"""What the files in pieces/ can use to change the sources of the game for g++."""
import os, re, subprocess, sys

piece, src, gen = sys.argv[1:4]  # the piece, the engine's source folder, and where everything goes
here = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(here))
from put_back import put_back  # what only Rust asks for in the game now

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "../common"))
from maths import folder
core = f"{src}/xrCore"
MATHS = folder(src)
found = {}  # the text of each file of the piece, by its name without the folder


# The last commit with the C++ of weapons and hands
BEFORE = "f851d3021"


def read(path):
    if os.path.exists(path):
        with open(path, "rb") as f:
            text = f.read()
    else:
        text = subprocess.run(["git", "show", f"{BEFORE}:./{os.path.basename(path)}"], cwd=os.path.dirname(path), check=True, capture_output=True).stdout
    text = text.decode("utf-8", "surrogateescape").replace("\r\n", "\n")
    # Values that Rust owns in the game. The rig has them itself.
    return re.sub(r'(?m)^([ \t]*)extern "C" (?=[^({]*;)', r'\1extern ', text)


def with_action(himself):
    """What an older C++ says of a stalker, with the room for the action that Rust has in there today"""
    himself = himself.replace("\tconst SJourney* journey;\n\tu32 now;", "\tconst SJourney* journey;\n\tconst void* action = nullptr;\n\tu32 now;")
    return himself.replace("sizeof(xr_rs_stalker_himself) == 216", "sizeof(xr_rs_stalker_himself) == 224")


def of_commit(commit, name, folder="xrGame"):
    """A file of a folder of src as it was at a commit, for rules that the engine has only in Rust now."""
    text = subprocess.run(["git", "show", f"{commit}:src/{folder}/{name}"], cwd=here, check=True, capture_output=True, encoding="utf-8").stdout
    return with_settings(text) if name == "xr_rs_stalker_fighter.h" else text


def with_settings(text):
    """xr_rs_stalker_fighter.h of an older engine, with the room for what Rust has in there today"""
    return text.replace("MayLookAtPlayer, Count", "MayLookAtPlayer, HoldsTrigger, MayHoldTrigger, HasEndlessAmmo, Count")


def write(path, text):
    with open(path, "w", encoding="utf-8", errors="surrogateescape") as f:
        f.write(text)


def cut(text, first, last):
    start = text.index("\n" + first) + 1
    return text[start:text.index("\n" + last, start) + 1]


def only(f, *functions, keep="#include"):
    """Of a file, its includes, or what else starts like `keep`, and some of its functions."""
    text = found[f]
    parts = [line for line in text.split("\n") if line.startswith(keep)]
    for start in functions:
        i = text.find("\n" + start)
        if i >= 0:  # some are only there since the hook-up
            end = "\n};\n" if re.match(r"struct [\w:]+$|const XrRs\w+Game ", start) else "\n}\n"
            line = text.index("\n", i + 1)
            parts.append(text[i + 1:line] if text[line - 1] == "}" else text[i + 1:text.index(end, i) + len(end) - 1])  # some are one line
    found[f] = "\n".join(parts) + "\n"


def without_doors(*kinds):
    """Doors to these lead nowhere, for a rig that has none: "sounds", "particles", "lights", "glows", "colors"."""
    if (text := found.get("xr_rs_handles.cpp")) is None:
        return
    for kind in kinds:
        begin = text.index(f"\t// ---- {kind}")
        end = min(i for i in (text.find("\n\n", begin), text.find("\n};", begin)) if i > 0)
        doors = len(re.findall(r"^\t\[\]", text[begin:end], re.M))
        text = text[:begin] + "\t" + "nullptr, " * doors + text[end:]
    if "particles" in kinds:
        text = text.replace("typedef XrRsHandles::Particles Particles_;", "")
    found["xr_rs_handles.cpp"] = text


def without(f, *functions):
    """Of a file, all but some of its functions. Those that the engine does not have any more are passed over."""
    for start in functions:
        i = found[f].find("\n" + start) + 1
        if i == 0:
            continue
        found[f] = found[f][:i] + found[f][found[f].index("\n}", i) + 2:].lstrip(";")


FIGHTER = "xr_rs_stalker_fighter.h xr_rs_config.h ai/monsters/mutant_guard.h"  # what stub/_fighter.h needs


def fighter():
    """What Rust keeps of a stalker, with the config of the rig."""
    if "xr_rs_stalker_fighter.h" in found:
        found["xr_rs_stalker_fighter.h"] = with_settings(found["xr_rs_stalker_fighter.h"])
    if "xr_rs_config.h" in found:
        found["xr_rs_config.h"] = found["xr_rs_config.h"].replace("CInifile", "RigConfig")
        write(f"{gen}/xrCore/_fighter.h", read(f"{here}/stub/_fighter.h"))


def boxes():
    """Rectangles and boxes, without a function that no template has asked for."""
    for f in ("_rect.h", "_fbox.h"):
        write(f"{gen}/xrCore/{f}", re.sub(r"template <class T>\nBOOL _valid.*?}\n", "", read(f"{MATHS}/{f}"), flags=re.S))

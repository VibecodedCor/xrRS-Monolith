"""Lays out one piece of the game's rules for g++: the real files, a few words changed that only
Microsoft's compiler accepts, and the stand-ins in stub/ for whatever else they include.
What belongs to one piece alone is in pieces/<piece>.py and stub/<piece>.h, never in here:
several people add pieces at the same time.

    prepare.py                         lists the pieces
    prepare.py <piece>                 where its Rust is, and what else of the crate that needs
    prepare.py <piece> original        the commit that has its C++, if the engine has only the Rust now
    prepare.py <piece> plain           "rust" if that C++ needs the Rust for something else
    prepare.py <piece> joined          the commit whose engine calls the Rust in a way that g++ can build, if not today's
    prepare.py <piece> <src> <gen>     lays it out"""
import ast, importlib, os, re, sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "../common"))
from maths import FOLDER

# What the game's rules use of the rest of the crate, all pieces taken together
RULES_NEED = ("actor_condition anomalies area cdb collide_form condition core_code frustum game_sound hit lzhuf materials mutants navigation net_packet physics "
              "shooting stop weather weather_config").split()

sys.dont_write_bytecode = True
if len(sys.argv) == 1:
    pieces = os.path.join(os.path.dirname(os.path.abspath(__file__)), "pieces")
    for f in sorted(os.listdir(pieces)):
        if f.endswith(".py"):
            with open(os.path.join(pieces, f), encoding="utf-8") as text:
                print(f"{f[:-3]}\n    " + ast.get_docstring(ast.parse(text.read())).replace("\n", "\n    "))
    sys.exit()
commit = sys.argv[2].upper() if sys.argv[2:] in (["original"], ["joined"]) else None
plain = sys.argv[2:] == ["plain"]
if len(sys.argv) == 2 or commit or plain:
    sys.argv[2:] = ["", ""]
    the_piece = importlib.import_module(f"pieces.{sys.argv[1]}")
    if commit:
        print(getattr(the_piece, commit, ""))
        sys.exit()
    if plain:
        print("rust" if getattr(the_piece, "PLAIN_NEEDS_RUST", False) else "")
        sys.exit()
    folder = getattr(the_piece, "RUST", "rules")
    needs = getattr(the_piece, "NEEDS", "").split()
    if folder == "rules":
        needs += [n for n in RULES_NEED if n not in needs]
    print(folder, *needs)
    sys.exit()

from rig import MATHS, core, cut, found, gen, here, of_commit, only, piece, read, src, write

the_piece = importlib.import_module(f"pieces.{piece}")
for d in ("game", "xrCore"):
    os.makedirs(f"{gen}/{d}")
for f in the_piece.FILES.split() + ["xr_rs_rules.h", "xr_rs_tape.h", "xr_rs_check.h", "xr_rs_caught.h"]:
    for folder in ("xrGame", "xrServerEntities", "xrCDB", "xrCore", "xrEngine"):
        path = f"{src}/{folder}/{f}"
        if os.path.exists(path):  # an older engine has no xr_rs_rules
            found[os.path.basename(f)] = read(path)
            if "xr_rs_config_value" in found[os.path.basename(f)]:  # the rig's configs are no Rust
                found[f] = read(f"{here}/../common/xr_rs_config.h")
            break

if "alife_space.h" in found:  # without the names of the kinds of hit
    space = found["alife_space.h"]
    found["alife_space.h"] = space[:space.index("	IC EHitType")] + "}\n#endif\n" if "	IC EHitType" in space else space
if hasattr(the_piece, "change"):
    the_piece.change()
if "xr_trims.cpp" in the_piece.FILES.split():  # as it was before only Rust had it
    found["xr_trims.cpp"] = of_commit("8b49064a", "xr_trims.cpp", "xrCore").replace("\r\n", "\n")
    only("xr_trims.cpp", "LPSTR _TrimLeft(", "LPSTR _TrimRight(", "LPSTR _Trim(", "LPCSTR _SetPos(", "LPCSTR _CopyVal(",
         "int _GetItemCount(", "LPSTR _GetItem(LPCSTR src, int index, LPSTR dst, u32")
    found["xr_trims.cpp"] = found["xr_trims.cpp"].replace("(p > 0)", "(p != 0)")


def include(m):
    name = re.split(r"[\\/]", m[2])[-1]
    for f in found:
        if f.lower() == name.lower():
            return f'#include "{f}"'
    return '#include "xr_rs.h"' if name == "xr_rs.h" else '#include "game.h"'  # the stand-in


LINE = """static LPCSTR xr_rs_line_of_config(void* ini, LPCSTR section, LPCSTR key, int needed)
{
	const CInifile* const from = static_cast<const CInifile*>(ini);
	if (!needed && (!from || !from->line_exist(section, key))) return nullptr;
	const LPCSTR text = from->r_string(section, key);
	return text ? text : "";
}
"""
for f, text in found.items():
    if f.endswith(".cpp") and "xr_rs_line_of_config" in text:  # xr_rs_config.h has it, for configs that are Rust's
        if "\n#define FACE(" in text:
            text = text.replace("\n#define FACE(", "\n" + LINE + "#define FACE(", 1)
        else:
            at = [m.end() for m in re.finditer(r'^#include .*\n', text, flags=re.M)][-1]
            text = text[:at] + "#ifndef RIG_OWN_LINES\n" + LINE + "#endif\n" + text[at:]
    write(f"{gen}/game/{f}", re.sub(r'#(\s*)include "([^"]+)"', include, text).replace("#include <intrin.h>", ""))

for f in "_types.h _bitwise.h _vector3d.h _vector2.h _fbox2.h _random.h _matrix.h _quaternion.h _plane.h _color.h xr_rs.h".split():
    os.symlink(f"{MATHS if f[0] == '_' else core}/{f}", f"{gen}/xrCore/{f}")
os.symlink(f"{FOLDER}/_flags.h", f"{gen}/xrCore/_flags.h")  # before, it needed a library
os.symlink(os.path.join(here, "../../../../src/3rd party"), f"{gen}/3rd party")
ext, vec = read(f"{MATHS}/_std_extensions.h"), read(f"{MATHS}/vector.h")
write(f"{gen}/xrCore/_math_excerpt.h", cut(ext, "// generic", "IC float _sqrt_sse") + cut(ext, "IC float _sqrt(float x)", "// int8")
      + cut(ext, "IC s32 _min(s32", "// int64") + '#include "_bitwise.h"\n' + cut(vec, "// comparisions", "// degree 2 radians")
      + cut(vec, "// degree 2 radians", "// clamping/snapping")
      + cut(vec, "// clamping/snapping", "inline float snapto"))
write(f"{gen}/xrCore/_rotation_excerpt.h", cut(vec, "template <class T>\nIC _matrix<T>& _matrix<T>::rotation(", "//-----"))
write(f"{gen}/xrCore/_sphere.h", read(f"{MATHS}/_sphere.h").replace("Fsphere::", ""))
shapes = of_commit("d2083f6a2", "xr_collide_form.h", "xrEngine")  # as long as they were in C++
write(f"{gen}/xrCore/_shapes_excerpt.h", cut(shapes, "	union shape_data", "	xr_vector<shape_def> shapes;") + "	xr_vector<shape_def> shapes;\n")
write(f"{gen}/xrCore/_angles_excerpt.h", cut(vec, "// normalize angle", "IC Fvector EulerYawPitchRollInertion"))
stubs = {"common.h": "common.h", "main.h": "main.h", f"{piece}.h": "game.h", **{f: f for f in getattr(the_piece, "STUBS", ())}}
for f, to in stubs.items():
    os.symlink(f"{here}/stub/{f}", f"{gen}/game/{to}")

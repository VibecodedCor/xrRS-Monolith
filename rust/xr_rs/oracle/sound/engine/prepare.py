"""Lays out the engine's source for g++: links to the real files under every spelling the includes
use (the engine's do not care about upper and lower case or backslashes), and copies with a few
words changed where only Microsoft's compiler accepts the original."""
import os, re, subprocess, sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../common"))
from maths import folder

src, gen = sys.argv[1:3]
here = os.path.dirname(os.path.abspath(__file__))
for d in ("xrCore", "xrCDB", "xrSound", "xrEngine", "xrServerEntities", "inc/fast_dynamic_cast"):
    os.makedirs(f"{gen}/{d}")


def read(path):
    with open(path, encoding="utf-8", errors="surrogateescape", newline="") as f:
        return f.read().replace("\r\n", "\n")


def write(path, text):
    with open(path, "w", encoding="utf-8", errors="surrogateescape") as f:
        f.write(text)


def change(text, *pairs):
    for old, new in pairs:
        assert old in text, old
        text = text.replace(old, new)
    return text


def cut(text, first, last):
    """From the line that starts with `first` up to the one that starts with `last`."""
    start = text.index("\n" + first) + 1
    return text[start:text.index("\n" + last, start) + 1]


# ---- xrCore: the real math and small types; stub/xrCore.h has the rest
core = f"{src}/xrCore"
MATHS = folder(src)
old_core = subprocess.check_output([f"{here}/../../common/old_source.sh"], text=True).strip() + "/xrCore"
for f in "_types.h _bitwise.h _vector3d.h _vector2.h _vector4.h _matrix.h _plane.h _random.h FixedVector.h xrPool.h xr_rs.h".split():
    os.symlink(f"{core if f == 'xr_rs.h' else old_core if f == '_types.h' else MATHS}/{f}", f"{gen}/xrCore/{f}")
# Five things only Microsoft's compiler lets through, the first four as in ../../cdb/build.sh.
write(f"{gen}/xrCore/_matrix33.h", re.sub(r" T\.([xyz])", r" V.\1", read(f"{MATHS}/_matrix33.h").replace("const Tvector& T)", "const Tvector& V)")))
write(f"{gen}/xrCore/_obb.h", re.sub(r"return _valid\(m_rotate\).*", "return TRUE;", read(f"{MATHS}/_obb.h")))
write(f"{gen}/xrCore/_fbox.h", read(f"{MATHS}/_fbox.h").replace("return _valid(min) && _valid(max);", "return TRUE;"))
write(f"{gen}/xrCore/_sphere.h", read(f"{MATHS}/_sphere.h").replace("Fsphere::", ""))
write(f"{gen}/xrCore/xr_resource.h", change(read(f"{core}/xr_resource.h"), ("typedef resptr_core<T, C> self;\n",
      "typedef resptr_core<T, C> self;\nprotected:\n\tusing C::p_; using C::_inc; using C::_dec;\npublic:\n\tusing C::_set; using C::_get;\n")))
ext, vec = (read(f"{MATHS}/{f}") for f in ("_std_extensions.h", "vector.h"))
# Reading files is only in Rust now
old = subprocess.run(["../../common/original.sh"], cwd=here, check=True, capture_output=True, text=True).stdout.strip() + "/xrCore"
fs, fs_cpp = (read(f"{old}/{f}") for f in ("FS.h", "FS.cpp"))
write(f"{gen}/xrCore/_math_excerpt.h", cut(ext, "// generic", "IC float _sqrt_sse") + cut(ext, "IC float _sqrt(float x)", "// int8")
      + '#include "_bitwise.h"\n' + cut(vec, "// comparisions", "// degree 2 radians") + cut(vec, "// clamping/snapping", "inline float snapto"))
write(f"{gen}/xrCore/_reader.h", cut(fs, "template <typename implementation_type>", "class XRCORE_API CVirtualFileRW"))
# The Rust that reads files has a rig of its own
def without_rust(text):
    return '#pragma push_macro("XR_USE_RUST")\n#undef XR_USE_RUST\n' + text + '\n#pragma pop_macro("XR_USE_RUST")\n'
write(f"{gen}/xrCore/_reader.inc", without_rust(cut(fs_cpp, "void IReader::r(void", "IC BOOL is_term")
      + cut(fs_cpp, "void IReader::r_stringZ(char", "void IReader::r_stringZ(xr_string")))
os.symlink(f"{old}/FS_impl.h", f"{gen}/xrCore/FS_impl.h")
write(f"{gen}/xrCore/_open_chunk.inc", cut(fs_cpp, "IReader* IReader::open_chunk(u32 ID)", '#include "FS_impl.h"')
      + '#include "FS_impl.h"\n' + without_rust(cut(fs_cpp, "u32 IReader::find_chunk", "IReader* IReader::open_chunk_iterator")))
# What the collision code needs (from ../../cdb/stub, kept apart so that each can change), with the real random numbers and a log.
write(f"{gen}/xrCore/xrCore_cdb.h", change(re.sub(r"class CRandom \{.*\n", "", read(f"{here}/stub/xrCore_cdb.h")),
      ("extern CRandom Random;", '#include "_random.h"'),
      ("inline void Msg(const char*, ...) {}", "void Msg(const char*, ...);"),
      ("inline void Log(const char*) {}", "void Log(const char*); void Log(const char*, const char*); void Log(const char*, unsigned);"),
      ("typedef u32 xr_atomic_u32;", "typedef std::atomic<u32> xr_atomic_u32;"),
      ("#define ICF inline", "#define ICF inline\n#define ICN __attribute__((noinline))"),
      ("#include <algorithm>", "#include <algorithm>\n#include <atomic>")))
os.symlink(f"{here}/stub/xrCore.h", f"{gen}/xrCore/xrCore.h")
os.symlink(os.path.abspath("../../common/xr_rs_load_parts.h"), f"{gen}/xrCore/xr_rs_load_parts.h")
write(f"{gen}/xrCore/profiler.h", "")
write(f"{gen}/xrCore/_thread_types.h", "")
write(f"{gen}/xrCore/ScopeLock.hpp", "")
write(f"{gen}/inc/fast_dynamic_cast/fast_dynamic_cast.hpp", "#define fast_dynamic_cast dynamic_cast\n")
for f in "Math.h intrin.h msacm.h mmsystem.h mmreg.h mmdeviceapi.h endpointvolume.h objbase.h".split():
    write(f"{gen}/inc/{f}", "#include <math.h>\n")

# ---- xrCDB: the real ray casts and collision models, in C++ as they were before Rust took them over
cdb = subprocess.check_output([f"{here}/../../common/old_source.sh"], text=True).strip() + "/xrCDB"
def old_cdb(f):
    text = subprocess.check_output(["awk", "-f", f"{here}/../../common/without_rust.awk", f"{cdb}/{f}"], encoding="latin1")
    write(f"{gen}/xrCDB/{f}", text)
for f in os.listdir(cdb):
    if f.endswith(".h"):
        old_cdb(f)
write(f"{gen}/xrCDB/profiler.h", "")
for f in """xrCDB.cpp xrCDB_ray.cpp xrCDB_box.cpp xrCDB_frustum.cpp Frustum.cpp xrCDB_Collector.cpp Opcode.cpp OPC_Model.cpp OPC_AABB.cpp
        OPC_AABBTree.cpp OPC_Common.cpp OPC_OptimizedTree.cpp OPC_TreeBuilders.cpp OPC_Point.cpp OPC_Triangle.cpp""".split():
    old_cdb(f)
os.symlink(f"{os.path.dirname(cdb)}/xrEngine/cl_intersect.h", f"{gen}/xrCDB/cl_intersect.h")

# ---- xrSound: everything but what only talks to Windows
sound = f"{src}/xrSound"
changed = {
    # The libvorbis of the rig has 32 bits in a long, as on Windows
    "SoundRender_Source_loader.cpp": [("_max(0ul, iFloor(", "_max(0, iFloor("), ("long ov_tell_func(", "int ov_tell_func(")],
    "xr_rs_vorbis.cpp": [("long ov_tell_func(", "int ov_tell_func(")],
    "SoundRender_CoreA.cpp": [("make_string(", "make_text("), ("\tIC float get", "\tfloat get")],
}
for f in os.listdir(sound):
    if f in ("NotificationClient.cpp", "NotificationClient.h", "guids.cpp", "stdafx.cpp") or not f.endswith((".h", ".cpp")):
        continue
    if f in changed:
        write(f"{gen}/xrSound/{f}", change(read(f"{sound}/{f}"), *changed[f]))
    else:
        os.symlink(f"{sound}/{f}", f"{gen}/xrSound/{f}")
write(f"{gen}/xrSound/NotificationClient.h", "#pragma once\nclass CNotificationClient {};\n")
write(f"{gen}/xrEngine/pure.h", "")
write(f"{gen}/xrEngine/XR_IOConsole.h", "#pragma once\nstruct CConsole { void Execute(const char*); };\n")
write(f"{gen}/xrEngine/xrLevel.h", "#pragma once\n#pragma pack(push,8)\n" + cut(read(f"{src}/xrEngine/xrLevel.h"), "struct hdrCFORM", "struct hdrNODES") + "#pragma pack(pop)\n")
write(f"{gen}/xrServerEntities/ai_sounds.h", read(f"{src}/xrServerEntities/ai_sounds.h").replace("ui32", "u").replace("extern xr_token", "//"))

# ---- a link for every spelling of an include
for d in ("xrCore", "xrCDB", "xrSound"):
    for f in os.listdir(f"{gen}/{d}"):
        for name in re.findall(r'^\s*#\s*include\s+"([^"]+)"', read(f"{gen}/{d}/{f}"), re.M):
            path = f"{gen}/{d}/{name}"
            if os.path.exists(path):
                continue
            # folders first: ../xrcore for ../xrCore
            folder, last = os.path.split(path)
            if not os.path.isdir(folder):
                parent, wrong = os.path.split(folder)
                right = [x for x in os.listdir(gen) if x.lower() == wrong.lower()]
                if not right:
                    continue
                os.symlink(f"{gen}/{right[0]}", os.path.normpath(folder))
            want = os.path.normpath(f"{gen}/{d}/" + name.replace("\\", "/"))
            where = os.path.dirname(want)
            match = [x for x in (os.listdir(where) if os.path.isdir(where) else []) if x.lower() == os.path.basename(want).lower()]
            if match and not os.path.lexists(path):
                os.symlink(f"{where}/{match[0]}", path)

#!/bin/sh
# Makes an object file with every setting that Rust owns in the game (settings! in the Rust tables), as C++ sees it, with
# its first value. On this system Rust does not give them these names, so that a rig can have its own: these are weak.
#   common/settings.sh gen/settings.o     (CXX: compiler)
set -e
src=$(cd "$(dirname "$0")/../../src" && pwd)
python3 - "$src" > "$1.cpp" <<'PY'
import math, re, sys
kinds = {"f32": ("float", 1), "i32": ("int", 1), "u32": ("unsigned", 1)}
for file in ("engine_settings.rs", "game_settings.rs", "graphics/settings.rs"):
    table = open(f"{sys.argv[1]}/{file}", encoding="utf-8").read().split("\nsettings! {", 1)[1]
    table = re.sub(r"[ \t]*//.*", "", table)
    for name, kind, first in re.findall(r"^    (\w+): ([^=]+) = (.*?)(?: => .*)?;?$", table, re.M):
        size = re.match(r"\[(\w+); (\d+)\]", kind)
        kind, count = (size[1], int(size[2])) if size else (kind, 1)
        first = first.rstrip(";")
        try:
            first = eval(re.sub(r"\b(true|false)\b", lambda m: m[0].capitalize(), re.sub(r"^\[(.+); (\d+)\]$", r"[\1] * \2", first)), {"PI": math.pi, "PI_DIV_2": math.pi / 2, "PI_DIV_4": math.pi / 4, "PI_DIV_6": math.pi / 6, "PI_DIV_8": math.pi / 8})
        except Exception:
            continue  # made of constants of Rust: a rig that needs it has to say what it is
        if kind not in kinds: continue
        values = first if isinstance(first, list) else [first]
        if len(values) != count: continue
        print(f'extern "C" __attribute__((weak)) {kinds[kind][0]} {name}[{count}] = {{{", ".join(f"({kinds[kind][0]}){v!r}" for v in values)}}};')
PY
${CXX:-g++} -c -w -fPIC -o "$1" "$1.cpp"

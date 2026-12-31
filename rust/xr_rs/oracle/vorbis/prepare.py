#!/usr/bin/env python3
"""Copies the C to a folder, with the few changes that make it the library the game has.

* `long` becomes `int`: it has 32 bits on Windows.
* Three guards where damaged files make the C read outside its own tables, whatever is there. The
  Rust has the same guards.
"""
import re
import sys
from pathlib import Path

sdk, out = map(Path, sys.argv[1:])

GUARDS = {
    "floor1.c": [
        ("    int ly=fit_value[0]*info->mult;\n    for(j=1", "    int ly=fit_value[0]*info->mult;\n    ly=ly<0?0:ly>255?255:ly;\n    for(j=1"),
        ("        hy*=info->mult;\n        hx=info->postlist[current];\n\n        render_line(n",
         "        hy*=info->mult;\n        hy=hy<0?0:hy>255?255:hy;\n        hx=info->postlist[current];\n\n        render_line(n"),
    ],
    "res0.c": [
        ("            if(temp==-1)goto eopbreak;", "            if(temp==-1 || temp>=look->partvals)goto eopbreak;"),
        ("          if(temp==-1)goto eopbreak;", "          if(temp==-1 || temp>=look->partvals)goto eopbreak;"),
    ],
    "synthesis.c": [
        ("  if(mode==-1)return(OV_EBADPACKET);", "  if(mode==-1 || mode>=ci->modes)return(OV_EBADPACKET);"),
    ],
}


def copy(source, target):
    text = source.read_text(encoding="latin-1").replace("\r\n", "\n")
    for old, new in GUARDS.get(source.name, []):
        assert old in text, (source.name, old)
        text = text.replace(old, new)
    text = re.sub(r"\blong long\b", "LONGLONG", text)
    text = re.sub(r"\blong\b", "int", text).replace("LONGLONG", "long long")
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(text, encoding="latin-1")


for name in ("ogg.h", "os_types.h"):
    copy(sdk / "ogg" / name, out / "inc/ogg" / name)
for name in ("codec.h", "vorbisenc.h", "vorbisfile.h"):
    copy(sdk / "vorbis" / name, out / "inc/vorbis" / name)
for source in (sdk / "ogg/src").glob("*.c"):
    copy(source, out / "ogg" / source.name)
SKIP = {"barkmel.c", "tone.c", "psytune.c"}  # programs of their own
for source in (sdk / "vorbis/lib").rglob("*"):
    if source.suffix in (".c", ".h", ".vqh") and source.name not in SKIP:
        copy(source, out / "lib" / source.relative_to(sdk / "vorbis/lib"))
# On Linux the types come from a file that the library's configure script writes.
(out / "inc/ogg/config_types.h").write_text(
    "#include <stdint.h>\n"
    + "".join(f"typedef {t}_t ogg_{t}_t;\n" for t in ("int16", "uint16", "int32", "uint32", "int64", "uint64"))
)

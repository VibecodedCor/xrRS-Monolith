#!/usr/bin/env python3
"""Writes THIRD-PARTY-LICENSES.txt and builds the launcher for a release.

    python3 release.py            both
    python3 release.py licences   only the texts

The list is that of the crates whose code ends up in the Windows program. The program has no folder of this computer in it:
the paths that Rust puts into messages are shortened, and the build ends with an error if one is left."""
import json
import os
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
TARGET = "x86_64-pc-windows-gnu"
NAMES = re.compile(r"(licen[sc]e|copying|unlicense|notice|copyright)", re.I)
# Crates that come without a text. All of them may be used under the Apache License, whose text is the same for everybody.
APACHE = "Apache-2.0"


def cargo(*words):
    return subprocess.run(["cargo", *words], cwd=HERE, check=True, capture_output=True, text=True, encoding="utf-8").stdout


def clean(text):
    return "\n".join(line.rstrip() for line in text.replace("\r\n", "\n").strip("\ufeff\n ").split("\n"))


def texts(folder):
    def is_one(f):
        return f.is_file() and f.suffix not in (".rs", ".ttf") and NAMES.search(f.name)
    top = sorted(f for f in folder.iterdir() if is_one(f))
    below = [f for d in folder.iterdir() if d.is_dir() and NAMES.search(d.name) for f in sorted(d.iterdir()) if f.is_file()]
    return [(f.name, clean(f.read_text("utf-8", "replace"))) for f in top + below]


def licences():
    tree = cargo("tree", "--target", TARGET, "-e", "normal,no-proc-macro", "--prefix", "none", "-f", "{p}")
    wanted = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    packages = json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", TARGET))["packages"]
    packages = sorted((p for p in packages if (p["name"], "v" + p["version"]) in wanted and p["name"] != "launcher"), key=lambda p: p["name"])
    found = {p["id"]: texts(Path(p["manifest_path"]).parent) for p in packages}
    apache = next(t for all in found.values() for _, t in all if "TERMS AND CONDITIONS FOR USE" in t and "APPENDIX" in t and "[yyyy]" in t)

    users = {}
    out = ["What is in xrRS-Launcher.exe besides our own code. Written by release.py, don't change it by hand.", "", "CRATES", ""]
    for p in packages:
        name = f"{p['name']} {p['version']}"
        out.append(f"{name}: {p['license']}" + (f", {p['repository']}" if p["repository"] else ""))
        mine = found[p["id"]]
        if not mine:
            if APACHE not in p["license"]:
                sys.exit(f"{name} has no licence text, and it isn't under {APACHE}")
            mine = [("", apache)]
            out.append("    used under the Apache License 2.0. By " + (", ".join(re.sub(r" ?<.*?>", "", a) for a in p["authors"]) or "its contributors"))
        for _, text in mine:
            users.setdefault(text, []).append(name)
    out += ["", "Rust's standard library: MIT OR Apache-2.0, https://github.com/rust-lang/rust, used under the Apache License 2.0. By The Rust Project contributors", ""]
    users[apache].append("Rust's standard library")

    fonts = next(Path(p["manifest_path"]).parent / "fonts" for p in packages if p["name"] == "epaint_default_fonts")
    chivo = [("Chivo Mono", HERE / "art/ChivoMono-OFL.txt")]
    egui = [("Hack", "Hack-Regular.txt"), ("Noto Emoji", "OFL.txt"), ("Ubuntu Light", "UFL.txt"), ("emoji-icon-font and egui-icons", "emoji-icon-font-mit-license.txt")]
    out += ["FONTS", "", "Chivo Mono; and from egui: Hack, Noto Emoji, Ubuntu Light, emoji-icon-font, egui-icons", "",
            "PICTURES", "", "The X-rayed crab and the icon, a badge with a crab, were made for this project.", "", "TEXTS"]
    for name, file in chivo + [(n, fonts / f) for n, f in egui]:
        users.setdefault(clean(file.read_text("utf-8")), []).append(f"the font {name}")
    users.setdefault(clean((HERE / "licences/mingw-w64-runtime.txt").read_text("utf-8")), []).append("the C runtime of MinGW-w64")
    for text, who in users.items():
        out += ["", "=" * 100, "For " + ", ".join(dict.fromkeys(who)), "=" * 100, "", text]
    (HERE / "THIRD-PARTY-LICENSES.txt").write_text("\n".join(out) + "\n", "utf-8", newline="\n")
    print(f"THIRD-PARTY-LICENSES.txt: {len(packages)} crates, {len(users)} texts")


def build():
    home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
    sysroot = subprocess.run(["rustc", "--print", "sysroot"], check=True, capture_output=True, text=True).stdout.strip()
    sources = sorted((home / "registry/src").iterdir())
    folder = Path(os.environ.get("CARGO_TARGET_DIR") or HERE / "target").resolve()
    # The last one that fits counts.
    to_hide = [(Path.home(), "home"), (home, "cargo"), (sysroot, "rust"), (HERE, "launcher"), (folder, "target")] + [(s, "crates") for s in sources]
    flags = [f"--remap-path-prefix={a}={b}" for a, b in to_hide]
    env = {**os.environ, "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags)}
    subprocess.run(["cargo", "build", "--release", "--target", TARGET], cwd=HERE, env=env, check=True)
    program = folder / TARGET / "release/xrRS-Launcher.exe"
    data = program.read_bytes().lower()
    for path in {str(Path.home()), str(HERE), str(home), str(folder)}:
        for form in {path, path.replace("\\", "/")}:
            for coded in (form.lower().encode(), form.lower().encode("utf-16-le")):
                if coded in data:
                    sys.exit(f"{program} has {form} in it")
    print(program)


licences()
if sys.argv[1:] != ["licences"]:
    build()

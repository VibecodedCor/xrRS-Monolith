#!/usr/bin/env python3
"""What Visual Studio stops at or leaves out and clang does not see. Ends with 1 if there is something.

- A file that includes another precompiled header than its entry in the project names (C1010).
- A project or a solution that names a project or a .cpp file that is not there.
- A call to Rust that only a variable outside of functions makes: if nobody asks for a name of that file, the linker leaves
  the file out of the static library, and the call is never made.
- A function that Rust's `imports!` asks of C++ and that no C++ has, which only the linker of Visual Studio would tell."""
import os, re, subprocess, sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../../../.."))
os.chdir(ROOT)
bad = 0


def tell(text):
    global bad
    bad += 1
    print(text)


def includes(path):
    with open(path, encoding="latin1") as f:
        found = re.findall(r'^\s*#\s*include\s*["<]([^">]*)', re.sub(r"/\*.*?\*/", "", f.read(), flags=re.S), re.M)
    return [re.split(r"[/\\]", name)[-1].lower() for name in found]


tracked = subprocess.check_output(["git", "ls-files", "src"], text=True).splitlines()
spelled = {p.lower(): p for p in tracked}
with open("src/engine-vs2026.sln", encoding="utf-8-sig", errors="replace") as f:
    used = {"src/" + p.replace("\\", "/").lower() for p in re.findall(r'"([^"]*\.vcxproj)"', f.read())}
here = {p.lower() for p in subprocess.check_output(["git", "ls-files"], text=True).splitlines() if os.path.exists(p)}
modules = tuple(p.lower() + "/" for p in re.findall(r"path = (.*)", open(".gitmodules").read())) if os.path.exists(".gitmodules") else ()
for project in (p for p in tracked if os.path.exists(p) and p.lower() in used and "3rd party" not in p):
    with open(project, encoding="utf-8-sig", errors="replace") as f:
        text = f.read()
    headers = re.findall(r"<ItemDefinitionGroup.*?</ItemDefinitionGroup>", text, re.S)
    usual = re.search(r"<PrecompiledHeaderFile>([^<]*)", "".join(headers))
    if "<PrecompiledHeader>Use" not in "".join(headers):
        continue
    usual = usual[1].lower() if usual else "stdafx.h"
    for name, inside in re.findall(r'<ClCompile Include="([^"]*)"\s*(?:/>|>(.*?)</ClCompile>)', text, re.S):
        if re.search(r"<PrecompiledHeader[ >][^<]*(NotUsing|Create)|<ExcludedFromBuild[^>]*>true", inside):
            continue
        path = os.path.normpath(os.path.join(os.path.dirname(project), name.replace("\\", "/")))
        path = spelled.get(path.lower())
        if not path:
            continue
        named = re.search(r"<PrecompiledHeaderFile[^>]*>([^<]*)", inside)
        named = re.split(r"[/\\]", named[1])[-1].lower() if named else usual
        # Where another header comes first, the precompiled one may come with that.
        names = includes(path)
        first = names[:1]
        if first and first[0] in ("stdafx.h", "pch_script.h") and named not in names:
            tell(f"{project}: {name} includes {first[0]}, its entry says {named}")
        # Visual Studio skips everything in front of the precompiled header.
        elif named in names and first[0] not in ("stdafx.h", "pch_script.h", named):
            tell(f"{path}: includes {first[0]} in front of {named}, where it does not count")

for path in (p for p in tracked if os.path.exists(p) and (p.lower() in used or p == "src/engine-vs2026.sln")):
    with open(path, encoding="utf-8-sig", errors="replace") as f:
        text = f.read()
    for name in re.findall(r'<(?:ProjectReference|ClCompile) Include="([^"]*)"|^Project\(.*"([^"]*\.vcxproj)"', text, re.M):
        name = "".join(name).replace("\\", "/")
        at = name.replace("$(SolutionDir)", "src/") if "$(" in name else os.path.join(os.path.dirname(path), name)
        at = os.path.normpath(at).lower()
        if not re.search(r"[$*]", at) and at not in here and not at.startswith(modules):
            tell(f"{path}: names {name}, which is not there")

for path in tracked:
    if path.endswith(".cpp") and "3rd party" not in path and os.path.exists(path):
        with open(path, encoding="latin1") as f:
            for number, line in enumerate(f, 1):
                if re.match(r"((static |const )*|\tconst )bool \w+ = (\(xr_rs_\w+\(.*\), true\)|\[\] ?(\(\) ?)?\{.*xr_rs_\w+\()", line):
                    tell(f"{path}:{number}: a variable outside of functions calls Rust")

words = set()
for path in tracked:
    if path.endswith((".cpp", ".c", ".h", ".inl")) and "3rd party" not in path and os.path.exists(path):
        with open(path, encoding="latin1") as f:
            words.update(re.findall(r"\w+", f.read()))
for path in subprocess.check_output(["git", "ls-files", "rust/xr_rs/src"], text=True).splitlines():
    if path.endswith(".rs") and os.path.exists(path):
        with open(path, encoding="utf8") as f:
            text = f.read()
        for start, inside in re.findall(r'^\s*imports!\s*\{\s*"(\w+)";(.*?)^\s*\}$', text, re.M | re.S):
            for name in re.findall(r"^\s*fn (\w+)\(", inside, re.M):
                if start + name not in words:
                    tell(f"{path}: asks C++ for {start}{name}, which is not there")
sys.exit(bad > 0)

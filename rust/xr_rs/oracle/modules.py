#!/usr/bin/env python3
"""Prints the modules of the Rust code that these need, with themselves: for rigs that build only a part of it.

    ./modules.py bullet cdb"""
import glob, os, re, sys

R = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../src/")
mods = set(re.findall(r"^\s*(?:pub(?:\(crate\))? )?mod (\w+);", open(R + "lib.rs").read(), re.M))
# Macros go by the name of the crate, not of their module
macros = {name: m for m in mods if os.path.exists(R + m + ".rs") for name in re.findall(r"#\[macro_export\]\s*macro_rules! (\w+)", open(R + m + ".rs", encoding="utf-8").read())}
seen, todo = set(), sys.argv[1:]
while todo:
	m = todo.pop()
	m = macros.get(m, m)
	if m in seen or m not in mods:
		continue
	seen.add(m)
	if m == "scripts":
		todo.append("attached")  # says for Box3 and the like that Lua knows them, and nobody names it
	for f in glob.glob(R + m + ".rs") + glob.glob(R + m + "/**/*.rs", recursive=True):
		text = re.sub("//.*", "", open(f, encoding="utf-8").read())
		todo += re.findall(r"crate::(\w+)", text)
		if "crate::hands!" in text:
			todo.append("rig_hands")  # that is where it is
		for group in re.findall(r"crate::\{([^;]*)\};", text):
			todo += re.findall(r"\w+", group)
print(*sorted(seen))

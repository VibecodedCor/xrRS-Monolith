#!/usr/bin/env python3
"""What the engine's C++ still has and nothing in it needs: functions, classes, enums, typedefs, variables.

    ./needed.py [--again] [--cut] [--not name.h ...] folder ...     (below src, such as xrGame)

clang reads all .cpp files, as they are built and with the checks of the Verified build, and needed.cpp says who needs whom. What counts is needed by
the functions that Rust calls by name, by variables that do work when the program starts, and by what outside libraries name. A class that is only
pointed at keeps its name and loses its description. Fields, macros, constructors, destructors, operators and the virtual functions of a class that is
needed all stay. --again uses what the last run has read. --cut takes everything found out; then run check.py --changed --link.
"""
import collections, concurrent.futures, os, re, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from check import CACHE, NAMES, REPO, Project, Tree, plugin

PROJECTS = "xrPhysics xrEngine xrGame".split()
kept = os.path.join(CACHE, "needed.txt")


def ask():
	so = plugin("needed.cpp")
	if not so: sys.exit("needed.cpp could not be built, see README.md")
	tree, jobs, found = Tree(REPO + "/src", REPO + "/sdk"), [], set()
	for name in PROJECTS:
		project = Project(tree, name, "Release-AVX")
		flags = [f for f in project.flags() if not f.startswith("-fplugin")]
		for more in [], ["-DUSE_VERIFY_IN_RELEASE"]: jobs += [(flags + more, unit) for unit in project.units]

	def one(job):
		r = subprocess.run(job[0] + ["-fsyntax-only", "-Xclang", "-load", "-Xclang", so, "-Xclang", "-plugin", "-Xclang", "engine-needs", "-x", "c++", "-"],
			input=NAMES + f'#include "/v/src/{job[1]}"\n', capture_output=True, text=True, errors="replace")
		if not r.stdout: print("NOT read:", job[1], r.stderr[:300], file=sys.stderr)
		return r.stdout.splitlines()
	with concurrent.futures.ThreadPoolExecutor(4) as pool:
		for lines in pool.map(one, jobs): found.update(lines)
	os.remove(tree.map)
	with open(kept, "w") as f: f.write("\n".join(sorted(found)))


def last(name): return re.sub(r"@.*", "", name.split(":", 1)[1].replace("(anonymous`", "(").split("`")[0]).split("::")[-1]


def where(file):
	path = os.path.join(REPO, "src", file)
	if os.path.exists(path): return path
	return next(os.path.join(REPO, "src", d) for d in subprocess.check_output(["git", "-C", REPO + "/src", "ls-files"], text=True).splitlines() if d.lower() == file.lower())


def main():
	words = sys.argv[1:]
	leave = set()
	while "--not" in words:
		at = words.index("--not") + 1
		while at < len(words) and words[at].endswith(".h"): leave.add(words.pop(at).lower())
		words.pop(at - 1)
	folders = tuple(w.rstrip("/") + "/" for w in words if not w.startswith("--"))
	if not folders: sys.exit(__doc__)
	if "--again" not in words: ask()
	stands, needs, todo, work = collections.defaultdict(set), collections.defaultdict(set), set(), set()
	with open(kept) as f:
		for line in f.read().splitlines():
			w = line.split(" ")
			if w[0] == "D": stands[w[1]].add((w[2], w[3], *map(int, w[4:])))
			elif w[0] == "E": needs[w[1]].add(w[2])
			else: todo.add(w[1])
	rust = []
	for place, _, names in os.walk(REPO + "/rust/xr_rs/src"):
		for n in names:
			if n.endswith(".rs"):
				with open(os.path.join(place, n), errors="replace") as f: rust.append(re.sub(r"//[^\n]*", "", f.read()))
	rust = "\n".join(rust)
	plain, mangled = set(re.findall(r"\w+", rust)), set(re.findall(r'\?+(\w+)@', rust))
	for m in re.finditer(r"(?ms)^\s*imports!\s*\{\s*\"(\w*)\";(.*?)^\s*\}$", rust): plain.update(m[1] + n for n in re.findall(r"\bfn (\w+)", m[2]))
	outside = subprocess.run(["grep", "-rhoE", r"\b[A-Za-z_][A-Za-z0-9_]*\b", *(REPO + "/src/3rd party/" + d for d in ("lua-extensions", "fast_dynamic_cast"))], capture_output=True, text=True, errors="replace")
	outside, named = set(outside.stdout.split()), collections.defaultdict(set)
	for n, places in stands.items():
		if n[0] not in "FVTNW": continue
		word = last(n)
		named[word].add(n)
		if n[0] not in "FV": continue
		kinds = {p[0] for p in places}
		if kinds & {"c-body", "c-variable"} and word in plain or word in mangled or word in outside or word in ("WinMain", "DllMain", "main"): todo.add(n)
	texts = {}
	for n, places in stands.items():  # the body of a template that nobody uses: clang has not read it, so all its words count
		for kind, file, a, b, c, d in places:
			if n[0] != "F" or kind not in ("body", "stays"): continue
			if file not in texts:
				with open(where(file), encoding="latin-1", newline="") as f: texts[file] = f.read().split("\n")
			lines = texts[file]
			if c > len(lines) or lines[c - 1][:d - 1].rstrip().endswith(("}", ";", "default", "delete", "0")): continue
			depth, body = 0, []
			for line in [lines[c - 1][d - 1:]] + lines[c:]:
				body.append(line)
				depth += line.count("{") - line.count("}")
				if "}" in line and depth <= 0 or ";" in line and not depth: break
			needs[n].update("name:" + w for w in re.findall(r"[A-Za-z_]\w+", " ".join(body)))
	stay = lambda file: not file.startswith(folders) or os.path.basename(file).lower() in leave
	for n, places in stands.items():
		if any(stay(p[1]) for p in places): todo.add(n)
	seen, todo = set(todo), list(todo)
	while True:
		while todo:
			n = todo.pop()
			for m in named[n[5:]] if n.startswith("name:") else needs.get(n, ()):
				if m not in seen:
					seen.add(m)
					todo.append(m)
		# a class in a class cannot only be named, so it stays whole
		todo = [n for n in stands if n[0] == "W" and n not in seen and "C:" + n[2:] in seen and "W:" + n[2:].split("@")[0].rpartition("::")[0] in stands]
		if not todo: break
		seen.update(todo)
	dead = collections.defaultdict(set)
	alive = {p[1:] for n, places in stands.items() if n in seen for p in places}
	for n, places in stands.items():
		if n in seen or "(unnamed" in n: continue
		for kind, file, *at in places:
			if (file, *at) not in alive: dead[file].add((*at, kind, n))
	for n, on in needs.items():  # what is only said about a dead class
		if n.startswith("A:") and any(m not in seen and m in stands for m in on):
			file, line = n[2:].rsplit(":", 1)
			if file.startswith(folders) and os.path.basename(file).lower() not in leave: dead[file].add((int(line), 0, 0, 0, "assert", n))
	total = 0
	for file, some in sorted(dead.items()):
		path = where(file)
		with open(path, encoding="latin-1", newline="") as f: text = f.read()
		starts = [0] + [m.end() for m in re.finditer("\n", text)] + [len(text)]
		cuts, words_, look = [], [], []
		for a, b, c, d, kind, n in sorted(some):
			if kind == "assert":
				m = re.compile(r"[ \t]*(?:static_assert\(|\w+\([^\n]*\);)").match(text, starts[a - 1])
				if not m: look.append((starts[a - 1], a, n)); continue
				begin, end = m.start(), text.index(";", m.start()) + 1
			else:
				begin, end = starts[a - 1] + b - 1, starts[c - 1] + d - 1
				if kind in ("body", "c-body", "stays", "class") and text[end - 1] != "}" and "{" in text[end:end + 200] and not re.match(r"\s*;", text[end:]):
					depth, end = 0, text.index("{", end)  # the body of a template, which clang has not read
					while True:
						depth += {"{": 1, "}": -1}.get(text[end], 0)
						end += 1
						if not depth: break
				elif kind in ("ahead", "typedef", "function", "c") and "{" not in text[begin:end]: end = text.index(";", begin)
				rest = re.compile(r"\s*;").match(text, end)
				if rest and (kind not in ("body", "c-body") or text[end - 1] != "}"): end = rest.end()
				elif text[end - 1] != "}": look.append((begin, a, last(n), kind)); continue
			word = last(n) if kind != "assert" else ""
			if word not in text[begin:end]: look.append((begin, a, word, kind)); continue
			before = re.search(r'(?:extern\s+"C"\s*|typedef\s+)$', text[starts[a - 1]:begin])
			if before: begin = starts[a - 1] + before.start()
			instead = ""
			if kind == "class" and "C:" + n[2:] in seen:
				instead = re.match(r"(?:template\s*<[^;{]*?>\s*)?(?:class|struct|union)\b", text[begin:end])
				instead = instead and instead[0] + " " + word + ";"
				if not instead: look.append((begin, a, word, kind)); continue
			line = starts[a - 1]
			if not text[line:begin].strip():  # a line of its own goes whole, with what is said above it
				if instead: instead = text[line:begin] + instead
				begin = line
				after = re.compile(r"[ \t]*(?://[^\n]*)?\r?\n").match(text, end)
				if after and not instead: end = after.end()
				while not instead:
					up = text.rfind("\n", 0, max(begin - 1, 0)) + 1
					if begin and re.match(r"[ \t]*//", text[up:begin]) and "\n" in text[up:begin]: begin = up
					else: break
			cuts.append((begin, end, instead))
			words_.append(("~" if instead else "") + word)
		at, out, gone = 0, [], 0
		for begin, end, instead in sorted(cuts, key=lambda c: (c[0], -c[1])):
			if end <= at: continue
			begin = max(begin, at)
			out.append(text[at:begin] + instead)
			gone += text.count("\n", begin, end) - instead.count("\n")
			at = end
		for spot, *what in look:
			if not any(begin <= spot < end for begin, end, instead in cuts): print("  look at", file, *what)
		total += gone
		if words_: print(f"{file} {gone} lines:", " ".join(words_))
		if "--cut" in words and cuts:
			with open(path, "w", encoding="latin-1", newline="") as f: f.write("".join(out) + text[at:])
	print(total, "lines")


if __name__ == "__main__": main()

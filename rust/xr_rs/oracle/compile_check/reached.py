#!/usr/bin/env python3
"""Functions that nothing in the whole program reaches: over all projects, headers too, so it finds more than unused.py.

    ./reached.py xrEngine [--again]     of this folder of src; --again uses what the last run has read, within seconds
    ./reached.py xrEngine --members     what classes in headers have that no file of objects has: nobody calls it, or the class is a template

It reads all projects twice, as they are built and with the checks of the Verified build (about ten minutes), and follows calls,
tables of virtual functions and addresses from what the program runs by itself, from what Rust calls by name, and from filters of
__except. clang makes no object of some files. Every function with a name that occurs in one of them counts as used, and so do all
methods of a class that one of them names.
A function that shows may still be named somewhere: in a macro or in code that is not built. So compile after taking it out.
"""
import collections, concurrent.futures, json, os, re, subprocess, sys
sys.argv, args = sys.argv[:1] + ["xrGame", "--base", "HEAD"], sys.argv[1:]
HERE_ = os.path.dirname(os.path.abspath(__file__))
exec(compile(open(os.path.join(HERE_, "check.py")).read().replace('\nif __name__ == "__main__": main()\n', "\n"), "check.py", "exec"))


def one(unit):
	"""Its functions, and who names whom. A name that only this file knows gets the file in front."""
	out = os.path.join(place, re.sub(r"\W", "_", unit) + ".o")
	project.read(unit, out)
	if not os.path.exists(out): return unit, None, None
	own, functions = set(), set()
	for line in subprocess.check_output(["x86_64-w64-mingw32-nm", out], text=True).splitlines():
		kind, name = line.split()[-2:]
		if name[0] == ".": continue
		if kind in "tdbr": own.add(name)
		if kind in "Tt": functions.add(name)
	called = lambda name: unit + ":" + name if name in own else name
	edges, at = collections.defaultdict(set), None
	pipe = subprocess.Popen(["llvm-objdump-18", "-r", out], stdout=subprocess.PIPE, text=True)
	for line in pipe.stdout:
		if line.startswith("RELOCATION RECORDS FOR ["):
			section = line[line.index("[") + 1:line.rindex("]")]
			at = None if re.match(r"\.(pdata|xdata|debug)", section) else called(section.split("$", 1)[1]) if "$" in section else ""
		elif at is not None and "IMAGE_REL" in line:
			name = re.sub(r"[+-]0x[0-9a-f]+$", "", line.split()[-1]).removeprefix("__imp_").removeprefix(".refptr.")
			edges[at].add(called(name.split("$", 1)[1] if name.startswith(".") and "$" in name else name))
	pipe.wait()
	os.remove(out)
	# Where both are the same, clang gives the constructor of a whole object only another name for that of a part
	for name in functions:
		for whole, part in ("C1E", "C2E"), ("D1E", "D2E"): edges[called(name)].add(called(name.replace(whole, part)))
	return unit, {called(f) for f in functions}, edges


PROJECTS = "xrEngine xrGame".split()
kept = os.path.join(CACHE, "reached.json")
home, spoken_of, calls = {}, set(), collections.defaultdict(set)
if "--again" in args:
	with open(kept) as f: home, spoken_of, read = json.load(f)
	for a, b in read: calls[a] = set(b)
else:
	os.makedirs(CACHE, exist_ok=True)
	tree = Tree(REPO + "/src", REPO + "/sdk")
	place = os.path.join(CACHE, f"reached_{os.getpid()}")
	os.makedirs(place)
	for more in [], ["-DUSE_VERIFY_IN_RELEASE"]:
		for name in PROJECTS:
			project = Project(tree, name, "Release-AVX")
			project.prepare()
			plain = project.flags
			project.flags = lambda plain=plain: plain()[:-2] + ["-ffunction-sections", "-fdata-sections", "-D__forceinline=inline"] + more + plain()[-2:]
			with concurrent.futures.ThreadPoolExecutor(3) as pool:
				for unit, functions, edges in pool.map(one, project.units):
					if functions is None:
						with open(tree.files.get(unit.lower(), os.devnull), encoding="latin1") as f: spoken_of.update(re.findall(r"\w+", f.read()))
						continue
					for f in functions: home.setdefault(f, unit)
					for a, b in edges.items(): calls[a] |= b
	os.rmdir(place)
	os.remove(tree.map)
	with open(kept, "w") as f: json.dump([home, sorted(spoken_of), [(a, sorted(b)) for a, b in calls.items()]], f)
spoken_of, rust = set(spoken_of), set()
for folder, _, files in os.walk(REPO + "/rust/xr_rs/src"):
	for f in files:
		if f.endswith(".rs"):
			with open(os.path.join(folder, f)) as text: rust.update(re.findall(r"\w+", text.read()))


def speak(names):
	return subprocess.run(["c++filt"], input="\n".join(n.split(":")[-1] for n in names), capture_output=True, text=True).stdout.splitlines()


names = sorted(home)
spoken = dict(zip(names, speak(names)))
last = lambda text: (re.findall(r"~?\w+", re.sub(r"\(.*", "", re.sub(r"<.*>", "", text)) or "_") or [""])[-1]
tables = {b for v in calls.values() for b in v if "_ZTV" in b} | {a for a in calls if "_ZTV" in a}
lost = {t.replace("vtable for ", "") for t in speak([t for t in tables if t not in calls and ":" not in t])}
todo = ["", "DllMain", "WinMain", "main"]
for n in names:
	word, plain = last(spoken[n]), spoken[n] == n.split(":")[-1]  # plain: a name without types is that of a C function
	owner = re.sub(r"\(.*", "", spoken[n]).rpartition("::")[0].split(" ")[-1]
	if (plain and word in rust) or word in spoken_of or owner in lost or owner.split("::")[-1].split("<")[0] in spoken_of or "__filt__" in n or "ehgcr" in n: todo.append(n)
seen = set(todo)
while todo:
	for b in calls.get(todo.pop(), ()):
		if b not in seen:
			seen.add(b)
			todo.append(b)
reached = {spoken[n] for n in seen if n in spoken}  # clang makes a constructor twice, as a whole object and as part of another
found = collections.defaultdict(set)
for n in names:
	text = spoken[n]
	if n in seen or text in reached or "thunk to" in text or "~" in text or re.search(r"\$_\d|\{lambda", text): continue
	if re.match(r"[^(]*\b(std|__gnu_cxx)::", text): continue
	if home[n].startswith(args[0].rstrip("/") + "/"): found[home[n]].add(text)
for unit, some in sorted(found.items()):
	print(unit)
	for f in sorted(some): print("\t" + f)
print(sum(map(len, found.values())), "functions that nothing reaches")

if "--members" in args:
	print("members of classes in headers that nobody calls:")
	used = {re.sub(r"\(.*", "", re.sub(r"<[^()]*>", "", t)).split(" ")[-1] for t in speak(sorted(set(home) | {b for some in calls.values() for b in some}))}
	for folder, _, files in os.walk(os.path.join(REPO, "src", args[0])):
		for f in sorted(files):
			if not f.endswith((".h", ".inl")): continue
			with open(os.path.join(folder, f), encoding="latin1") as text: text = re.sub(r"//[^\n]*|/\*.*?\*/", "", text.read(), flags=re.S)
			for head in re.finditer(r"\b(?:class|struct)\s+(?:\w+_API\s+)?(\w+)[^;{}()]*\{", text):
				depth, at, body = 1, head.end(), []
				while depth and at < len(text):  # what is right in the class, without what is in braces inside it
					c = text[at]
					depth += (c == "{") - (c == "}")
					if depth == 1: body.append(c if c != "}" else ";")
					at += 1
				own = {m for m in re.findall(r"(~?\b\w+)\s*\([^;]*?\)", "".join(body)) if not re.match(r"[A-Z_]+$|static_assert|operator|sizeof|decltype|if|for|return", m)}
				never = sorted(m for m in own if m != head[1] and m[0] != "~" and f"{head[1]}::{m}" not in {u[-len(head[1]) - len(m) - 2:] for u in used if u.endswith("::" + m)})
				if never: print(f"{args[0]}/{f} {head[1]}: {' '.join(never)}")

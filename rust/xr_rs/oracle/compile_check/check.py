#!/usr/bin/env python3
"""Reads the engine's C++ with clang and reports errors that a base version does not have. See README.md."""
import argparse, collections, concurrent.futures, hashlib, json, os, re, subprocess, sys, time
import xml.etree.ElementTree as xml

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = subprocess.check_output(["git", "-C", HERE, "rev-parse", "--show-toplevel"], text=True).strip()
CACHE = os.environ.get("WORK", "/tmp/compile_check")
WINDOWS = "/usr/x86_64-w64-mingw32/include"
TEXT = (".h", ".hpp", ".inl", ".cpp", ".c", ".cc", ".inc", ".hxx", ".ch", ".def")
ERROR = re.compile(r"^(.*?):(\d+):\d+: (fatal )?error: (.*)$")
SHARED = "shared with Rust: "
BROKEN = "clang failed, so this file is NOT checked: "
STOP = "; clang reads no further here, so what follows is NOT checked"

# What only Visual Studio understands, said in a way that clang understands too
TYPES = b"""	using typename inherited::iterator; using typename inherited::const_iterator; using typename inherited::reference;
	using typename inherited::const_reference; using typename inherited::size_type;
"""
SPELLINGS = {
	"xrCore/_stl_extensions.h": [(rb"(class xr_vector : public std::vector<T, allocator>.*?\r?\npublic:\r?\n)", rb"\1" + TYPES)],
	"Include/xrRender/FactoryPtr.h": [(rb"inline void FactoryPtr<", rb"template<> inline void FactoryPtr<")],
}

SPELLINGS["xrServerEntities/PropertiesListTypes.h"] = [(rb"\b(On\w+)\s*=\s*0;", rb"\1.clear();"),
	(rb"\bvalue = val;", rb"this->value = val;"), (rb"(= |draw_val, )\*value\b", rb"\1*this->value")]
for name in ("object_destroyer", "object_loader", "object_saver", "object_comparer", "object_cloner"):
	SPELLINGS[f"xrServerEntities/{name}.h"] = [(rb"(\bCHelper\w*<[^<>]*>::)(\w+\s*<)", rb"\1template \2")]
WANTED_TYPENAME = re.compile(rb"(?<!typename )(?<![\w:<])((?:\w+::)?\w+<[^<>;(){}]*>::(?:const_|reverse_)?(?:iterator|value_type|MapType|size_type|reference))(?=\s*&?\s+&?\w)")
STRAY_TYPENAME = re.compile(rb"^((?:IC\s+)?)typename (?=void |const )", re.M)
EXPORTER = re.compile(rb"\btypedef\s+(?:class|enum)_exporter<[^;]*>\s*(\w+)\s*;")
SPECIAL = re.compile(rb"^(void (\w+)::script_register)", re.M)
AHEAD = re.compile(rb"\benum\s+(\w+)\s*;")
# clang forgets, between a prepared header and the file, that the library has a class of this name
NAMES = "namespace check_names { template <class> struct __is_pointer; }\n"


class Tree:
	"""One version of src, which clang sees as /v/src without regard to upper and lower case."""

	def __init__(self, src, sdk):
		self.src, self.sdk = src, sdk
		self.files = {}  # path below src, in small letters -> path on disk
		self.ahead = self.enums()
		contents = self.folder(src)
		self.map = os.path.join(CACHE, "map_" + hashlib.md5(src.encode()).hexdigest()[:8] + f"_{os.getpid()}.json")
		with open(self.map, "w") as f:
			json.dump({"version": 0, "case-sensitive": "false", "roots": [{"name": "/v/src", "type": "directory", "contents": contents},
				{"name": "/v/sdk/include", "type": "directory", "contents": self.folder(sdk + "/include", False) if os.path.exists(sdk + "/include") else []},
				{"name": "/v/windows", "type": "directory", "contents": self.folder(WINDOWS, False)}]}, f)

	def enums(self):
		"""Visual Studio lets an enum be named before it is described. In clang it needs its size for that."""
		found, sized, self.exporters = set(), {}, set()
		for place, folders, names in os.walk(self.src):
			if "3rd party" in folders: folders.remove("3rd party")
			for name in names:
				if not name.lower().endswith((".h", ".cpp")): continue
				with open(os.path.join(place, name), "rb") as f: text = f.read()
				found.update(AHEAD.findall(text))
				self.exporters.update(EXPORTER.findall(text))
				sized.update(re.findall(rb"\benum\s+(\w+)\s*:\s*(\w+)", text))
		self.sized = sized
		return re.compile(rb"\b(enum\s+(" + b"|".join(sorted(found)) + rb"))(?=\s*[;{])") if found else None

	def folder(self, path, ours=True):
		found = []
		for name in sorted(os.listdir(path)):
			full = os.path.join(path, name)
			if os.path.isdir(full):
				found.append({"name": name, "type": "directory", "contents": self.folder(full, ours)})
			elif not ours:
				found.append({"name": name, "type": "file", "external-contents": full})
			elif name.lower().endswith(TEXT) or "." not in name:
				below = os.path.relpath(full, self.src)
				self.files[below.lower()] = full
				found.append({"name": name, "type": "file", "external-contents": self.spelled(full, below)})
		return found

	def spelled(self, full, below):
		if below.startswith("3rd party"): return full
		with open(full, "rb") as f: text = was = f.read()
		for old, new in SPELLINGS.get(below, []): text = re.sub(old, new, text, flags=re.S)
		if below.endswith(".cpp"): text = SPECIAL.sub(lambda m: (b"template<> " if m.group(2) in self.exporters else b"") + m.group(1), text)
		text = STRAY_TYPENAME.sub(rb"\1", text)
		text = WANTED_TYPENAME.sub(rb"typename \1", text)
		if self.ahead: text = self.ahead.sub(lambda m: m.group() + b" : " + self.sized.get(m.group(2), b"int"), text)
		if text == was: return full
		out = os.path.join(CACHE, "spelled", hashlib.md5(text).hexdigest(), below)
		os.makedirs(os.path.dirname(out), exist_ok=True)
		if not os.path.exists(out):
			with open(out, "wb") as f: f.write(text)
		return out


def plugin(source="shared.cpp"):
	"""A plugin for clang, built once. shared.cpp looks at what C++ and Rust hand each other."""
	with open(f"{HERE}/{source}", "rb") as f: out = os.path.join(CACHE, source[:-4] + "_" + hashlib.md5(f.read()).hexdigest()[:12] + ".so")
	if os.path.exists(out): return out
	version = re.search(r"version (\d+)", subprocess.check_output(["clang++", "--version"], text=True)).group(1)
	try:
		flags = subprocess.check_output(["llvm-config-" + version, "--cxxflags"], text=True).split()
		subprocess.run(["clang++", "-shared", "-fPIC", "-O1", "-w", *flags, "-fno-rtti", f"{HERE}/{source}", "-o", out + ".new"], check=True, capture_output=True)
	except (OSError, subprocess.CalledProcessError): return None
	os.replace(out + ".new", out)
	return out


class Project:
	"""The settings of one .vcxproj."""
	plugin = layout = names = None

	def written(self, unit):
		"""Where layout.cpp writes down what this file shares with Rust, for the tree that is looked at and not for its base"""
		if not self.layout or self.tree.src != REPO + "/src": return None
		if not Project.names:
			import layout
			Project.names = layout.rust_names()
		out = os.path.join(CACHE, "layout", self.folder.replace("/", "_"), re.sub(r"\W", "_", unit) + ".txt")
		os.makedirs(os.path.dirname(out), exist_ok=True)
		return {**os.environ, "LAYOUT_OUT": out, "LAYOUT_NAMES": Project.names}

	def __init__(self, tree, folder, config):
		files = [f for f in os.listdir(os.path.join(tree.src, folder)) if f.endswith(".vcxproj")]
		if len(files) != 1: sys.exit(f"src/{folder} has {len(files)} project files, one was expected")
		self.folder, self.tree = folder, tree
		root = xml.parse(os.path.join(tree.src, folder, files[0])).getroot()
		for e in root.iter(): e.tag = e.tag.split("}")[-1]
		names = [e.attrib["Include"].split("|")[0] for e in root.iter("ProjectConfiguration")]
		config = next((c for c in (config, config.replace("Release", "ReleaseR4")) if c in names), None)
		if not config: sys.exit(f"src/{folder} has no such configuration, only " + ", ".join(names))
		wanted = lambda e: "Condition" not in e.attrib or f"=='{config}|x64'" in e.attrib["Condition"]
		self.defines, self.includes = ["_VC80_UPGRADE=0x0710", "XR_USE_RUST"], []
		for group in filter(wanted, root.iter("ItemDefinitionGroup")):
			for e in group.iter("PreprocessorDefinitions"): self.defines += self.split(e.text)
			for e in group.iter("AdditionalIncludeDirectories"): self.includes += [self.place(d) for d in self.split(e.text)]
		self.units = []
		for e in root.iter("ClCompile"):
			if "Include" not in e.attrib or any(wanted(x) and x.text == "true" for x in e.iter("ExcludedFromBuild")): continue
			path = os.path.normpath(os.path.join(folder, e.attrib["Include"].replace("$(SolutionDir)", "../" * (folder.count("/") + 1)).replace("\\", "/")))
			if path.lower().endswith(".cpp") and os.path.basename(path).lower() != "stdafx.cpp" and ("3rd party" not in path or folder.startswith("3rd party")): self.units.append(path)

	def split(self, text): return [x for x in (text or "").split(";") if x.strip() and not x.startswith("%")]

	def place(self, folder):
		folder = folder.replace("$(SolutionDir)", "/v/src/").replace("$(xrSdkDir)", "/v/sdk/").replace("$(ProjectDir)", "").replace("\\", "/")
		return folder if folder.startswith("/") else "/v/src/" + self.folder + "/" + folder

	def flags(self):
		sdk = "/v/sdk/include"
		return (["clang++", *["-fplugin=" + p for p in (self.plugin, self.layout) if p], "--target=x86_64-w64-mingw32", "-std=gnu++17", "-fms-extensions", "-fms-compatibility", "-fms-compatibility-version=19.40",
			"-fgnuc-version=4.2.1", "-fno-operator-names", "-fdelayed-template-parsing", "-ferror-limit=0", "-w", "-Wno-narrowing", "-Wno-address-of-temporary", "-mavx", "-D_MT", "-DM_VISUAL",
			"-ivfsoverlay", self.tree.map, "-I" + HERE + "/win"]
			+ ["-D" + d for d in self.defines] + ["-I" + i for i in self.includes if "$(" not in i]
			+ ["-I/v/src/" + self.folder, "-I/v/src/3rd party", "-I/v/src/3rd party/icu/include"]
			+ [x for d in (sdk, sdk + "/OpenAutomate", sdk + "/nvapi", sdk + "/dxsdk", "/v/windows") for x in ("-idirafter", d)]
			+ ["-include", HERE + "/before.h"])

	def prepare(self):
		"""The common header, read once for all files."""
		self.ready, self.common = None, []
		if f"{self.folder}/stdafx.h".lower() not in self.tree.files: return
		out = os.path.join(CACHE, "ready_" + hashlib.md5((self.tree.map + self.folder).encode()).hexdigest() + ".pch")
		start = out[:-4] + ".h"
		with open(start, "w") as f: f.write(f'#include "{HERE}/before.h"\n#include "/v/src/{self.folder}/stdafx.h"\n')
		flags = self.flags()[:-2]
		r = subprocess.run(flags + ["-Xclang", "-fallow-pch-with-compiler-errors", "-x", "c++-header", start, "-o", out], capture_output=True, text=True, errors="replace", env=self.written("stdafx.h"))
		if os.path.exists(out): self.ready = out
		self.common = self.errors(r.stderr)

	def errors(self, text):  # the path on disk becomes the one below src
		found = []
		for line in text.splitlines():
			m = ERROR.match(line)
			if not m: continue
			path, number, fatal, words = m.groups()
			if fatal: words += STOP
			for start in (self.tree.src + "/", "/v/src/"):
				if path.startswith(start): path = path[len(start):]
			if path.startswith(CACHE + "/spelled/"): path = path[len(CACHE + "/spelled/") + 33:]
			found.append((path, int(number), words.replace(self.tree.src, "src")))
		return found

	def headers(self, folder, names, more):
		"""Reads headers alone, only for layout.cpp"""
		env = self.written("headers of " + folder)
		if env: subprocess.run(self.flags() + ["-fsyntax-only", "-x", "c++", "-"], input=NAMES + f'#include "/v/src/{self.folder}/stdafx.h"\n' + "".join(f'#include "{n}"\n' for n in names) + '# 1 "/v/src/cpp"\n' + more + "\n", capture_output=True, text=True, errors="replace", env=env)

	def read(self, unit, out=None):
		"""The errors of one file; its object goes to `out`."""
		full = self.tree.files.get(unit.lower())
		if not full: return [(unit, 0, "the project names this file, but it does not exist")]
		with open(full, encoding="latin1") as f: first = re.search(r'^\s*#\s*include\s*["<]([^">]*)', f.read(), re.M)
		flags = self.flags()
		if self.ready and first and first.group(1).lower().split("/")[-1] in ("stdafx.h", "pch_script.h"):
			flags = flags[:-2] + ["-include-pch", self.ready, "-Xclang", "-fallow-pch-with-compiler-errors"]
		try: r = subprocess.run(flags + (["-c", "-O0", "-o", out] if out else ["-fsyntax-only"]) + ["-x", "c++", "-"], input=NAMES + f'#include "/v/src/{unit}"\n', capture_output=True, text=True, errors="replace", timeout=300, env=self.written(unit))
		except subprocess.TimeoutExpired: return [(unit, 0, "clang did not finish within 5 minutes")]
		found = self.errors(r.stderr)
		if r.returncode and not found: found.append((unit, 0, BROKEN + (r.stderr.strip() or f"code {r.returncode}").splitlines()[0]))
		return found


	def symbols(self, pool):
		"""What the objects of all files have (name -> files), and what they need (name -> files)."""
		place = os.path.join(CACHE, "objects_" + hashlib.md5((self.tree.map + self.folder).encode()).hexdigest()[:12])
		os.makedirs(place, exist_ok=True)

		def one(unit):
			out = os.path.join(place, re.sub(r"\W", "_", unit) + ".o")
			errors = self.read(unit, out)
			if not os.path.exists(out): return unit, None, errors
			lines = subprocess.check_output(["x86_64-w64-mingw32-nm", out], text=True).splitlines()
			os.remove(out)
			return unit, [line.split()[-2:] for line in lines], errors

		has, needs, unread = collections.defaultdict(list), collections.defaultdict(list), []
		for unit, names, errors in pool.map(one, self.units):
			if names is None: unread.append(unit)
			for kind, name in names or []:
				if kind == "U": needs[name].append(unit)
				elif kind in "TDBR": has[name].append(unit)
				elif kind.isupper() or kind in "wv": has.setdefault(name, [])
		return dict(has), dict(needs), unread


def link(now, then, commit, pool):
	"""Names that are needed and that no file has, compared with the base."""
	print("symbols: " + ", ".join(p.folder for p in now), flush=True)
	def gather(projects):
		has, needs, unread = {}, {}, []
		for p in projects:
			h, n, u = p.symbols(pool)
			for k, v in h.items(): has.setdefault(k, []).extend(v)
			for k, v in n.items(): needs.setdefault(k, []).extend(v)
			unread += u
		return has, needs, unread
	marks = [open(os.path.join(HERE, f)).read() for f in ("check.py", "before.h")] + [p.folder + " ".join(p.defines) for p in then]
	kept = os.path.join(CACHE, f"symbols_{commit[:12]}_{hashlib.md5(''.join(marks).encode()).hexdigest()[:12]}.json")
	if not os.path.exists(kept):
		found = gather(then)
		with open(kept, "w") as f: json.dump(found, f)
	with open(kept) as f: old_has, old_needs, _ = json.load(f)
	has, needs, unread = gather(now)
	rust = set()
	for place, _, names in os.walk(REPO + "/rust/xr_rs/src"):
		for name in names:
			with open(os.path.join(place, name), encoding="utf8", errors="replace") as f: rust.update(re.findall(r"\w+", f.read()))
	import names as cpp_names
	of_rust, for_rust, wrong = cpp_names.of_rust()
	for name in for_rust: needs.setdefault(name, []).append("Rust")
	for line in wrong: print("  " + line)
	# How far a thunk moves `this` is a part of its name, and changes with the size of the class.
	plain = lambda n: re.sub(r"^_ZThn\d+_", "_ZThn_", n.removeprefix("__imp_"))
	there = {plain(n) for n in has} | of_rust
	old_missing = {plain(n) for n in old_needs} - {plain(n) for n in old_has}
	missing = {}
	for name, units in needs.items():
		name = plain(name)
		if name.startswith(("_ZNSt", "_ZNKSt", "_ZSt", "__cxa_")) or name in ("memmove", "memcpy", "memset", "memcmp", "atexit"): continue  # of the library
		if name not in there and name not in old_missing and name not in rust: missing.setdefault(name, []).extend(units)
	names = subprocess.run(["c++filt"], input="\n".join(missing), capture_output=True, text=True).stdout.splitlines()
	outside = {name for name in names if of_outside_library(name)}
	names_of_windows = {name for name in names if of_windows(name)}
	names, missing = [n for n in names if n not in names_of_windows], {k: v for (k, v), n in zip(list(missing.items()), names) if n not in names_of_windows}
	missing = {k: v for (k, v), name in zip(list(missing.items()), names) if name not in outside}
	names = [name for name in names if name not in outside]
	if outside: print(f"  {len(outside)} names have their bodies in Dear ImGui or ImPlot, which imgui.vcxproj builds")
	for name, units in zip(names, missing.values()): print(f"  no file has a body for {name}, needed by {', '.join(sorted(set(units))[:3])}" + (" and others" if len(set(units)) > 3 else ""))
	if unread: print("  NOT looked at, since clang made no object: " + ", ".join(unread))
	print(f"  {len(missing)} names without a body")
	return len(missing) + len(wrong)


def git(*words): return subprocess.check_output(["git", "-C", REPO, *words], text=True)


def base_tree(commit):
	"""The base version, unpacked once and kept."""
	commit = git("rev-parse", commit + "^{commit}").strip()
	place = os.path.join(CACHE, "base_sdk_" + commit[:12])
	if not os.path.exists(place + "/done"):
		os.makedirs(place, exist_ok=True)
		pack = subprocess.Popen(["git", "-C", REPO, "archive", commit, "src", "sdk"], stdout=subprocess.PIPE)
		subprocess.check_call(["tar", "x", "-C", place], stdin=pack.stdout)
		if pack.wait(): sys.exit("git archive failed")
		open(place + "/done", "w").close()
	return place + "/src"


def touched(tree, base):
	"""Files that changed since the base, and all that include them. Headers are told apart by name only, so it is rather too many."""
	names = set(git("diff", "--name-only", base, "--", "src").splitlines() + git("ls-files", "-o", "--exclude-standard", "--", "src").splitlines())
	users = collections.defaultdict(set)
	for path, full in tree.files.items():
		if path.startswith("3rd party"): continue
		with open(full, encoding="latin1") as f:
			for name in re.findall(r'^[ \t]*#[ \t]*include[ \t]*["<]([^">]*)', f.read(), re.M): users[re.split(r"[/\\]", name.lower())[-1]].add(path)
	todo, found = [n[4:].lower() for n in names], set()
	while todo:
		path = todo.pop()
		if path in found: continue
		found.add(path)
		todo += users[path.split("/")[-1]]
	return found


def shared(a, tree):
	"""Only what the plugin says"""
	found = collections.OrderedDict()
	with concurrent.futures.ThreadPoolExecutor(max(1, min(3, a.jobs))) as pool:
		for folder in a.projects:
			p = Project(tree, folder.strip("/").removeprefix("src/"), a.config)
			units = []
			for u in p.units:
				if a.only.lower() not in u.lower() or u.lower() not in tree.files: continue
				with open(tree.files[u.lower()], "rb") as f:
					if re.search(rb"xr_rs|functor|luabind", f.read()): units.append(u)
			print(f"{p.folder}: {len(units)} files", flush=True)
			p.prepare()
			for errors in [p.common, *pool.map(p.read, units)]:
				for path, number, words in errors:
					if SHARED in words: found.setdefault((path, number, words[len(SHARED):]))
					elif STOP in words or words.startswith(BROKEN): print(f"  {path}:{number}: {words}")
	for path, number, words in found: print(f"  src/{path}:{number}: {words}")
	print(f"  {len(found)} found")
	os.remove(tree.map)
	return 1 if found else 0


def of_windows(name):
	"""A plain function that Windows has: its headers declare it."""
	return name == "_stricmp" or bool(re.fullmatch(r"[A-Z]\w+", name)) and subprocess.run(["grep", "-qRw", name, WINDOWS]).returncode == 0
def of_outside_library(name):
	"""A function of Dear ImGui or ImPlot. Their files are not compiled here, so this looks for a body in the text of those that imgui.vcxproj names."""
	if name.startswith("luaopen_lua_extensions("):
		return "int luaopen_lua_extensions(" in open(REPO + "/src/3rd party/lua-extensions/base.cpp", encoding="latin-1").read()
	# A template has its result in front: void ImPlot::PlotBars<double>(...
	found = re.match(r"(?:void )?(ImGui|ImPlot|ImFont\w*|ImDrawList|ImGuiIO)::([\w:]+)(?:<double>)?\(", name)
	if not found: return False
	folder = "src/3rd party/imgui/"
	if not hasattr(of_outside_library, "text"):
		root = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True).stdout.strip() + "/" + folder
		files = re.findall(r'ClCompile Include="([^"]+)"', open(root + "imgui.vcxproj", encoding="latin-1").read())
		of_outside_library.text = "\n".join(open(root + f.replace("\\", "/"), encoding="latin-1").read() for f in files)
	owner, function = found.groups()
	# ImPlot's are written inside of its namespace.
	start = r"^[\w \*&:<>]*\b" + (function if owner == "ImPlot" else f"{owner}::{function}")
	return re.search(start + r"\([^;{}]*\)[^;{}]*\{", of_outside_library.text, re.M) is not None


def main():
	p = argparse.ArgumentParser(description=__doc__)
	p.add_argument("projects", nargs="+", help="folders of projects below src, such as xrGame")
	p.add_argument("--base", help="a commit that Visual Studio is known to build")
	p.add_argument("--changed", action="store_true", help="only files that changed since the base, and those that include them")
	p.add_argument("--only", default="", help="only files whose path contains this")
	p.add_argument("--config", default="Release-AVX", help="configuration of the projects (default: %(default)s)")
	p.add_argument("--jobs", type=int, default=3, help="files at a time (default and most: 3)")
	p.add_argument("--link", action="store_true", help="also look for names without a body in all files of the projects; slower")
	p.add_argument("--all", action="store_true", help="also list the errors that the base has too")
	p.add_argument("--shared", action="store_true", help="only what C++ and Rust hand each other wrongly, in all files that name Rust; needs no base")
	a = p.parse_args()
	if not a.base and not a.shared: p.error("--base is needed")
	os.makedirs(CACHE, exist_ok=True)
	sdk = REPO + "/sdk"
	started = time.time() - 1
	Project.plugin, Project.layout = plugin(), plugin("layout.cpp")
	if not Project.plugin: print("NOT checked: what C++ and Rust hand each other. shared.cpp could not be built, see README.md")
	if a.shared: sys.exit(shared(a, Tree(REPO + "/src", sdk)) if Project.plugin else 1)
	new, old = Tree(REPO + "/src", sdk), Tree(base_tree(a.base), base_tree(a.base)[:-3] + "sdk")
	wanted = touched(new, a.base) if a.changed else None
	bad, pairs = 0, []
	with concurrent.futures.ThreadPoolExecutor(max(1, min(3, a.jobs))) as pool:
		for folder in a.projects:
			folder = folder.strip("/").removeprefix("src/")
			now = Project(new, folder, a.config)
			units = [u for u in now.units if a.only.lower() in u.lower() and (wanted is None or u.lower() in wanted)]
			print(f"{folder}: {len(units)} of {len(now.units)} files", flush=True)
			if not units and not a.link: continue
			then = Project(old, folder, a.config)
			pairs.append((now, then))
			for ready in [pool.submit(x.prepare) for x in (now, then)]: ready.result()
			errors = {folder + "/stdafx.h": now.common, **dict(zip(units, pool.map(now.read, units)))}
			# The base is read only where there is something to compare
			doubtful = [u for u in errors if errors[u]]
			before = dict(zip(doubtful, pool.map(lambda u: then.common if u.endswith("/stdafx.h") else then.read(u) if u.lower() in old.files else [], doubtful)))
			fresh, known = collections.OrderedDict(), 0
			for unit in doubtful:
				left = collections.Counter((path, words) for path, _, words in before[unit])
				for path, number, words in errors[unit]:
					if left[path, words] > 0:
						left[path, words] -= 1
						known += 1
						if not (a.all or STOP in words or words.startswith(BROKEN)): continue
						words += " (the base has it too)"
					fresh.setdefault((path, number, words), []).append(unit)
			for (path, number, words), where in fresh.items():
				more = f" ({len(where)} files)" if len(where) > 1 else "" if where[0] == path else f" (from {where[0]})"
				print(f"  {path if path[0] == '/' else 'src/' + path}:{number}: {words}{more}")
			count = sum(1 for k in fresh if not k[2].endswith("(the base has it too)"))
			bad += count
			print(f"  {count} new errors; {known} that the base has too, in {sum(1 for u in doubtful if before[u])} files")
		if a.link: bad += link([p[0] for p in pairs], [p[1] for p in pairs], git("rev-parse", a.base + "^{commit}").strip(), pool)
	for t in (new, old): os.remove(t.map)
	import layout
	print("what C++ and Rust hand each other, in the files read now:", flush=True)
	bad += layout.check(started)
	sys.exit(1 if bad else 0)


if __name__ == "__main__": main()

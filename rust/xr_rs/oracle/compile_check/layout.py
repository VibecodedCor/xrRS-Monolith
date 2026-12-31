#!/usr/bin/env python3
"""Compares what C++ and Rust hand each other: the place, kind and size of every member, argument and answer. See README.md.

	./layout.py            with what the last run of check.py wrote down of C++, in about 20 seconds
	./layout.py --read     reads the C++ first, which takes some minutes

It ends with 1 if something differs, and lists the structs of C++ that it found nothing in Rust for."""
import collections, concurrent.futures, glob, json, os, re, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
CRATE = os.path.realpath(HERE + "/../..")
CACHE = os.environ.get("WORK", "/tmp/compile_check")
VOID, FEW = ("v",), 16  # so many elements of an array are looked at
# Room in C++ for what only Rust knows
ROOM = re.compile(r"(^|\.)(m_rust|rest|counts|unused|spare|numbers|_\w*)(\[[\d.]+\])*$|Data[1-4](\[\d+\])?$")


def folder():
	return os.path.join(CACHE, "layout")


def rust_names():
	"""The names by which Visual Studio knows what Rust has or needs, for the plugin"""
	import names
	has, needs, _ = names.in_rust()
	path = os.path.join(CACHE, "layout_names.txt")
	with open(path, "w") as f: f.write("\n".join(sorted({**has, **needs})) + "\n")
	return path


class Struct:
	"""One struct of either language. `members` is None as long as nobody asked; `known` says that Rust or Visual Studio promise the places."""

	def __init__(self, name, size=None, members=(), union=False, known=True, at=""):
		self.name, self.size, self.members, self.union, self.known, self.at, self.align = name, size, members, union, known, at, 1


# ---- C++

class Cpp:
	def __init__(self, since=0):
		self.functions, self.variables, self.structs = collections.defaultdict(dict), collections.defaultdict(dict), {}
		self.ways = collections.defaultdict(dict)  # name -> how it is described -> name with a number
		self.count = 0
		for path in sorted(glob.glob(folder() + "/**/*.txt", recursive=True)):
			if os.path.getmtime(path) < since: continue  # of an earlier run, so it may not be true any more
			with open(path, encoding="utf8", errors="replace") as f: lines = [json.loads(l) for l in f if l.endswith("}\n")]
			self.count += len(lines)
			# Two files may have different structs of one name. Each file means its own.
			self.here, mine = {}, []
			for one in lines:
				if "s" not in one: continue
				ways, text = self.ways[one["s"]], json.dumps([one["n"], one["m"]])
				if text not in ways:
					ways[text] = one["s"] + (f"#{len(ways) + 1}" if ways else "")
				mine.append((ways[text], one))
				self.here[one["s"]] = ways[text]
			for name, one in mine:
				if name not in self.structs: self.structs[name] = Struct(one["s"], one["n"], [], one["u"], True, one["at"])
				# A struct that is only named in one file can be described in the next.
				members = [(o, n, self.kind(t)) for o, n, t in one["m"]]
				self.structs[name].members = [new if not old or "'?'" in repr(old) else old for new, old in zip(members, self.structs[name].members or [None] * len(members))]
			for one in lines:
				if "f" in one: self.functions[one["f"]].setdefault((self.kind(one["r"]), tuple(self.kind(a) for a in one["a"])), one["at"])
				elif "v" in one: self.variables[one["v"]].setdefault(self.kind(one["t"]), one["at"])

	def kind(self, t):
		if t[0] == "s": return ("s", self.here[t[1]]) if t[1] in self.here else ("s", "?", t[1])
		if t[0] == "p": return ("p", self.kind(t[1]))
		if t[0] == "c": return ("c", self.kind(t[1]), tuple(self.kind(a) for a in t[2]))
		if t[0] == "a": return ("a", t[1], self.kind(t[2]))
		return tuple(t)

	def struct(self, name):
		return self.structs.get(name)

	def size(self, k):
		if k[0] in "if?": return k[1]
		if k[0] == "b": return 1
		if k[0] in "pc": return 8
		if k[0] == "v": return 0
		if k[0] == "a": return None if self.size(k[2]) is None else k[1] * self.size(k[2])
		s = self.struct(k[1])
		return s.size if s else None


# ---- Rust

INTS = {"i8": 1, "u8": 1, "i16": 2, "u16": 2, "i32": 4, "u32": 4, "char": 4, "i64": 8, "u64": 8, "isize": 8, "usize": 8, "i128": 16, "u128": 16,
	"c_char": 1, "c_schar": 1, "c_uchar": 1, "c_short": 2, "c_ushort": 2, "c_int": 4, "c_uint": 4, "c_long": 4, "c_ulong": 4, "c_longlong": 8, "c_ulonglong": 8,
	"AtomicU8": 1, "AtomicI8": 1, "AtomicU16": 2, "AtomicI16": 2, "AtomicU32": 4, "AtomicI32": 4, "AtomicU64": 8, "AtomicI64": 8, "AtomicUsize": 8, "AtomicIsize": 8}
THROUGH = {"Cell", "UnsafeCell", "SyncUnsafeCell", "MaybeUninit", "ManuallyDrop", "Wrapping"}
OPAQUE = {"Vec": 24, "String": 24, "CString": 16, "__m128i": 16, "__m128": 16, "PhantomPinned": 0, "PhantomData": 0}


def number(text):
	"""None: rustdoc does not say what it comes to"""
	m = re.match(r"\d+", text)
	return int(m.group()) if m else None


class Rust:
	def __init__(self, path):
		with open(path) as f: self.index = json.load(f)["index"]
		self.made = {}
		self.functions, self.variables = collections.defaultdict(list), collections.defaultdict(list)
		for id, item in self.index.items():
			if item["crate_id"] != 0: continue
			what = item["inner"]
			if "function" in what and what["function"]["header"]["abi"] != "Rust" or "static" in what:
				name = self.outside(item, what)
				if name: (self.functions if "function" in what else self.variables)[name].append(item)

	def outside(self, item, what):
		for a in item["attrs"]:
			if a == "no_mangle": return item["name"]
			if isinstance(a, dict):
				if "export_name" in a: return a["export_name"]
				m = re.search(r'LinkName \{ ?name: "([^"]+)"', a.get("other", ""))
				if m: return m.group(1)
		return item["name"] if "function" in what and not what["function"]["has_body"] else None

	def at(self, item): return item["span"]["filename"] + ":" + str(item["span"]["begin"][0]) if item.get("span") else "?"

	def kind(self, t, given={}):
		if t is None: return VOID
		(how, v), = t.items() if isinstance(t, dict) else ((t, None),)
		if how == "primitive":
			if v in INTS: return ("i", INTS[v])
			return {"bool": ("b",), "f32": ("f", 4), "f64": ("f", 8), "never": VOID, "unit": VOID}.get(v, ("?", None))
		if how in ("raw_pointer", "borrowed_ref"):
			to = v["type"]
			if isinstance(to, dict) and ("slice" in to or "dyn_trait" in to or to.get("primitive") == "str"): return ("?", 16)
			return ("p", self.kind(to, given))
		if how == "function_pointer": return self.call(v["sig"], given)
		if how == "array": 
			n = given.get(v["len"], number(v["len"]))
			return ("?", None) if n is None else ("a", n, self.kind(v["type"], given))
		if how == "tuple": return VOID if not v else ("?", None)
		if how == "generic": return given.get(v, ("?", None))
		if how == "resolved_path": return self.path(v, given)
		return ("?", None)

	def call(self, sig, given={}):
		return ("c", self.kind(sig["output"], given), tuple(self.kind(t, given) for _, t in sig["inputs"]))

	def path(self, v, given):
		args = []
		for a in ((v["args"] or {}).get("angle_bracketed") or {}).get("args", []):
			if "type" in a: args.append(self.kind(a["type"], given))
			elif "const" in a: n = a["const"]; args.append(given.get(n["expr"], number(n.get("value") or n["expr"])))
		item, last = self.index.get(str(v["id"])), v["path"].split("::")[-1]
		if item is None or item["crate_id"] != 0:
			if item is not None and item.get("name"): last = item["name"]
			if last in INTS: return ("i", INTS[last])
			if last == "c_void": return VOID
			if last in ("c_float", "c_double"): return ("f", 4 if last == "c_float" else 8)
			if last == "AtomicBool": return ("b",)
			if last in THROUGH and args: return args[0]
			if last in ("NonNull", "AtomicPtr") and args: return ("p", args[0]) if args[0] != ("?", None) else ("?", None)
			if last == "Box" and args: return ("p", args[0])
			if last in ("Rc", "Arc", "Weak"): return ("p", VOID)
			if last == "Option" and args and args[0][0] in "pc": return args[0]
			return ("?", OPAQUE.get(last))
		what = item["inner"]
		if "type_alias" in what:
			names = [p["name"] for p in what["type_alias"]["generics"]["params"] if "type" in p["kind"] or "const" in p["kind"]]
			return self.kind(what["type_alias"]["type"], dict(zip(names, args)))
		if "struct" in what or "union" in what or "enum" in what:
			key = (str(v["id"]), tuple(args))
			made = self.struct(key)
			return made if isinstance(made, tuple) else ("s", key)
		return ("?", None)

	def struct(self, key):
		"""The struct, or a simple kind if it is nothing more than that"""
		if key in self.made: return self.made[key]
		item = self.index[key[0]]
		(how, v), = item["inner"].items()
		repr_ = next((a["repr"] for a in item["attrs"] if isinstance(a, dict) and "repr" in a), {"kind": "rust", "align": None, "packed": None, "int": None})
		made = self.made[key] = Struct(item["name"], None, [], how == "union", repr_["kind"] != "rust", self.at(item))
		if how == "enum":
			plain = all(self.index[str(i)]["inner"]["variant"]["kind"] == "plain" for i in v["variants"] if str(i) in self.index)
			if repr_["int"] and plain: made = ("i", INTS[repr_["int"]])
			elif plain: made = ("i", 4 if repr_["kind"] == "c" else 1)
			else: made.known = False
			self.made[key] = made
			return made
		given = dict(zip([p["name"] for p in v["generics"]["params"] if "type" in p["kind"] or "const" in p["kind"]], key[1]))
		if how == "union": fields = v["fields"]
		else:
			fields = v["kind"]
			fields = [] if fields == "unit" else fields["tuple"] if "tuple" in fields else fields["plain"]["fields"]
		kinds = [(self.index[str(i)]["name"], self.kind(self.index[str(i)]["inner"]["struct_field"], given)) for i in fields if i is not None and str(i) in self.index]
		if repr_["kind"] == "transparent":
			real = [k for _, k in kinds if self.size(k) != 0]
			made = self.made[key] = real[0] if real else ("?", 0)
			return made
		if not made.known: return made
		end, most, whole = 0, 1, True
		for name, k in kinds:
			size, align = self.size(k), self.align(k)
			if repr_["packed"]: align = min(align, int(repr_["packed"]))
			most = max(most, align)
			if size is None: made.members.append((-1, name, k)); whole = False; break
			if how == "union": made.members.append((0, name, k)); end = max(end, size); continue
			end = (end + align - 1) // align * align
			made.members.append((end, name, k))
			end += size
		most = max(most, int(repr_["align"] or 1))
		made.align = most
		if whole: made.size = (end + most - 1) // most * most
		return made

	def size(self, k):
		if k[0] in "if?": return k[1]
		if k[0] == "b": return 1
		if k[0] in "pc": return 8
		if k[0] == "v": return 0
		if k[0] == "a": return None if self.size(k[2]) is None else k[1] * self.size(k[2])
		return self.struct(k[1]).size

	def align(self, k):
		if k[0] in "if": return k[1]
		if k[0] in "bv": return 1
		if k[0] in "pc": return 8
		if k[0] == "?": return 16 if k[1] == 16 else 8 if k[1] else 1
		if k[0] == "a": return self.align(k[2])
		return self.struct(k[1]).align


# ---- Comparison

def parts(side, k, at=0, name="", out=None):
	"""Every simple thing in it: [place, bytes, kind, name]. A row of more than FEW ends with something unknown."""
	if out is None: out = []
	if k[0] == "a":
		one = side.size(k[2])
		if one is None: out.append((at, None, ("?", None), name)); return out
		if k[2] == ("i", 1) and k[1] > 1: out.append((at, k[1], ("bytes",), name)); return out
		for n in range(min(k[1], FEW)): parts(side, k[2], at + n * one, f"{name}[{n}]", out)
		if k[1] > FEW: out.append((at + FEW * one, (k[1] - FEW) * one, ("?", None), name + "[..]"))
	elif k[0] == "s":
		s = side.struct(k[1])
		if s is None or not s.known: out.append((at, s.size if s else None, ("?", None), name)); return out
		for place, member, kind in s.members:
			if place < 0: out.append((at, None, ("?", None), name)); break
			parts(side, kind, at + place, f"{name}.{member}" if name else member, out)
	elif k[0] != "v": out.append((at, side.size(k), k, name))
	return out


def words(k):
	return {"i": lambda: f"whole number of {k[1]}", "f": lambda: f"float of {k[1]}", "b": lambda: "bool", "p": lambda: "address", "c": lambda: "function", "v": lambda: "nothing",
		"bytes": lambda: "bytes"}.get(k[0], lambda: "something else")()


def alike(c, r):
	if "?" in (c[0], r[0]) or c[0] == r[0]: return True
	return {c[0], r[0]} <= {"i", "b", "bytes"} or {c[0], r[0]} <= {"i", "p", "c"}


def joined(spans):
	out = []
	for a, b in sorted(spans):
		if out and a <= out[-1][1]: out[-1] = (out[-1][0], max(b, out[-1][1]))
		else: out.append((a, b))
	return out


class Compare:
	def __init__(self, cpp, rust):
		self.cpp, self.rust = cpp, rust
		self.fronts = set()
		self.seen, self.wrong, self.paired, self.structs, self.calls, self.blind = set(), collections.OrderedDict(), {}, 0, 0, collections.Counter()

	def say(self, where, text): self.wrong.setdefault(text, where)

	def label(self, side, k):
		if k[0] == "s": s = side.struct(k[1]); return (s.name if s else str(k[1]))
		return f"[{self.label(side, k[2])}; {k[1]}]" if k[0] == "a" else words(k)

	def value(self, c, r, where, name, prefix=False, front=False):
		"""The same bytes, read by both"""
		cs, rs = self.cpp.size(c), self.rust.size(r)
		if cs is None or rs is None and r[0] != "s": return
		if c[0] == "a" and not c[1]: c, prefix = c[2], True  # a row whose length only one side knows
		if c[0] == "s" and not self.cpp.struct(c[1]).members or r[0] == "s" and self.rust.struct(r[1]).known and not self.rust.struct(r[1]).members: return
		cs = self.cpp.size(c)
		title = f"{name}: {self.label(self.cpp, c)} / {self.label(self.rust, r)}" if name else f"{self.label(self.cpp, c)} / {self.label(self.rust, r)}"
		# Of a class of the engine one side often knows only the front, and has it only by its address. What is shared by its name is whole.
		if front and rs is not None and cs != rs and not (c[0] == "s" and "XrRs" in c[1]): self.fronts.add(title); prefix = True
		if rs is not None and cs != rs and not prefix: self.say(where, f"{title}: {cs} bytes in C++, {rs} in Rust")
		mine, theirs = parts(self.cpp, c), parts(self.rust, r)
		if not mine or not theirs: return
		end = min(cs, rs if rs is not None else cs)
		starts = collections.defaultdict(list)
		for p in mine: starts[p[0]].append(p)
		vague = [(a, a + n if n is not None else cs) for a, n, k, m in mine if k[0] in ("?", "bytes") or ROOM.search(m)]
		vague = joined(vague)
		last = max((a + n for a, n, _, _ in mine if n), default=0)
		bad = {}
		good = set()
		for at, size, k, member in theirs:
			if size is None: end = min(end, at); break
			if at >= min(end, last) or not size: continue  # behind the last member of C++ is room for what Rust adds
			found = next((p for p in starts[at] if p[1] == size and alike(p[2], k)), None)
			if found:
				good.add(at)
				if found[2][0] in "pc" and k[0] in "pc": self.address(found[2], k, where, f"{title}, {member}" if member else title)
			elif k[0] in ("?", "bytes") or any(a <= at and at + size <= b for a, b in vague): good.add(at)
			else:
				there = starts[at] or [p for p in mine if p[1] and p[0] < at < p[0] + p[1]]
				bad.setdefault(at, f"{title}: at {at} Rust has `{member}`, {words(k)}, and C++ " + (f"`{there[0][3]}`, {words(there[0][2])}" if there else "nothing"))
		first = min((a for a in bad if a not in good), default=None)
		if first is not None: return self.say(where, bad[first])
		covered = [(a, a + n) for a, n, _, _ in theirs if n]
		for at, size, k, member in mine:
			if size and at + size <= end and not ROOM.search(member) and not any(a < at + size and at < b for a, b in covered):
				return self.say(where, f"{title}: at {at} C++ has `{member}`, {words(k)}, and Rust nothing")

	def address(self, c, r, where, name):
		"""Two addresses of the same thing"""
		if c[0] != r[0]:
			if "c" in (c[0], r[0]) and (c[1] if c[0] == "p" else r[1]) != VOID: self.say(where, f"{name}: {words(c)} in C++, {words(r)} in Rust")
			return
		if (c, r) in self.seen: return
		self.seen.add((c, r))
		if c[0] == "c": return self.call(c, r, where, name)
		c, r = c[1], r[1]
		if c[0] == "p" and r[0] in "pc" or c[0] == "c" and r[0] in "pc": return self.address(c, r, where, name + ", what it points to")
		if c[0] == "s" and self.cpp.struct(c[1]) is None: return
		if VOID in (c, r) or "?" in (c[0], r[0]) or ("i", 1) in (c, r):
			if c[0] == "s": self.blind[c[1]] += 1
			return
		if c[0] == "s" and r[0] == "s":
			self.paired.setdefault(c[1], set()).add(r[1])
			s = self.rust.struct(r[1])
			if not s.known:
				if c[1].startswith("XrRs"): self.say(where, f"{c[1]} / {s.name}: Rust does not promise the order of its members, #[repr(C)] is missing")
				return
			if not s.members: return
			self.structs += 1
			return self.value(c, r, self.where(c, s) + ", from " + name.split(",")[0].split(":")[0], "", front=True)
		# A row is handed over by its first element, so only that much is compared
		self.value(c, r, where, name, prefix=True)

	def where(self, c, s): return f"src/{self.cpp.struct(c[1]).at}, {s.at}"

	def call(self, c, r, where, name):
		self.calls += 1
		if len(c[2]) != len(r[2]): return self.say(where, f"{name}: {len(c[2])} arguments in C++, {len(r[2])} in Rust")
		for n, (a, b) in enumerate(zip(c[2], r[2])): self.argument(a, b, where, f"{name}, argument {n + 1}")
		if c[1] != VOID and r[1] == VOID: self.say(where, f"{name}: C++ expects an answer, Rust gives none")
		elif c[1] != VOID: self.argument(c[1], r[1], where, f"{name}, the answer")

	def argument(self, c, r, where, name):
		if c[0] in "pc" and r[0] in "pc": return self.address(c, r, where, name)
		# A struct goes in a register for whole numbers, even if it holds a float
		if c[0] == "s" and r[0] == "f" or c[0] == "f" and r[0] in "sa": return self.say(where, f"{name}: {self.label(self.cpp, c)} in C++, {self.label(self.rust, r)} in Rust, which travel in different registers")
		if c[0] == "s" and r[0] == "s": self.paired.setdefault(c[1], set()).add(r[1])
		self.value(c, r, where, name)

	def run(self):
		names = 0
		for name, items in self.rust.functions.items():
			for (answer, taken), at in self.cpp.functions.get(name, {}).items():
				for item in items:
					names += 1
					self.call(("c", answer, taken), self.rust.call(item["inner"]["function"]["sig"]), f"src/{at}, {self.rust.at(item)}", name)
		for name, items in self.rust.variables.items():
			for kind, at in self.cpp.variables.get(name, {}).items():
				for item in items:
					names += 1
					self.argument(kind, self.rust.kind(item["inner"]["static"]["type"]), f"src/{at}, {self.rust.at(item)}", name)
		# By the name of the struct in C++, which a comment in Rust tells, if no function led to it
		for id, item in self.rust.index.items():
			if item["crate_id"] != 0 or "struct" not in item["inner"] or item["inner"]["struct"]["generics"]["params"]: continue
			m = re.match(r"\W*(?:struct )?`?(?:\w+::)*(XrRs\w+)(?![\w:])", item.get("docs") or "")
			ways = list(self.cpp.ways.get(m.group(1), {}).values()) if m else []
			if len(ways) == 1 and ways[0] not in self.paired:
				kind = self.rust.path({"id": id, "path": item["name"], "args": None}, {})
				if kind[0] == "s": self.address(("p", ("s", ways[0])), ("p", kind), "", m.group(1))
		return names


def known():
	"""What differs on purpose: the text, or its beginning, and after a tab the reason"""
	path = HERE + "/layout_known.txt"
	if not os.path.exists(path): return []
	with open(path) as f: return [l.rstrip("\n").split("\t")[0] for l in f if l.strip() and l[0] != "#"]


def rust_side():
	out = os.path.join(CACHE, "rustdoc")
	run = subprocess.run(["cargo", "rustdoc", "--quiet", "--lib", "--target", "x86_64-pc-windows-msvc", "--target-dir", out, "--", "-Z", "unstable-options", "--output-format", "json", "--document-private-items",
		"--document-hidden-items", "--cap-lints", "allow"], cwd=CRATE, env={**os.environ, "RUSTC_BOOTSTRAP": "1"}, capture_output=True, text=True)
	if run.returncode: sys.exit("rustdoc failed:\n" + run.stderr[-3000:])
	return Rust(out + "/x86_64-pc-windows-msvc/doc/xr_rs.json")


def check(since=0, tells=False):
	"""The number of things that differ, in what was written down since then"""
	cpp = Cpp(since)
	if not cpp.count: print("  NOT checked: nothing of C++ is written down, layout.cpp could not be built or no file was read"); return 1
	it = Compare(cpp, rust_side())
	names = it.run()
	fine, bad = known(), 0
	for text, where in it.wrong.items():
		if any(text.startswith(k) for k in fine): continue
		bad += 1
		print(f"  {text}  ({where})")
	alone = sorted(n for n in cpp.structs if n.startswith("XrRs") and n not in it.paired)
	if alone and tells: print(f"  to be read by hand, since nothing says what they are in Rust: " + ", ".join(f"{n} (src/{cpp.struct(n).at})" for n in alone))
	print(f"  {names} functions and variables, {it.calls} calls and {it.structs} structs compared, {bad} differ, {len(it.wrong) - bad} on purpose, {len(alone)} not compared")
	return bad


def main():
	since = 0
	if "--read" in sys.argv:
		from check import Project, Tree, REPO, plugin
		from names import HEADERS, settings
		since = time.time() - 1
		Project.layout = plugin("layout.cpp")
		tree = Tree(REPO + "/src", REPO + "/sdk")
		with concurrent.futures.ThreadPoolExecutor(4) as pool:
			for path in sys.argv[2:] or sorted(glob.glob(REPO + "/src/*/*.vcxproj")):
				name = os.path.relpath(os.path.dirname(path), REPO + "/src") if path.endswith(".vcxproj") else path
				if name.startswith("3rd party"): continue
				p = Project(tree, name, "Release-AVX")
				p.prepare()
				units = []
				for u in p.units:
					if u.lower() not in tree.files: continue
					with open(tree.files[u.lower()], "rb") as f:
						if re.search(rb"xr_rs|XrRs", f.read()): units.append(u)
				print(f"{name}: {len(units)} files", flush=True)
				list(pool.map(p.read, units))
			if not sys.argv[2:]: list(pool.map(lambda name: settings(tree, name).headers(name, *HEADERS[name]), HEADERS))
		os.remove(tree.map)
	sys.exit(1 if check(since, True) else 0)


if __name__ == "__main__": main()

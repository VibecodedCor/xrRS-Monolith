#!/usr/bin/env python3
"""Takes out what nothing needs any more, C++ and then Rust. Commit first: it changes files and uses the index of git.

    ./clean_out.py [cpp] [rust]     both without a word; then run check.py --changed --link and the unit tests

cpp   needed.py --cut, macros that nobody names, headers with nothing in them or that nobody includes (what they include moves to who
      included them), entries of projects without a file
rust  functions for C++ that no C++ and no rig in oracle names, then what the compiler calls dead for Windows and for the tests alike.
      Fields and variants stay. If something is missed after all, it comes back and the round begins again.
"""
import collections, json, os, re, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(HERE + "/../../../..")
CRATE = REPO + "/rust/xr_rs/"
FOLDERS = ["xrGame", "xrEngine", "xrCDB", "xrSound", "Include"]
# Other parts work on these now. Empty this list when they are done, and add xrCore, xrServerEntities and xrPhysics to FOLDERS.
NOT = """GameObject.h PhysicsShellHolder.h Entity.h entity_alive.h EntityCondition.h xr_object.h IRenderable.h ICollidable.h ISheduled.h
	Feel_Sound.h Feel_Touch.h Feel_Vision.h""".split()
KEPT_HEADERS = {"stdafx.h", "pch_script.h", "resource.h"}
KEPT_MACROS = re.compile(r"_?(XR_|WIN|NO|_|DIRECT|IMGUI|LUABIND|LUA_|INITGUID|BOOST|STRICT)")
WINDOWS = ["--target", "x86_64-pc-windows-msvc"]


def read(path):
	with open(path, encoding="latin-1", newline="") as f: return f.read()


def write(path, text):
	with open(path, "w", encoding="latin-1", newline="") as f: f.write(text)


def bare(text): return re.sub(r"//[^\n]*|/\*.*?\*/", lambda m: "\n" * m[0].count("\n"), text, flags=re.S)


def run(*words, cwd=REPO): return subprocess.run(words, cwd=cwd, capture_output=True, text=True, errors="replace").stdout


def ours():
	paths = run("git", "ls-files", "src").splitlines()
	return [p for p in paths if "3rd party" not in p and p.endswith((".h", ".cpp", ".inl", ".hpp", ".c")) and os.path.exists(f"{REPO}/{p}")]


def mine(path):
	name = os.path.basename(path)
	return path.startswith(tuple(f"src/{f}/" for f in FOLDERS)) and name not in NOT and name.lower() not in KEPT_HEADERS


# ---- C++

def blank_lines():
	for p in run("git", "diff", "--name-only", "HEAD", "--", "src").splitlines():
		if not p.endswith((".h", ".cpp")) or not os.path.exists(f"{REPO}/{p}"): continue
		text = was = read(f"{REPO}/{p}")
		text = re.sub(r'(?:extern[ \t]*"C"|namespace[ \t]+\w+)[ \t]*\r?\n?[ \t]*\{\s*\}[ \t]*\r?\n', "", text)
		text = re.sub(r"(\r?\n)(?:[ \t]*\r?\n){2,}", r"\1\1", text)
		text = re.sub(r"(\{[ \t]*\r?\n)(?:[ \t]*\r?\n)+", r"\1", text)
		text = re.sub(r"\n(?:[ \t]*\r?\n)+([ \t]*\})", r"\n\1", text)
		if text != was: write(f"{REPO}/{p}", text)


def macros():
	texts, gone = {p: read(f"{REPO}/{p}") for p in ours()}, []
	while True:
		count, before = collections.Counter(), len(gone)
		for t in texts.values(): count.update(re.findall(r"\w+", bare(t)))

		def cut(m):
			if count[m[1]] != 1 or KEPT_MACROS.match(m[1]): return m[0]
			gone.append(m[1])
			return ""
		for p, t in texts.items():
			if not mine(p): continue
			texts[p] = re.sub(r"(?m)^[ \t]*#[ \t]*define[ \t]+(\w+)(?:[^\n]*\\\r?\n)*[^\n]*\n", cut, t)
			if texts[p] != t: write(f"{REPO}/{p}", texts[p])
		if len(gone) == before: break
	if gone: print("macros:", " ".join(gone))


def empty_headers():
	"""Those that only include others, name classes or are included by nobody"""
	low, gone = {p.lower(): p for p in ours()}, []
	for p in ours():
		if not p.endswith((".h", ".inl")) or not mine(p): continue
		lines = "\n".join(l.strip() for l in bare(read(f"{REPO}/{p}")).split("\n") if l.strip())
		guard = re.match(r"#\s*ifndef\s+(\w+)\n#\s*define\s+\1\n(.*)#\s*endif$", lines, re.S)
		left = [l for l in (guard[2] if guard else lines).split("\n") if l and not re.match(r"#\s*pragma once", l)]
		include = re.compile(r'(?im)^[ \t]*#[ \t]*include[ \t]*["<](?:[^">]*[\\/])?' + re.escape(os.path.basename(p)) + r'[">][^\n]*\n')
		users = [q for q in ours() if q != p and include.search(read(f"{REPO}/{q}"))]
		if users and not all(re.match(r"#\s*include|(class|struct)\s+\w+\s*;$", l) for l in left): continue
		for q in users:
			text, more = read(f"{REPO}/{q}"), []
			end = "\r\n" if "\r\n" in text else "\n"
			for l in dict.fromkeys(left):
				m = re.match(r'#\s*include\s*"([^"]+)"', l)
				if m:
					named = m[1].replace("\\", "/")
					at = low.get(os.path.normpath(os.path.join(os.path.dirname(p), named)).lower())
					if os.path.basename(named).lower() in text.lower(): continue
					if at: l = '#include "' + os.path.relpath(at, os.path.dirname(q)) + '"'
					elif "/" not in named and os.path.dirname(p) != os.path.dirname(q): l = f'#include "{named}"'
				elif l in text: continue
				more.append(l)
			write(f"{REPO}/{q}", include.sub(lambda _: "".join(l + end for l in more), text))
		os.remove(f"{REPO}/{p}")
		gone.append(os.path.basename(p))
	if gone: print("headers:", " ".join(gone))
	there = {os.path.join(place, n).lower() for place, _, names in os.walk(REPO + "/src") for n in names}
	for folder in ("xrGame", "xrEngine"):
		for end in (".vcxproj", ".vcxproj.filters"):
			path = f"{REPO}/src/{folder}/{folder}{end}"

			def entry(m):
				at = os.path.normpath(os.path.join(os.path.dirname(path), m[2].replace("$(SolutionDir)", "../").replace("\\", "/"))).lower()
				return m[0] if at in there or "$" in m[2] else ""
			text = read(path)
			out = re.sub(r'[ \t]*<(ClInclude|ClCompile|None|Text) Include="([^"]+)"(?: ?/>|>.*?</\1>)\r?\n', entry, text, flags=re.S)
			if out != text: write(path, out)
	return gone


def cpp():
	while True:
		out = run(sys.executable, HERE + "/needed.py", "--cut", *FOLDERS, "--not", *NOT)
		print(out.rstrip(), flush=True)
		blank_lines()
		macros()
		gone = empty_headers()
		if out.splitlines()[-1] == "0 lines" and not gone: break


# ---- Rust

TOKEN = re.compile(r"""//[^\n]*|/\*.*?\*/|b?r#+".*?"#+|b?"(?:\\.|[^"\\])*"|b?'(?:\\.[^']*|[^\\'])'|[{};()\[\]]""", re.S)
VISIBLE = r"(?:pub(?:\([^)]*\))? )?"


def end_of(text, at, has_body):
	"""Behind the item that begins there"""
	depth = 0
	for m in TOKEN.finditer(text, at):
		if m[0] in ("(", "[", "{"): depth += 1
		elif m[0] in (")", "]", "}"):
			depth -= 1
			if has_body and m[0] == "}" and not depth: return m.end()
		elif m[0] == ";" and not depth: return m.end()
	return None


def without(text, at, has_body):
	end = end_of(text, at, has_body)
	if end is None: return text
	while at:
		line = text.rfind("\n", 0, max(at - 1, 0)) + 1
		if not text[line:at].strip().startswith(("#[", "///")): break
		at = line
	if text[end:end + 1] == "\n": end += 1
	if text[:at].endswith("\n\n") and (text[end:end + 1] == "\n" or re.match(r"\s*\}", text[end:])): at -= 1
	return text[:at] + text[end:]


def doors():
	"""Functions for C++ that nobody calls. rust/xr_rs/src/ffi.rs stays as it is."""
	word, count, home, gone = re.compile(r"\bxr_rs_\w+"), collections.Counter(), {}, 0
	named = set(word.findall(run("git", "grep", "-hoE", r"\bxr_rs_\w+", "--", "rust/xr_rs/oracle")))
	for p in ours(): named.update(word.findall(bare(read(f"{REPO}/{p}"))))
	files = [os.path.join(place, n) for place, _, names in os.walk(CRATE + "src") for n in names if n.endswith(".rs")]
	for path in files:
		with open(path) as f: text = f.read()
		count.update(word.findall(re.sub(r"//[^\n]*", "", text)))
		for n in re.findall(r"\bfn (xr_rs_\w+)", text): home[n] = path
	for n, path in home.items():
		if count[n] != 1 or n in named or path == CRATE + "src/ffi.rs" or os.path.basename(path).startswith("rig_"): continue
		if re.match("xr_rs_(plan|stalker_hands|looks)_", n): continue  # rigs that take old headers out of git name these
		with open(path) as f: text = f.read()
		m = re.search(r"(?m)^[ \t]*" + VISIBLE + r"(?:const )?(?:unsafe )?(?:extern \"[^\"]*\" )?fn " + n + r"\b", text)
		if not m: continue
		out = re.sub(r"(?m)^exports! \{\s*\}\n", "", without(text, m.start(), True))
		gone += text.count("\n") - out.count("\n")
		with open(path, "w") as f: f.write(out)
	print(gone, "lines of functions for C++", flush=True)


def warnings(words, code):
	"""[file, line, name, kind] that the compiler warns of, and names in errors"""
	lib = CRATE + "src/lib.rs"
	with open(lib) as f: text = f.read()
	with open(lib, "w") as f: f.write(re.sub(r"(?m)^pub mod ", "mod ", text) if code == "dead_code" else text)
	try: out = run("cargo", "rustc", "--lib", *words, "--message-format=json", "--", "--force-warn", code, cwd=CRATE)
	finally:
		with open(lib, "w") as f: f.write(text)
	found, missed = set(), set()
	for line in out.splitlines():
		m = json.loads(line).get("message")
		if not m: continue
		spans = [(s["file_name"], s["line_start"], s["text"][0]["text"][s["column_start"] - 1:s["column_end"] - 1]) for s in m["spans"] if s["is_primary"] and s["text"]]
		if m["level"] == "error": missed.update([*re.findall(r"`(?:[^`]*::)?(\w+)`", m["message"]), *(s[2] for s in spans)])
		elif (m.get("code") or {}).get("code") == code:
			kind = re.match(r"(?:multiple )?(\w+)", m["message"])[1].rstrip("s")
			found.update((*s, kind) for s in spans)
	return found, missed


def dead():
	keep = set()
	for folder in ("src/bin", "tests"):
		for name in os.listdir(CRATE + folder):
			if name.endswith(".rs"):
				with open(f"{CRATE}{folder}/{name}") as f: keep.update(re.findall(r"\w+", f.read()))
	run("git", "add", "-A")
	while True:
		(for_game, wrong), (for_tests, wrong_too) = warnings([*WINDOWS, "--profile=check"], "dead_code"), warnings(["--profile=test"], "dead_code")
		wrong |= wrong_too
		if wrong:
			if wrong <= keep: sys.exit("still wrong: " + " ".join(sorted(wrong)[:20]))
			keep |= wrong
			run("git", "checkout", "-q", "--", "rust/xr_rs/src")
			continue
		run("git", "add", "-A")
		files, gone = collections.defaultdict(list), 0
		for file, line, name, kind in for_game & for_tests:
			if file not in ("src/ffi.rs", "src/cpp.rs") and "/rig_" not in file and name not in keep: files[file].append((line, name, kind))
		for file, some in files.items():
			with open(CRATE + file) as f: text = was = f.read()
			for line, name, kind in sorted(some, reverse=True):
				at = [0, *(m.end() for m in re.finditer("\n", text))][line - 1]
				if kind in ("struct", "enum", "type", "trait", "union"):
					if not re.compile(r"\s*" + VISIBLE + kind + " " + name + r"\b").match(text, at): continue
					if len(re.findall(rf"\b{name}\b", text)) != 1 or len(run("grep", "-rlw", name, CRATE + "src").split()) != 1: continue
					text = without(text, at, True)
				elif kind in ("function", "method", "associated", "constant", "static"):
					m = re.compile(r"\s*" + VISIBLE + r"(?:const |static (?:mut )?)?(?:unsafe )?(?:extern \"[^\"]*\" )?(fn )?" + re.escape(name) + r"\b").match(text, at)
					if m: text = without(text, at, bool(m[1]))
			text = re.sub(r"(?m)^((?:unsafe )?impl(?:<[^>\n]*>)? [^\n{]*|exports!) \{\s*\}\n\n?", lambda m: m[0] if " for " in m[0] else "", text)
			gone += was.count("\n") - text.count("\n")
			if text != was:
				with open(CRATE + file, "w") as f: f.write(text)
		print(gone, "lines of dead Rust", flush=True)
		if not gone: break


def imports():
	both = warnings([*WINDOWS, "--profile=check"], "unused_imports")[0] & warnings(["--profile=check"], "unused_imports")[0] & warnings(["--profile=test"], "unused_imports")[0]
	files = collections.defaultdict(lambda: collections.defaultdict(set))
	for file, line, name, _ in both: files[file][line].add(name)
	for file, some in files.items():
		with open(CRATE + file) as f: lines = f.read().split("\n")
		for line, names in sorted(some.items(), reverse=True):
			text = lines[line - 1]
			group = re.match(r"(\s*" + VISIBLE + r"use [\w:]*)\{([^{}]*)\};$", text)
			if group:
				left = [w for w in (w.strip() for w in group[2].split(",")) if w and w not in names]
				text = group[1] + (left[0] if len(left) == 1 and left[0] != "self" else "{" + ", ".join(left) + "}") + ";" if left else None
			elif re.match(r"\s*" + VISIBLE + r"use [\w: ]+;$", text): text = None
			if text is None: del lines[line - 1]
			else: lines[line - 1] = text
		with open(CRATE + file, "w") as f: f.write("\n".join(lines))
	print(len(files), "files with unused imports")


if __name__ == "__main__":
	words = sys.argv[1:] or ["cpp", "rust"]
	if set(words) - {"cpp", "rust"}: sys.exit(__doc__)
	if "cpp" in words: cpp()
	if "rust" in words:
		doors()
		dead()
		imports()
	run("git", "add", "-A")
	print(run("git", "diff", "--cached", "--shortstat").strip())

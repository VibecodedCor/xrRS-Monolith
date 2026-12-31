#!/usr/bin/env python3
"""Takes members out of classes in headers that nobody calls. Needs what ./reached.py has read last.

    ./members.py xrEngine xrCore ...

A member goes if no object of any file has it or asks for it. Virtual ones stay, and so do constructors. Then all is compiled again and
again, and whatever somebody misses comes back, until there is no new error.
"""
import collections, json, os, re, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(HERE + "/../../../..")
CACHE = "/tmp/compile_check"
with open(os.path.join(CACHE, "reached.json")) as f: home, _, calls = json.load(f)
names = set(home) | {b for _, some in calls for b in some}
said = subprocess.run(["c++filt"], input="\n".join(n.split(":")[-1] for n in names), capture_output=True, text=True).stdout.splitlines()


def plain(text):
	"""Without what is in angle brackets and after the name"""
	while re.search(r"<[^<>]*>", text): text = re.sub(r"<[^<>]*>", "", text)
	return text.split("(")[0].split(" ")[-1]


used = {plain(t) for t in said}
used = {"::".join(u.split("::")[-2:]) for u in used}
read = lambda p: open(p, encoding="latin1", newline="").read()
sources = [os.path.join(a, f) for a, _, fs in os.walk(REPO + "/src") if "3rd party" not in a for f in fs if f.endswith((".h", ".cpp", ".inl"))]
virtual = {m for p in sources for m in re.findall(r"\bvirtual\b[^;{(]*?(\w+)\s*\(", read(p)) + re.findall(r"(\w+)\s*\([^;{]*\)[^;{(]*\boverride\b", read(p))}


def blank(text):
	"""The same length, but nothing in comments, texts and lines for the preprocessor"""
	return re.sub(r'//[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\\n])*"|^[ \t]*#(?:[^\n]*\\\r?\n)*[^\n]*', lambda m: re.sub(r"[^\n]", " ", m[0]) if m[0][0] != "#" and "#" not in m[0][:20].strip()[:1] else re.sub(r"[^\n]", ";", m[0]), text, flags=re.S | re.M)


def closing(text, at):
	depth = 0
	while at < len(text):
		depth += (text[at] == "{") - (text[at] == "}")
		at += 1
		if not depth: return at
	return at


def members(text):
	"""(class, name, from, to) of all functions of classes, and of their bodies outside"""
	bare = blank(text)
	for head in re.finditer(r"(?<![<,\w])(?<![<,] )\b(?:class|struct)\s+(?:\w+_API\s+)?(\w+)[^;{}()]*\{", bare):
		at = start = head.end()
		while at < len(bare) and bare[at] != "}":
			c = bare[at]
			if c == "{": at = closing(bare, at)
			elif c in ";:" and not (c == ":" and (bare[at + 1] == ":" or bare[at - 1] == ":" or "(" in bare[start:at])): at += 1
			else:
				at += 1
				continue
			piece = bare[start:at]
			if c == "{" and re.match(r"\s*;", bare[at:]): at = bare.index(";", at) + 1
			m = re.match(r"[^(={]*?(\w+)\s*\(", piece)
			if m and not re.search(r"\b(virtual|operator|friend|typedef|using|override|static_assert|enum|struct|class|union|alignas)\b|[=~]\s*\w*\s*\(|~", piece[:m.end()]) and piece[m.end():m.end() + 1] != "*" and re.match(r"\s*[\w:<>,*&\s]+[\s*&]\w+\s*\($", m[0].strip()):
				yield head[1], m[1], start, at
			start = at
	for m in re.finditer(r"^(?:template\s*<[^;{}]*?>\s*)?[\w:<>,*&\s]*?\b(\w+)(?:<\w+>)?::(\w+)\s*\([^;{}]*\)[^;{}()]*\{", bare, flags=re.M):
		yield m[1], m[2], m.start(), closing(bare, m.end() - 1)


back = {"ps_Size", "size", "do_exit", "error2string", "soft_fail", "error", "_initialize"}  # what somebody misses. These are for the Verified build
files = {p: read(p) for p in sources if p.endswith((".h", ".inl")) and os.path.relpath(p, REPO + "/src").split(os.sep)[0] in sys.argv[1:]}
while True:
	gone = collections.Counter()
	for path, text in files.items():
		out = [(a, b) for owner, name, a, b in members(text) if owner != name and f"{owner}::{name}" not in used and name not in virtual and name not in back and not re.match(r"[A-Z_0-9]+$", name)]
		for a, b in sorted(out, reverse=True):
			a += len(text[a:b]) - len(text[a:b].lstrip()) if "\n" not in text[a:b][:len(text[a:b]) - len(text[a:b].lstrip())] else 0
			b += len(re.match(r"[ \t]*;?[ \t]*(//[^\n]*)?", text[b:])[0])
			text = text[:a] + text[b:]
			gone[path] += 1
		with open(path, "w", encoding="latin1", newline="") as f: f.write(text)
	errors = subprocess.run([sys.executable, HERE + "/check.py", "--base", "HEAD", "xrEngine", "xrGame"], capture_output=True, text=True, cwd=HERE + "/..").stdout
	with open("/tmp/members.out", "w") as f: f.write(errors)
	missed = set(re.findall(r"(?:no member named|undeclared identifier|unknown type name|no matching (?:member )?function for call to|out-of-line definition of|no template named|has no member) '(\w+)'", errors)) - back
	print(sum(gone.values()), "out,", len(missed), "come back:", " ".join(sorted(missed))[:300], flush=True)
	if not missed: break
	back |= missed
for path, n in gone.items(): print(os.path.relpath(path, REPO), n)
print("\n".join(l for l in errors.replace("\r", "\n").split("\n") if "new errors" in l))

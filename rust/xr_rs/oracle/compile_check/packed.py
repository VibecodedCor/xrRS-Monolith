#!/usr/bin/env python3
"""Finds members that lie elsewhere in C++ than in Rust.

The engine packs its vectors to single bytes, so C++ puts one right behind a bool, where Rust leaves a gap. The size of the
struct can still be the same, so that a static_assert of sizeof says nothing. This reads the structs below src that
Rust shares (named XrRs..., or in a file xr_rs...) and reports each vector whose place is no multiple of 4. alignas(4) in front of the member repairs it.

    ./packed.py        ends with 1 if there is one"""
import glob, os, re, sys

ROOT = os.path.realpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../../.."))
ONLY_CPP = {"CenterResult"}
SMALL = {"bool": 1, "u8": 1, "s8": 1, "char": 1, "BYTE": 1, "Flags8": 1, "u16": 2, "s16": 2, "Flags16": 2}
PACKED = re.compile(r"(F|I|D)(vector[234]?|rect|matrix(33|43)?|plane[23]?|box[23]?|color|quaternion|sphere|obb|cylinder)$|_(vector[234]|rect)<\w+>$|Rvector$")


def structs(text):
	"""Name and members of each struct, with enums and functions taken out."""
	text = re.sub(r"//[^\n]*|/\*.*?\*/", "", text, flags=re.S)
	for m in re.finditer(r"\bstruct\s+(?:alignas\(\w+\)\s*)?(\w+)[^;{}()]*\{", text):
		depth, end = 1, m.end()
		while depth and end < len(text):
			depth += {"{": 1, "}": -1}.get(text[end], 0)
			end += 1
		body = re.sub(r"\benum\b[^;{]*\{[^}]*\}\s*;?", "", text[m.end():end - 1])
		yield m[1], re.sub(r"\)\s*(?:const)?\s*(?::[^{;]*)?\{[^{}]*(?:\{[^{}]*\}[^{}]*)*\}", ");", body)


def members(body):
	for part in re.sub(r"\{[^{}]*\}", "", body).split(";"):
		part = re.sub(r"\b(public|protected|private)\s*:|\b(mutable|const)\b", "", part).strip()
		m = re.match(r"(alignas\(\w+\)\s+)?([\w:]+(?:<\w+>)?)([\s*&]+)(.+)", part, re.S)
		if m and "(" not in m[4] and m[2] not in ("static", "typedef", "using", "friend", "struct", "union"):
			yield bool(m[1]), m[2], "*" in m[3] + m[4], re.sub(r"=\s*[^,]*", "", m[4])


def main():
	files = [f for f in glob.glob(ROOT + "/src/**/*", recursive=True) if f.endswith((".h", ".cpp", ".hpp"))]
	texts = {f: open(f, encoding="utf-8", errors="replace").read() for f in files}
	found = {}
	for f, text in texts.items():
		if "XrRs" in text or os.path.basename(f).startswith("xr_rs"):
			for name, body in structs(text): found.setdefault(name, (f, list(members(body))))
	# Structs that hold nothing but packed ones are packed themselves
	packed = lambda t: PACKED.match(t) or t in loose
	loose = set()
	while True:
		more = {n for n, (_, all) in found.items() if n not in loose and all and all_packed(all, packed)}
		if not more: break
		loose |= more
	bad = 0
	for name, (f, all) in sorted(found.items()):
		if name in ONLY_CPP or not name.startswith("XrRs") and not os.path.basename(f).startswith("xr_rs"): continue
		at = 0 # modulo 4
		for aligned, kind, pointer, names in all:
			count = 0
			for n in names.split(","):
				one = 1
				for k in re.findall(r"\[(\w+)\]", n): one *= int(k) if k.isdigit() else 4
				count += one
			if pointer or aligned: at = 0
			elif packed(kind):
				if at:
					bad += 1
					print(f"{os.path.relpath(f, ROOT)}: {name}: {kind} {names.strip()} is at an odd place")
			elif kind in SMALL: at = ((at + 1 & ~1 if SMALL[kind] == 2 else at) + SMALL[kind] * count) % 4
			else: at = 0
	print(f"{len(found)} structs, {bad} members at an odd place")
	return bad != 0


def all_packed(all, packed): return not any(pointer or not packed(kind) for _, kind, pointer, _ in all)


sys.exit(main())

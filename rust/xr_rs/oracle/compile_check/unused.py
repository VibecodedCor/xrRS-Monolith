"""Functions that headers have and no C++ names any more:  python3 unused.py [--cut] folder ...   (below src, such as xrGame)

It says which, and with --cut takes them out, again and again until nothing is left to find. Virtual functions stay, since their order counts, and so
do fields, macros and operators. What outside libraries name stays too. Afterwards:

- compile_check/check.py --changed, for what only looked unused
- names.py says which functions of Rust stand for a class (`for_cpp!`) that no header declares now. They can go, or become plain functions of Rust.
"""
import collections, os, re, subprocess, sys

REPO = os.path.realpath(__file__).split("/rust/xr_rs/")[0]
WORD = re.compile(r"\b[A-Za-z_]\w*\b")
BEFORE = r"(?:(?:template\s*<[^>]*>|extern|\"C\"|static|inline|IC|ICF|const|unsigned|struct|class|\w+_API|__forceinline|constexpr|__declspec\(\w+\)|__\w+call|friend)\s+)*"
FUNCTION = re.compile(r"^\s*" + BEFORE + r"[\w:<>,\*& ]*?[\w>\*&]\s*[\*& ]\s*([A-Za-z_]\w*)\s*\(")
NOT = re.compile(r"\bvirtual\b|^\s*#|\boperator\b|\btypedef\b|\boverride\b|~|^\s*(return|if|for|while|else|case|switch)\b")


def read(path):
	with open(path, encoding="latin-1", newline="") as f: return f.read()


def without_comments(text):
	return re.sub(r"//[^\n]*|/\*.*?\*/", lambda m: re.sub(r"[^\n]", " ", m[0]), text, flags=re.S)


def last_line(lines, i):
	"""Where the function that begins in line i ends, or None if that is not clear"""
	line = lines[i].rstrip()
	if line.endswith((";", "}")) and line.count("{") == line.count("}"): return i
	if not line.endswith((")", "const", "{")): return None
	depth, begun = 0, False
	for k in range(i, min(i + 60, len(lines))):
		if lines[k].strip().startswith("#"): return None
		depth += lines[k].count("{") - lines[k].count("}")
		begun |= "{" in lines[k]
		if not begun and k > i and lines[k].strip() and lines[k].strip()[0] not in "{:": return None
		if begun and depth == 0: return k
	return None


def cut(text, is_unused):
	"""The text without them, and their names"""
	end = "\r\n" if "\r\n" in text else "\n"
	raw, lines = text.split(end), without_comments(text).split(end)
	out, names, i = [], [], 0
	while i < len(lines):
		found = None if NOT.search(lines[i]) or lines[i].count("(") != lines[i].count(")") else FUNCTION.match(lines[i])
		last = last_line(lines, i) if found and is_unused(found[1]) and "=" not in lines[i][:found.start(1)] else None
		if last is None:
			out.append(raw[i])
			i += 1
			continue
		while out and re.match(r"^\s*template\s*<[^;{]*>\s*$", out[-1]): out.pop()
		names.append(found[1])
		i = last + 1
	return end.join(out), names


def main():
	os.chdir(REPO)
	wanted = tuple(f"src/{a}/" for a in sys.argv[1:] if a != "--cut")
	if not wanted: sys.exit(__doc__)
	ours = lambda p: "3rd party" not in p and p.endswith((".h", ".cpp", ".hpp", ".inl"))
	tracked = subprocess.check_output(["git", "ls-files", "src"], text=True).splitlines()
	texts = {p: read(p) for p in tracked if ours(p) and os.path.exists(p)}
	outside = subprocess.run(["grep", "-rhoE", r"\b[A-Za-z_][A-Za-z0-9_]*\b", "src/3rd party/lua-extensions", "src/3rd party/fast_dynamic_cast",
		"src/3rd party/fastdelegate"], capture_output=True, text=True, errors="replace")
	outside, gone, lines = set(outside.stdout.split()), collections.defaultdict(list), 0
	while True:
		count = collections.Counter()
		for text in texts.values(): count.update(WORD.findall(without_comments(text)))
		before = lines
		for path, text in texts.items():
			if path.startswith(wanted) and not path.endswith(".cpp"):
				texts[path], names = cut(text, lambda name: count[name] == 1 and name not in outside)
				gone[path] += names
				lines += text.count("\n") - texts[path].count("\n")
		if lines == before: break
	for path, names in gone.items():
		if names: print(f"{path}: {' '.join(names)}")
		if names and "--cut" in sys.argv:
			with open(path, "w", encoding="latin-1", newline="") as f: f.write(texts[path])
	print(f"{sum(map(len, gone.values()))} functions, {lines} lines")


main()

#!/usr/bin/env python3
"""Makes up mistakes for a file of Rust: one line of a mistakes.sh list for each.

    python3 mutants.py <file under src> <first line that has this text> [last line that has this text] [--texts] [--doors]

Leaves statements out, turns conditions around, swaps `&&` and `||`, and changes comparisons and whole numbers.
With --texts also the texts for C++, such as names of lines of a config. With --doors only leaves out what is asked of sounds,
particles and lights (src/handles.rs).
"""
import re, sys
from pathlib import Path

texts = "--texts" in sys.argv
if texts:
    sys.argv.remove("--texts")
doors = "--doors" in sys.argv
if doors:
    sys.argv.remove("--doors")
file, first = sys.argv[1:3]
last = sys.argv[3] if len(sys.argv) > 3 else None
lines = (Path(__file__).resolve().parent.parent / "src" / file).read_text().split("\n")
begin = next(i for i, l in enumerate(lines) if first in l)
end = next((i for i, l in enumerate(lines) if last and last in l and i > begin), len(lines))
quote = lambda s: re.sub(r"([\[\]*.^$/\\&])", r"\\\1", s)


def mistake(n, what, old, new):
    text = lines[n].strip().replace("|", "/")
    print(f"{file}|{n + 1}: {what}: {text}|{n + 1}s/{quote(old)}/{quote(new)}/".replace("||", "\x00").replace("\x00", "||"))


for n in range(begin, end):
    line = lines[n]
    code = line.split(" // ")[0]
    s = code.strip()
    if not s or s.startswith(("//", "#", "fn ", "pub ", "impl", "use ", "unsafe")):
        continue
    if doors:
        if re.fullmatch(r"[\w.]+\.(shine|paint|set_\w+|move_(to|by)|turn(_by)?|play(_at|_by)?|stop|fade|leave|mask)\(.*\);", s):
            mistake(n, "door left out", s, "")
        continue
    for text in set(re.findall(r'c"[^"]+"', code)) if texts else ():
        mistake(n, "other text", text, 'c"other' + text[2:])
    if re.fullmatch(r"(return )?(self|\*self|h|\(h)\b.*;", s) and not re.match(r"let ", s):
        if s.startswith("return "):
            mistake(n, "goes on", "return " + s[7:], s[7:])
        elif not (n + 1 < end and lines[n + 1].strip() == "return false;"):
            mistake(n, "left out", s, "")
        else:
            mistake(n, "left out", s, "")
    m = re.match(r"(\} else )?if (?!let)(.*) \{$", s)
    if m:
        mistake(n, "turned around", "if " + m[2] + " {", "if !(" + m[2] + ") {")
    for a, b in ((" && ", " || "), (" || ", " && ")):
        for k in range(code.count(a)):
            at = [i.start() for i in re.finditer(re.escape(a), code)][k]
            mistake(n, "other word", code[at:], b + code[at + 4:])
    for a, b in ((" < ", " <= "), (" <= ", " < "), (" > ", " >= "), (" == ", " != "), (" != ", " == ")):
        if a in code and not (m and code.count(a) == 1 and a in (" == ", " != ") and "&&" not in code and "||" not in code):
            mistake(n, "other comparison", a, b)
    m = re.match(r"([A-Z_:a-zA-Z |]+?)( if .*)? => (.*),$", s)
    if m and m[3] not in ("{}", "return false") and m[3].startswith("self."):
        mistake(n, "left out", "=> " + m[3], "=> {}")
    for a, b in ((", true)", ", false)"), (", false)", ", true)"), ("(true)", "(false)"), ("(false)", "(true)"), ("= true;", "= false;"), ("= false;", "= true;")):
        if a in code:
            mistake(n, "other answer", a, b)

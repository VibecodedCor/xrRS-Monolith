#!/usr/bin/env python3
"""Is there still everything that scripts used to have? See README.md."""
import argparse, collections, os, re, subprocess, sys, tempfile

import cpp

HERE = os.path.dirname(os.path.abspath(__file__))
CRATE = os.path.dirname(os.path.dirname(HERE))
ROOT = os.path.dirname(os.path.dirname(CRATE))
BEFORE = "8b49064a"  # the last version in which C++ offered everything
KINDS = {"function": "{owner}{dot}{name}", "class": "class {owner}", "constructor": "{owner}()", "method": "{owner}:{name}", "static": "{owner}.{name}",
         "property": "{owner}.{name}", "constant": "{owner}.{name}"}


def from_rust(problems):
    """What `src/scripts/roll.rs` is told"""
    with tempfile.TemporaryDirectory() as folder:
        path = f"{folder}/roll"
        run = subprocess.run(["cargo", "test", "--quiet", "--lib", "scripts::roll::roll"], cwd=CRATE, env={**os.environ, "XR_RS_ROLL": path}, capture_output=True, text=True)
        if run.returncode or not os.path.exists(path):
            sys.exit("scripts/roll.rs failed:\n" + "\n".join(line for line in (run.stdout + run.stderr).splitlines() if "warning" not in line)[-3000:])
        lines = [line.split("\t") for line in open(path).read().splitlines()]
    found = []
    for kind, owner, name, detail in lines:
        if owner.startswith("?"):
            problems.add(f"src/scripts/roll.rs: CLASSES does not say what scripts call {owner[1:]}")
        value = detail if kind == "class" else detail == "true" if kind == "property" else int(detail)
        found.append((kind, owner, name, value))
    return found


def offers_of_rust(problems, called):
    """Everything that offers has to be in roll.rs, and everything.rs or C++ has to call it. What only a rig calls is not built for Windows."""
    listed = set(re.findall(r"::(xr_rs_\w+)\(l\b", open(f"{CRATE}/src/scripts/roll.rs").read()))
    for folder in ("scripts", "attached"):
        for file in sorted(os.listdir(f"{CRATE}/src/{folder}")):
            text = open(f"{CRATE}/src/{folder}/{file}").read() if file.endswith(".rs") and file not in ("roll.rs", "everything.rs") else ""
            for m in re.finditer(r'(?<!cfg\(not\(windows\)\)\]\n#\[no_mangle\]\nunsafe )extern "C(?:-unwind)?" fn (xr_rs_\w+)\(\s*l: \*mut \w+.*?\n}\n', text, re.S):
                if re.search(r"\b(offer|offer_fields|offer_in|offer_to_all|begin)(::<[^;]*?>)?\(|Whole::<|::register\(", m[0]) and m[1] not in listed:
                    problems.add(f"src/scripts/roll.rs does not have {m[1]} of {file}")
    called = {*called, *re.findall(r"\b(xr_rs_\w+)\(l\b", open(f"{CRATE}/src/scripts/everything.rs").read())}
    for name in sorted(listed - {c.split("::")[-1] for c in called}):
        problems.add(f"{name} is never called: what it offers is missing in the game")


def table(found):
    """(kind, owner, name) -> the details of all that are called so"""
    all_of = collections.defaultdict(list)
    for kind, owner, name, detail in found:
        all_of[kind, owner, name].append(detail)
    return all_of


def title(key):
    kind, owner, name = key
    return KINDS[kind].format(owner=owner, name=name, dot="." * bool(owner))


def same_counts(before, now):
    """Whether functions with so many arguments can be the same. None is not known."""
    if len(before) != len(now):
        return False
    known, left = sorted(n for n in before if n is not None), list(now)
    if None not in now:
        for n in known:
            if n not in left:
                return False
            left.remove(n)
        return True
    return True


def number(value):
    try:
        return int(str(value).strip("()"), 0)
    except ValueError:
        return None


def compare(before, now):
    """-> {what: how it differs}"""
    out = {}
    for key in sorted(set(before) | set(now)):
        kind, a, b = key[0], before.get(key), now.get(key)
        if b is None:
            if kind == "constructor" and ("class", key[1], "") not in now or kind != "class" and key[1] and kind != "function" and ("class", key[1], "") not in now:
                continue  # its class is missing, which is said already
            out[title(key)] = "missing"
        elif a is None:
            if ("class", key[1], "") in before or kind in ("class", "function"):
                out[title(key)] = "new"
        elif kind == "class":
            if len(b) != len(a):
                out[title(key)] = f"offered {len(b)} times, before {len(a)}"
            elif a[0] != b[0]:
                out[title(key)] = f"derived from [{b[0]}], before from [{a[0]}]"
        elif kind == "property":
            if a[-1] != b[-1]:
                out[title(key)] = "can be written now" if b[-1] else "can only be read now"
        elif kind == "constant":
            x, y = (number(v[-1]) for v in (a, b))
            if x is not None and y is not None and x != y:
                out[title(key)] = f"is {y}, was {x}"
        elif not same_counts(a, b):
            say = lambda counts: ", ".join("?" if c is None else str(c) for c in sorted(counts, key=lambda c: -1 if c is None else c))
            out[title(key)] = f"takes {say(b)} arguments, before {say(a)}"
    return out


def meant():
    """The file `meant`: reasons as comments, below each what differs"""
    lines = [line.rstrip("\n") for line in open(f"{HERE}/meant")]
    return [line for line in lines if line and not line.startswith("#")]


def used_by_scripts(folders, before, now):
    """Names of classes and functions that scripts mention, which were there and are not any more"""
    words = set()
    for where, _, files in (step for folder in folders for step in os.walk(folder)):
        for file in files:
            if file.endswith((".script", ".lua")):
                text = re.sub(r"--.*", "", open(f"{where}/{file}", encoding="latin1").read())
                words.update(re.findall(r"[A-Za-z_]\w*", text))
    names = lambda found: {n for kind, owner, name in found for n in (owner.split(".")[-1], name) if n}
    return sorted((names(before) - names(now)) & words)


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--before", default=BEFORE, help="a commit, without what Rust offered then")
    args.add_argument("--scripts", nargs="*", default=[], help="folders with scripts of the game besides gamedata/scripts: do they mention what is missing?")
    args = args.parse_args()
    problems = set()
    old, _ = cpp.offered(ROOT, args.before)
    of_rust = from_rust(problems)
    new, reader = cpp.offered(ROOT, others=[name for kind, name, *_ in of_rust if kind == "class"])
    offers_of_rust(problems, reader.outside)
    before, now = table(old), table(new + of_rust)
    found = {f"{what}: {how}" for what, how in compare(before, now).items()}
    allowed = meant()
    fits = lambda line, rule: line == rule or rule.endswith("*") and line.startswith(rule[:-1])
    wrong = sorted(line for line in found if not any(fits(line, rule) for rule in allowed))
    gone = [rule for rule in allowed if not any(fits(line, rule) for line in found)]
    for line in sorted(problems) + wrong:
        print(line)
    for rule in gone:
        print(f"no longer so, take it out of `meant`: {rule}")
    mentioned = used_by_scripts([f"{ROOT}/gamedata/scripts", *args.scripts], before, now)
    if mentioned:
        print("gone, but scripts have these words:", ", ".join(mentioned))
    counts = collections.Counter(kind for kind, _, _ in now)
    print(f"{len(now)} names ({', '.join(f'{n} {kind}' for kind, n in counts.most_common())}): {len(found) - len(wrong)} differ on purpose, {len(wrong)} do not"
          + f", {len(problems)} cannot be told" * bool(problems))
    return bool(wrong or problems)


if __name__ == "__main__":
    sys.exit(main())

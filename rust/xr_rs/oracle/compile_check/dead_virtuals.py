"""Takes virtual functions out of all classes of objects at once, when Rust does what they did and nothing calls them any more.

    python3 dead_virtuals.py [--dry] [name ...]

Without names: those of NAMES. It cuts the function out of every class that is made from CObject (also through a template) and that says
`virtual` or `override`, and the body in the .cpp file. Whoever has a conflict because of it takes their own version of the file and runs
this once more. What is left of calls to them the compiler tells.
"""
import re
import sys
from pathlib import Path

SRC = Path(__file__).resolve().parents[4] / "src"
FOLDERS = ["xrEngine", "xrGame"]
NAMES = """renderable_Render renderable_RenderUI renderable_ShadowGenerate renderable_ShadowReceive renderable_Root renderable_ObjectID
GetHotness GetTransparency GetGlowing spatial_register spatial_unregister spatial_move shedule_Scale shedule_Update shedule_Needed shedule_Name
register_schedule AlwaysTheCrow net_Relevant net_Export net_Import net_SaveRelevant net_Save net_Relcase net_Destroy net_Spawn Load reload reinit
save load UpdateCL OnEvent Hit PHHit HitSignal SetHitInfo OnChangeVisual OnH_B_Chield OnH_A_Chield OnH_B_Independent OnH_A_Independent
On_LostEntity UsedAI_Locations can_validate_position_on_spawn use_parent_ai_locations destroy_anim_mov_ctrl spawn_supplies on_before_change_team
on_after_change_team get_new_local_point_on_mesh get_last_local_point_on_mesh Die activate_physic_shell setup_physic_shell on_activate_physic_shell
Ready ps_Element OnHUDDraw Center Radius BoundingBox""".split()
CLASS = re.compile(r"\b(?:class|struct)\s+(?:\w+_API\s+)?(\w+)(?:\s+final)?\s*(:[^:;{][^;{]*)?\{")


def after(text, at, opens, closes):
    """Behind the bracket that belongs to the one at `at`"""
    depth = 0
    while at < len(text):
        if text[at] == opens:
            depth += 1
        elif text[at] == closes:
            depth -= 1
            if not depth:
                return at + 1
        at += 1
    raise ValueError("a bracket without its other half")


def blank(text):
    """The same without comments and texts, as long as before"""
    empty = lambda m: re.sub(r"[^\n]", " ", m[0])
    return re.sub(r"//[^\n]*|/\*.*?\*/|\"(?:\\.|[^\"\\\n])*\"|'(?:\\.|[^'\\\n])'", empty, text, flags=re.S)


def classes(plain):
    for m in CLASS.finditer(plain):
        yield m[1], m[2] or "", m.end() - 1, after(plain, m.end() - 1, "{", "}")


def objects(plains):
    bases = {}
    for plain in plains:
        for name, base, *_ in classes(plain):
            bases.setdefault(name, set()).update(re.findall(r"\w+", base))
    templates = {m[1] for plain in plains for m in re.finditer(r"template\s*<[^;{]*?>\s*(?:class|struct)\s+(\w+)", plain)}
    known, grew = {"CObject"}, True
    while grew:
        new = {name for name, of in bases.items() if of & known}
        # The templates that such a class is made with
        new |= {base for name in new for base in bases[name] if base in templates}
        new -= known
        known |= new
        grew = bool(new)
    # and what these are made from besides, such as CInventoryItem
    beside = known
    while beside := {base for name in beside for base in bases.get(name, ()) if base in bases} - known:
        known |= beside
    return known


def cut(text, known, names):
    plain, gone = blank(text), []
    inside = [(name, a, b) for name, _, a, b in classes(plain)]
    named = "|".join(names)
    head = re.compile(r"^[ \t]*(?:[\w:<>,*&]+[ \t*&]+)*?(?:(\w+)::)?(%s)[ \t]*\(" % named, re.M)
    for m in head.finditer(plain):
        if gone and m.start() < gone[-1][1]:
            continue
        end = after(plain, m.end() - 1, "(", ")")
        tail = re.match(r"\s*(?:const\s*)?(?:override\s*)?(?:=\s*0\s*)?([;{])", plain[end:])
        if not tail or re.match(r"\s*(?:return|else|case|delete|new)\b", m[0]):
            continue
        if m[1]:
            if m[1] not in known or tail[1] != "{" or m[0][0] in " \t" or m[0].startswith(m[1]):
                continue
        else:
            around = [name for name, a, b in inside if a < m.start() < b]
            is_virtual = "virtual" in m[0] or "override" in tail[0]
            if not around or around[-1] not in known or not is_virtual:
                continue
        stop = end + tail.end()
        if tail[1] == "{":
            stop = after(plain, stop - 1, "{", "}")
        stop = re.compile(r";?[^\n]*\n?").match(plain, stop).end()
        gone.append((m.start(), stop))
    for a, b in reversed(gone):
        # comments that stand right before it
        while (line := re.search(r"(?:^|\n)([ \t]*//[^\n-]*\n)$", text[:a])) and not line[1].strip().startswith("// ----"):
            a -= len(line[1])
        text = text[:a] + text[b:]
    return re.sub(r"\n{3,}", "\n\n", text) if gone else text, len(gone)


def main():
    names = [a for a in sys.argv[1:] if not a.startswith("--")] or NAMES
    files = [p for f in FOLDERS for p in sorted((SRC / f).rglob("*")) if p.suffix in (".h", ".cpp") and "vs2022" not in p.parts]
    texts = {p: p.read_bytes().decode("utf-8-sig", "surrogateescape") for p in files}
    known = objects([blank(t) for t in texts.values()])
    for p, text in texts.items():
        crlf = "\r\n" in text
        new, count = cut(text.replace("\r\n", "\n"), known, names)
        if count:
            print(count, p.relative_to(SRC))
            if "--dry" not in sys.argv:
                bom = b"\xef\xbb\xbf" if p.read_bytes().startswith(b"\xef\xbb\xbf") else b""
                p.write_bytes(bom + (new.replace("\n", "\r\n") if crlf else new).encode("utf-8", "surrogateescape"))


if __name__ == "__main__":
    main()

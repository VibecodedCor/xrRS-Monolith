"""Reads out of the C++ what it offers to scripts through luabind: everything that `export_classes` reaches."""
import collections, os, re, subprocess

TOKEN = re.compile(r'"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\])*\'|[A-Za-z_]\w*|\d[\w.]*|::|->|\S')
OPENS = {"(": ")", "[": "]", "{": "}"}
FROM_RUST = re.compile(r"xr_rs_\w+")
# Headers with macros that registrations are written with. Other headers are left out of what the compiler prepares.
MACROS = ["src/build_config_defines.h", "src/xrServerEntities/script_export_macroses.h", "src/xrServerEntities/xrServer_script_macroses.h",
          "src/xrGame/memory_space.h", "src/xrGame/mixed_delegate.h"]
PREFIX = re.compile(r"(::\s*)?\bluabind\s*::")
# The second row is what `scripts/everything.rs` calls back.
ROOTS = ["export_classes", "CObjectFactory::register_script",
         "xr_rs_script_level_classes"]


class Unreadable(Exception):
    pass


class Source:
    """The files of a commit, or those of the working tree"""

    def __init__(self, root, commit=None):
        self.root, self.commit = root, commit

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.root, capture_output=True, check=True).stdout.decode("latin1")

    def files(self, pattern):
        """Those with a line that fits"""
        where = ["-lE", pattern, self.commit] if self.commit else ["--untracked", "-lE", pattern]
        found = self.git("grep", *where, "--", "src/xrGame", "src/xrServerEntities").splitlines()
        return [f.split(":", 1)[1] if self.commit else f for f in found]

    def lines(self, pattern, files=""):
        """The lines that fit, of all files"""
        where = ["-hE", pattern, self.commit] if self.commit else ["--untracked", "-hE", pattern]
        folders = ("src/xrGame", "src/xrServerEntities", "src/xrPhysics", "src/xrEngine", "src/xrCore")
        return self.git("grep", *where, "--", *(f"{folder}/{files}" for folder in folders)).splitlines()

    def read_all(self, paths):
        if not self.commit:
            return {p: open(f"{self.root}/{p}", encoding="latin1").read().replace("\r\n", "\n") for p in paths if os.path.exists(f"{self.root}/{p}")}
        asked = "".join(f"{self.commit}:{p}\n" for p in paths).encode()
        out = subprocess.run(["git", "cat-file", "--batch"], cwd=self.root, input=asked, capture_output=True, check=True).stdout
        texts, at = {}, 0
        for path in paths:
            end = out.index(b"\n", at)
            head = out[at:end].split()
            at = end + 1
            if head[-1] == b"missing":
                continue
            size = int(head[2])
            texts[path] = out[at:at + size].decode("latin1").replace("\r\n", "\n")
            at += size + 1
        return texts


def prepare(texts, macros, wanted):
    """Macros and conditions done by the compiler's preprocessor, with only the headers in MACROS"""
    quiet = lambda text: re.sub(r"^[ \t]*#[ \t]*(include|pragma|error|import|line)\b.*$", "", text, flags=re.M)
    head = "".join(quiet(macros[p]) + "\n" for p in MACROS if p in macros)
    only_macros = "".join(m[0] + "\n" for m in re.finditer(r"^[ \t]*#(?:.*\\\n)*.*$", head, re.M))
    forget = lambda text: "".join(f"#undef {name}\n" for name in re.findall(r"^[ \t]*#[ \t]*define[ \t]+(\w+)", text, re.M))
    whole = "".join(f"\n#pragma file {p}\n{only_macros}{quiet(texts[p])}\n{forget(texts[p])}" for p in wanted)
    out = subprocess.run(["cpp", "-P", "-w", "-undef", "-D_WIN64", "-DWIN32", "-DNDEBUG", "-DXRGAME_EXPORTS", "-x", "c++", "-"], input=whole.encode("latin1"), capture_output=True)
    # Microsoft's compiler lets strings be pasted with ##
    errors = [e for e in out.stderr.decode().splitlines() if " error: " in e and not e.endswith("does not give a valid preprocessing token")]
    if errors:
        raise Unreadable("\n".join(errors[:20]))
    parts = re.split(r"^#pragma file (.*)$", out.stdout.decode("latin1"), flags=re.M)
    return dict(zip(parts[1::2], parts[2::2]))


def matching(tokens):
    """For each bracket the place of the other one"""
    pairs, open_ones = {}, []
    for i, t in enumerate(tokens):
        if t in OPENS:
            open_ones.append(i)
        elif t in ")]}" and open_ones:
            j = open_ones.pop()
            if OPENS[tokens[j]] != t:
                raise Unreadable(f"brackets near {' '.join(tokens[max(0, i - 12):i + 3])}")
            pairs[i], pairs[j] = j, i
    return pairs


def angle(tokens, i):
    """The end of the template arguments that begin at `i`"""
    depth = 0
    while True:
        depth += {"<": 1, ">": -1}.get(tokens[i], 0)
        if not depth:
            return i
        i += 1


def split(tokens):
    """At the commas that are in no bracket"""
    parts, depth = [[]], 0
    for t in tokens:
        depth += {"<": 1, "(": 1, "[": 1, "{": 1, ">": -1, ")": -1, "]": -1, "}": -1}.get(t, 0)
        if t == "," and not depth:
            parts.append([])
        else:
            parts[-1].append(t)
    return [p for p in parts if p]


def spell(tokens):
    text = ""
    for t in tokens:
        if t in ("const", "class", "struct", "typename"):
            continue
        text += " " * bool(text and re.match(r"\w", t) and re.match(r"\w", text[-1])) + t
    return text


class Reader:
    def __init__(self):
        self.functions = collections.defaultdict(list)  # short name -> (tokens of the arguments, body, file)
        self.types = {}
        self.shortened = {}
        self.declared = collections.defaultdict(set)  # name -> how many arguments headers give functions of that name
        self.whole_names = collections.defaultdict(set)  # (last name, file) -> with the namespace or class
        self.templates = {}  # function -> its parameters
        self.classes = {}  # type -> name
        self.found = []  # (kind, owner, name, detail), an owner is a type until the end
        self.outside = set()  # functions of Rust that are called

    def collect(self, text, path):
        text = PREFIX.sub("", text)
        for name, meaning in self.shortened.items():  # typedef luabind::class_<...> export_class
            text = re.sub(rf"\b{name}\b", meaning, text)
        tokens = TOKEN.findall(text)
        pairs = matching(tokens)
        self.blocks(tokens, pairs, 0, len(tokens), path, [])

    def blocks(self, tokens, pairs, i, end, path, inside):
        while i < end:
            if tokens[i] != "{":
                i += 1
                continue
            close, j = pairs[i], i - 1
            while j >= 0 and tokens[j] in ("const", "noexcept", "override"):
                j -= 1
            before = tokens[max(0, j - 40):j + 1]
            cut = max((k for k, t in enumerate(before) if t in ";{}"), default=-1)
            before = before[cut + 1:]
            head = next((t for t in before if t in ("namespace", "class", "struct", "extern", "enum", "union")), None)
            if tokens[j] == ")":
                begin, args = pairs[j], None
                if ":" in before:  # a constructor with what it sets first
                    i = close + 1
                    continue
                k = begin - 1
                name = [tokens[k]]
                while k > 1 and (tokens[k - 1] == "::"):
                    k -= 2
                    last = k
                    if tokens[k] == ">":
                        depth = 0
                        while True:
                            depth += {">": 1, "<": -1}.get(tokens[k], 0)
                            k -= 1
                            if not depth:
                                break
                    name.insert(0, spell(tokens[k:last + 1]))
                name = (inside + name)[-2:]
                self.whole_names[name[-1], path].add("::".join(name))
                self.functions["::".join(name)].append((tokens[begin + 1:j], tokens[i:close + 1], path))
                if before[0] == "template" and len(name) == 1:
                    self.templates[name[0]] = [p[-1] for p in split(before[2:angle(before, 1)])]
            elif head in ("namespace", "class", "struct", "extern"):
                k = before.index(head) + 1
                named = head != "extern" and k < len(before) and re.match(r"[A-Za-z_]", before[k]) and before[k] != "luabind"
                self.blocks(tokens, pairs, i + 1, close, path, inside + before[k:k + 1] * bool(named))
            i = close + 1

    def real(self, name):
        for _ in range(8):
            if name not in self.types:
                break
            name = self.types[name]
        return name

    def look_up(self, name):
        if name in self.functions:
            return name
        owner, _, last = name.rpartition("::")
        if not owner:
            return name
        for _ in range(8):  # by one of its names
            for name in (f"{owner}::{last}", "::".join(f"{owner}::{last}".split("::")[-2:])):
                if name in self.functions:
                    return name
            if owner not in self.types:
                break
            owner = self.types[owner]
        return name

    def read(self, roots):
        """What is reached from there"""
        todo, seen = list(roots), set()
        while todo:
            name = self.look_up(todo.pop())
            if name in seen or name not in self.functions:
                if name.startswith("xr_rs_"):
                    self.outside.add(name)
                continue
            seen.add(name)
            for args, body, path in self.functions[name]:
                if self.is_pattern(name):
                    continue
                try:
                    self.items(body, matching(body), 0, len(body), "", self.passed(args), path, {})
                except (Unreadable, IndexError) as e:
                    raise Unreadable(f"{path}, {name}: {e}")
                for i, t in enumerate(body):
                    if i + 1 < len(body) and body[i + 1] in ("(", "<") or t.startswith("xr_rs_"):
                        todo.append(f"{body[i - 2]}::{t}" if body[i - 1] == "::" else t)
                        todo.extend(self.whole_names.get((t, path), ()) if body[i - 1] != "::" else [t])
        self.seen = seen

    def is_pattern(self, name):
        """Whether it registers classes whose names it is given"""
        for args, body, _ in self.functions.get(name, []):
            given = {a[-1] for a in split(args)}
            for i, t in enumerate(body):
                if t == "class_" and body[i + 1] == "<":
                    close = angle(body, i + 1)
                    if body[close + 1] == "(" and body[close + 2] in given:
                        return True
        return False

    def filled_in(self, name, types, given, path):
        """offer<CTorch, CGameObject>(L, "CTorch"): the function with that put in"""
        for args, body, where in self.functions[name]:
            if where != path:
                continue
            put = {a[-1]: g for a, g in zip(split(args), given) if g[0][0] == '"'}
            put.update(zip(self.templates.get(name, []), types))
            body = [x for t in body for x in put.get(t, [t])]
            for i, t in enumerate(body):
                if t == "typedef":
                    end = body.index(";", i)
                    put[body[end - 1]] = body[i + 1:end - 1]
                    body[i:end] = ["_"] * (end - i)
            body = [x for t in body for x in put.get(t, [t]) if t != "typename"]
            self.items(body, matching(body), 0, len(body), "", None, path, {})

    def passed(self, args):
        for i, t in enumerate(args):
            if t == "class_" and i + 1 < len(args) and args[i + 1] == "<":
                return self.first(args[i + 2:angle(args, i + 1)])
        return None

    def first(self, args):
        return spell(split(args)[0])

    def note(self, kind, owner, name, detail=""):
        self.found.append((kind, owner, name, detail))

    def count(self, what, path, policies):
        """How many arguments a function has, or None if it does not say"""
        if any("pure_out_value" in p for p in policies):
            return None
        # A cast: (bool (X::*)(u16) const)(&X::f)
        if what[0] == "(":
            pairs = matching(what)
            inner = what[1:pairs[0]]
            star = next((i for i, t in enumerate(inner) if t == "*" and i and inner[i - 1] in ("(", "::") and inner[i + 1] == ")"), None)
            if star is None:
                return self.count(inner, path, []) if len(inner) and pairs[0] == len(what) - 1 else None
            args = split(inner[star + 3:matching(inner)[star + 2]])
            return self.real_count(args) + (inner[star - 1] == "::")
        if len(what) > 2 and what[1] == "(" and matching(what)[1] == len(what) - 1:  # SAFE_WRAP(&X::f)
            return self.count(what[2:-1], path, [])
        if "[" in what[:2] and "(" in what:
            i = what.index("(")
            return self.real_count(split(what[i + 1:matching(what)[i]]))
        name = [t for t in what if t != "&"]
        # A function of the same file; one of a class says it only in a header
        if len(name) <= 2 and name[-1] in self.functions:
            here = {self.real_count(split(a)) for a, _, p in self.functions[name[-1]] if p == path}
            return here.pop() if len(here) == 1 else None
        # One of a class, if all headers agree on it
        if len(name) >= 3 and name[-2] == "::" and len(self.declared[name[-1]]) == 1 and None not in self.declared[name[-1]]:
            return next(iter(self.declared[name[-1]]))
        return None

    def declaration(self, line):
        tokens = TOKEN.findall(line.split("//")[0])
        if "(" not in tokens or tokens[0] in ("return", "if", "else", "#"):
            return
        i = tokens.index("(")
        try:
            close = matching(tokens)[i]
        except (KeyError, Unreadable):
            close = None  # goes on in the next line
        self.declared[tokens[i - 1]].add(None if close is None else self.real_count(split(tokens[i + 1:close])) + ("static" not in tokens[:i]))

    @staticmethod
    def real_count(args):
        return sum(1 for a in args if a != ["void"] and "lua_State" not in a)

    def items(self, t, pairs, i, end, space, mine, path, names):
        while i < end:
            if t[i] == "module" and t[i + 1] == "(":
                args = split(t[i + 2:pairs[i + 1]])
                inside = args[1][0].strip('"') if len(args) > 1 else space
                i = pairs[i + 1] + 1
                if t[i] == "[":
                    self.items(t, pairs, i + 1, pairs[i], inside, mine, path, names)
                    i = pairs[i] + 1
            elif t[i] == "namespace_" and t[i + 1] == "(":
                inside = f"{space}.{t[i + 2].strip(chr(34))}".strip(".")
                i = pairs[i + 1] + 1
                if t[i] != "[":
                    raise Unreadable("namespace_ without [")
                self.items(t, pairs, i + 1, pairs[i], inside, mine, path, names)
                i = pairs[i] + 1
            elif t[i] == "def" and t[i + 1] == "(" and t[i - 1] != ".":
                args = split(t[i + 2:pairs[i + 1]])
                if args[0][0][0] != '"':
                    raise Unreadable(f"def without a name: {args[0]}")
                self.note("function", space, args[0][0][1:-1], self.count(args[1], path, args[2:]))
                i = pairs[i + 1] + 1
            elif t[i] == "class_" and t[i + 1] == "<":
                close = angle(t, i + 1)
                args = [spell(a) for a in split(t[i + 2:close])]
                i = close + 1
                variable = None
                if re.match(r"[A-Za-z_]", t[i]):
                    variable, i = t[i], i + 1
                    names[variable] = args[0]
                    mine = mine or args[0]
                if t[i] == "(" and t[i + 1][0] == '"':
                    self.note("class", args[0], space, (t[i + 1][1:-1], args[1:]))
                    i = self.chain(t, pairs, pairs[i] + 1, args[0], path)
            elif self.is_pattern(t[i]) and t[i + 1] in ("<", "("):
                name, types, i = t[i], [], i + 1
                if t[i] == "<":
                    close = angle(t, i)
                    types, i = split(t[i + 1:close]), close + 1
                self.filled_in(name, types, split(t[i + 1:pairs[i]]), path)
                i = pairs[i] + 1
            elif t[i] == "." and t[i + 1] in ("def", "def_readonly", "def_readwrite", "property", "enum_") and t[i + 2] == "(":
                whose = (t[i - 1] == ")" and self.passed(t[pairs[i - 1]:i])) or mine  # f(class_<X>("x")).def(...)
                if not whose:
                    raise Unreadable(f"nobody knows whose: {' '.join(t[i:i + 8])}")
                i = self.chain(t, pairs, i, whose, path)
            else:
                i += 1

    def chain(self, t, pairs, i, owner, path):
        """What follows a class: .def(..).property(..).enum_("..")[..]"""
        while i < len(t) and t[i] == ".":
            what = t[i + 1]
            if what == "scope":  # .scope()[def(..), ..]
                i = pairs[i + 2] + 1
                for one in split(t[i + 1:pairs[i]]):
                    if one[0] != "def":
                        raise Unreadable(f"in a scope: {one[:6]}")
                    args = split(one[2:-1])
                    self.note("static", owner, args[0][0][1:-1], self.count(args[1], path, args[2:]))
                i = pairs[i] + 1
                continue
            args = split(t[i + 3:pairs[i + 2]])
            i = pairs[i + 2] + 1
            if what == "def" and args[0][0] == "constructor":
                inner = args[0][2:angle(args[0], 1)]
                self.note("constructor", owner, "", len(split(inner)))
            elif what == "def" and args[0][0][0] == '"':
                self.note("method", owner, args[0][0][1:-1], self.count(args[1], path, args[2:]))
            elif what == "def":
                text = spell(args[0])
                operator = next((o for s, o in (("==", "__eq"), ("<=", "__le"), (">=", "__le"), ("<", "__lt"), (">", "__lt"), ("+", "__add"), ("-", "__sub"), ("*", "__mul"), ("/", "__div"),
                                                ("tostring", "__tostring")) if s in text), None)
                if not operator:
                    raise Unreadable(f"an operator: {text}")
                self.note("method", owner, operator, 1 if operator == "__tostring" else 2)
            elif what in ("def_readonly", "def_readwrite"):
                self.note("property", owner, args[0][0][1:-1], what == "def_readwrite")
            elif what == "property":
                self.note("property", owner, args[0][0][1:-1], len(args) > 2 and "policy" not in spell(args[2]) and "return_" not in spell(args[2]))
            elif what == "enum_":
                if t[i] != "[":
                    raise Unreadable("enum_ without [")
                for one in split(t[i + 1:pairs[i]]):
                    if one[0] != "value":
                        raise Unreadable(f"not a value: {one[:6]}")
                    name, value = split(one[2:-1])
                    if name[0][0] != '"':
                        continue  # out of configs, or see `clsids`
                    self.note("constant", owner, name[0][1:-1], spell(value))
                i = pairs[i] + 1
            else:
                raise Unreadable(f"what is .{what}?")
        return i


def offered(root, commit=None, others=()):
    """-> [(kind, owner, name, detail)], functions of Rust that it calls"""
    source = Source(root, commit)
    wanted = source.files(r"class_<|module\(|script_register|register_classes|script_offer|xr_rs_script|xr_rs_\w+\(L|luabind::def|lua_State ?\*")
    texts = source.read_all(sorted(set(wanted) | set(MACROS)))
    reader = Reader()
    for line in source.lines(r"^\s*typedef\s+[A-Za-z_:<> ,0-9*]+;"):
        meaning, name = PREFIX.sub("", line.split(";")[0].strip()[7:]).strip().rsplit(None, 1)
        if re.match(r"class_\s*<", meaning):
            if reader.shortened.setdefault(name, meaning) != meaning:
                raise Unreadable(f"{name} is two classes")
        else:
            reader.types.setdefault(name, spell(TOKEN.findall(meaning)))
    for line in source.lines(r"^[[:space:]]*[A-Za-z_][A-Za-z_0-9:<>*&, ]*[ \t*&][A-Za-z_0-9]+[ \t]*\(", "*.h"):
        reader.declaration(line)
    prepared = prepare(texts, texts, [p for p in wanted if p not in MACROS])
    for path, text in prepared.items():
        try:
            reader.collect(text, path)
        except Unreadable as e:
            if re.search(r"class_\s*<|module\s*\(", text):
                raise Unreadable(f"{path}: {e}")
    reader.read(ROOTS)
    return finish(reader, others) + clsids(reader), reader


def clsids(reader):
    """The classes that objects can be made of, as long as C++ had the list: add<CScope>(CLSID_SCOPE, "wpn_scope")"""
    bodies = [body for _, body, _ in reader.functions.get("CObjectFactory::register_classes", [])]
    text = " ".join(t for body in bodies for t in body).split("return ;")[0]  # behind it is what only servers without scripts had
    return [("constant", "clsid", name, "") for name in re.findall(r'\badd [^;]*?, "(\w+)" (?:\) )+;', text)]


def finish(reader, others):
    names = {name: name for name in others}  # of Rust, which C++ can derive from
    for kind, owner, space, detail in reader.found:
        if kind == "class":
            names[reader.real(owner)] = f"{space}.{detail[0]}".strip(".")
    out = []
    for kind, owner, name, detail in reader.found:
        if kind == "function":
            out.append((kind, owner, name, detail))
            continue
        if reader.real(owner) not in names:
            raise Unreadable(f"{owner} has no name for scripts, but {kind} {name}")
        whole = names[reader.real(owner)]
        if kind == "class":
            bases = [b for a in detail[1] for b in (split(TOKEN.findall(a[a.index("<") + 1:-1])) if a.startswith("bases<") else [TOKEN.findall(a)])]
            out.append((kind, whole, "", " ".join(sorted(names[b] for b in (reader.real(spell(b)) for b in bases) if b in names))))
        else:
            out.append((kind, whole, name, detail))
    return out

//! The engine's XML files: reads the text into a tree of nodes that [`super::xml_files`] and its
//! callers walk. The nodes, their attributes and all their texts lie in three blocks that Rust owns.
//!
//! It reads the way TinyXML 2.5.3 by Lee Thomason did, which the engine had until here, down to its messages
//! about mistakes (none of its code is left). What a reader of XML would not expect:
//! * an unknown `&name;` loses its `&`;
//! * white space in a text becomes one space, but in a value of an attribute it stays;
//! * in a file that says it is UTF-8, the bytes of a character stay together, even if one of them looks
//!   like a `<`: many files are in the Windows code page and say otherwise;
//! * text behind the last tag of the file ends the reading, without an error;
//! * the same attribute twice, or a declaration without an end, stops the reading. That is a mistake only
//!   inside of another tag;
//! * after a mistake the tree has what came before it.
//!
//! TinyXML read past the end of a file that ends within a comment, a CDATA, or a value in quotes. Here the
//! text just ends there.

use core::ffi::{c_char, CStr};
use core::ptr;

/// A node of an XML file
#[repr(C)]
pub struct Node {
    pub value: *const c_char,
    pub first_child: *const Node,
    pub next: *const Node,
    pub attributes: *const Attribute,
    pub attribute_count: u32,
    pub kind: Kind,
}
/// One of its attributes
#[repr(C)]
pub struct Attribute {
    pub name: *const c_char,
    pub value: *const c_char,
}
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Element,
    /// CDATA too.
    Text,
    /// A comment, `<!DOCTYPE ...>`, or a declaration, whose value is empty. They count when somebody counts
    /// all nodes, and are found by their value like the others.
    Other,
}

/// What was read from one text. The pointers in it lead into its own three blocks.
pub struct Tree {
    nodes: Vec<Node>,
    attributes: Vec<Attribute>,
    /// Each ends with a zero. It begins with an empty one.
    strings: Vec<u8>,
    last: usize,
}

const ELEMENT: &CStr = c"Error parsing Element.";
const ELEMENT_NAME: &CStr = c"Failed to read Element name";
const ELEMENT_VALUE: &CStr = c"Error reading Element value.";
const ATTRIBUTES: &CStr = c"Error reading Attributes.";
const EMPTY_TAG: &CStr = c"Error: empty tag.";
const END_TAG: &CStr = c"Error reading end tag.";
const EMPTY: &CStr = c"Error document empty.";

/// The reading ends here: with a mistake, or with [`None`] if that is one only inside of a tag.
type Stop = Option<&'static CStr>;

impl Tree {
    /// The first node at the top, or null.
    pub fn first(&self) -> *const Node {
        if self.nodes.is_empty() { ptr::null() } else { self.nodes.as_ptr() }
    }

    /// Puts the nodes at the top of `other` behind those of this one. `other` has to live as long.
    pub fn followed_by(&mut self, other: &Tree) {
        let first = other.first();
        if let Some(last) = self.nodes.get_mut(self.last) {
            last.next = first;
        }
    }
}

struct Reader<'a> {
    s: &'a [u8],
    /// At most `s.len()`.
    at: usize,
    /// `isspace` of the C runtime for each byte.
    space: &'a [bool; 256],
    utf8: bool,
    // Until the end, the pointers in nodes and attributes are places: in the strings, or of a node plus one.
    tree: Tree,
}

struct Open<'a> {
    name: &'a [u8],
    node: usize,
    /// Its last child plus one, or 0
    last: usize,
}

/// Names begin with a letter or `_`. All bytes above ASCII count as letters.
fn starts_name(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c >= 127
}
fn in_name(c: u8) -> bool {
    starts_name(c) || c.is_ascii_digit() || matches!(c, b'-' | b'.' | b':')
}

/// Bytes of a character in UTF-8, by the first. What cannot be a first byte is a character of its own.
fn utf8_len(c: u8) -> usize {
    match c {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 1,
    }
}

fn starts_with_any_case(s: &[u8], what: &[u8]) -> bool {
    s.get(..what.len()).is_some_and(|s| s.eq_ignore_ascii_case(what))
}

/// The number of `&#...;` from its digits. Like TinyXML it looks at them from the end, up to an `x` or `#`.
fn number(digits: &[u8], start: u8, base: u32) -> Option<u32> {
    let (mut sum, mut mult) = (0u32, 1u32);
    for &c in digits.iter().rev().take_while(|&&c| c != start) {
        sum = sum.wrapping_add(mult.wrapping_mul((c as char).to_digit(base)?));
        mult = mult.wrapping_mul(base);
    }
    Some(sum)
}

fn push_utf8(to: &mut Vec<u8>, c: u32) {
    let tail = |shift: u32| 0x80 | (c >> shift & 0x3f) as u8;
    match c {
        0..=0x7f => to.push(c as u8),
        0x80..=0x7ff => to.extend([0xc0 | (c >> 6) as u8, tail(0)]),
        0x800..=0xffff => to.extend([0xe0 | (c >> 12) as u8, tail(6), tail(0)]),
        0x1_0000..=0x1f_ffff => to.extend([0xf0 | (c >> 18) as u8, tail(12), tail(6), tail(0)]),
        _ => {}
    }
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }

    fn is_space(&self, c: u8) -> bool {
        self.space[c as usize] || c == b'\n' || c == b'\r'
    }

    fn skip_space(&mut self) {
        while let Some(c) = self.peek() {
            // three characters that mark UTF-8 or are none
            if c == 0xef && self.utf8 && matches!(self.s.get(self.at + 1..self.at + 3), Some([0xbb, 0xbf] | [0xbf, 0xbe | 0xbf])) {
                self.at += 3;
            } else if self.is_space(c) {
                self.at += 1;
            } else {
                break;
            }
        }
    }

    fn node(&mut self, open: &mut [Open], kind: Kind) -> usize {
        let i = self.tree.nodes.len();
        self.tree.nodes.push(Node { value: ptr::null(), first_child: ptr::null(), next: ptr::null(), attributes: ptr::null(), attribute_count: 0, kind });
        match open.last_mut() {
            Some(parent) => {
                match parent.last {
                    0 => self.tree.nodes[parent.node].first_child = (i + 1) as _,
                    last => self.tree.nodes[last - 1].next = (i + 1) as _,
                }
                parent.last = i + 1;
            }
            None => {
                if i > 0 {
                    self.tree.nodes[self.tree.last].next = (i + 1) as _;
                }
                self.tree.last = i;
            }
        }
        i
    }

    fn string(&mut self, s: &[u8]) -> *const c_char {
        if s.is_empty() {
            return ptr::null();
        }
        let start = self.tree.strings.len();
        self.tree.strings.extend_from_slice(s);
        self.tree.strings.push(0);
        start as _
    }

    fn name(&mut self) -> Option<&'a [u8]> {
        let rest = &self.s[self.at..];
        if !starts_name(*rest.first()?) {
            return None;
        }
        let len = rest.iter().position(|&c| !in_name(c)).unwrap_or(rest.len());
        self.at += len;
        Some(&rest[..len])
    }

    /// What is before `end` or the end of the file, and goes on behind it.
    fn until(&mut self, end: &[u8]) -> &'a [u8] {
        let rest = &self.s[self.at..];
        let mut from = 0;
        while let Some(n) = rest[from..].iter().position(|&c| c == end[0]) {
            from += n;
            if rest[from..].starts_with(end) {
                self.at += from + end.len();
                return &rest[..from];
            }
            from += 1;
        }
        self.at = self.s.len();
        rest
    }

    /// The character at `at` that is not a plain one: adds it to the strings.
    fn special(&mut self) -> Result<(), Stop> {
        let rest = &self.s[self.at..];
        let to = &mut self.tree.strings;
        if rest[0] != b'&' {
            let len = if self.utf8 { utf8_len(rest[0]) } else { 1 }.min(rest.len());
            to.extend_from_slice(&rest[..len]);
            self.at += len;
            return Ok(());
        }
        if rest.get(1) == Some(&b'#') && rest.len() > 2 {
            let (digits, start, base) = if rest[2] == b'x' { (3, b'x', 16) } else { (2, b'#', 10) };
            let end = digits + rest[digits..].iter().position(|&c| c == b';').ok_or(None)?;
            let c = number(&rest[digits..end], start, base).ok_or(None)?;
            if self.utf8 {
                push_utf8(to, c);
            } else {
                to.push(c as u8);
            }
            self.at += end + 1;
            return Ok(());
        }
        let known: [(&[u8], u8); 5] = [(b"&amp;", b'&'), (b"&lt;", b'<'), (b"&gt;", b'>'), (b"&quot;", b'"'), (b"&apos;", b'\'')];
        for (name, c) in known {
            if rest.starts_with(name) {
                to.push(c);
                self.at += name.len();
                return Ok(());
            }
        }
        self.at += 1;
        Ok(())
    }

    /// Adds the value of an attribute up to its quote, which is passed over.
    fn quoted(&mut self, quote: u8) -> Result<(), Stop> {
        loop {
            let rest = &self.s[self.at..];
            let plain = rest.iter().position(|&c| c == quote || c == b'&' || (self.utf8 && c >= 0x80)).unwrap_or(rest.len());
            self.tree.strings.extend_from_slice(&rest[..plain]);
            self.at += plain;
            match rest.get(plain) {
                None => return Ok(()),
                Some(&c) if c == quote => {
                    self.at += 1;
                    return Ok(());
                }
                Some(_) => self.special()?,
            }
        }
    }

    /// Adds a text up to the next `<`, which stays, or the end. There is no white space at `at`.
    fn text(&mut self) -> Result<(), Stop> {
        let mut space = false;
        loop {
            // most texts are one piece without a row of spaces
            let rest = &self.s[self.at..];
            let mut plain = 0;
            while let Some(&c) = rest.get(plain) {
                if c == b'<' || c == b'&' || (self.utf8 && c >= 0x80) {
                    break;
                }
                if self.is_space(c) && (c != b' ' || rest.get(plain + 1).is_none_or(|&c| c == b'<' || self.is_space(c))) {
                    break;
                }
                plain += 1;
            }
            if plain > 0 {
                // (a single space can be the first)
                if space && !self.is_space(rest[0]) {
                    self.tree.strings.push(b' ');
                }
                space = false;
                self.tree.strings.extend_from_slice(&rest[..plain]);
                self.at += plain;
            }
            let Some(c) = self.peek() else { return Ok(()) };
            if c == b'<' {
                return Ok(());
            }
            if self.is_space(c) {
                space = true;
                self.at += 1;
                continue;
            }
            if space {
                self.tree.strings.push(b' ');
                space = false;
            }
            self.special()?;
        }
    }

    /// Adds the value to the strings, without a zero.
    fn attribute(&mut self) -> Result<&'a [u8], Stop> {
        let name = self.name().ok_or(Some(ATTRIBUTES))?;
        self.skip_space();
        if self.peek() != Some(b'=') {
            return Err(Some(ATTRIBUTES));
        }
        self.at += 1;
        self.skip_space();
        let quote = self.peek().ok_or(Some(ATTRIBUTES))?;
        if quote == b'"' || quote == b'\'' {
            self.at += 1;
            self.quoted(quote)?;
            return Ok(name);
        }
        // without quotes
        let rest = &self.s[self.at..];
        let len = rest.iter().position(|&c| self.is_space(c) || matches!(c, b'/' | b'>' | b'"' | b'\'')).unwrap_or(rest.len());
        if matches!(rest.get(len), Some(b'"' | b'\'')) {
            return Err(Some(ATTRIBUTES));
        }
        self.tree.strings.extend_from_slice(&rest[..len]);
        self.at += len;
        Ok(name)
    }

    /// `at` is behind `<?xml`. Is the file in UTF-8 if this is what says so?
    fn declaration(&mut self) -> Result<bool, Stop> {
        let mut utf8 = true;
        while let Some(c) = self.peek() {
            if c == b'>' {
                self.at += 1;
                return Ok(utf8);
            }
            self.skip_space();
            let rest = &self.s[self.at..];
            let encoding = starts_with_any_case(rest, b"encoding");
            if encoding || starts_with_any_case(rest, b"version") || starts_with_any_case(rest, b"standalone") {
                let start = self.tree.strings.len();
                self.attribute()?;
                if encoding {
                    let value = &self.tree.strings[start..];
                    utf8 = matches!(value, [] | [0, ..]) || starts_with_any_case(value, b"UTF-8") || starts_with_any_case(value, b"UTF8");
                }
                self.tree.strings.truncate(start);
            } else {
                while self.peek().is_some_and(|c| c != b'>' && !self.is_space(c)) {
                    self.at += 1;
                }
            }
        }
        Err(None)
    }

    /// From behind the name to the end of the tag. Is it an open one?
    fn attributes(&mut self, node: usize) -> Result<bool, Stop> {
        let first = self.tree.attributes.len();
        loop {
            self.skip_space();
            match self.peek().ok_or(Some(ATTRIBUTES))? {
                b'/' => {
                    if self.s.get(self.at + 1) != Some(&b'>') {
                        return Err(Some(EMPTY_TAG));
                    }
                    self.at += 2;
                    return Ok(false);
                }
                b'>' => {
                    self.at += 1;
                    return Ok(true);
                }
                _ => {}
            }
            let start = self.tree.strings.len();
            let name = self.attribute().map_err(|e| e.or(Some(ELEMENT)))?;
            self.peek().ok_or(Some(ELEMENT))?;
            let value = if self.tree.strings.len() == start {
                ptr::null()
            } else {
                self.tree.strings.push(0);
                start as _
            };
            let strings = &self.tree.strings;
            if let Some(same) = self.tree.attributes[first..].iter_mut().find(|a| {
                let known = &strings[a.name as usize..];
                known.starts_with(name) && known[name.len()] == 0
            }) {
                same.value = value;
                return Err(None);
            }
            let name = self.string(name);
            self.tree.attributes.push(Attribute { name, value });
            let node = &mut self.tree.nodes[node];
            node.attributes = first as _;
            node.attribute_count += 1;
        }
    }

    /// Reads all. Inside of a tag every stop is a mistake.
    fn document(&mut self, open: &mut Vec<Open<'a>>) -> Result<(), Stop> {
        let s = self.s;
        // Until a declaration says what the file is
        let mut known = s.starts_with(b"\xef\xbb\xbf");
        self.utf8 = known;
        self.skip_space();
        loop {
            let Some(c) = self.peek() else { return Ok(()) };
            if c != b'<' {
                if open.is_empty() {
                    return Ok(());
                }
                let start = self.tree.strings.len();
                let read = self.text();
                // (it can be empty: a single `&`)
                if self.tree.strings[start..].iter().all(|&c| self.is_space(c)) {
                    self.tree.strings.truncate(start);
                } else {
                    self.tree.strings.push(0);
                    let node = self.node(open, Kind::Text);
                    self.tree.nodes[node].value = start as _;
                }
                read?;
            } else if let (Some(b'/'), Some(tag)) = (s.get(self.at + 1), open.last()) {
                // nothing may be between the name and the bracket
                let rest = &s[self.at + 2..];
                if !rest.starts_with(tag.name) || rest.get(tag.name.len()) != Some(&b'>') {
                    return Err(Some(END_TAG));
                }
                self.at += tag.name.len() + 3;
                open.pop();
            } else {
                self.tag(open, &mut known)?;
            }
            if !open.is_empty() {
                self.peek().ok_or(Some(ELEMENT_VALUE))?;
                self.skip_space();
                self.peek().ok_or(Some(END_TAG))?;
            } else {
                self.skip_space();
            }
        }
    }

    /// What begins with the `<` at `at`, up to the end of this tag.
    fn tag(&mut self, open: &mut Vec<Open<'a>>, known: &mut bool) -> Result<(), Stop> {
        let rest = &self.s[self.at..];
        let (kind, value) = if starts_with_any_case(rest, b"<?xml") {
            self.node(open, Kind::Other);
            self.at += 5;
            let utf8 = self.declaration()?;
            if open.is_empty() && !*known {
                (self.utf8, *known) = (utf8, true);
            }
            return Ok(());
        } else if rest.starts_with(b"<!--") {
            self.at += 4;
            (Kind::Other, self.until(b"-->"))
        } else if rest.starts_with(b"<![CDATA[") {
            self.at += 9;
            (Kind::Text, self.until(b"]]>"))
        } else if !rest.get(1).is_some_and(|&c| starts_name(c)) {
            self.at += 1;
            (Kind::Other, self.until(b">"))
        } else {
            let node = self.node(open, Kind::Element);
            self.at += 1;
            self.skip_space(); // a mark of UTF-8 counts as a letter, and can be here
            let name = self.name().ok_or(Some(ELEMENT_NAME))?;
            self.tree.nodes[node].value = self.string(name);
            self.peek().ok_or(Some(ELEMENT_NAME))?;
            if self.attributes(node)? {
                open.push(Open { name, node, last: 0 });
            }
            return Ok(());
        };
        let node = self.node(open, kind);
        self.tree.nodes[node].value = self.string(value);
        Ok(())
    }
}

/// The tree of a text without zeros, and TinyXML's message if there is a mistake. `space` says which bytes the C
/// runtime takes for white space. `more`: the nodes go behind others, so that none at all are no mistake.
pub fn read(s: &[u8], space: &[bool; 256], more: bool) -> (Tree, Stop) {
    let mut strings = Vec::with_capacity(s.len() + 1);
    strings.push(0);
    let tree = Tree { nodes: Vec::with_capacity(s.len() / 48 + 4), attributes: Vec::with_capacity(s.len() / 48 + 4), strings, last: 0 };
    let mut r = Reader { s, at: 0, space, utf8: false, tree };
    let mut open = Vec::new();
    let mut error = match r.document(&mut open) {
        Ok(()) => None,
        Err(None) if !open.is_empty() => Some(ELEMENT_VALUE),
        Err(e) => e,
    };
    let mut tree = r.tree;
    if s.is_empty() || (tree.nodes.is_empty() && !more) {
        error = Some(EMPTY);
    }
    // Places become pointers
    let (nodes, attributes, strings) = (tree.nodes.as_ptr(), tree.attributes.as_ptr(), tree.strings.as_ptr());
    let node = |p: *const Node| if p.is_null() { p } else { nodes.wrapping_add(p as usize - 1) };
    let string = |p: *const c_char| strings.wrapping_add(p as usize).cast::<c_char>();
    for n in &mut tree.nodes {
        n.value = string(n.value);
        n.first_child = node(n.first_child);
        n.next = node(n.next);
        n.attributes = attributes.wrapping_add(n.attributes as usize);
    }
    for a in &mut tree.attributes {
        a.name = string(a.name);
        a.value = string(a.value);
    }
    (tree, error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spaces() -> [bool; 256] {
        core::array::from_fn(|c| matches!(c, 9..=13 | 32))
    }

    unsafe fn show(mut n: *const Node, to: &mut String) {
        let text = |p| CStr::from_ptr(p).to_string_lossy();
        while let Some(node) = n.as_ref() {
            *to += match node.kind {
                Kind::Element => "<",
                Kind::Text => "'",
                Kind::Other => "!",
            };
            *to += &text(node.value);
            for i in 0..node.attribute_count as usize {
                let a = &*node.attributes.add(i);
                *to += &format!(" {}={}", text(a.name), text(a.value));
            }
            *to += "(";
            show(node.first_child, to);
            *to += ")";
            n = node.next;
        }
    }

    fn got(s: &[u8]) -> String {
        let (tree, error) = read(s, &spaces(), false);
        let mut to = String::new();
        unsafe { show(tree.first(), &mut to) };
        to + error.map_or("", |e| e.to_str().unwrap())
    }

    #[test]
    fn reads_a_file() {
        assert_eq!(
            got(b"<?xml version=\"1.0\" encoding='windows-1251'?>\r\n<w a = 'x  y' b=2>\n one\r\n two &lt; &no;<!-- c --><e/></w>\n junk"),
            "!()<w a=x  y b=2('one two < no;()! c ()<e())"
        );
    }

    #[test]
    fn characters_of_utf8_stay_together() {
        assert_eq!(got(b"<?xml version='1.0'?><a>\xd0<</a>"), "!()<a('\u{fffd}<())");
    }

    #[test]
    fn characters_by_number() {
        assert_eq!(got(b"<a>&#65;&#x42;&#xx43;&#;D</a>"), "<a('ABC())"); // a zero ends it
        assert_eq!(got("<?xml?><a>&#1102;&#x20ac;&#x1f600;&#x200000;.</a>".as_bytes()), "!()<a('\u{44e}\u{20ac}\u{1f600}.())");
        assert_eq!(got(b"<a>x &#6a5;</a>"), "<a('x ())Error reading Element value.");
        assert_eq!(got(b"<a b='&#65'/>"), "<a()Error parsing Element.");
    }

    #[test]
    fn mistakes() {
        for (s, want) in [
            ("", "Error document empty."),
            (" x", "Error document empty."),
            ("<a>", "<a()Error reading Element value."),
            ("<a> ", "<a()Error reading end tag."),
            ("<a>t", "<a('t())Error reading Element value."),
            ("<a></b>", "<a()Error reading end tag."),
            ("<a></a >", "<a()Error reading end tag."),
            ("<a x></a>", "<a()Error reading Attributes."),
            ("<a x=1", "<a()Error parsing Element."),
            ("<a x='1' / >", "<a x=1()Error: empty tag."),
            ("<a x='1' x='2'/><b/>", "<a x=2()"),
            ("<b><a x='1' x='2'/></b>", "<b(<a x=2())Error reading Element value."),
            ("<a", "<a()Failed to read Element name"),
            ("<!--", "!()"),
            ("<a><![CDATA[x", "<a('x())Error reading Element value."),
            ("<?xml", "!()"),
        ] {
            assert_eq!(got(s.as_bytes()), want, "{s}");
        }
    }

    #[test]
    fn one_file_behind_another() {
        let (mut a, _) = read(b"<a/><!--b-->", &spaces(), false);
        let (b, error) = read(b" ", &spaces(), true);
        assert!(error.is_none());
        a.followed_by(&b);
        let (b, _) = read(b"<c/>", &spaces(), true);
        a.followed_by(&b);
        let mut to = String::new();
        unsafe { show(a.first(), &mut to) };
        assert_eq!(to, "<a()!b()<c()");
    }

    #[test]
    fn deep_files() {
        let deep = "<a>".repeat(200_000) + &"</a>".repeat(200_000);
        assert!(read(deep.as_bytes(), &spaces(), false).1.is_none());
    }
}

//! XML files on their way through the scripts (`gamedata/scripts/slaxml.script`).
//!
//! `dxml_core.script` hands every XML file of the game to mods before the engine reads it: Lua makes
//! tables of the text ([`read`], `SLAXML:simple_dom`), mods change them, and Lua writes text again
//! ([`Writer`], `SLAXML:simple_xml`). Lua needs about thirty times as long for that as the engine for
//! its own reading of the result.
//!
//! What is odd in the Lua is so here, because mods and files are made for it:
//! * before reading, a tag gets spaces and quotes where its writer forgot them, which also happens
//!   inside of a value: `t="a=b"` becomes `t="a="b""`, which cannot be read;
//! * a tag that closes need not have the name of the one that is open;
//! * writing cuts an attribute at each space and at its second `=`, so `t="a b"` becomes `t="a"`;
//! * text after the last tag is lost, and so are comments.
//!
//! [`read`] gives up where the Lua would stop with an error, and on what the game's files do not have:
//! prefixes with a colon, characters by number, and more than [`MAX_DEPTH`] tags in each other. The script reads those files itself then.

/// A step of making the tables, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// `el` of a tag that opens: `<name a=1 b=2`.
    Open(Text),
    Close,
    /// `el` of a text: `#text`.
    Text(Text),
    /// What is in `<?name ... ?>` behind the name. The script puts `?xml ` before it, and trims it.
    Instruction(Text),
}

/// A piece of [`Dom::text`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Default)]
pub struct Dom {
    pub steps: Vec<Step>,
    pub text: Vec<u8>,
}

/// Deepest tag in a tag. The tables are made on Lua's stack, which has an end.
pub const MAX_DEPTH: usize = 200;

// ---- Lua's classes of characters, which only know ASCII ----

fn is_space(c: u8) -> bool {
    matches!(c, 9..=13 | b' ')
}
/// `[%a_]`
fn starts_name(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}
/// `[%w_.-]`
fn in_name(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-')
}
/// `[%w_]`
fn in_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The first place from `at` on where `is` does not hold.
fn skip(s: &[u8], at: usize, is: impl Fn(u8) -> bool) -> usize {
    s[at..].iter().position(|&c| !is(c)).map_or(s.len(), |n| at + n)
}

fn find(s: &[u8], from: usize, what: &[u8]) -> Option<usize> {
    let mut at = from;
    loop {
        at += s.get(at..)?.iter().position(|&c| c == what[0])?;
        if s[at..].starts_with(what) {
            return Some(at);
        }
        at += 1;
    }
}

/// The Lua `trim`: `^%s*(.-)%s*$`.
fn trim(s: &[u8]) -> &[u8] {
    let start = skip(s, 0, is_space);
    let end = s.iter().rposition(|&c| !is_space(c)).map_or(start, |n| n + 1);
    &s[start..end]
}

// ---- reading ----

/// Adds `s` with one space for each row of them.
fn push_one_space(to: &mut Vec<u8>, s: &[u8]) {
    let mut before = 0;
    for &c in s {
        if c != b' ' || before != b' ' {
            to.push(c);
        }
        before = c;
    }
}

/// Puts one space after each `name = "value"`, and takes those around the `=` away.
fn space_attributes(to: &mut Vec<u8>, s: &[u8]) {
    let mut at = 0;
    while at < s.len() {
        if !starts_name(s[at]) && s[at] != b':' {
            to.push(s[at]);
            at += 1;
            continue;
        }
        let end = skip(s, at, |c| in_name(c) || c == b':');
        let equals = skip(s, end, is_space);
        if s.get(equals) == Some(&b'=') {
            let quote = skip(s, equals + 1, is_space);
            if s.get(quote) == Some(&b'"') {
                if let Some(last) = find(s, quote + 1, b"\"") {
                    to.extend_from_slice(&s[at..end]);
                    to.push(b'=');
                    to.extend_from_slice(&s[quote..=last]);
                    to.push(b' ');
                    at = last + 1;
                    continue;
                }
            }
        }
        // the same would be missing for a shorter name
        to.extend_from_slice(&s[at..end]);
        at = end;
    }
}

/// `name=word` becomes `name="word"`.
fn quote_words(to: &mut Vec<u8>, s: &[u8]) {
    let mut at = 0;
    while at < s.len() {
        if !starts_name(s[at]) && s[at] != b':' {
            to.push(s[at]);
            at += 1;
            continue;
        }
        let end = skip(s, at, |c| in_name(c) || c == b':');
        to.extend_from_slice(&s[at..end]);
        at = end;
        if s.get(end) != Some(&b'=') {
            continue;
        }
        let word = end + 1;
        let word_end = skip(s, word, in_word);
        if word_end == word {
            continue;
        }
        to.extend_from_slice(b"=\"");
        to.extend_from_slice(&s[word..word_end]);
        to.push(b'"');
        at = word_end;
        if let Some(&c @ (b' ' | b'/' | b'>')) = s.get(word_end) {
            to.push(c);
            at += 1;
        }
    }
}

/// `sanitize`: puts the attributes of all tags in order.
fn sanitize(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() + s.len() / 8);
    let (mut a, mut b, mut c) = (Vec::new(), Vec::new(), Vec::new());
    let mut at = 0;
    while let Some(open) = find(s, at, b"<") {
        out.extend_from_slice(&s[at..open]);
        at = open;
        let name = open + 1;
        let name_end = skip(s, name, in_name);
        if s.get(name).is_some_and(|&c| starts_name(c)) && s.get(name_end) == Some(&b' ') {
            // up to the first `>`, even if that is in a value
            let Some(last) = find(s, name_end + 1, b">") else { break };
            let end = if last > name_end + 1 && s[last - 1] == b'/' { last - 1 } else { last };
            (a.clear(), b.clear(), c.clear());
            space_attributes(&mut a, &s[name_end + 1..end]);
            push_one_space(&mut b, &a);
            quote_words(&mut c, &b);
            out.extend_from_slice(&s[open..name_end]);
            // the spaces between name and attributes are one as well
            a.clear();
            a.push(b' ');
            a.extend_from_slice(&c);
            push_one_space(&mut out, &a);
            out.extend_from_slice(&s[end..=last]);
            at = last + 1;
        } else {
            out.push(b'<');
            at += 1;
        }
    }
    out.extend_from_slice(&s[at..]);
    out
}

/// Adds `s` with `&lt;` and the like as characters. `None` for a character by number.
fn push_unescaped(to: &mut Vec<u8>, s: &[u8]) -> Option<()> {
    let mut at = 0;
    while let Some(and) = find(s, at, b"&") {
        to.extend_from_slice(&s[at..and]);
        let name = and + 1;
        if s.get(name) == Some(&b'#') {
            return None;
        }
        let end = skip(s, name, |c| c.is_ascii_alphanumeric());
        let known = match (&s[name..end], s.get(end)) {
            (b"lt", Some(b';')) => Some(b'<'),
            (b"gt", Some(b';')) => Some(b'>'),
            (b"amp", Some(b';')) => Some(b'&'),
            (b"quot", Some(b';')) => Some(b'"'),
            (b"apos", Some(b';')) => Some(b'\''),
            _ => None,
        };
        to.push(known.unwrap_or(b'&'));
        at = if known.is_some() { end + 1 } else { name };
    }
    to.extend_from_slice(&s[at..]);
    Some(())
}

impl Dom {
    fn text_since(&self, start: usize) -> Text {
        Text { start, end: self.text.len() }
    }

    fn add_text(&mut self, s: &[u8]) {
        let start = self.text.len();
        self.text.push(b'#');
        self.text.extend_from_slice(s);
        let t = self.text_since(start);
        self.steps.push(Step::Text(t));
    }

    /// `finishText`: the text between two tags, if there is one.
    fn finish_text(&mut self, s: &[u8], strip: bool) -> Option<()> {
        let s = if strip { trim(s) } else { s };
        if s.is_empty() {
            return Some(());
        }
        let start = self.text.len();
        self.text.push(b'#');
        push_unescaped(&mut self.text, s)?;
        let t = self.text_since(start);
        self.steps.push(Step::Text(t));
        Some(())
    }

    pub fn bytes(&self, t: Text) -> &[u8] {
        &self.text[t.start..t.end]
    }
}

/// `SLAXML:simple_dom`, or `None` if the script has to read the file. `strip` takes the white space
/// around each text away.
pub fn read(xml: &[u8], strip: bool) -> Option<Dom> {
    if xml.contains(&0) {
        return None;
    }
    let s = &sanitize(xml)[..];
    let mut dom = Dom { steps: Vec::new(), text: Vec::with_capacity(s.len()) };
    let mut at = 0;
    let mut text_start = 0;
    let mut depth = 0;
    let mut any_tag = false;
    // (nothing begins at the last character)
    while at + 1 < s.len() {
        if s[at] != b'<' {
            any_tag = true;
            at = skip(s, at, |c| c != b'<');
            continue;
        }
        let rest = &s[at..];
        let next = rest[1];
        // <?name ... ?>
        if next == b'?' && rest.get(2).is_some_and(|&c| starts_name(c) || c == b':') {
            let name_end = skip(s, at + 2, |c| in_name(c) || c == b':');
            let start = name_end + usize::from(s.get(name_end) == Some(&b' '));
            if let Some(end) = find(s, start, b"?>") {
                dom.finish_text(&s[text_start..at], strip)?;
                let t = dom.text.len();
                dom.text.extend_from_slice(&s[start..end]);
                let t = dom.text_since(t);
                dom.steps.push(Step::Instruction(t));
                at = end + 2;
                text_start = at;
                continue;
            }
        }
        if rest.starts_with(b"<!--") {
            if let Some(end) = find(s, at + 4, b"-->") {
                dom.finish_text(&s[text_start..at], strip)?;
                at = end + 3;
                text_start = at;
                continue;
            }
        }
        if rest.starts_with(b"<![CDATA[") {
            if let Some(end) = find(s, at + 9, b"]]>") {
                dom.finish_text(&s[text_start..at], strip)?;
                dom.add_text(&s[at + 9..end]);
                at = end + 3;
                text_start = at;
                continue;
            }
        }
        if next == b'/' && rest.get(2).is_some_and(|&c| starts_name(c)) {
            let name_end = skip(s, at + 2, in_name);
            if s.get(name_end) == Some(&b':') {
                return None;
            }
            let end = skip(s, name_end, is_space);
            if s.get(end) == Some(&b'>') {
                if depth == 0 {
                    return None;
                }
                dom.finish_text(&s[text_start..at], strip)?;
                dom.steps.push(Step::Close);
                depth -= 1;
                at = end + 1;
                text_start = at;
                continue;
            }
        }
        any_tag = true;
        if !starts_name(next) {
            at += 1; // a `<` in a text
            continue;
        }
        // a tag that opens
        dom.finish_text(&s[text_start..at], strip)?;
        let name_end = skip(s, at + 1, in_name);
        if s.get(name_end) == Some(&b':') {
            return None;
        }
        let start = dom.text.len();
        dom.text.extend_from_slice(&s[at..name_end]);
        at = name_end;
        loop {
            // (this ends the outer loop of the Lua, and the tag stays open)
            if at + 1 >= s.len() {
                return None;
            }
            let name = skip(s, at, is_space);
            if name > at && s.get(name).is_some_and(|&c| starts_name(c)) {
                let name_end = skip(s, name, in_name);
                let equals = skip(s, name_end, is_space);
                if s.get(name_end) == Some(&b':') || s.get(equals) != Some(&b'=') {
                    return None;
                }
                let quote = skip(s, equals + 1, is_space);
                let &q @ (b'"' | b'\'') = s.get(quote)? else { return None };
                let end = skip(s, quote + 1, |c| c != q && c != b'<');
                if s.get(end) != Some(&q) {
                    return None;
                }
                dom.text.push(b' ');
                dom.text.extend_from_slice(&s[name..name_end]);
                dom.text.push(b'=');
                push_unescaped(&mut dom.text, &s[quote + 1..end])?;
                at = end + 1;
                continue;
            }
            let closes = s.get(name) == Some(&b'/');
            let end = name + usize::from(closes);
            if s.get(end) != Some(&b'>') {
                return None;
            }
            let el = dom.text_since(start);
            dom.steps.push(Step::Open(el));
            if closes {
                dom.steps.push(Step::Close);
            } else {
                depth += 1;
                if depth > MAX_DEPTH {
                    return None;
                }
            }
            at = end + 1;
            text_start = at;
            break;
        }
    }
    (any_tag && depth == 0).then_some(dom)
}

// ---- writing ----

/// `SLAXML:simple_xml`: gets the tables in order and puts the text together.
#[derive(Debug, Default)]
pub struct Writer {
    pub out: Vec<u8>,
    /// Names of the tags that are open, one after another, and where each starts.
    names: Vec<u8>,
    starts: Vec<usize>,
}

impl Writer {
    /// A tag: `el` without its `<`.
    pub fn open(&mut self, el: &[u8], has_kids: bool) {
        self.out.push(b'<');
        let start = self.out.len();
        push_attributes(&mut self.out, el);
        if !has_kids {
            self.out.extend_from_slice(b"/>");
            return;
        }
        let el = &self.out[start..];
        self.starts.push(self.names.len());
        let space = el.iter().position(|&c| c == b' ');
        self.names.extend_from_slice(space.map_or(el, |n| trim(&el[..n])));
        self.out.push(b'>');
    }

    pub fn close(&mut self) {
        let Some(start) = self.starts.pop() else { return };
        self.out.extend_from_slice(b"</");
        self.out.extend_from_slice(&self.names[start..]);
        self.out.push(b'>');
        self.names.truncate(start);
    }

    pub fn text(&mut self, s: &[u8]) {
        for &c in s {
            match c {
                b'<' => self.out.extend_from_slice(b"&lt;"),
                b'>' => self.out.extend_from_slice(b"&gt;"),
                b'&' => self.out.extend_from_slice(b"&amp;"),
                b'"' => self.out.extend_from_slice(b"&quot;"),
                _ => self.out.push(c),
            }
        }
    }

    pub fn instruction(&mut self, s: &[u8]) {
        self.out.extend_from_slice(b"<?");
        self.out.extend_from_slice(s);
        self.out.extend_from_slice(b"?>");
    }
}

/// `sanitize_attr_list`: quotes around the values. They are divided by spaces.
pub fn push_attributes(to: &mut Vec<u8>, el: &[u8]) {
    let Some(space) = el.iter().position(|&c| c == b' ') else {
        to.extend_from_slice(el);
        return;
    };
    let list = &el[space + 1..];
    if trim(list).is_empty() {
        to.extend_from_slice(el);
        return;
    }
    to.extend_from_slice(trim(&el[..space]));
    let alone = !list.contains(&b' ');
    for attribute in list.split(|&c| c == b' ') {
        let attribute = if alone { attribute } else { trim(attribute) };
        let mut parts = attribute.split(|&c| c == b'=');
        let (Some(name), Some(value)) = (parts.next(), parts.next()) else { continue };
        to.push(b' ');
        to.extend_from_slice(trim(name));
        to.extend_from_slice(b"=\"");
        to.extend_from_slice(trim(value));
        to.push(b'"');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(xml: &str) -> Option<String> {
        let dom = read(xml.as_bytes(), true)?;
        let text = |t| String::from_utf8_lossy(dom.bytes(t)).into_owned();
        Some(
            dom.steps
                .iter()
                .map(|s| match *s {
                    Step::Open(t) => format!("{}>", text(t)),
                    Step::Close => "/".into(),
                    Step::Text(t) => text(t),
                    Step::Instruction(t) => format!("?{}", text(t)),
                })
                .collect::<Vec<_>>()
                .join("|"),
        )
    }

    #[test]
    fn reads_what_the_game_has() {
        let got = show("<?xml version=\"1.0\" ?>\r\n<w>\n <a x=\"1\"  y = \"2\"/><!-- no --> t &lt; u &no;\n<b z=3>k</b></w>\n");
        assert_eq!(got.unwrap(), "?version=\"1.0\" |<w>|<a x=1 y=2>|/|#t < u &no;|<b z=3>|#k|/|/");
        assert_eq!(show("<a><![CDATA[ <x> ]]></b>").unwrap(), "<a>|# <x> |/");
    }

    #[test]
    fn leaves_the_rest_to_lua() {
        for xml in ["", "<a>", "</a>", "<a t=\"b=c\"/>\n", "<n:a/>\n", "<a>&#65;</a>", "<a b></a>"] {
            assert_eq!(show(xml), None, "{xml}");
        }
    }

    #[test]
    fn writes_attributes_like_lua() {
        let mut w = Writer::default();
        w.instruction(b"xml version");
        w.open(b"a x=1 y=b c z=d=e", true);
        w.text(b"<\"&'>");
        w.open(b"b ", false);
        w.close();
        assert_eq!(w.out, b"<?xml version?><a x=\"1\" y=\"b\" z=\"d\">&lt;&quot;&amp;'&gt;<b /></a>");
    }
}

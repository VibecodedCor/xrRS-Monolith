//! What is done to the text of a script file before Lua gets it, from `script_storage.cpp` in
//! `src/xrServerEntities`: it starts with a line that gives it its own namespace, and variables that are
//! listed in `unlocalizers\*.ltx` lose their `local`, so that mods see them from outside.

/// Between the parts of the first line, as it is written in the C++. It has to stay one line, for the
/// numbers of the lines in messages about errors.
const GAP: &str = "                          ";

/// As much of the first line as there is room for.
const LONGEST: usize = 511;

/// The first line of the file for the namespace `name`: `a.b` becomes `a={b= this }`. None if nothing is behind
/// the last dot; parts before that can be empty. With `sees_globals` (`-_g`) the globals are only in `_G`.
pub fn first_line(name: &[u8], sees_globals: bool) -> Option<Vec<u8>> {
    let parts: Vec<&[u8]> = name.split(|&c| c == b'.').collect();
    if parts.last().is_some_and(|part| part.is_empty()) {
        return None;
    }
    let returns_name = [b"return \"", name, b"\" "].concat();
    let mut table = parts.join(&b"={"[..]);
    table.extend_from_slice(b"= this ");
    table.resize(table.len() + parts.len() - 1, b'}');
    table.push(b' ');
    let mut line = Vec::with_capacity(LONGEST + 1);
    for (is_there, text) in [
        (true, &b"local function script_name() "[..]),
        (true, &returns_name),
        (true, b"end "),
        (true, b"local this = {} "),
        (sees_globals, b"this._G = _G "),
        (true, &table),
        (!sees_globals, b"setmetatable(this, {__index = _G}) "),
        (true, b"setfenv(1, this) "),
        (true, b"      "),
    ] {
        if is_there {
            line.extend_from_slice(GAP.as_bytes());
            line.extend_from_slice(text);
        }
    }
    // What is cut off are spaces, unless the name is very long
    line.truncate(LONGEST);
    Some(line)
}

/// What [`unlocalize`] finds
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Found {
    Function,
    Variable,
    /// Not a name: the whole text.
    Text,
}

/// Variables and functions in `names` lose their `local`. `put` gets each name that is found, and then the
/// text, if there were any. Empty lines at the beginning are gone then, and all lines end in `\n`.
pub fn unlocalize(text: &[u8], names: &[Vec<u8>], put: &mut dyn FnMut(Found, &[u8])) {
    let mut is_found = false;
    let mut to = Vec::with_capacity(text.len());
    for line in text.strip_suffix(b"\n").unwrap_or(text).split(|&c| c == b'\n') {
        let line = trim(line, b"\r");
        if !to.is_empty() {
            to.push(b'\n');
        }
        let Some((found, name, has_value)) = find(line, names) else {
            to.extend_from_slice(line);
            continue;
        };
        is_found = true;
        put(found, name);
        let line = after_local(line).unwrap_or(line);
        if has_value {
            to.extend_from_slice(line);
        } else {
            // Before the comment
            let (code, comment) = line.split_at(comment_at(line).unwrap_or(line.len()));
            to.extend_from_slice(code);
            to.extend_from_slice(if comment.is_empty() { b" = nil" } else { b"= nil " });
            to.extend_from_slice(comment);
        }
    }
    if is_found {
        put(Found::Text, &to);
    }
}

/// The name in a line that makes something local, and whether that gets a value, or is a function.
fn find<'a>(line: &'a [u8], names: &[Vec<u8>]) -> Option<(Found, &'a [u8], bool)> {
    let is_wanted = |name: &&[u8]| names.iter().any(|n| n == name);
    let what = after_local(line)?;
    if let Some(name) = function_name(what).filter(is_wanted) {
        return Some((Found::Function, name, true));
    }

    let code = &what[..comment_at(what).unwrap_or(what.len())];
    // What is before the first `=` that has something before it
    let start = code.iter().position(|&c| c != b'=')?;
    let end = code[start..].iter().position(|&c| c == b'=').map(|i| start + i);
    let variables = &code[start..end.unwrap_or(code.len())];
    let name = variables.split(|&c| c == b',').filter(|name| !name.is_empty()).map(|name| trim(name, SPACES)).find(is_wanted)?;
    Some((Found::Variable, name, end.is_some()))
}

/// What is behind `local` and the space after it.
fn after_local(line: &[u8]) -> Option<&[u8]> {
    after_word(line, b"local").filter(|rest| !rest.contains(&b'\r'))
}

fn after_word<'a>(text: &'a [u8], word: &[u8]) -> Option<&'a [u8]> {
    let rest = text.strip_prefix(word)?;
    let space = rest.iter().take_while(|&&c| is_space(c)).count();
    (space > 0).then_some(&rest[space..])
}

/// All up to the last bracket that opens, so one with brackets behind its own is not found.
fn function_name(what: &[u8]) -> Option<&[u8]> {
    let name = after_word(what, b"function")?;
    let is_name = name.first().is_some_and(|&c| c == b'_' || c.is_ascii_alphabetic());
    let end = name.iter().rposition(|&c| c == b'(')?;
    is_name.then_some(&name[..end])
}

/// Where the last `--` is.
fn comment_at(code: &[u8]) -> Option<usize> {
    code.windows(2).rposition(|two| two == b"--")
}

const SPACES: &[u8] = b" \t\n\r\x0c\x0b";

fn is_space(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

fn trim<'a>(text: &'a [u8], what: &[u8]) -> &'a [u8] {
    let is_kept = |c: &u8| !what.contains(c);
    let start = text.iter().position(is_kept).unwrap_or(text.len());
    let end = text.iter().rposition(is_kept).map_or(start, |i| i + 1);
    &text[start..end]
}

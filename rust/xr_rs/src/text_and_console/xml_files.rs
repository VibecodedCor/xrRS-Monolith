//! Puts an XML file and those that it includes together (`ParseFile` of `src/xrXMLParser/xrXMLParser.cpp`), and finds nodes in the
//! tree that is read from it (`CXml::NavigateToNode` and the like).
//!
//! A line that begins with `#` and has `#include` somewhere stands for the file between its first two quotes. If that has `*.xml`
//! in its name, it stands for all files whose names fit. A file of the interface (`ui\...`) can have another one for wide screens.
#![allow(clippy::missing_safety_doc)]

use super::xml_tree::{read, Kind, Node, Tree};
use crate::configs;
use crate::core_code::stream::Reader;
use crate::file_system::game::{self, GameFiles};
use crate::game_sound::item_by;
use crate::interface::screen::layout_file;
use crate::ai_space::xr_rs_ai_begin;
use crate::scripts::ask;
use crate::scripts::bind::offer::Text;
use core::ffi::{c_char, CStr};
use core::{ptr, slice};
use std::collections::HashMap;
use std::ffi::CString;

/// Files that include each other have no end. The C++ went on until its stack was full.
const DEEPEST: usize = 64;

fn has(text: &[u8], part: &[u8]) -> bool {
    text.windows(part.len()).any(|w| w == part)
}

/// The text up to its first zero
fn text(bytes: &[u8]) -> CString {
    CString::new(bytes.split(|&c| c == 0).next().unwrap_or_default()).unwrap_or_default()
}

struct Gathering<'a> {
    files: &'static dyn GameFiles,
    /// How the folder is called
    folder: &'a CStr,
    all: Vec<u8>,
    /// What each file of `gameplay` is with those it includes. Such files include the same ones many times.
    whole: HashMap<Vec<u8>, Vec<u8>>,
    keeps: bool,
}

/// In a file of `gameplay` the others of it are kept.
fn is_gameplay(name: &CStr) -> bool {
    name.to_bytes().starts_with(b"gameplay\\")
}

type Try = Result<(), CString>;

impl Gathering<'_> {
    /// Adds a file. False if there is none.
    unsafe fn add(&mut self, name: &CStr, depth: usize) -> Result<bool, CString> {
        if depth > DEEPEST {
            return Err(text(&[b"XML file[", self.folder.to_bytes(), b"] parsing failed. Too many files in each other:[", name.to_bytes(), b"]"].concat()));
        }
        let Some(file) = self.files.open(&self.files.path_in(self.folder, name.to_bytes())) else { return Ok(false) };
        self.lines(&file, depth).map(|()| true)
    }

    unsafe fn lines(&mut self, bytes: &[u8], depth: usize) -> Try {
        let Ok(mut reader) = Reader::new(bytes) else { return Ok(()) };
        while (reader.tell() as usize) < bytes.len() {
            let line = reader.any_string();
            let line = line.split(|&c| c == 0).next().unwrap_or_default();
            if line.starts_with(b"#") && has(line, b"#include") {
                self.include(&text(item_by(line, 1, 256, b'"')), depth + 1)?;
            } else {
                self.all.extend_from_slice(line);
                self.all.extend_from_slice(b"\r\n");
            }
        }
        Ok(())
    }

    unsafe fn include(&mut self, name: &CStr, depth: usize) -> Try {
        let is_there = if has(name.to_bytes(), b"*.xml") {
            let mut all = true;
            for name in &self.files.list(self.folder.to_bytes(), name.to_bytes()) {
                let name = &text(name);
                all = all && match self.for_screen(name) {
                    Some(name) => self.add(&name, depth)?,
                    None => self.add(name, depth)?,
                };
            }
            all
        } else if let Some(text) = self.whole.get(name.to_bytes()) {
            self.all.extend_from_slice(text);
            true
        } else {
            let start = self.all.len();
            let is_there = match self.for_screen(name) {
                Some(better) if self.add(&better, depth)? => true,
                _ => self.add(name, depth)?,
            };
            if is_there && self.keeps && is_gameplay(name) {
                self.whole.insert(name.to_bytes().to_vec(), self.all[start..].to_vec());
            }
            is_there
        };
        if is_there {
            return Ok(());
        }
        Err(text(&[b"XML file[", self.folder.to_bytes(), b"] parsing failed. Can't find include file:[", name.to_bytes(), b"]"].concat()))
    }

    /// Of a file of the interface, the one for this screen
    unsafe fn for_screen(&self, name: &CStr) -> Option<CString> {
        let rest = name.to_bytes().strip_prefix(b"ui\\")?;
        Some(text(&[b"ui\\", &layout_file(rest)[..]].concat()))
    }
}

unsafe fn gather(files: &'static dyn GameFiles, folder: &CStr, name: &CStr) -> Result<CString, CString> {
    let mut gathering = Gathering { files, folder, all: Vec::new(), whole: HashMap::new(), keeps: is_gameplay(name) };
    if gathering.add(name, 0)? { Ok(text(&gathering.all)) } else { Err(name.to_owned()) }
}

/// Whether the C function `isspace` takes it for white space
const SPACE: [bool; 256] = {
    let mut space = [false; 256];
    let mut c = 9;
    while c <= 13 {
        space[c] = true;
        c += 1;
    }
    space[32] = true;
    space
};

/// An XML file of the game, with all files that it includes and what scripts make of it. Paths of elements are names with colons between
/// them. They begin at the first element of the file, or at the one that somebody has chosen.
pub struct XmlFile {
    /// With its folder
    name: CString,
    /// One for each text that was read. A second one goes behind the first.
    trees: Vec<Tree>,
    top: *const Node,
    chosen: *const Node,
}

/// SAFETY of all: only the thread comes that runs scripts, and an element is of this file and used no longer than it.
impl XmlFile {
    pub fn empty() -> XmlFile {
        XmlFile { name: CString::default(), trees: Vec::new(), top: ptr::null(), chosen: ptr::null() }
    }
    /// From this folder of `$game_config$`. The game ends if there is no such file, or something is wrong with it.
    pub unsafe fn open(folder: &CStr, name: &CStr) -> XmlFile {
        let mut file = XmlFile::empty();
        file.load(folder, name);
        file
    }
    /// The same behind what is there already, unless scripts answer with another text: then only that is there.
    pub unsafe fn load(&mut self, folder: &CStr, name: &CStr) {
        let name = if matches!(folder.to_bytes(), b"ui" | b"UI") { text(&layout_file(name.to_bytes())) } else { name.to_owned() };
        self.name = text(&[folder.to_bytes(), b"\\", name.to_bytes()].concat());
        let content = match gather(game::files(), c"$game_config$", &self.name) {
            Ok(content) => content,
            Err(why) => return configs::stop(why.to_bytes()),
        };
        match self.of_scripts(&content) {
            Some(content) => {
                self.trees.clear();
                self.read(&content);
            }
            None => self.read(&content),
        }
    }
    /// What the scripts of mods make of it. None: it is to be read as it is.
    unsafe fn of_scripts(&self, content: &CStr) -> Option<CString> {
        const READ: &CStr = c"_G.COnXmlRead";
        if content.is_empty() {
            return None;
        }
        let bytes = content.to_bytes_with_nul();
        let content = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes); // the mark of UTF-8
        // SAFETY: only the main thread reads texts for scripts.
        unsafe { xr_rs_ai_begin() };
        let answer = ask::ask_text(READ, (Text(self.name.as_ptr()), Text(content.as_ptr().cast())));
        // One that is no text is an empty one.
        answer.or_else(|| ask::exists(READ).then(CString::default))
    }
    fn read(&mut self, content: &CStr) {
        let (tree, error) = read(content.to_bytes(), &SPACE, !self.trees.is_empty());
        if let Some(error) = error {
            configs::stop(&[b"XML file:", self.name.to_bytes(), b" value: errDescr:", error.to_bytes()].concat());
        }
        // One without nodes has no last node for the next.
        if !tree.first().is_null() {
            if let Some(last) = self.trees.last_mut() {
                last.followed_by(&tree);
            }
            self.trees.push(tree);
        }
        // SAFETY: the nodes of a tree lead to others of these trees.
        let first = self.trees.first().map_or(ptr::null(), Tree::first);
        self.top = or_null(unsafe { from_here(first) }.find(|node| node.kind == Kind::Element));
    }

    pub fn name(&self) -> &CStr {
        &self.name
    }
    /// The first element of the file. Null if it has none
    pub fn top(&self) -> *const Node {
        self.top
    }
    /// Where paths begin
    pub fn root(&self) -> *const Node {
        if self.chosen.is_null() { self.top } else { self.chosen }
    }
    pub fn chosen(&self) -> *const Node {
        self.chosen
    }
    /// Null: they begin at that of the file again. Returns the one until now
    pub fn choose(&mut self, root: *const Node) -> *const Node {
        core::mem::replace(&mut self.chosen, root)
    }
    /// Null if there is none. `index`: one of several with the same name
    pub unsafe fn node(&self, path: &CStr, index: i32) -> *const Node {
        let Some(root) = self.root().as_ref() else {
            configs::stop(&[b"NavigateToNode failed in XML file ", self.name.to_bytes()].concat());
            return ptr::null();
        };
        or_null(navigate(root, path.to_bytes(), index))
    }
}


// ---- finding ----

/// This one and those behind it
unsafe fn from_here<'a>(node: *const Node) -> impl Iterator<Item = &'a Node> {
    core::iter::successors(node.as_ref(), |node| node.next.as_ref())
}

/// Those whose value it is. That is the name of an element, but others are found too.
unsafe fn named<'a>(node: *const Node, name: &'a [u8]) -> impl Iterator<Item = &'a Node> {
    from_here(node).filter(move |node| CStr::from_ptr(node.value).to_bytes() == name)
}

unsafe fn attribute<'a>(node: &'a Node, name: &CStr) -> Option<&'a CStr> {
    let all = if node.attribute_count == 0 { &[] } else { slice::from_raw_parts(node.attributes, node.attribute_count as usize) };
    all.iter().find(|a| CStr::from_ptr(a.name) == name).map(|a| CStr::from_ptr(a.value))
}

/// `a:b:c` below a node. If there are several `a`, it is the one with that number; of the others it is the first one.
unsafe fn navigate<'a>(start: &'a Node, path: &'a [u8], index: i32) -> Option<&'a Node> {
    let mut names = path.split(|&c| c == b':').filter(|name| !name.is_empty());
    let first = named(start.first_child, names.next()?).nth(usize::try_from(index).unwrap_or(0))?;
    names.try_fold(first, |node, name| named(node.first_child, name).next())
}

unsafe fn search<'a>(start: *const Node, tag: &'a CStr, name: &CStr, value: &CStr) -> Option<&'a Node> {
    let mut next = start.as_ref();
    while let Some(node) = next {
        if node.kind == Kind::Element && CStr::from_ptr(node.value) == tag && attribute(node, name) == Some(value) {
            return Some(node);
        }
        let below = named(node.first_child, tag.to_bytes()).next().map_or(ptr::null(), ptr::from_ref);
        if let Some(found) = search(below, tag, name, value) {
            return Some(found);
        }
        next = named(node.next, tag.to_bytes()).next();
    }
    None
}

fn or_null(node: Option<&Node>) -> *const Node {
    node.map_or(ptr::null(), ptr::from_ref)
}

/// `NavigateToNodeWithAttribute`: the first `tag` with that value. One without the attribute has an empty one.
pub unsafe fn with_attribute(root: *const Node, tag: *const c_char, name: *const c_char, value: *const c_char) -> *const Node {
    let (Some(root), tag, name, value) = (root.as_ref(), CStr::from_ptr(tag).to_bytes(), CStr::from_ptr(name), CStr::from_ptr(value)) else {
        return ptr::null();
    };
    let fits = |node: Option<&Node>| node.and_then(|node| attribute(node, name)).unwrap_or_default() == value;
    let mut all = named(root.first_child, tag);
    if !tag.is_empty() && !tag.contains(&b':') {
        return or_null(all.find(|node| fits(Some(node))));
    }
    // Such a name is counted as a name and then looked for as a path
    let found = (0..).zip(all).map(|(i, _)| navigate(root, tag, i)).find(|&node| fits(node));
    or_null(found.flatten())
}

/// `SearchForAttribute`: from a node on, those behind it and, of the same name, below.
pub unsafe fn find_with(start: *const Node, tag: *const c_char, name: *const c_char, value: *const c_char) -> *const Node {
    or_null(search(start, CStr::from_ptr(tag), CStr::from_ptr(name), CStr::from_ptr(value)))
}

/// `GetNodesNum`: how many nodes with this name are below one, or how many at all without a name.
pub unsafe fn count_in(node: *const Node, name: *const c_char) -> i32 {
    let Some(node) = node.as_ref() else { return 0 };
    let count = if name.is_null() { from_here(node.first_child).count() } else { named(node.first_child, CStr::from_ptr(name).to_bytes()).count() };
    count as i32
}

/// `Read`: the text in a node, or null if it does not begin with one.
pub unsafe fn words_in(node: *const Node) -> *const c_char {
    let first = node.as_ref().and_then(|node| node.first_child.as_ref());
    first.filter(|first| first.kind == Kind::Text).map_or(ptr::null(), |first| first.value)
}

/// `ReadAttrib`: null if there is none.
pub unsafe fn attribute_of(node: *const Node, name: *const c_char) -> *const c_char {
    node.as_ref().and_then(|node| attribute(node, CStr::from_ptr(name))).map_or(ptr::null(), CStr::as_ptr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_system::game::GameFile;

    struct Folder(Vec<(&'static str, String)>);

    impl GameFiles for Folder {
        fn exists(&self, _: Option<&CStr>, name: &[u8]) -> bool {
            self.open(name).is_some()
        }
        fn path_in(&self, _: &CStr, name: &[u8]) -> Vec<u8> {
            name.to_vec()
        }
        fn open(&self, path: &[u8]) -> Option<GameFile> {
            self.0.iter().find(|(name, _)| name.as_bytes() == path).map(|(_, text)| text.clone().into_bytes().into())
        }
        fn list(&self, _: &[u8], _: &[u8]) -> Vec<Vec<u8>> {
            Vec::new()
        }
    }

    fn gather(files: Vec<(&'static str, String)>) -> (bool, String) {
        let answer = unsafe { super::gather(Box::leak(Box::new(Folder(files))), c"$f$", c"a") };
        (answer.is_err(), answer.unwrap_or_else(|wrong| wrong).into_string().unwrap())
    }

    #[test]
    fn what_ended_the_game() {
        // a line that is longer than the buffer was
        let long = "x".repeat(5000);
        assert_eq!(gather(vec![("a", long.clone())]), (false, long + "\r\n"));
        // files in each other
        let (is_wrong, text) = gather(vec![("a", "#include \"b\"".into()), ("b", "#include \"a\"".into())]);
        assert!(is_wrong && text.contains("Too many files in each other"), "{text}");
        assert_eq!(gather(vec![]), (true, "a".into()));
    }
}

//! What the game finds by its id in a list of XML files: dialogs, profiles and characters. From
//! `xml_str_id_loader.h` in `src/xrServerEntities`.
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

use super::settings;
use super::xml_files::XmlFile;
use super::xml_tree::{Kind, Node};
use crate::configs::{self, shared, SharedStr};
use crate::core_code::text::items;
use crate::num::{atof, atoi};
use core::ffi::{c_char, c_void, CStr};
use core::iter::successors;
use core::ptr::{self, null_mut};
use core::sync::atomic::AtomicPtr;
use std::collections::{HashMap, HashSet};
use std::ffi::CString;

/// Finds what is in a node as `CUIXml` does. A name is looked for among nodes of every kind.
impl Node {
    fn value(&self) -> &CStr {
        // SAFETY: a node of a tree always has one.
        unsafe { CStr::from_ptr(self.value) }
    }

    fn nodes(&self) -> impl Iterator<Item = &Node> {
        // SAFETY: the pointers of a tree lead to its own nodes, or are null.
        unsafe { successors(self.first_child.as_ref(), |n| n.next.as_ref()) }
    }

    pub fn children<'a>(&'a self, name: &'a CStr) -> impl Iterator<Item = &'a Node> {
        self.nodes().filter(move |n| n.value() == name)
    }

    pub fn child<'a>(&'a self, name: &'a CStr) -> Option<&'a Node> {
        self.children(name).next()
    }

    /// The text at its beginning
    pub fn words(&self) -> Option<&CStr> {
        self.nodes().next().filter(|n| n.kind == Kind::Text).map(Node::value)
    }

    pub fn attribute(&self, name: &CStr) -> Option<&CStr> {
        // SAFETY: a node has as many attributes as it says. They lie in its tree.
        unsafe {
            let found = (0..self.attribute_count as usize).map(|i| &*self.attributes.add(i)).find(|a| CStr::from_ptr(a.name) == name)?;
            (!found.value.is_null()).then(|| CStr::from_ptr(found.value))
        }
    }

    /// `Read` of the first child with this name
    pub fn text<'a>(&'a self, child: &'a CStr) -> Option<&'a CStr> {
        self.child(child)?.words()
    }

    pub fn int(&self, child: &CStr) -> Option<i32> {
        self.text(child).map(|t| atoi(t.to_bytes()))
    }

    pub fn float(&self, child: &CStr) -> Option<f32> {
        self.text(child).map(|t| atof(t.to_bytes()) as f32)
    }

    pub fn int_attribute(&self, name: &CStr) -> Option<i32> {
        self.attribute(name).map(|t| atoi(t.to_bytes()))
    }
}

/// All `tag` at the top of these files of `gameplay`, which have commas between their names. The elements live as long as the files.
/// The game ends without a file, and if an element has no `id`, or one that is there already.
///
/// # Safety
/// As for [`XmlFile`]
pub unsafe fn read(files: &CStr, tag: &CStr) -> (Vec<XmlFile>, Vec<(CString, *const Node)>) {
    let (mut all, mut found, mut known) = (Vec::new(), Vec::new(), HashSet::new());
    for name in items(files, b',') {
        let file = XmlFile::open(c"gameplay", &CString::new([&name[..], b".xml"].concat()).unwrap_or_default());
        let Some(top) = file.top().as_ref() else { continue };
        for (number, node) in top.children(tag).enumerate() {
            let Some(id) = node.attribute(c"id") else {
                configs::stop(&[format!("id for item don't set, number {number} in ").as_bytes(), &name].concat());
                break;
            };
            if !known.insert(id.to_owned()) {
                configs::stop(&[b"duplicate item id: ", id.to_bytes()].concat());
            }
            found.push((id.to_owned(), ptr::from_ref(node)));
        }
        all.push(file);
    }
    (all, found)
}
/// What is asked for is not there: says what is, and ends the game.
pub fn missing<'a>(id: &CStr, all: impl Iterator<Item = &'a CStr>) {
    settings::say([b"item with id [", id.to_bytes(), b"] not found in files:"].concat());
    for (i, known) in all.enumerate() {
        settings::say([format!("[{i}]=[").as_bytes(), known.to_bytes(), b"]"].concat());
    }
    configs::stop(&[b"item not found, id: ", id.to_bytes()].concat());
}

/// One of them, for [`Items`]
pub struct Item {
    pub id: SharedStr,
    pub node: *const Node,
    /// What was read from it, if it was. Who does that frees it.
    pub shared: AtomicPtr<c_void>,
}

/// Profiles or characters
pub struct Items {
    all: Vec<Item>,
    /// By where the text of the id is: equal shared texts are the same one.
    by_id: HashMap<*const c_char, usize>,
    /// All nodes are in them.
    _files: Vec<XmlFile>,
}

impl Items {
    /// # Safety
    /// As for [`read`]
    pub unsafe fn read(files: &CStr, tag: &CStr) -> Items {
        let (files, found) = unsafe { read(files, tag) };
        let all = found.into_iter().map(|(id, node)| Item { id: shared(id.to_bytes()), node, shared: AtomicPtr::new(null_mut()) });
        let all: Vec<_> = all.collect();
        Items { by_id: all.iter().enumerate().map(|(at, item)| (item.id.c_text(), at)).collect(), all, _files: files }
    }

    pub fn all(&self) -> &[Item] {
        &self.all
    }

    /// The game ends if there is none.
    pub fn find(&self, id: &SharedStr) -> &Item {
        let Some(&at) = self.by_id.get(&id.c_text()) else {
            // SAFETY: shared texts
            missing(&CString::new(id.text()).unwrap_or_default(), self.all.iter().map(|item| unsafe { CStr::from_ptr(item.id.c_text()) }));
            unreachable!("the game has ended");
        };
        &self.all[at]
    }

    /// The game ends if there are not so many.
    pub fn at(&self, at: i32) -> &Item {
        self.all.get(at as usize).unwrap_or_else(|| {
            configs::stop(b"item by index not found in files");
            unreachable!("the game has ended")
        })
    }
}

//! Finding what the renderer has loaded: textures, targets and shaders by name, and shaders, passes,
//! states and lists by what they are made of, so that the same thing is not made twice. Also the names
//! in a list like `a,b` and the parts of `shaders.xr`. Ported from `ResourceManager*.cpp` and
//! `dx10ResourceManager_Resources.cpp`, where the lists are searched one by one.
//!
//! The things themselves are C++ objects, or those of `shaders.rs`. Here they are numbers: their addresses.

use crate::core_code::stream::Reader;
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_char;
use std::hash::{BuildHasherDefault, Hash, Hasher};

type Address = usize;

/// Quick, for names and addresses that nobody chooses to harm us.
#[derive(Default)]
pub(super) struct Mixer(u64);
impl Mixer {
    fn mix(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(26) ^ x).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}
impl Hasher for Mixer {
    fn write(&mut self, bytes: &[u8]) {
        let mut words = bytes.chunks_exact(8);
        for w in &mut words {
            self.mix(u64::from_le_bytes(w.try_into().unwrap()));
        }
        let rest = words.remainder();
        if !rest.is_empty() {
            let mut last = [0; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.mix(u64::from_le_bytes(last));
        }
    }
    fn write_u8(&mut self, x: u8) {
        self.mix(x.into());
    }
    fn write_usize(&mut self, x: usize) {
        self.mix(x as u64);
    }
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }
}
pub(super) type Quick = BuildHasherDefault<Mixer>;

// ---- By name -----------------------------------------------------------------------------------

/// A name that belongs to C++, and stays where it is as long as its thing is in the table.
#[derive(Clone, Copy)]
struct Name {
    start: *const u8,
    length: usize,
}
impl Name {
    /// # Safety
    /// `name` ends with a zero.
    unsafe fn new(name: *const c_char) -> Name {
        Name { start: name.cast(), length: std::ffi::CStr::from_ptr(name).count_bytes() }
    }
    fn bytes(&self) -> &[u8] {
        // SAFETY: see above
        unsafe { std::slice::from_raw_parts(self.start, self.length) }
    }
}
impl PartialEq for Name {
    fn eq(&self, other: &Name) -> bool {
        self.bytes() == other.bytes()
    }
}
impl Eq for Name {}
impl PartialOrd for Name {
    fn partial_cmp(&self, other: &Name) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
/// As `strcmp`
impl Ord for Name {
    fn cmp(&self, other: &Name) -> std::cmp::Ordering {
        self.bytes().cmp(other.bytes())
    }
}
impl Hash for Name {
    fn hash<H: Hasher>(&self, h: &mut H) {
        h.write(self.bytes());
        h.write_usize(self.length);
    }
}

/// `std::pair<const char*, T*>`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    name: *const c_char,
    thing: Address,
}
impl Entry {
    pub(super) fn thing(&self) -> Address {
        self.thing
    }
    /// With its zero
    pub(super) fn text(&self) -> *const c_char {
        self.name
    }
    pub(super) fn name(&self) -> &[u8] {
        // SAFETY: as those of `Name`
        unsafe { std::ffi::CStr::from_ptr(self.name) }.to_bytes()
    }
}
/// In place of a `std::map` with names as keys
#[derive(Default)]
pub struct Names {
    find: HashMap<Name, Entry, Quick>,
    /// For going through all of them
    order: BTreeMap<Name, Entry>,
    /// Where `next_batch` goes on. A copy, for that one may be gone by then. Empty: from the start
    mark: Vec<u8>,
}
impl Names {
    pub(super) fn thing(&self, name: &std::ffi::CStr) -> Option<Address> {
        let name = Name { start: name.as_ptr().cast(), length: name.count_bytes() };
        self.find.get(&name).map(Entry::thing)
    }
    /// # Safety
    /// `name` does not change or go away before it is taken out.
    pub(super) unsafe fn add(&mut self, name: *const c_char, thing: Address) {
        self.insert(Name::new(name), Entry { name, thing });
    }
    pub(super) fn take(&mut self, name: &std::ffi::CStr) {
        self.remove(Name { start: name.as_ptr().cast(), length: name.count_bytes() });
    }
    /// In the order of their names
    pub(super) fn all(&self) -> impl Iterator<Item = &Entry> {
        self.order.values()
    }
    /// The next `count` of them after those of the last call. At the end it stops; the call after that is from the start.
    pub(super) fn next_batch(&mut self, count: usize, mut each: impl FnMut(&Entry)) {
        let mark = Name { start: self.mark.as_ptr(), length: self.mark.len() };
        let from = if self.order.range(mark..).next().is_some() { mark } else { Name { length: 0, ..mark } };
        let mut rest = self.order.range(from..);
        for (_, entry) in rest.by_ref().take(count) {
            each(entry);
        }
        let mark = rest.next().map(|(name, _)| name.bytes().to_vec());
        self.mark = mark.unwrap_or_default();
    }
    fn insert(&mut self, name: Name, entry: Entry) -> bool {
        if self.find.contains_key(&name) {
            return false;
        }
        self.find.insert(name, entry);
        self.order.insert(name, entry);
        true
    }
    fn remove(&mut self, name: Name) -> bool {
        self.order.remove(&name);
        self.find.remove(&name).is_some()
    }
}

// ---- By content --------------------------------------------------------------------------------

/// Things of one kind. What makes two of them equal is given as numbers: addresses of parts, flags.
#[derive(Default)]
pub struct Contents {
    /// In the order in which they were added. There is more than one only if somebody adds a second one
    /// without asking.
    find: HashMap<Box<[u64]>, Vec<Address>, Quick>,
    things: HashMap<Address, (u64, Box<[u64]>), Quick>,
    added: u64,
}
impl Contents {
    pub(super) fn find(&self, content: &[u64]) -> Address {
        self.find.get(content).map_or(0, |same| same[0])
    }
    pub(super) fn add(&mut self, thing: Address, content: &[u64]) {
        self.remove(thing);
        self.find.entry(content.into()).or_default().push(thing);
        self.things.insert(thing, (self.added, content.into()));
        self.added += 1;
    }
    pub(super) fn has(&self, thing: Address) -> bool {
        self.things.contains_key(&thing)
    }
    pub(super) fn count(&self) -> usize {
        self.things.len()
    }
    /// In any order
    pub(super) fn things(&self) -> impl Iterator<Item = Address> + '_ {
        self.things.keys().copied()
    }
    pub(super) fn remove(&mut self, thing: Address) -> bool {
        let Some((_, content)) = self.things.remove(&thing) else { return false };
        if let Some(same) = self.find.get_mut(&content) {
            same.retain(|&t| t != thing);
            if same.is_empty() {
                self.find.remove(&content);
            }
        }
        true
    }
    /// In the order in which they were added
    pub(super) fn in_order(&self) -> Vec<Address> {
        let mut all = vec![0; self.things.len()];
        self.all(&mut all);
        all
    }
    fn all(&self, out: &mut [Address]) {
        let mut all: Vec<_> = self.things.iter().map(|(&thing, (added, _))| (*added, thing)).collect();
        all.sort_unstable();
        for (to, (_, thing)) in out.iter_mut().zip(all) {
            *to = thing;
        }
    }
}

// ---- Texts and files ---------------------------------------------------------------------------

/// `fix_texture_name`: without its extension, if it is one of a texture.
pub(super) fn without_extension(name: &[u8]) -> &[u8] {
    let Some(dot) = name.iter().rposition(|&c| c == b'.') else { return name };
    let known: [&[u8]; 5] = [b".tga", b".dds", b".bmp", b".ogm", b".gif"];
    if known.iter().any(|k| name[dot..].eq_ignore_ascii_case(k)) { &name[..dot] } else { name }
}
/// `_ParseList`: the names in `a,b`. An empty one counts, but not at the end.
pub(super) fn names_in(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    let list = if list.is_empty() { b"$null" } else { list };
    let mut names = list.split(|&c| c == b',').peekable();
    std::iter::from_fn(move || {
        let name = names.next()?;
        if name.is_empty() && names.peek().is_none() {
            return None;
        }
        Some(without_extension(name))
    })
}

/// `LibraryPart`: a part of `shaders.xr`
#[repr(C)]
#[derive(Debug, PartialEq)]
pub struct Part {
    pub(super) kind: u32,
    pub(super) size: u32,
    /// With its zero
    pub(super) name: *const u8,
    pub(super) data: *const u8,
}
const CONSTANT: u32 = 0;
const MATRIX: u32 = 1;
pub(super) const BLENDER: u32 = 2;
/// Four `WaveForm`, and two numbers with five of them
const SIZES: [usize; 2] = [4 * 20, 8 + 5 * 20];
/// `CBlender_DESC`
const DESCRIPTION: usize = 8 + 128 + 32 + 4 + 4;
/// Longest name that C++ has room for, with its zero
const LONGEST: usize = 256;
/// Most that a packed part can become
const MOST: usize = 64 << 20;

/// What `shaders.xr` has. The parts are places in the file or in what was packed there.
pub struct Library {
    parts: Vec<Part>,
    unpacked: Vec<Vec<u8>>,
}
impl Library {
    /// `open_chunk`: an empty chunk is none. The inner `None`: it cannot be read.
    /// With what is behind it in the file, and its size.
    fn chunk(&mut self, r: &mut Reader, data: *const [u8], id: u32) -> Option<Option<(*const [u8], usize)>> {
        let Some(found) = r.find_chunk(id) else { return Some(None) };
        if found.size == 0 {
            return Some(None);
        }
        // SAFETY: `data` is the file or in `unpacked`, whose contents stay where they are.
        let chunk = unsafe { &*data }.get(r.tell() as usize..)?;
        let size = chunk.len().min(found.size as usize);
        if !found.compressed {
            return Some(Some((chunk, size)));
        }
        self.unpacked.push(crate::lzhuf::decompress(&chunk[..size], MOST).ok()?);
        self.unpacked.last().map(|u| Some((&raw const u[..], u.len())))
    }
    /// Constants, matrices and blenders, in this order. `None`: the rest cannot be read.
    fn read(&mut self, file: *const [u8]) -> Option<()> {
        // SAFETY: as above
        let mut r = Reader::new(unsafe { &*file }).ok()?;
        for kind in [CONSTANT, MATRIX] {
            let Some(chunk) = self.chunk(&mut r, file, kind)? else { continue };
            let (chunk, size) = (unsafe { &*chunk.0 }, chunk.1);
            let mut rest = chunk;
            while !rest.is_empty() && chunk.len() - rest.len() < size {
                let end = rest.iter().position(|&c| c == 0).filter(|&n| n < LONGEST)?;
                let data = rest.get(end + 1..end + 1 + SIZES[kind as usize])?;
                self.parts.push(Part { kind, size: data.len() as u32, name: rest.as_ptr(), data: data.as_ptr() });
                rest = &rest[end + 1 + data.len()..];
            }
        }
        if let Some(blenders) = self.chunk(&mut r, file, BLENDER)? {
            let (blenders, size) = blenders;
            let mut r = Reader::within(unsafe { &*blenders }, size).ok()?;
            for id in 0.. {
                let Some((data, _)) = self.chunk(&mut r, blenders, id)? else { break };
                // All that is behind it too: the C++ did not look where a blender ends.
                let data = unsafe { &*data };
                // The name in it comes after the kind of blender.
                let name = data.get(..DESCRIPTION)?[8..].as_ptr();
                self.parts.push(Part { kind: BLENDER, size: data.len() as u32, name, data: data.as_ptr() });
            }
        }
        Some(())
    }
}

// ---- For the rig oracle/blenders ----------------------------------------------------------------

/// The parts of `shaders.xr`. `whole`: 0 if something is wrong after them.
/// # Safety
/// There are `size` bytes at `file`, and they stay as long as the library.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_library_read(file: *const u8, size: u32, parts: &mut *const Part, count: &mut u32, whole: &mut u32) -> *mut Library {
    let mut library = Box::new(Library { parts: Vec::new(), unpacked: Vec::new() });
    *whole = library.read(std::ptr::slice_from_raw_parts(file, size as usize)).is_some().into();
    *parts = library.parts.as_ptr();
    *count = library.parts.len() as u32;
    Box::into_raw(library)
}
/// # Safety
/// `library` is from `xr_rs_library_read` and not used again.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_library_delete(library: *mut Library) {
    drop(Box::from_raw(library));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_lists() {
        fn names(s: &str) -> Vec<&str> {
            names_in(s.as_bytes()).map(|n| std::str::from_utf8(n).unwrap()).collect()
        }
        assert_eq!(names(""), ["$null"]);
        assert_eq!(names("Act\\A.TGA,b.b.dds,c.thm"), ["Act\\A", "b.b", "c.thm"]);
        assert_eq!(names("a,,b,"), ["a", "", "b"]);
        assert_eq!(names(","), [""]);
    }
    #[test]
    fn first_of_equal_things() {
        let mut c = Contents::default();
        c.add(10, &[1, 2]);
        c.add(20, &[1, 2]);
        c.add(5, &[1]);
        assert_eq!((c.find(&[1, 2]), c.find(&[1]), c.find(&[2])), (10, 5, 0));
        assert!(c.remove(10) && !c.remove(10));
        assert_eq!(c.find(&[1, 2]), 20);
        let mut all = [0; 2];
        c.all(&mut all);
        assert_eq!(all, [20, 5]);
    }
    #[test]
    fn in_the_order_of_names() {
        let mut t = Names::default();
        let names = [c"b", c"a\\x", c"a", c"\xE4"];
        for (i, n) in names.iter().enumerate() {
            assert!(t.insert(unsafe { Name::new(n.as_ptr()) }, Entry { name: n.as_ptr(), thing: i + 1 }));
        }
        assert!(!t.insert(unsafe { Name::new(c"b".as_ptr()) }, Entry { name: c"b".as_ptr(), thing: 9 }));
        assert_eq!(t.all().map(|e| e.thing).collect::<Vec<_>>(), [3, 2, 1, 4]);
    }
}

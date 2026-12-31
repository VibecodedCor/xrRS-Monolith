//! The store of motions: what is in the files with motions, once for all models. The C++ had `motions_container`,
//! `motions_value`, `CPartition` and `CMotionDef` in `src/xrEngine/SkeletonMotions.cpp`.
//!
//! A [`MotionSet`] is one file. The game holds pointers into it (`CMotionDef`, `CMotion`), so nothing in it moves as long as
//! it is there. Two things in it can change, while other threads look at them: the parts of the body, which a text file
//! beside the model may set otherwise, and the marks of a motion, which scripts may replace. What was there before stays in
//! memory until the whole set goes.
//!
//! Keys that are the same in several motions are in memory once, see [`KeyPool`].

use crate::core_code::stream::Chunk;
use super::{Keys, R_KEY_ABSENT, SAMPLE_FPS, SAMPLE_SPF, T_KEY_16_BIT, T_KEY_PRESENT};
use crate::graphics::motion_file::{self, Damage, Interval, MotionFile, Problem, Track, MOST_PARTS};
use crate::graphics::skeleton::{self, Skeleton};
use crate::math::scalar::i_floor;
use crate::math::Vec3;
use core::arch::x86_64::*;
use core::ffi::{c_char, CStr};
use core::sync::atomic::{AtomicPtr, AtomicU16, AtomicU32, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::alloc::{alloc, dealloc, handle_alloc_error, Layout};
use std::collections::HashMap;
use std::ffi::CString;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// `OGF_S_SMPARAMS`, `OGF_S_MOTIONS`
const PARAMS: u32 = 15;
const MOTIONS: u32 = 14;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- keys --------------------------------------------------------------------------------

/// `CMotion`: one motion of one bone.
#[repr(C)]
pub struct StoredMotion {
    /// 8 bits of flags, 24 bits of how many keys there are
    flags_count: u32,
    init_t: Vec3,
    size_t: Vec3,
    /// The address of the turns, or the only turn itself
    turns: u64,
    /// The address of the places, or 0
    places: *const u8,
}

impl StoredMotion {
    /// What the C++ had for a motion that is not in the file: no keys
    const NOTHING: StoredMotion =
        StoredMotion { flags_count: 0, init_t: Vec3::ZERO, size_t: Vec3::ZERO, turns: 0, places: core::ptr::null() };

    /// `CMotion::GetLength`, in seconds
    pub(in crate::graphics) fn length(&self) -> f32 {
        (self.flags_count >> 8) as f32 * SAMPLE_SPF
    }
    #[inline(always)]
    fn has(&self, flag: u32) -> bool {
        self.flags_count & flag != 0
    }
    #[inline(always)]
    pub(super) fn open(&self) -> Keys {
        Keys {
            keys_r: if self.has(R_KEY_ABSENT) { (&raw const self.turns).cast() } else { self.turns as usize as *const _ },
            keys_t8: self.places.cast(),
            keys_t16: self.places.cast(),
            flags: self.flags_count & 0xFF,
            count: self.flags_count >> 8,
            init_t: self.init_t,
            size_t: self.size_t,
        }
    }

    /// Has the keys around `time` brought into the cache. Only a hint: it need not be right.
    #[inline(always)]
    pub(super) fn fetch_keys(&self, time: f32) {
        let count = self.flags_count >> 8;
        let frame = i_floor(time * SAMPLE_FPS) as u32;
        let i = if frame < count { frame } else { frame.checked_rem(count).unwrap_or(0) } as usize;
        if !self.has(R_KEY_ABSENT) {
            fetch((self.turns as usize as *const [i16; 4]).wrapping_add(i));
        }
        if self.has(T_KEY_PRESENT) {
            fetch(self.places.wrapping_add(i * if self.has(T_KEY_16_BIT) { 6 } else { 3 }));
        }
    }

    /// The keys that are in the pool
    fn kept(&self) -> [*const u8; 2] {
        [if self.has(R_KEY_ABSENT) { core::ptr::null() } else { self.turns as usize as *const u8 }, self.places]
    }
}

#[inline(always)]
pub(super) fn fetch<T>(p: *const T) {
    // SAFETY: a hint, which may be given for any address.
    unsafe { _mm_prefetch::<_MM_HINT_T0>(p.cast()) }
}

/// Before the bytes of some keys
#[repr(C)]
struct Block {
    /// Another one with the same checksum
    next: *mut Block,
    uses: u32,
    crc: u32,
    len: usize,
}

impl Block {
    const HEADER: usize = size_of::<Block>();
    fn layout(len: usize) -> Layout {
        Layout::from_size_align(Self::HEADER + len, align_of::<Block>()).expect("keys are from a file of less than 2 GiB")
    }
    /// # Safety
    /// `this` is one of the pool.
    unsafe fn bytes<'a>(this: *const Block) -> &'a [u8] {
        core::slice::from_raw_parts(this.cast::<u8>().add(Self::HEADER), (*this).len)
    }
}

/// The checksum is already as good as a hash.
#[derive(Default)]
struct AsItIs(u64);
impl Hasher for AsItIs {
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|&b| self.0 = self.0 << 8 | u64::from(b));
    }
    fn write_u32(&mut self, n: u32) {
        // The table looks at the highest bits too.
        self.0 = u64::from(n).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

/// Keys, by the checksum in the file. Each is there once, and counts its uses. (`smem_container`)
struct KeyPool(HashMap<u32, *mut Block, BuildHasherDefault<AsItIs>>);

// SAFETY: the blocks belong to the pool, which has a lock.
unsafe impl Send for KeyPool {}

static KEYS: Mutex<KeyPool> = Mutex::new(KeyPool(HashMap::with_hasher(BuildHasherDefault::new())));

impl KeyPool {
    /// One use of these bytes, for [`KeyPool::give_back`]
    fn keep(&mut self, crc: u32, bytes: &[u8]) -> *const u8 {
        let first = self.0.entry(crc).or_insert(core::ptr::null_mut());
        // SAFETY: all blocks in the list are there, and only the owner of the pool changes them.
        unsafe {
            let mut block = *first;
            while !block.is_null() && Block::bytes(block) != bytes {
                block = (*block).next;
            }
            if block.is_null() {
                let layout = Block::layout(bytes.len());
                block = alloc(layout).cast();
                if block.is_null() {
                    handle_alloc_error(layout);
                }
                block.write(Block { next: *first, uses: 0, crc, len: bytes.len() });
                let to = block.cast::<u8>().add(Block::HEADER);
                to.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
                *first = block;
            }
            (*block).uses += 1;
            block.cast::<u8>().add(Block::HEADER)
        }
    }

    /// # Safety
    /// `keys` is null or from [`KeyPool::keep`], and this use is over.
    unsafe fn give_back(&mut self, keys: *const u8) {
        if keys.is_null() {
            return;
        }
        let block = keys.sub(Block::HEADER).cast_mut().cast::<Block>();
        (*block).uses -= 1;
        if (*block).uses != 0 {
            return;
        }
        let crc = (*block).crc;
        if let Some(first) = self.0.get_mut(&crc) {
            let mut link: *mut *mut Block = first;
            while *link != block {
                link = &raw mut (**link).next;
            }
            *link = (*block).next;
            if first.is_null() {
                self.0.remove(&crc);
            }
        }
        dealloc(block.cast(), Block::layout((*block).len));
    }
}

// ---- one file ----------------------------------------------------------------------------

/// `XrRsList`
#[repr(C)]
pub struct List<T> {
    first: *const T,
    count: u32,
}
impl<T> List<T> {
    const NOTHING: List<T> = List { first: core::ptr::null(), count: 0 };
    fn of(items: &[T]) -> List<T> {
        List { first: items.as_ptr(), count: items.len() as u32 }
    }
    fn all(&self) -> &[T] {
        if self.count == 0 {
            return &[];
        }
        // SAFETY: there are so many, as long as the list.
        unsafe { core::slice::from_raw_parts(self.first, self.count as usize) }
    }
}

/// `motion_marks`
#[repr(C)]
pub struct Marks {
    name: *const c_char,
    intervals: List<Interval>,
}
impl Marks {
    /// They only last as long as the text and the times.
    pub(crate) fn new(name: &std::ffi::CStr, times: &[Interval]) -> Marks {
        Marks { name: name.as_ptr(), intervals: List::of(times) }
    }
    pub(crate) fn name(&self) -> *const c_char {
        self.name
    }
    pub(crate) fn times(&self) -> &[Interval] {
        self.intervals.all()
    }
}

/// `CMotionDef`
#[repr(C)]
pub struct Definition {
    bone_or_part: u16,
    motion: u16,
    speed: u16,
    power: u16,
    accrue: u16,
    falloff: u16,
    /// Scripts may change them while the motion plays.
    flags: AtomicU16,
    marks: List<Marks>,
}

/// What the file has as whole numbers. `CMotionDef::Accrue` and the like
impl Definition {
    const MORE: f32 = 1.5;

    fn number(part: u16) -> f32 {
        part as f32 / 655.35
    }
    pub(crate) fn bone_or_part(&self) -> u16 {
        self.bone_or_part
    }
    pub(crate) fn speed(&self) -> f32 {
        Self::number(self.speed)
    }
    pub(crate) fn accrue(&self) -> f32 {
        Self::MORE * Self::number(self.accrue)
    }
    pub(crate) fn falloff(&self) -> f32 {
        Self::MORE * Self::number(self.falloff)
    }
    pub(crate) fn power(&self) -> f32 {
        Self::number(self.power)
    }
    /// `esmSyncPart`
    pub(crate) fn keeps_step(&self) -> bool {
        self.is(1 << 3)
    }
    /// `esmRootMover`
    pub(crate) fn leads(&self) -> bool {
        self.is(1 << 5)
    }
    /// `esmIdle`
    pub(crate) fn stands(&self) -> bool {
        self.is(1 << 6)
    }
    pub(crate) fn marked_feet(&self) -> u32 {
        self.marks.count
    }
    /// The times of a foot on the ground, if there are any for this one
    pub(crate) fn marks(&self, foot: u32) -> Option<&[Interval]> {
        self.marks.all().get(foot as usize).map(|marks| marks.intervals.all())
    }
    pub(crate) fn all_marks(&self) -> &[Marks] {
        self.marks.all()
    }
    /// Its marks, each with its name and all of its times
    pub(crate) fn named_marks(&self) -> impl Iterator<Item = (&CStr, Interval)> {
        let marks = self.marks.all().iter();
        // SAFETY: the names of marks are texts, as long as the motion.
        marks.flat_map(|mark| mark.intervals.all().iter().map(|&times| (unsafe { CStr::from_ptr(mark.name) }, times)))
    }
    /// `esmSkipFirstFrame`
    pub(crate) fn skips_first(&self) -> bool {
        self.is(1 << 8)
    }
    fn is(&self, flag: u16) -> bool {
        self.flags() & flag != 0
    }
    pub(crate) fn flags(&self) -> u16 {
        self.flags.load(Relaxed)
    }
    /// Instead of those it has, or besides them. For all models that have the motion
    pub(crate) fn set_flags(&self, flags: u16, instead: bool) {
        if instead {
            self.flags.store(flags, Relaxed);
        } else {
            self.flags.fetch_or(flags, Relaxed);
        }
    }
    /// `esmStopAtEnd`
    pub(crate) fn stops(&self) -> bool {
        self.is(1 << 1)
    }
}

/// Marks of a motion, and their memory
struct OwnMarks {
    marks: Box<[Marks]>,
    _intervals: Box<[Interval]>,
    /// Empty for those of the file, whose names are with the others
    _names: Box<[CString]>,
}

/// `CPartDef`
struct Part {
    /// With a zero at the end. `None` if nobody has given it one.
    name: Option<Box<[u8]>>,
    bones: Box<[u32]>,
}

/// `motions_value`: a file with motions. `XrRsMotionSet`
pub struct MotionSet {
    /// With a zero at the end
    path: Box<[u8]>,
    /// The marks in them can change.
    definitions: *mut [Definition],
    /// For each `Kind`: names, sorted, and which definition has it. Of two with one name the first counts.
    names: [Box<[(&'static CStr, u16)]>; 3],
    /// What `names` points to
    text: *mut [u8],
    /// The first `part_count` are there. One can only take the place of another.
    parts: [AtomicPtr<Part>; MOST_PARTS],
    part_count: AtomicU32,
    /// All parts and marks there ever were: other threads may still be looking at them.
    old_parts: Mutex<Vec<*mut Part>>,
    old_marks: Mutex<Vec<OwnMarks>>,
    /// Names of bones with a zero at the end, sorted, and where in `motions` those of each begin
    bones: Box<[(Box<[u8]>, u32)]>,
    motions: Box<[StoredMotion]>,
    motions_of_bone: u32,
}

// SAFETY: what can change does so in a way that fits other threads, see above.
unsafe impl Send for MotionSet {}
unsafe impl Sync for MotionSet {}

impl MotionSet {
    fn new(path: &CStr, file: MotionFile, keys: &[u8], skeleton: &Skeleton) -> MotionSet {
        let mut intervals = file.intervals.into_boxed_slice();
        let at = intervals.as_mut_ptr();
        // SAFETY: nobody changes the text, and it goes with this.
        let text: &'static [u8] = unsafe { &*Box::into_raw(file.text.into_boxed_slice()) };
        let name = |at: u32| CStr::from_bytes_until_nul(&text[at as usize..]).unwrap_or_default();
        let marks: Box<[Marks]> = file
            .marks
            .iter()
            .map(|m| Marks {
                name: name(m.name).as_ptr(),
                intervals: List { first: at.wrapping_add(m.first_interval as usize), count: m.intervals },
            })
            .collect();
        let definitions: Box<[Definition]> = file
            .defs
            .iter()
            .map(|d| Definition {
                bone_or_part: d.bone_or_part,
                motion: d.motion,
                speed: d.speed,
                power: d.power,
                accrue: d.accrue,
                falloff: d.falloff,
                flags: AtomicU16::new(d.flags),
                marks: List::of(&marks[d.first_mark as usize..][..d.marks as usize]),
            })
            .collect();
        let sorted = |wanted: &dyn Fn(bool) -> bool| {
            let of_kind = file.defs.iter().enumerate().filter(|(_, d)| wanted(d.is_fx));
            let mut names: Vec<(&'static CStr, u16)> = of_kind.map(|(i, d)| (name(d.name), i as u16)).collect();
            names.sort();
            names.dedup_by_key(|n| n.0);
            names.into_boxed_slice()
        };
        let names = [sorted(&|_| true), sorted(&|fx| !fx), sorted(&|fx| fx)];

        // Two bones with one name have the same motions, those of the first.
        let mut bones: Vec<(Box<[u8]>, u32)> = Vec::new();
        let mut place = vec![0; skeleton.parents().len()];
        for (name, bone) in skeleton.names() {
            if bones.last().is_none_or(|(last, _)| **last != *name) {
                bones.push((name.into(), bones.len() as u32 * file.motions));
            }
            place[bone as usize] = bones.len() - 1;
        }
        let mut motions: Vec<StoredMotion> = Vec::new();
        motions.resize_with(bones.len() * file.motions as usize, || StoredMotion::NOTHING);
        for t in &file.tracks {
            let to = &mut motions[place[t.bone as usize] * file.motions as usize + t.motion as usize];
            let before = core::mem::replace(to, stored(t, keys));
            give_back(core::slice::from_ref(&before));
        }

        let set = MotionSet {
            path: path.to_bytes_with_nul().into(),
            definitions: Box::into_raw(definitions),
            names,
            parts: Default::default(),
            part_count: AtomicU32::new(0),
            old_parts: Mutex::default(),
            old_marks: Mutex::new(vec![OwnMarks { marks, _intervals: intervals, _names: Box::default() }]),
            bones: bones.into(),
            motions: motions.into(),
            motions_of_bone: file.motions,
            text: core::ptr::from_ref(text).cast_mut(),
        };
        for (i, p) in file.parts.iter().enumerate() {
            let bones = &file.part_bones[p.first_bone as usize..][..p.bones as usize];
            set.set_part(i, Some(name(p.name)), bones);
        }
        set
    }

    /// `CPartition::part`: the bones of a part, as numbers. `None` if there is no such part.
    #[inline(always)]
    pub(super) fn part(&self, i: u16) -> Option<&[u32]> {
        self.whole_part(i).map(|p| &*p.bones)
    }
    fn whole_part(&self, i: u16) -> Option<&Part> {
        // SAFETY: it stays as long as this, even if there is another in its place.
        unsafe { self.parts.get(usize::from(i))?.load(Acquire).as_ref() }
    }

    /// Changes a part. Without a name it keeps the one it has. Models that move with these parts already get the change
    /// too, as in the C++; mostly there is none, because every model of a kind says the same.
    pub(in crate::graphics) fn set_part(&self, i: usize, name: Option<&CStr>, bones: &[u32]) {
        let mut all = lock(&self.old_parts);
        let mut put = |i: usize, part: Part| {
            let part = Box::into_raw(Box::new(part));
            all.push(part);
            self.parts[i].store(part, Release);
        };
        for before in self.part_count.load(Relaxed) as usize..=i {
            put(before, Part { name: None, bones: Box::default() });
            self.part_count.store(before as u32 + 1, Relaxed);
        }
        if let Some(now) = self.whole_part(i as u16) {
            let name = name.map(|n| n.to_bytes_with_nul().into()).or_else(|| now.name.clone());
            if name != now.name || *bones != *now.bones {
                put(i, Part { name, bones: bones.into() });
            }
        }
    }

    /// Gives a motion other marks. `false` if it is not there.
    fn set_marks(&self, definition: u16, new: &[Marks]) -> bool {
        let Some(to) = self.definition(definition) else { return false };
        let counts = new.iter().map(|m| m.intervals.count as usize);
        let mut intervals = Vec::with_capacity(counts.sum());
        let mut marks: Vec<Marks> = Vec::with_capacity(new.len());
        // SAFETY: the caller says so.
        let names: Box<[CString]> = new.iter().map(|m| unsafe { CStr::from_ptr(m.name) }.to_owned()).collect();
        for (m, name) in new.iter().zip(&names) {
            let from = intervals.len();
            if m.intervals.count != 0 {
                // SAFETY: the caller says so.
                intervals.extend_from_slice(unsafe { core::slice::from_raw_parts(m.intervals.first, m.intervals.count as usize) });
            }
            // No more than there was room for, so it does not move any more.
            marks.push(Marks { name: name.as_ptr(), intervals: List::of(&intervals[from..]) });
        }
        let own = OwnMarks { marks: marks.into(), _intervals: intervals.into(), _names: names };
        let list = if own.marks.is_empty() { List::NOTHING } else { List::of(&own.marks) };
        lock(&self.old_marks).push(own);
        // SAFETY: a field of this. The marks of the hands, which scripts change, are only read by the thread of the scripts.
        unsafe { (&raw mut (*to).marks).write(list) };
        true
    }

    /// `motion_def`
    pub(super) fn definition(&self, i: u16) -> Option<*mut Definition> {
        (usize::from(i) < self.definitions.len()).then(|| self.definitions.cast::<Definition>().wrapping_add(usize::from(i)))
    }
    pub(super) fn names(&self, kind: usize) -> &[(&'static CStr, u16)] {
        &self.names[kind]
    }
    /// `bone_motions`: those of the bone with this name, which has a zero at the end. None if the first model that used
    /// the file has no such bone.
    pub(super) fn motions(&self, bone: &[u8]) -> &[StoredMotion] {
        match self.bones.binary_search_by(|(name, _)| (**name).cmp(bone)) {
            Ok(at) => &self.motions[self.bones[at].1 as usize..][..self.motions_of_bone as usize],
            Err(_) => &[],
        }
    }
}

impl Drop for MotionSet {
    fn drop(&mut self) {
        give_back(&self.motions);
        // SAFETY: nobody uses this any more.
        unsafe {
            drop(Box::from_raw(self.definitions));
            drop(Box::from_raw(self.text));
            lock(&self.old_parts).drain(..).for_each(|part| drop(Box::from_raw(part)));
        }
    }
}

/// One motion of one bone, with its keys in the pool
fn stored(t: &Track, file: &[u8]) -> StoredMotion {
    let bytes = |at: u32, size: u32| &file[at as usize..][..t.count as usize * size as usize];
    // `QR2Quat` makes no turn at all of this.
    let mut turns = u64::from_le_bytes([0, 0, 0, 0, 0, 0, 0xFF, 0x7F]);
    let mut places = core::ptr::null();
    if let Some(at) = t.turns {
        if t.flags & R_KEY_ABSENT != 0 {
            turns = file[at as usize..].first_chunk().map_or(turns, |&b| u64::from_le_bytes(b));
        } else {
            turns = lock(&KEYS).keep(t.turns_crc, bytes(at, 8)) as usize as u64;
        }
        if t.flags & T_KEY_PRESENT != 0 {
            places = lock(&KEYS).keep(t.places_crc, bytes(t.places, if t.flags & T_KEY_16_BIT != 0 { 6 } else { 3 }));
        }
    }
    StoredMotion { flags_count: t.count << 8 | t.flags & 0xFF, init_t: t.init_t, size_t: t.size_t, turns, places }
}

fn give_back(motions: &[StoredMotion]) {
    let mut pool = lock(&KEYS);
    for keys in motions.iter().flat_map(StoredMotion::kept) {
        // SAFETY: these are from the pool, and the motions go.
        unsafe { pool.give_back(keys) };
    }
}

// ---- all files ---------------------------------------------------------------------------

/// `motions_container`. Several threads load models. The lock is only held to look something up or to enter it, never while a
/// file is read.
static SETS: Mutex<Vec<Arc<MotionSet>>> = Mutex::new(Vec::new());

/// `dock` without a file. The names are sorted.
fn find(sets: &[Arc<MotionSet>], path: &CStr) -> Result<usize, usize> {
    sets.binary_search_by(|set| (*set.path).cmp(path.to_bytes_with_nul()))
}

/// A file that somebody has read already
pub(in crate::graphics) fn known(path: &CStr) -> Option<Arc<MotionSet>> {
    let sets = lock(&SETS);
    find(&sets, path).ok().map(|at| sets[at].clone())
}

/// Reads a file for a model with these bones, and says what is wrong with it. If another thread has done so meanwhile, its motions stay.
pub(in crate::graphics) fn read(path: &CStr, data: &[u8], skeleton: &Skeleton) -> Result<(Arc<MotionSet>, Option<Damage>), Problem> {
    let (params, motions) = (skeleton::open(data, PARAMS), skeleton::open(data, MOTIONS));
    let file = motion_file::read(params.as_ref().map(Chunk::reader), motions.as_ref().map(Chunk::reader), skeleton.parents().len(), |name| skeleton.bone(name))?;
    let damage = file.damage;
    let new = Arc::new(MotionSet::new(path, file, motions.as_ref().map_or(&[], |m| m.memory()), skeleton));
    let mut sets = lock(&SETS);
    let set = match find(&sets, path) {
        Ok(at) => sets[at].clone(),
        Err(at) => {
            sets.insert(at, new.clone());
            new.clone()
        }
    };
    drop(sets);
    Ok((set, damage))
}

/// `clean`: forgets the files that no model uses.
pub(in crate::graphics) fn clean() {
    // Another use can only come from this list, or from who has one.
    let unused: Vec<_> = lock(&SETS).extract_if(.., |set| Arc::strong_count(set) == 1).collect();
    drop(unused);
}

// ---- for the test programs alone -----------------------------------------------------------

#[cfg(not(windows))]
#[no_mangle]
extern "C" fn xr_rs_motion_store_clean() {
    clean();
}

/// How many files there are, and different keys
#[no_mangle]
pub extern "C" fn xr_rs_motion_store_size(files: &mut u32, keys: &mut u32) {
    *files = lock(&SETS).len() as u32;
    let mut count = 0;
    for &first in lock(&KEYS).0.values() {
        let mut block = first;
        while !block.is_null() {
            count += 1;
            // SAFETY: one of the pool, whose lock this has.
            block = unsafe { (*block).next };
        }
    }
    *keys = count;
}

// Used by moves.rs for the C interface
impl MotionSet {
    pub(super) fn path(&self) -> *const c_char {
        self.path.as_ptr().cast()
    }
    pub(super) fn part_count(&self) -> u32 {
        self.part_count.load(Relaxed)
    }
    /// `LL_PartID`: the first of the parts with this name, in whatever case
    pub(super) fn part_of(&self, name: &CStr) -> Option<u16> {
        let is_it = |p: &Part| p.name.as_deref().is_some_and(|own| own.eq_ignore_ascii_case(name.to_bytes_with_nul()));
        (0..super::plays::MAX_PARTS as u16).find(|&i| self.whole_part(i).is_some_and(is_it))
    }
    /// # Safety
    /// `marks` are `count` with their intervals.
    pub(super) unsafe fn replace_marks(&self, definition: u16, marks: *const Marks, count: u32) -> bool {
        self.set_marks(definition, if count == 0 { &[] } else { core::slice::from_raw_parts(marks, count as usize) })
    }
}

/// For a motion that is asked for and not there
pub(super) static NO_MOTION: StoredMotion = StoredMotion::NOTHING;
// SAFETY: it never changes.
unsafe impl Sync for StoredMotion {}
/// The same for how it is played
pub(super) static NO_DEFINITION: Definition = Definition { bone_or_part: 0, motion: 0, speed: 655, power: 655, accrue: 0, falloff: 0, flags: AtomicU16::new(0), marks: List::NOTHING };
// SAFETY: this one never changes, and others belong to a [`MotionSet`].
unsafe impl Sync for Definition {}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::offset_of;

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!((size_of::<StoredMotion>(), offset_of!(StoredMotion, turns), offset_of!(StoredMotion, places)), (48, 32, 40));
        assert_eq!((size_of::<Definition>(), offset_of!(Definition, marks), size_of::<Marks>()), (32, 16, 24));
    }

    #[test]
    fn same_keys_are_there_once() {
        let mut pool = KeyPool(HashMap::default());
        let (a, b, c) = (pool.keep(7, b"keys"), pool.keep(7, b"keys"), pool.keep(7, b"other"));
        assert!(a == b && a != c);
        unsafe {
            pool.give_back(a);
            assert_eq!(pool.keep(7, b"other"), c);
            pool.give_back(b);
            pool.give_back(c);
            pool.give_back(c);
        }
        assert!(pool.0.is_empty());
    }
}

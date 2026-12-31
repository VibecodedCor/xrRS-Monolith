//! What the models of one kind can do: their motions, by name and by bone. They are from files with motions, which are in the
//! [`store`](super::store).

use super::store::{Definition, MotionSet, Marks, StoredMotion, NO_DEFINITION, NO_MOTION as NOTHING};
use crate::graphics::skeleton::Skeleton;
use core::ffi::{c_char, CStr};
use std::sync::Arc;

/// `XrRsMoves`
pub struct Moves {
    /// The first says which parts the body has.
    sets: Box<[Arc<MotionSet>]>,
    /// Of `sets`
    names: NameIndex<'static>,
    /// For each file with motions, one after the other: those of all bones
    motions: Box<[BoneMotions]>,
    bones: usize,
}

// SAFETY: it never changes, and the sets are made for several threads.
unsafe impl Send for Moves {}
unsafe impl Sync for Moves {}

/// The motions that one file has for one bone
struct BoneMotions {
    first: *const StoredMotion,
    count: u32,
}

/// The parts of a `MotionID::val`: number of the file, and of the motion in it
fn split(id: u32) -> (usize, u16) {
    ((id >> 16) as usize, id as u16)
}

impl Moves {
    pub(in crate::graphics) fn new(sets: Box<[Arc<MotionSet>]>, skeleton: &Skeleton) -> Moves {
        let bones = skeleton.parents().len();
        let mut motions = Vec::with_capacity(sets.len() * bones);
        for set in &sets {
            let from = motions.len();
            motions.resize_with(from + bones, || BoneMotions { first: core::ptr::null(), count: 0 });
            for (name, bone) in skeleton.names() {
                let all = set.motions(name);
                motions[from + usize::from(bone)] = BoneMotions { first: all.as_ptr(), count: all.len() as u32 };
            }
        }
        let kinds = [Kind::All, Kind::Cycle, Kind::Fx];
        let entries = sets.iter().enumerate().rev().flat_map(|(file, set)| {
            kinds.into_iter().flat_map(move |kind| set.names(kind as usize).iter().map(move |&(name, i)| (name, kind, (file as u32) << 16 | u32::from(i))))
        });
        let names = NameIndex::new(entries);
        Moves { sets, names, motions: motions.into(), bones }
    }

    /// `LL_GetMotion`. `None` if there is no such motion.
    #[inline(always)]
    pub(super) fn motion(&self, id: u32, bone: usize) -> Option<*const StoredMotion> {
        let (file, number) = split(id);
        let of_bone = self.motions.get(file * self.bones + bone).filter(|m| u32::from(number) < m.count)?;
        Some(of_bone.first.wrapping_add(usize::from(number)))
    }
    pub(super) fn files(&self) -> usize {
        self.sets.len()
    }
    /// `CMotion::GetLength`, in seconds
    pub(crate) fn length(&self, id: u32, bone: usize) -> Option<f32> {
        // SAFETY: the motion is there as long as this.
        self.motion(id, bone).map(|m| unsafe { (*m).length() })
    }
    /// `ListCycles`: the names of all cycles, those of the last file first
    pub(crate) fn cycles(&self) -> impl Iterator<Item = &'static CStr> + '_ {
        self.sets.iter().rev().flat_map(|set| set.names(Kind::Cycle as usize).iter().map(|&(name, _)| name))
    }
    /// The bones of a part of the body, as numbers. `None` if the model does not have it.
    pub(super) fn part(&self, part: u16) -> Option<&[u32]> {
        self.sets.first()?.part(part)
    }
}

// ---- names -------------------------------------------------------------------------------

/// `MotionID::invalidate`
pub const NO_MOTION: u32 = 0xffff;

/// Which motions a name is looked up in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Kind {
    All = 0,
    Cycle = 1,
    Fx = 2,
}

impl Kind {
    fn of(number: u32) -> Kind {
        match number {
            0 => Kind::All,
            1 => Kind::Cycle,
            _ => Kind::Fx,
        }
    }
}

/// All motions of a model by name. If more than one of its files has a name, the last file counts.
pub struct NameIndex<'a> {
    names: Vec<(&'a CStr, [u32; 3])>,
}

impl<'a> NameIndex<'a> {
    /// From the names of the files, the last file first, each name once per file and kind.
    pub fn new(entries: impl Iterator<Item = (&'a CStr, Kind, u32)>) -> Self {
        let mut names: Vec<_> = entries
            .map(|(name, kind, id)| {
                let mut ids = [NO_MOTION; 3];
                ids[kind as usize] = id;
                (name, ids)
            })
            .collect();
        names.sort_by_key(|&(name, _)| name);
        names.dedup_by(|later, first| {
            let same = later.0 == first.0;
            if same {
                for (id, more) in first.1.iter_mut().zip(later.1) {
                    if *id == NO_MOTION {
                        *id = more;
                    }
                }
            }
            same
        });
        names.shrink_to_fit();
        NameIndex { names }
    }

    /// The `MotionID`, or [`NO_MOTION`].
    pub fn find(&self, name: &CStr, kind: Kind) -> u32 {
        self.names.binary_search_by_key(&name, |&(n, _)| n).map_or(NO_MOTION, |i| self.names[i].1[kind as usize])
    }
}

// ---- C interface, declared in src/Include/xrRender/KinematicsAnimated.h ------------------------------

/// Returns the `val` of a `MotionID`. No motion has the name null.
///
/// # Safety
/// `name` is a C string or null.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_moves_find(moves: &Moves, name: *const c_char, kind: u32) -> u32 {
    if name.is_null() {
        return NO_MOTION;
    }
    moves.names.find(CStr::from_ptr(name), Kind::of(kind))
}
/// The file with this number. Null if there are not so many.
#[no_mangle]
pub extern "C" fn xr_rs_moves_set(moves: &Moves, file: u32) -> *const MotionSet {
    moves.sets.get(file as usize).map_or(core::ptr::null(), Arc::as_ptr)
}
/// `partitions().count()`
#[no_mangle]
pub extern "C" fn xr_rs_moves_part_count(moves: &Moves) -> u32 {
    moves.sets.first().map_or(0, |set| set.part_count())
}
/// `LL_PartID`. [`NONE`](u16::MAX) if there is none with this name.
///
/// # Safety
/// `name` is a C string or null.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_moves_part_of(moves: &Moves, name: *const c_char) -> u16 {
    if name.is_null() {
        return u16::MAX;
    }
    moves.sets.first().and_then(|set| set.part_of(CStr::from_ptr(name))).unwrap_or(u16::MAX)
}
/// `LL_GetMotionDef`. It stays where it is as long as a model of the kind is there. If there is no such motion, one at normal
/// speed, for who does not look whether there is one.
#[no_mangle]
pub extern "C" fn xr_rs_moves_definition(moves: &Moves, id: u32) -> *const Definition {
    let (file, number) = split(id);
    moves.sets.get(file).and_then(|set| set.definition(number)).map_or(&raw const NO_DEFINITION, |definition| definition)
}
#[no_mangle]
pub extern "C" fn xr_rs_moves_has(moves: &Moves, id: u32) -> bool {
    let (file, number) = split(id);
    moves.sets.get(file).is_some_and(|set| set.definition(number).is_some())
}
/// `LL_GetMotion`. One without keys if there is no such motion.
#[no_mangle]
pub extern "C" fn xr_rs_moves_motion(moves: &Moves, id: u32, bone: u16) -> *const StoredMotion {
    moves.motion(id, usize::from(bone)).filter(|_| usize::from(bone) < moves.bones).unwrap_or(&raw const NOTHING)
}
/// The name of a motion. Null if it has none. `path`: the file it is from, or null.
#[no_mangle]
pub extern "C" fn xr_rs_moves_name(moves: &Moves, id: u32, path: &mut *const c_char) -> *const c_char {
    let (file, number) = split(id);
    let set = moves.sets.get(file);
    *path = set.map_or(core::ptr::null(), |set| set.path());
    let mut names = set.into_iter().flat_map(|set| set.names(Kind::All as usize));
    names.find(|&&(_, i)| i == number).map_or(core::ptr::null(), |(name, _)| name.as_ptr())
}
/// Gives a motion other marks, for all models that have it. Returns 0 if it is not there.
///
/// # Safety
/// There are `count` marks, with their intervals.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_moves_replace_marks(moves: &Moves, id: u32, marks: *const Marks, count: u32) -> i32 {
    let (file, number) = split(id);
    moves.sets.get(file).is_some_and(|set| set.replace_marks(number, marks, count)) as i32
}
/// Only for the rigs: the bones of a part. Null if there is no such part, or no bone in it.
#[no_mangle]
pub extern "C" fn xr_rs_moves_part(moves: &Moves, part: u16, count: &mut u32) -> *const u32 {
    let bones = moves.part(part).unwrap_or_default();
    *count = bones.len() as u32;
    if bones.is_empty() { core::ptr::null() } else { bones.as_ptr() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_file_wins() {
        let index = NameIndex::new(
            [
                (c"walk", Kind::Cycle, 0x10002),
                (c"run", Kind::Cycle, 0x10001),
                (c"run", Kind::Cycle, 7),
                (c"run", Kind::Fx, 8),
            ]
            .into_iter(),
        );
        assert_eq!(index.find(c"run", Kind::Cycle), 0x10001);
        assert_eq!(index.find(c"run", Kind::Fx), 8);
        assert_eq!(index.find(c"walk", Kind::Fx), NO_MOTION);
        assert_eq!(index.find(c"Walk", Kind::Cycle), NO_MOTION);
    }
}

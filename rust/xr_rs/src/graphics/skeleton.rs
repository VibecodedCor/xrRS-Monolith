//! The bones of a model: reading them from its file, finding one by name, hiding and showing them,
//! copying a pose, and which parts of the model are left to draw. Ported from
//! `src/Layers/xrRender/SkeletonCustom.cpp`, and `CalculateM2B` from `src/xrEngine/bone.cpp`.
//!
//! A [`Skeleton`] is what all models of a kind share: a [`Bone`] for each, which the rest of the engine
//! reads as `CBoneData`, and bones in the order of the tree, so that a bone and all below it are one piece.
//! Each model has a [`Body`](body::Body) of its own, `IKinematics` in C++: where its bones are, which of them
//! are seen, and what moves them. How one is made from a file is in [`loading`].
//!
//! Everything that the game ever accepted is read here, see [`Problem`].
//!
//! How bones move is in [`super::animation`], what they do to vertices in [`super::skin`].

use super::skin::Surface;
use crate::core_code::stream::{Chunk, Reader};
use crate::math::{Matrix, Obb, Vec2, Vec3};
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::ffi::CString;
use std::sync::OnceLock;

pub mod body;
pub(super) mod loading;

// `OGF_Chuncks`
const BONE_NAMES: u32 = 13;
const JOINTS: u32 = 16;

/// `BI_NONE`
const NONE: u16 = u16::MAX;

/// The bit of a bone in the masks of visible bones. A model with more than 64 bones is allowed: bone 64
/// has the bit of bone 0, and is seen or hidden with it.
#[inline(always)]
pub(super) fn bit(bone: usize) -> u64 {
    1 << (bone & 63)
}

/// `CBoneData`: what the file says about a bone
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bone {
    /// In lower case
    pub(super) name: *const c_char,
    /// `game_mtl_name`. Empty if the file does not say anything about the joint, the shape and the mass.
    material: *const c_char,
    pub(super) number: u16,
    /// Or `BI_NONE`
    pub(super) parent: u16,
    /// `game_mtl_idx`, from the game
    material_number: u16,
    _pad: u16,
    /// `SJointIKData`. The friction, which is the last, is 0 in old files.
    joint: [u32; 19],
    /// `Fobb`
    bounds: [u32; 15],
    /// `SBoneShape`
    pub(super) shape: [u32; 28],
    /// Against the parent
    bind: Matrix,
    /// From the model to the bone
    to_bone: Matrix,
    mass: f32,
    center_of_mass: Vec3,
}

impl Bone {
    pub(in crate::graphics) fn material_number(&self) -> u16 {
        self.material_number
    }
    /// Empty for none
    pub(crate) fn material_name(&self) -> *const c_char {
        self.material
    }
    pub(crate) fn set_material(&mut self, number: u16) {
        self.material_number = number;
    }
    pub(super) fn bind(&self) -> *const Matrix {
        &self.bind
    }
    pub(super) fn bounds(&self) -> *const Obb {
        (&raw const self.bounds).cast()
    }
    /// `EJointType`
    pub(super) fn joint_kind(&self) -> u32 {
        self.joint[0]
    }
    /// `IK_data`, its mass and the middle of it
    pub(super) fn physics(&self) -> (*const c_void, f32, Vec3) {
        ((&raw const self.joint).cast(), self.mass, self.center_of_mass)
    }
    /// How far the joint turns about each axis
    pub(super) fn limits(&self) -> [Vec2; 3] {
        core::array::from_fn(|axis| Vec2 { x: f32::from_bits(self.joint[1 + 4 * axis]), y: f32::from_bits(self.joint[2 + 4 * axis]) })
    }
}

/// `SJointIKData::Reset`, but for the friction
const NO_JOINT_DATA: [u32; 19] = {
    let mut joint = [0; 19];
    let mut i = 3;
    while i <= 14 {
        joint[i] = if i > 12 || i % 4 == 3 || i % 4 == 0 { 1f32.to_bits() } else { 0 };
        i += 1;
    }
    joint
};
/// `SBoneShape::Reset`
const NO_SHAPE: [u32; 28] = {
    let mut shape = [0; 28];
    // The turn of the box
    (shape[1], shape[5], shape[9]) = (1f32.to_bits(), 1f32.to_bits(), 1f32.to_bits());
    shape
};

fn numbers<const N: usize>(r: &mut Reader) -> Option<[u32; N]> {
    let mut out = [0; N];
    for x in &mut out {
        *x = r.r_u32().ok()?;
    }
    Some(out)
}

/// The tree of the bones, in an order in which each comes before those below it.
struct Tree {
    /// Numbers of bones, the root first. Bones in a circle, and those that hang on one, come after the tree:
    /// the game never gets to them.
    order: Vec<u16>,
    /// Of each bone: where it is in `order`, and how many are in its branch, itself included
    place: Vec<(u16, u16)>,
}

impl Tree {
    /// `root` is the only one without a parent.
    fn new(parents: &[u16], root: u16) -> Tree {
        let mut below = vec![Vec::new(); parents.len()];
        for (i, &parent) in parents.iter().enumerate().filter(|(_, &parent)| parent != NONE) {
            below[parent as usize].push(i as u16);
        }
        let mut order = Vec::with_capacity(parents.len());
        let mut left = vec![root];
        while let Some(i) = left.pop() {
            order.push(i);
            left.extend(below[i as usize].iter().rev());
        }
        let mut place = vec![(NONE, 1); parents.len()];
        for (at, &i) in order.iter().enumerate().rev() {
            place[i as usize].0 = at as u16;
            if i != root {
                place[parents[i as usize] as usize].1 += place[i as usize].1;
            }
        }
        for (i, place) in place.iter_mut().enumerate().filter(|(_, place)| place.0 == NONE) {
            place.0 = order.len() as u16;
            order.push(i as u16);
        }
        Tree { order, place }
    }
    /// The bone and all below it. A bone that does not belong to the tree is alone.
    #[inline]
    fn branch(&self, bone: u16) -> &[u16] {
        let (at, len) = self.place[bone as usize];
        &self.order[at as usize..][..len as usize]
    }
}

pub struct Skeleton {
    /// For the game, which writes into them which material they are of
    bones: UnsafeCell<Box<[Bone]>>,
    /// Where [`Bone::material`] points to
    _materials: Vec<CString>,
    /// The numbers of the bones by name
    by_name: Box<[u16]>,
    tree: Tree,
    parents: Vec<u16>,
    bind: Vec<Matrix>,
    to_bone: Vec<Matrix>,
    /// Sorted. Each ends with a zero.
    names: Vec<(Box<[u8]>, u16)>,
    /// `CBoneData::obb`
    bounds: Vec<Obb>,
    /// The thing breaks apart above this bone.
    breaks: Vec<bool>,
    /// One of those has a joint.
    may_tear: bool,
    /// No shot hits it (`sfNoPickable`).
    not_hit: Vec<bool>,
    /// The parts of the model, as soon as they are read
    surfaces: OnceLock<Vec<Surface>>,
}

// SAFETY: `bones` are only written while the model is read, before anyone else knows it.
unsafe impl Send for Skeleton {}
unsafe impl Sync for Skeleton {}

impl Skeleton {
    /// For C++. They stay as long as this.
    fn for_the_game(&self) -> (*mut Bone, *const u16) {
        // SAFETY: only where they are is asked.
        (unsafe { (*self.bones.get()).as_mut_ptr() }, self.by_name.as_ptr())
    }
    /// The bone and all below it, each after its parent and in the order in which the C++ goes through them
    pub(super) fn branch(&self, bone: u16) -> &[u16] {
        self.tree.branch(bone)
    }
    pub(super) fn parents(&self) -> &[u16] {
        &self.parents
    }
    /// Against the parent
    pub(super) fn bind(&self) -> &[Matrix] {
        &self.bind
    }
    /// From the model to the bone
    pub(super) fn to_bone(&self) -> &[Matrix] {
        &self.to_bone
    }
    /// The first bone with this name, which has no zero at the end
    pub(super) fn bone(&self, name: &[u8]) -> Option<u16> {
        let own = |other: &[u8]| other.split_last().map_or(true, |(_, own)| own < name);
        let at = self.names.partition_point(|(other, _)| own(other));
        self.names.get(at).filter(|(other, _)| other.split_last().is_some_and(|(_, own)| own == name)).map(|&(_, i)| i)
    }
    pub(super) fn bounds(&self) -> &[Obb] {
        &self.bounds
    }
    pub(super) fn can_be_hit(&self, bone: usize) -> bool {
        !self.not_hit[bone]
    }
    pub(super) fn surfaces(&self) -> &[Surface] {
        self.surfaces.get().map_or(&[], |s| s)
    }
    /// Takes over the parts. If one would have to be torn when the thing breaks, it does not break, and this returns true
    /// (`LL_Validate`).
    ///
    /// # Safety
    /// Nobody else knows the skeleton yet.
    pub(super) unsafe fn dress(&self, surfaces: Vec<Surface>) -> bool {
        let torn = self.may_tear && self.tears(surfaces.iter().map(Surface::bones));
        if torn {
            (*self.bones.get()).iter_mut().for_each(|bone| bone.joint[15] &= !BREAKS);
        }
        let first = self.surfaces.set(surfaces).is_ok();
        debug_assert!(first);
        torn
    }
    /// Those with a zero at the end, in no special order
    pub(super) fn names(&self) -> impl Iterator<Item = (&[u8], u16)> {
        self.names.iter().map(|(name, i)| (&**name, *i))
    }
}

/// Why the game stops at a file
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// No chunk with names of bones
    NoNames,
    /// A name of 256 letters or more
    LongName,
    TwoRoots,
    /// A bone whose parent is not in the model
    NoParent,
    NoRoot,
}

/// The bones of the model in `data`, a whole file. True if that ends too early, or says nothing about the joints: the bones
/// without anything about them are at rest at their parent, without a shape. (The old C++ went on with whatever it found in
/// memory.)
fn load(data: &[u8]) -> Result<(Skeleton, bool), Problem> {
    let mut r = Reader::new(data).map_err(|_| Problem::NoNames)?;
    r.find_chunk(BONE_NAMES).filter(|found| found.size != 0).ok_or(Problem::NoNames)?;
    let count = r.r_u32().map_err(|_| Problem::NoNames)?;
    let mut damaged = false;
    let mut names = Vec::new();
    let mut parent_names = Vec::new();
    let mut bounds: Vec<Obb> = Vec::new();
    for i in 0..count {
        if r.elapsed() <= 0 || i >= NONE as u32 {
            damaged = true;
            break;
        }
        names.push((text(&mut r)?, i as u16));
        parent_names.push(text(&mut r)?);
        let b = r.r_floats::<15>();
        damaged |= b.is_err();
        // SAFETY: an `Obb` is 15 floats.
        bounds.push(unsafe { core::mem::transmute::<[f32; 15], Obb>(b.unwrap_or_default()) });
    }
    let count = names.len();
    // The C++ objects get these pointers. A box stays where it is when the list is sorted.
    let name_at: Vec<_> = names.iter().map(|(name, _)| name.as_ptr().cast::<c_char>()).collect();
    names.sort();
    let mut root = None;
    let mut parents = Vec::with_capacity(count);
    for (i, name) in parent_names.iter().enumerate() {
        if name.len() > 1 {
            parents.push(find(&names, name).ok_or(Problem::NoParent)?);
        } else if root.replace(i as u16).is_none() {
            parents.push(NONE);
        } else {
            return Err(Problem::TwoRoots);
        }
    }
    let root = root.ok_or(Problem::NoRoot)?;
    let tree = Tree::new(&parents, root);

    let joints = open(data, JOINTS);
    let mut r = joints.as_ref().map(Chunk::reader);
    let mut materials = Vec::with_capacity(count);
    let mut bones = Vec::with_capacity(count);
    for i in 0..count {
        let mut bone = Bone {
            name: name_at[i],
            material: c"".as_ptr(),
            number: i as u16,
            parent: parents[i],
            material_number: 0,
            _pad: 0,
            joint: NO_JOINT_DATA,
            // SAFETY: as above.
            bounds: unsafe { core::mem::transmute::<Obb, [u32; 15]>(bounds[i]) },
            shape: NO_SHAPE,
            bind: Matrix::IDENTITY,
            to_bone: Matrix::IDENTITY,
            mass: 0.0,
            center_of_mass: Vec3::ZERO,
        };
        match r.as_mut().and_then(|r| joint(r, &mut bone)) {
            Some(material) => {
                bone.material = material.as_ptr();
                materials.push(material);
            }
            None => {
                damaged = true;
                r = None;
            }
        }
        bones.push(bone);
    }
    let bind: Vec<_> = bones.iter().map(|b| b.bind).collect();
    // `CalculateM2B`
    let mut to_bone = vec![Matrix::IDENTITY; count];
    if !materials.is_empty() {
        bind_poses(&tree, &parents, &bind, root, &mut to_bone);
        for &i in tree.branch(root) {
            let m = &mut to_bone[i as usize];
            *m = m.invert();
            bones[i as usize].to_bone = *m;
        }
    }
    let breaks: Vec<_> = bones.iter().map(|b| b.joint[15] & BREAKS != 0).collect();
    let may_tear = bones.iter().zip(&breaks).any(|(b, &breaks)| breaks && b.joint[0] != NO_JOINT);
    // After the kind of shape, in the same number
    let not_hit = bones.iter().map(|b| (b.shape[0] >> 16) & NOT_HIT != 0).collect();
    let by_name = names.iter().map(|&(_, i)| i).collect();
    let skeleton = Skeleton {
        bones: UnsafeCell::new(bones.into()),
        _materials: materials,
        by_name,
        tree,
        parents,
        bind,
        to_bone,
        names,
        bounds,
        breaks,
        may_tear,
        not_hit,
        surfaces: OnceLock::new(),
    };
    Ok((skeleton, damaged))
}

/// A chunk, unpacked. Of one that the file ends in: as much as there is.
pub(super) fn open(data: &[u8], id: u32) -> Option<Chunk<'_>> {
    Reader::new(data).ok()?.open_chunk(id).ok()?
}

/// `sfNoPickable`
const NOT_HIT: u32 = 1;
/// `SJointIKData::flBreakable`
const BREAKS: u32 = 1;
/// `jtNone`
const NO_JOINT: u32 = 4;

/// What the file says about the joint, the shape and the mass of a bone, and the name of its material. `None` if
/// the file ends before that; the bone is as it was then.
fn joint(r: &mut Reader, bone: &mut Bone) -> Option<CString> {
    let version = r.r_u32().ok()? as u16;
    let material = CString::new(r.r_string_z().ok()?).ok()?;
    let shape = numbers(r)?;
    let mut joint = [0; 19];
    joint[..18].copy_from_slice(&numbers::<18>(r)?);
    if version > 0 {
        joint[18] = r.r_u32().ok()?;
    }
    let turn = r.r_floats::<3>().ok()?;
    let place = r.r_floats::<3>().ok()?;
    let mass = r.r_float().ok()?;
    bone.center_of_mass = Vec3::from(r.r_floats::<3>().ok()?);
    bone.mass = mass;
    bone.joint = joint;
    bone.shape = shape;
    bone.bind = Matrix::from_xyzi(Vec3::from(turn));
    bone.bind.c = Vec3::from(place);
    Some(material)
}

/// A name in lower case, with a zero at the end
fn text(r: &mut Reader) -> Result<Box<[u8]>, Problem> {
    let mut name = r.any_string_z_buf(256).ok_or(Problem::LongName)?.to_ascii_lowercase();
    name.push(0);
    Ok(name.into_boxed_slice())
}

/// `LL_BoneID`. `name` ends with a zero. If more than one bone has the name, the first in the file counts.
#[inline]
fn find(names: &[(Box<[u8]>, u16)], name: &[u8]) -> Option<u16> {
    let at = names.partition_point(|(other, _)| **other < *name);
    names.get(at).filter(|(other, _)| **other == *name).map(|&(_, i)| i)
}

/// `RecursiveBindTransform`: where the bones from `root` on are in the model before anything moves
/// them, if `root` were the root. Others are left alone.
fn bind_poses(tree: &Tree, parents: &[u16], bind: &[Matrix], root: u16, out: &mut [Matrix]) {
    for &i in tree.branch(root) {
        let parent = if i == root { Matrix::IDENTITY } else { out[parents[i as usize] as usize] };
        out[i as usize] = parent.mul_43(&bind[i as usize]);
    }
}

// ---- hiding bones --------------------------------------------------------------------------

/// The start of a `CBoneInstance`
#[repr(C)]
#[derive(Clone, Copy)]
struct Instance {
    now: Matrix,
    /// Of a hidden bone: where it would be
    hidden: Matrix,
    /// From where a vertex is in the file to where it is now
    render: Matrix,
}

/// The bones of one model in the game, `CKinematics::bone_instances`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pose {
    first: *mut u8,
    /// Bytes from one bone to the next
    stride: u32,
    count: u32,
}

impl Pose {
    /// # Safety
    /// There are `count` bones, and nothing else uses them now.
    #[inline(always)]
    unsafe fn get(&mut self, i: usize) -> &mut Instance {
        assert!(i < self.count as usize);
        &mut *self.first.add(i * self.stride as usize).cast()
    }
}

const POINT: Matrix = Matrix { i: Vec3::ZERO, iw: 0.0, j: Vec3::ZERO, jw: 0.0, k: Vec3::ZERO, kw: 0.0, c: Vec3::ZERO, cw: 1.0 };

// Another thread may be calculating the bones: it looks at the mask and writes the matrix of a bone after it.
// So the mask always changes before the matrices. The other way round it could still see a bone that is
// already a point here, and make it large again. It would stay so until it is hidden once more.
impl Skeleton {
    /// A hidden bone is as small as a point, at its parent.
    unsafe fn hide(&self, pose: &mut Pose, bone: u16) {
        let i = bone as usize;
        let mut point = POINT;
        if let Some(&parent) = self.parents.get(i).filter(|&&p| p != NONE) {
            point.c = pose.get(parent as usize).now.c;
        }
        let b = pose.get(i);
        b.hidden = b.now;
        b.now = point;
        b.render = point.mul_43(&self.to_bone[i]);
    }

    /// The mask when no bone is hidden
    fn all_seen(&self) -> u64 {
        u64::MAX >> (64 - self.parents.len().clamp(1, 64))
    }

    /// `LL_SetBoneVisible`
    unsafe fn show(&self, pose: &mut Pose, mask: &AtomicU64, bone: u16, show: bool, branch: bool) {
        let branch = if branch { self.tree.branch(bone) } else { &[bone] };
        let bits = branch.iter().fold(0, |bits, &b| bits | bit(b as usize));
        if show {
            mask.fetch_or(bits, SeqCst);
            for &bone in branch {
                let b = pose.get(bone as usize);
                b.now = b.hidden;
            }
        } else {
            mask.fetch_and(!bits, SeqCst);
            for &bone in branch {
                self.hide(pose, bone);
            }
        }
    }

    /// `LL_SetBonesVisible`
    unsafe fn show_only(&self, pose: &mut Pose, mask: &AtomicU64, wanted: u64) {
        let shown = wanted & self.all_seen();
        mask.store(shown, SeqCst);
        for bone in (0..self.parents.len() as u16).filter(|&b| shown & bit(b as usize) == 0) {
            self.hide(pose, bone);
        }
    }

    /// These bones have been hidden while another thread made their matrices. See [`Body::hide_again`](body::Body::hide_again).
    #[cold]
    unsafe fn make_points(&self, pose: &mut Pose, gone: u64, bones: &[u16]) {
        for &bone in bones.iter().filter(|&&bone| gone & bit(bone as usize) != 0) {
            let full = pose.get(bone as usize).hidden;
            self.hide(pose, bone);
            pose.get(bone as usize).hidden = full;
        }
    }
}

/// `CopyBonesFrom`: takes over the pose of another model. `from[i]` is the bone there that is like
/// bone `i`, or `BI_NONE`. Hidden bones stay hidden, but will be in the right place later.
unsafe fn copy_pose(to: &mut Pose, visible: &AtomicU64, other: &mut Pose, other_visible: u64, from: &[u16]) {
    for (i, &from) in from.iter().enumerate().filter(|(_, &from)| from != NONE) {
        let bone = other.get(from as usize);
        let now = if other_visible & bit(from as usize) != 0 { &bone.now } else { &bone.hidden };
        let b = to.get(i);
        b.hidden = *now;
        if visible.load(SeqCst) & bit(i) != 0 {
            b.now = *now;
            b.render = bone.render;
        }
    }
}

// ---- parts of the model --------------------------------------------------------------------

/// `Visibility_Update`: the first `drawn` parts are the ones that are drawn. Moves those without a
/// visible bone behind the others and back. Returns how many are drawn now, and whether something
/// moved. Then it has to be called again: what takes the place of a part is not looked at.
pub(super) fn sort_parts<T: Copy>(parts: &mut [T], drawn: usize, is_seen: impl Fn(&T) -> bool) -> (usize, bool) {
    if parts.iter().enumerate().all(|(i, p)| is_seen(p) == (i < drawn)) {
        return (drawn, false);
    }
    let mut shown = parts[..drawn].to_vec();
    let mut hidden = parts[drawn..].to_vec();
    let mut moved = false;
    let mut sort = |from: &mut Vec<T>, to: &mut Vec<T>, seen| {
        let mut i = 0;
        while i < from.len() {
            if is_seen(&from[i]) == seen {
                to.push(from.swap_remove(i));
                moved = true;
            }
            i += 1;
        }
    };
    sort(&mut shown, &mut hidden, false);
    sort(&mut hidden, &mut shown, true);
    for (to, part) in parts.iter_mut().zip(shown.iter().chain(&hidden)) {
        *to = *part;
    }
    (shown.len(), moved)
}

impl Skeleton {
    /// For things that break: whether a part, given as the bones that move it, would have to be torn.
    fn tears(&self, mut parts: impl Iterator<Item = impl Iterator<Item = u16>>) -> bool {
        // The piece a bone goes with: that of the breakable bone above it. All that the root does not hold are one.
        let mut piece = vec![u32::MAX; self.parents.len()];
        for &i in self.branch(self.tree.order[0]) {
            let (bone, parent) = (i as usize, self.parents[i as usize]);
            piece[bone] = match parent {
                _ if self.breaks[bone] => bone as u32 + 1,
                NONE => 0,
                _ => piece[parent as usize],
            };
        }
        parts.any(|bones| {
            let mut pieces = bones.map(|b| piece[usize::from(b)]);
            pieces.next().is_some_and(|first| pieces.any(|other| other != first))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_c_side_has_the_same_sizes() {
        assert_eq!(size_of::<Bone>(), 16 + 8 + 19 * 4 + 60 + 112 + 128 + 16);
        assert_eq!([size_of::<Instance>(), size_of::<Pose>()], [192, 16]);
    }
    #[test]
    fn branches_are_in_one_piece() {
        let t = Tree::new(&[2, 0, NONE, 2, 0], 2);
        assert_eq!(t.order, [2, 0, 1, 4, 3]);
        assert_eq!(t.branch(0), [0, 1, 4]);
        let t = Tree::new(&[NONE, 2, 1, 0, 2], 0);
        assert_eq!(t.order, [0, 3, 1, 2, 4]);
        assert_eq!([t.branch(0), t.branch(1), t.branch(4)], [&[0, 3][..], &[1], &[4]]);
    }
}

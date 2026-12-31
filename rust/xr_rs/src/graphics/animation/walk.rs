//! All bones of a model, or one and those below it: `CKinematics::Bone_Calculate`, `CLBone` and both
//! `BuildBoneMatrix` of `src/Layers/xrRender`.
//!
//! The game may have a callback on a bone, which can change anything: this bone, others, what plays,
//! which bones are seen. So the way is made in stretches, up to the next bone with a callback. Nothing is read before the
//! callbacks that could change it are over, and no reference to a bone and no lock is held while the game is called. The
//! results are those of the C++, bone by bone.
//!
//! Most of the time goes into waiting for memory: the keys of the motions of a level full of people do
//! not fit into any cache. So each stretch first finds out which keys it needs and asks for all of
//! them, and then calculates.

use super::moves::Moves;
use super::plays::{is_in, BoneList, Plays};
use super::store::{fetch, StoredMotion};
use super::{channel_pose, mix_channels, parent_times, Pose, ADDED, CHANNELS, MAX_BLENDED};
use crate::graphics::skeleton::body::Body;
use crate::graphics::skeleton::{bit, Skeleton};
use crate::math::matrix::WideRows;
use crate::math::Matrix;
use core::ffi::c_void;
use core::mem::MaybeUninit;

/// `BoneCallback`
pub type Callback = unsafe extern "C-unwind" fn(*mut Instance);

/// `BI_NONE`
const NONE: u16 = u16::MAX;
/// How many are calculated together at most
const MAX_BONES: usize = 64;

/// `CBoneInstance`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Instance {
    transform: Matrix,
    hidden: Matrix,
    render: Matrix,
    render_before: [Matrix; 2],
    callback: Option<Callback>,
    callback_param: *mut c_void,
    /// The callback makes the matrix: do not calculate it
    overwrite: i32,
    callback_type: u32,
    param: [f32; 4],
}

impl Instance {
    /// # Safety
    /// `this` is a bone of a model that is there.
    pub(in crate::graphics) unsafe fn params(this: *mut Instance) -> *mut [f32; 4] {
        &raw mut (*this).param
    }
    /// Where the matrix is that moves the vertices, `mRenderTransform`
    pub(in crate::graphics) const RENDER: usize = core::mem::offset_of!(Instance, render);
    /// The same of the picture before, `mRenderTransform_prev`
    pub(in crate::graphics) const RENDER_BEFORE: usize = core::mem::offset_of!(Instance, render_before);
    pub const AT_REST: Instance = Instance {
        transform: Matrix::IDENTITY,
        hidden: Matrix::IDENTITY,
        render: Matrix::IDENTITY,
        render_before: [Matrix::IDENTITY; 2],
        callback: None,
        callback_param: core::ptr::null_mut(),
        overwrite: 0,
        callback_type: 0,
        param: [0.0; 4],
    };
    /// `construct`, which leaves the pose of the last frame alone
    pub fn rest(&mut self) {
        *self = Instance { render_before: self.render_before, ..Self::AT_REST };
    }
    /// For a new picture. `is_new`: there was none before.
    pub(in crate::graphics) fn remember(&mut self, is_new: bool) {
        self.render_before = [if is_new { self.render } else { self.render_before[1] }, self.render];
    }
    pub(in crate::graphics) fn render(&self) -> &Matrix {
        &self.render
    }
    pub(in crate::graphics) fn render_before(&self) -> &Matrix {
        &self.render_before[0]
    }
    pub fn transform(&self) -> &Matrix {
        &self.transform
    }
    /// Where it would be if it were seen
    pub(crate) fn hidden(&self) -> &Matrix {
        &self.hidden
    }
    /// `mTransform` and `mTransformHidden`
    pub(crate) fn matrices(this: *mut Instance) -> (*mut Matrix, *mut Matrix) {
        let at = this.cast::<Matrix>();
        (at, at.wrapping_add(1))
    }
    /// For the physics: where the bone is now
    pub(crate) unsafe fn put(this: *mut Instance, pose: &Matrix) {
        (&raw mut (*this).transform).write(*pose);
    }
    pub(crate) fn callback_type(&self) -> u32 {
        self.callback_type
    }
    pub(crate) fn callback_param(&self) -> *mut c_void {
        self.callback_param
    }
    /// `set_callback`
    pub(crate) unsafe fn set_callback(this: *mut Instance, kind: u32, callback: Option<Callback>, param: *mut c_void, overwrite: bool) {
        (&raw mut (*this).callback).write_volatile(callback);
        (&raw mut (*this).callback_param).write_volatile(param);
        Self::set_overwrite(this, overwrite);
        (&raw mut (*this).callback_type).write_volatile(kind);
    }
    pub(crate) unsafe fn set_overwrite(this: *mut Instance, overwrite: bool) {
        (&raw mut (*this).overwrite).write_volatile(overwrite.into());
    }
    pub(crate) unsafe fn set_param(this: *mut Instance, which: usize, to: f32) {
        (&raw mut (*this).param[which]).write(to);
    }
    pub(crate) unsafe fn param_of(this: *const Instance, which: usize) -> f32 {
        (&raw const (*this).param[which]).read()
    }
    pub(crate) unsafe fn tie(this: *const Instance) -> crate::graphics::hands::Tie {
        let (kind, whom) = ((*this).callback_type, (*this).callback_param);
        crate::graphics::hands::Tie { kind, call: Self::calls(this), whom, overwrites: Self::is_overwritten(this) }
    }
    /// `mRenderTransform`
    pub(crate) fn drawn(this: *mut Instance) -> *mut Matrix {
        this.wrapping_byte_add(Self::RENDER).cast()
    }
    /// Other threads change both of these.
    pub(crate) unsafe fn calls(this: *const Instance) -> Option<Callback> {
        (&raw const (*this).callback).read_volatile()
    }
    unsafe fn is_overwritten(this: *const Instance) -> bool {
        (&raw const (*this).overwrite).read_volatile() != 0
    }
}

/// A motion that moves a bone
#[derive(Clone, Copy)]
struct Playing {
    motion: *const StoredMotion,
    // Of the blend, as they were under the lock: afterwards another motion may take its place.
    time: f32,
    amount: f32,
    channel: u8,
    skips_first: bool,
}

/// Room for what moves the bones of a stretch. Bone after bone, `ends` says where each ends.
struct Gathered {
    playing: [MaybeUninit<Playing>; MAX_BONES * MAX_BLENDED],
    ends: [u32; MAX_BONES],
    /// Bit for each: the callback makes its matrix. Other threads can change this for a bone, and it has
    /// to mean the same all the way.
    overwritten: u64,
}

impl Playing {
    /// Those of a bone in these channels
    #[inline(always)]
    unsafe fn on_bone(list: &BoneList, moves: &Moves, bone: usize, channels: u8, mut put: impl FnMut(Playing)) {
        for &blend in list.as_slice() {
            let channel = (*blend).channel;
            if !is_in(channels, channel) {
                continue;
            }
            if let Some(motion) = moves.motion((*blend).motion_id, bone) {
                put(Playing { motion, time: (*blend).time_current, amount: (*blend).amount, channel, skips_first: (*blend).skips_first });
            }
        }
    }
}

/// Writes the matrix of a bone. A hidden one keeps the turn it had.
#[inline(always)]
unsafe fn place(rows: &WideRows, to: *mut Instance, above: *const Matrix, seen: bool) {
    if seen {
        rows.store(&mut (*to).transform);
    } else {
        (*to).transform.c = (*above).c;
    }
    rows.store(&mut (*to).hidden);
}

/// One model
pub(in crate::graphics) struct Walk {
    skeleton: *const Skeleton,
    body: *const Body,
    instances: *mut Instance,
    /// Null for a model without motions
    plays: *const Plays,
}

impl Walk {
    /// # Safety
    /// Both, of which `plays` is null for a model without motions, belong to one model, which stays while the game is called.
    /// The caller has the lock of the model.
    pub(in crate::graphics) unsafe fn new(body: *const Body, plays: *const Plays) -> Walk {
        Walk { skeleton: (*body).skeleton(), body, instances: (*body).instances(), plays }
    }

    /// `Bone_Calculate`: this bone and all below it, whose parent has the matrix `parent`
    pub(in crate::graphics) unsafe fn run(&self, bone: u16, parent: *const Matrix) {
        let skeleton = &*self.skeleton;
        let branch = skeleton.branch(bone);
        let mut at = 0;
        while at < branch.len() {
            let next = self.run_stretch(skeleton, branch, parent, &mut at);
            if next != NONE {
                let b = self.instances.add(next as usize);
                // Another thread may have taken it away.
                if let Some(call) = Instance::calls(b) {
                    call(b);
                }
                self.finish(skeleton, next);
            }
        }
    }

    /// `Bone_GetAnimPos`: where a bone is in the model, if only these channels count. Nothing is changed: the bone and all
    /// above it are copies, made before the game is called. `None` for a bone that is not below the root.
    pub(in crate::graphics) unsafe fn alone(&self, bone: u16, channels: u8, without_calls: bool) -> Option<Matrix> {
        let skeleton = &*self.skeleton;
        let root = (*self.body).root();
        let mut way = vec![(bone, self.instances.add(bone as usize).read())];
        let mut last = bone;
        while last != root {
            last = skeleton.parents()[last as usize];
            if last == NONE || way.len() >= skeleton.parents().len() {
                return None;
            }
            way.push((last, self.instances.add(last as usize).read()));
        }
        let top = Matrix::IDENTITY;
        let copies = way.as_mut_ptr();
        for i in (0..way.len()).rev() {
            let bone = (*copies.add(i)).0 as usize;
            let to = &raw mut (*copies.add(i)).1;
            let above = if i + 1 < way.len() { &raw const (*copies.add(i + 1)).1.transform } else { &raw const top };
            if without_calls || (*to).overwrite == 0 {
                let rows = if self.plays.is_null() {
                    WideRows::of(&*above).mul_43(&WideRows::of(&skeleton.bind()[bone]))
                } else {
                    let mut playing = [MaybeUninit::<Playing>::uninit(); MAX_BLENDED];
                    let mut count = 0;
                    let lists = Plays::lists(self.plays);
                    Playing::on_bone(&lists[bone], &(*self.plays).moves, bone, channels, |p| {
                        playing[count].write(p);
                        count += 1;
                    });
                    drop(lists);
                    // The first `count` have just been written.
                    let playing = core::slice::from_raw_parts(playing.as_ptr().cast::<Playing>(), count);
                    let [i, j, k, c] = parent_times(&*above, pose_of(playing, &(*self.plays).factors));
                    WideRows { i, j, k, c }
                };
                place(&rows, to, above, (*self.body).is_seen(bone));
            }
            if let Some(call) = (*to).callback.filter(|_| !without_calls) {
                call(to);
            }
        }
        Some((*copies).1.transform)
    }

    /// The bones from the one at `at` on: up to the first with a callback, which is returned, or some of them.
    #[inline(always)]
    unsafe fn run_stretch(&self, skeleton: &Skeleton, branch: &[u16], parent: *const Matrix, at: &mut usize) -> u16 {
        let from = *at;
        let rest = &branch[from..branch.len().min(from + MAX_BONES)];
        let calls = |&b: &u16| Instance::calls(self.instances.add(b as usize)).is_some();
        let (stretch, next) = match rest.iter().position(calls) {
            Some(i) => (&rest[..=i], rest[i]),
            None => (rest, NONE),
        };
        *at = from + stretch.len();

        let mut gathered = MaybeUninit::<Gathered>::uninit();
        if !self.plays.is_null() {
            self.gather(stretch, gathered.as_mut_ptr());
        }
        let mut start = 0;
        let mut seen = 0;
        for (i, &b) in stretch.iter().enumerate() {
            let n = b as usize;
            let to = self.instances.add(n);
            let above = if from + i == 0 { parent } else { &raw const (*self.instances.add(skeleton.parents()[n] as usize)).transform };
            let rows = if self.plays.is_null() {
                (!Instance::is_overwritten(to)).then(|| WideRows::of(&*above).mul_43(&WideRows::of(&skeleton.bind()[n])))
            } else if (*gathered.as_ptr()).overwritten >> i & 1 != 0 {
                None
            } else {
                let g = gathered.as_ptr();
                let end = (*g).ends[i] as usize;
                let list = core::slice::from_raw_parts((&raw const (*g).playing).cast::<Playing>().add(start), end - start);
                start = end;
                let [i, j, k, c] = parent_times(&*above, pose_of(list, &(*self.plays).factors));
                Some(WideRows { i, j, k, c })
            };
            if let Some(rows) = rows {
                // Other threads hide bones and make their matrices zero. One that is hidden between this look and the
                // writing is put right at the end.
                let visible = (*self.body).is_seen(n);
                if visible {
                    seen |= bit(n);
                }
                place(&rows, to, above, visible);
            }
            if b != next {
                self.finish(skeleton, b);
            }
        }
        if seen != 0 {
            (*self.body).hide_again(seen, stretch);
        }
        next
    }

    /// The end of `CLBone`
    #[inline(always)]
    unsafe fn finish(&self, skeleton: &Skeleton, bone: u16) {
        let to = self.instances.add(bone as usize);
        let rows = WideRows::of(&(*to).transform).mul_43(&WideRows::of(&skeleton.to_bone()[bone as usize]));
        rows.store(&mut (*to).render);
    }

    /// Finds out what moves these bones, and has the keys brought into the cache.
    #[inline(always)]
    unsafe fn gather(&self, bones: &[u16], to: *mut Gathered) {
        // Other threads start and stop motions.
        let lists = Plays::lists(self.plays);
        let moves = &*(*self.plays).moves;
        for &b in bones {
            let list = (&raw const lists[b as usize]).cast::<u8>();
            fetch(list);
            fetch(list.wrapping_add(core::mem::size_of::<BoneList>() - 8));
            let matrices = self.instances.wrapping_add(b as usize).cast::<u8>();
            for line in 0..3 {
                fetch(matrices.wrapping_add(line * 64));
            }
        }
        let all = (&raw mut (*to).playing).cast::<Playing>();
        let mut count = 0;
        let mut overwritten = 0;
        for (i, &b) in bones.iter().enumerate() {
            if Instance::is_overwritten(self.instances.add(b as usize)) {
                overwritten |= 1 << i;
            } else {
                Playing::on_bone(&lists[b as usize], moves, b as usize, u8::MAX, |p| {
                    fetch(p.motion);
                    all.add(count).write(p);
                    count += 1;
                });
            }
            (*to).ends[i] = count as u32;
        }
        (*to).overwritten = overwritten;
        drop(lists);
        for i in 0..count {
            let p = &*all.add(i);
            (*p.motion).fetch_keys(p.time);
        }
    }
}

/// What these motions make of a bone together: `LL_BuldBoneMatrixDequatize` with all channels, and
/// the first half of `LL_BoneMatrixBuild`.
#[inline(always)]
unsafe fn pose_of(playing: &[Playing], factors: &[f32; CHANNELS]) -> Pose {
    // Most bones have one motion.
    if let [p] = playing {
        if p.channel == 0 {
            if let Some(pose) = (*p.motion).open().view().pose(p.time, false) {
                return pose;
            }
        }
    }
    let mut last = 0;
    for p in playing {
        last = last.max(p.channel as usize);
    }
    mix_channels(factors, |channel| {
        if channel > last {
            return None;
        }
        let mut poses = [MaybeUninit::<Pose>::uninit(); MAX_BLENDED];
        let mut amounts = [MaybeUninit::<f32>::uninit(); MAX_BLENDED];
        let mut count = 0;
        for p in playing.iter().take(MAX_BLENDED) {
            if p.channel as usize != channel {
                continue;
            }
            let motion = (*p.motion).open();
            let motion = motion.view();
            let Some(mut pose) = motion.pose(p.time, p.skips_first) else { continue };
            if ADDED[channel] {
                let Some(change) = pose.without_first(&motion) else { continue };
                pose = change;
            }
            poses[count].write(pose);
            amounts[count].write(p.amount);
            count += 1;
        }
        // The first `count` of both have been written.
        let amounts = core::slice::from_raw_parts(amounts.as_ptr().cast::<f32>(), count);
        (count > 0).then(|| channel_pose(channel, |i| poses[i].assume_init(), amounts))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{offset_of, size_of};

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!((size_of::<Instance>(), offset_of!(Instance, callback), offset_of!(Instance, overwrite)), (360, 320, 336));
        assert_eq!((offset_of!(Instance, transform), offset_of!(Instance, hidden)), (0, 64));
    }
}

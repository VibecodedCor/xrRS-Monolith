//! One model with bones: where they are, which of them are seen, which one is the root, and what plays on it. For C++ a
//! [`Body`] is an `IKinematics` (`src/Include/xrRender/Kinematics.h`), which reads its first fields and changes some; the
//! game holds the bones themselves (`CBoneInstance`), sets callbacks and writes matrices in them, so they never move.

use super::{bind_poses, bit, copy_pose, find, Bone, Pose, Skeleton, NONE};
use crate::graphics::animation::bounds;
use crate::graphics::animation::moves::Moves;
use crate::graphics::animation::plays::Plays;
use crate::graphics::animation::walk::{Instance, Walk};
use crate::graphics::model::{host, Moment, Visual};
use crate::graphics::settings::psSkeletonUpdate;
use crate::collide_form::BoneShape;
use crate::graphics::skin::Unseen;
use crate::graphics::skin_draw::History;
use crate::math::{Box3, Matrix, Sphere};
use core::cell::{Cell, UnsafeCell};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{fence, AtomicI32, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::alloc::{alloc, dealloc, handle_alloc_error, Layout};
use std::sync::{Arc, Mutex, MutexGuard};

/// `XrRsModelBody`: what the physics may know
#[repr(C)]
pub struct Bones {
    /// Null for the model that was read from the file: it is only there to be copied.
    bones: *mut Instance,
    /// Bit for each bone, see [`bit`]
    visible: AtomicU64,
    count: u32,
    root: u16,
    /// Of each bone, or `BI_NONE`. They belong to the skeleton.
    parents: *const u16,
}

const _: () = assert!(size_of::<Bones>() == 32 && core::mem::offset_of!(Bones, root) == 20 && core::mem::offset_of!(Bones, parents) == 24);

impl Bones {
    pub(crate) fn first(&self) -> *mut Instance {
        self.bones
    }
    pub(crate) fn count(&self) -> u16 {
        self.count as u16
    }
    /// The game may change it at any time.
    pub(crate) fn root(&self) -> u16 {
        // SAFETY: a field of this.
        unsafe { (&raw const self.root).read_volatile() }
    }
    #[inline(always)]
    pub(crate) fn is_seen(&self, bone: u16) -> bool {
        self.visible.load(Relaxed) & bit(bone.into()) != 0
    }
    pub(crate) fn seen(&self) -> u64 {
        self.visible.load(Relaxed)
    }
    pub(crate) fn at(&self, bone: u16) -> Option<*mut Instance> {
        // SAFETY: there are so many.
        (bone < self.count()).then(|| unsafe { self.bones.add(bone.into()) })
    }
    /// That of a part of the physics
    pub(crate) unsafe fn of(&self, part: &crate::physics::parts::Part) -> *mut Instance {
        self.at(part.bone_id()).expect("a part has a bone of the model")
    }
    fn parents(&self) -> &[u16] {
        // SAFETY: the skeleton has one for each bone, and stays as long as this.
        unsafe { core::slice::from_raw_parts(self.parents, self.count as usize) }
    }
    /// The bone and those above it, up to the root or to one without a parent
    pub(crate) fn up(&self, bone: u16) -> impl Iterator<Item = u16> + '_ {
        let root = self.root();
        let above = move |&bone: &u16| (bone != root).then(|| self.parents()[bone as usize]);
        // No more than there are: bones of a damaged file may hang on each other in a circle.
        let first = (bone < self.count()).then_some(bone);
        core::iter::successors(first, move |bone| above(bone).filter(|&parent| parent != NONE)).take(self.count as usize)
    }
    /// Those that hang on the bone, in the order of `CBoneData::children`
    pub(crate) fn below(&self, bone: u16) -> impl Iterator<Item = u16> + '_ {
        (0..self.count()).filter(move |&other| self.parents()[other as usize] == bone)
    }
}

/// `UpdateCallback`
pub type Callback = unsafe extern "C-unwind" fn(*const Body);

/// `UCalc_Interval`: who does not need the bones exactly gets them this many milliseconds old
const LAZY: u32 = 100;

/// `IKinematics`
#[repr(C)]
pub struct Body {
    shown: Bones,
    /// `CBoneData` of each, shared by all models of the kind
    pub(in crate::graphics) data: *mut Bone,
    /// The numbers of the bones, sorted by name
    pub(in crate::graphics) by_name: *const u16,
    /// The model itself
    pub(in crate::graphics) visual: *mut Visual,
    /// What plays on it. Null for one without motions, and for the model that was read from the file
    pub(in crate::graphics) plays: *mut Plays,
    /// `CInifile` of the kind, or null
    pub(in crate::graphics) settings: *mut c_void,
    /// `UCalc_Mutex`, an `xrCriticalSection`: who calculates the bones, or wants them to stay, has it.
    lock: *mut c_void,
    /// Called when the bones have been calculated anew, still with the lock
    pub(in crate::graphics) callback: Cell<Option<Callback>>,
    pub(in crate::graphics) callback_param: Cell<*mut c_void>,
    /// When the bones were calculated last, 0 for never
    time: Cell<u32>,
    /// After so many times more, counted up to [`psSkeletonUpdate`], the bounds are made anew.
    until_bounds: Cell<i32>,
    /// The picture they were made in
    bounds_frame: Cell<u32>,
    /// Bones were hidden or shown: see which parts of the model are drawn.
    parts_due: AtomicI32,
    /// The bounds were made anew the last time.
    pub(in crate::graphics) is_bounds_new: Cell<bool>,
    // From here on only for Rust
    skeleton: Arc<Skeleton>,
    moves: Option<Arc<Moves>>,
    unseen: Mutex<Unseen>,
    history: UnsafeCell<History>,
}

/// The lock of a model, until this is dropped, also if the game throws something meanwhile
pub(in crate::graphics) struct Held(*mut c_void);
impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: this thread has it.
        unsafe { (host().leave)(self.0) };
    }
}

impl core::ops::Deref for Body {
    type Target = Bones;
    fn deref(&self) -> &Bones {
        &self.shown
    }
}

impl Body {
    fn new(visual: *mut Visual, skeleton: Arc<Skeleton>, moves: Option<Arc<Moves>>, settings: *mut c_void, visible: u64, root: u16, with_bones: bool) -> Body {
        let count = skeleton.parents.len();
        let mut bones = core::ptr::null_mut::<Instance>();
        if with_bones {
            let layout = Self::layout(count);
            // SAFETY: there is always at least the root, so the size is not 0. All of it is written here.
            unsafe {
                bones = alloc(layout).cast();
                if bones.is_null() {
                    handle_alloc_error(layout);
                }
                (0..count).for_each(|i| bones.add(i).write(Instance::AT_REST));
            }
        }
        let shown = Bones { bones, visible: AtomicU64::new(visible), count: count as u32, root, parents: skeleton.parents.as_ptr() };
        let (data, by_name) = skeleton.for_the_game();
        Body {
            shown,
            data,
            by_name,
            visual,
            plays: null_mut(),
            settings,
            // SAFETY: the host makes a new one.
            lock: unsafe { (host().new_lock)() },
            callback: Cell::new(None),
            callback_param: Cell::new(null_mut()),
            time: Cell::new(0),
            until_bounds: Cell::new(0),
            bounds_frame: Cell::new(0),
            parts_due: AtomicI32::new(0),
            is_bounds_new: Cell::new(false),
            skeleton,
            moves,
            unseen: Mutex::default(),
            history: UnsafeCell::default(),
        }
    }
    /// For the model that was read: it has no bones, and is there to be copied. `settings` belong to it.
    pub(super) fn of_file(visual: *mut Visual, skeleton: Arc<Skeleton>, moves: Option<Arc<Moves>>, settings: *mut c_void) -> *mut Body {
        let (all, root) = (skeleton.all_seen(), skeleton.tree.order[0]);
        Box::into_raw(Box::new(Body::new(visual, skeleton, moves, settings, all, root, false)))
    }
    /// Of another model of the same kind, its bones at rest
    ///
    /// # Safety
    /// `from` was read from a file, and stays as long as this.
    pub(in crate::graphics) unsafe fn copy(from: &Body, visual: *mut Visual) -> *mut Body {
        let body = Body::new(visual, from.skeleton.clone(), from.moves.clone(), from.settings, from.visible.load(SeqCst), from.root, true);
        let this = Box::into_raw(Box::new(body));
        if let Some(moves) = &from.moves {
            (*this).plays = Plays::new(moves.clone(), this);
        }
        (*this).invalidate();
        this
    }
    /// # Safety
    /// Nobody uses it, or its bones, any more. `is_kind`: it was read from a file, and its copies are gone too.
    pub(in crate::graphics) unsafe fn free(this: *mut Body) {
        // Marks on it look at its bones.
        if let Some(marks) = crate::graphics::renderer::marks::game() {
            marks.forget_model(this);
        }
        let body = Box::from_raw(this);
        if !body.plays.is_null() {
            Plays::free(body.plays);
        }
        if body.bones.is_null() && !body.settings.is_null() {
            (host().drop_settings)(body.settings);
        }
        (host().drop_lock)(body.lock);
    }
    fn layout(count: usize) -> Layout {
        Layout::array::<Instance>(count).and_then(|l| l.align_to(16)).expect("at most 65535 bones")
    }

    /// Until what this returns is dropped, nobody else calculates the bones.
    pub(in crate::graphics) fn hold(&self) -> Held {
        // SAFETY: the lock is there as long as this.
        unsafe { (host().enter)(self.lock) };
        Held(self.lock)
    }
    pub(in crate::graphics) fn visual(&self) -> &Visual {
        // SAFETY: the model has this.
        unsafe { &*self.visual }
    }
    pub(in crate::graphics) fn name(&self) -> &CStr {
        self.visual().name_or_nothing()
    }
    /// Ready for the game: at rest, without callbacks, marks and motions
    pub(in crate::graphics) unsafe fn spawn(&self) {
        self.numbers().for_each(|i| (*self.bones.add(i)).rest());
        self.callback.set(None);
        self.invalidate();
        self.unseen().clear();
        self.parts_due.store(1, SeqCst);
        (&raw const self.shown.root).cast_mut().write_volatile(0);
        if !self.plays.is_null() {
            Plays::restart(self.plays);
        }
    }
    /// The game does not need it any more. All bones are seen again, but not calculated.
    pub(in crate::graphics) fn depart(&self) {
        self.unseen().clear();
        self.visible.store(self.skeleton.all_seen(), SeqCst);
    }

    /// `CalculateBones_Invalidate`: the bones are calculated anew when somebody asks for them, the bounds too.
    pub(in crate::graphics) fn invalidate(&self) {
        self.time.set(0);
        self.until_bounds.set(psSkeletonUpdate.get());
    }

    /// `CalculateBones`: moves the motions on, and the bones with them. Nothing is done if that was done for this moment, or,
    /// unless it has to be `exact`, not long ago.
    pub(crate) unsafe fn calculate(&self, exact: bool) {
        // The time is set before the matrices are made. Who waits here finds them done.
        let _held = self.hold();
        let now = Moment::now();
        if now.time == self.time.get() {
            return;
        }
        if !self.plays.is_null() {
            Plays::update(self.plays, &now);
        }
        if !exact && now.time < self.time.get().wrapping_add(LAZY) {
            return;
        }
        if self.parts_due.load(Relaxed) != 0 {
            self.sort_parts();
        }
        self.time.set(now.time);
        let top = Matrix::IDENTITY;
        Walk::new(self, self.plays).run(self.root(), &top);

        self.until_bounds.set(self.until_bounds.get().wrapping_add(1));
        let often = psSkeletonUpdate.get();
        let is_due = self.until_bounds.get() >= often;
        if is_due {
            self.until_bounds.set(-(*(host().random)()).rand_i_range(0, often - 1));
        }
        self.is_bounds_new.set(is_due);
        if is_due {
            self.make_bounds(now.frame);
        }
        if let Some(call) = self.callback.get() {
            call(self);
        }
    }
    /// `CalculateBBox`: the box and sphere around all bones that are seen. They stay as they are if none has a size.
    unsafe fn make_bounds(&self, frame: u32) {
        self.bounds_frame.set(frame);
        if let Some((all, around)) = self.bounds() {
            (*self.visual).set_bounds(all, around);
        }
    }
    /// `Visibility_Update`
    unsafe fn sort_parts(&self) {
        // First, and before a look at the mask: another thread that hides a bone changes the mask and then asks for this to be
        // done again.
        self.parts_due.store(0, SeqCst);
        fence(SeqCst);
        if (*self.visual).sort_parts(self.visible.load(SeqCst)) {
            self.parts_due.store(1, SeqCst); // What took the place of a part has not been looked at.
        }
    }

    /// `UCalc_Mutex`, an `xrCriticalSection`
    pub(crate) fn critical_section(&self) -> *mut c_void {
        self.lock
    }
    /// `LL_GetData(bone).shape`
    pub(crate) fn shape_of(&self, bone: u16) -> &BoneShape {
        // SAFETY: the kind of model has one for each bone, and stays.
        unsafe { &*(&raw const (*self.data_of(bone)).shape).cast() }
    }
    fn data_of(&self, bone: u16) -> *const Bone {
        assert!(bone < self.shown.count(), "bone {bone} of the model '{}'", self.name().to_string_lossy());
        // SAFETY: there are so many.
        unsafe { self.data.add(bone.into()) }
    }
    /// `LL_GetTransform`: where the bone is in the model, or where it is hidden. Another thread may be moving it.
    pub(crate) fn place_of(&self, bone: u16) -> Matrix {
        let one = self.at(bone).expect("a bone that the model has");
        // SAFETY: it is there as long as this.
        unsafe { (if self.shown.is_seen(bone) { (*one).transform() } else { (*one).hidden() } as *const Matrix).read_volatile() }
    }

    pub(in crate::graphics) fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }
    /// The marks on it that have not been seen yet
    pub(in crate::graphics) fn unseen(&self) -> MutexGuard<'_, Unseen> {
        self.unseen.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Only for the thread that draws
    pub(in crate::graphics) fn history(&self) -> *mut History {
        self.history.get()
    }
    /// `LL_SetBoneRoot`
    pub(in crate::graphics) unsafe fn set_root(this: *mut Body, bone: u16) {
        (&raw mut (*this).shown.root).write_volatile(bone);
    }
    pub(in crate::graphics) fn instances(&self) -> *mut Instance {
        self.bones
    }
    /// Around all bones that are not hidden, as they stand now. `None`: all are
    pub(in crate::graphics) fn box_now(&self) -> Option<Box3> {
        let seen = self.numbers().filter(|&i| self.is_seen(i));
        // SAFETY: there are so many.
        seen.fold(None, |all, i| Some(crate::graphics::animation::add_bone(all.unwrap_or(Box3::EMPTY), &self.skeleton.bounds()[i], unsafe { (*self.bones.add(i)).transform() })))
    }
    pub(in crate::graphics) fn count(&self) -> usize {
        self.count as usize
    }
    #[inline(always)]
    pub(in crate::graphics) fn is_seen(&self, bone: usize) -> bool {
        self.visible.load(Relaxed) & bit(bone) != 0
    }

    /// For the thread that calculates the bones: these were seen when it wrote their matrices. Makes those points that have
    /// been hidden since, in case it was the last to write.
    ///
    /// # Safety
    /// `bones` are in the order of the tree.
    #[inline(always)]
    pub(in crate::graphics) unsafe fn hide_again(&self, seen: u64, bones: &[u16]) {
        // What was written has to be there for others before this looks: the other thread changes the mask
        // first. Either this sees it, or the matrices of the other thread come after those of this one.
        fence(SeqCst);
        let gone = seen & !self.visible.load(SeqCst);
        if gone != 0 {
            self.skeleton.make_points(&mut self.pose(), gone, bones);
        }
    }

    /// The bones there are. None for the model that was read.
    fn numbers(&self) -> core::ops::Range<usize> {
        0..if self.bones.is_null() { 0 } else { self.count as usize }
    }

    fn pose(&self) -> Pose {
        Pose { first: self.bones.cast(), stride: size_of::<Instance>() as u32, count: self.numbers().len() as u32 }
    }

    /// `CopyBonesFrom`: the root in the middle, and the other bones as in the other model. Bones belong together if they
    /// have the same name; those of a model with as many bones are taken to be the same.
    unsafe fn copy_pose(&self, other: &Body) {
        let mut pose = self.pose();
        let root = pose.get(self.root as usize);
        root.now = Matrix::IDENTITY;
        root.render = Matrix::IDENTITY.mul_43(&self.skeleton.to_bone[self.root as usize]);

        let mut like: Vec<u16> = (0..self.count as u16).collect();
        if self.count != other.count {
            for (name, i) in &self.skeleton.names {
                like[*i as usize] = find(&other.skeleton.names, name).unwrap_or(NONE);
            }
        }
        copy_pose(&mut pose, &self.visible, &mut other.pose(), other.visible.load(SeqCst), &like);
    }

    /// Around all bones that are seen
    unsafe fn bounds(&self) -> Option<(Box3, Sphere)> {
        let seen = self.numbers().filter(|&i| self.visible.load(SeqCst) & bit(i) != 0);
        bounds(seen.map(|i| (&self.skeleton.bounds[i], (*self.bones.add(i)).transform())))
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        if !self.bones.is_null() {
            // SAFETY: from `new`, with as many bones.
            unsafe { dealloc(self.bones.cast(), Self::layout(self.count as usize)) };
        }
    }
}

// ---- C interface, declared in src/Include/xrRender/Kinematics.h -----------------------------
//
// Safety, for all of these: the model is a living one, and has the bone that a number is given of. What is called may do with
// it what the game likes, but for freeing it.

/// `LL_BoneID`. `BI_NONE` if there is none
///
/// # Safety
/// `name` ends with a zero, or is null.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_bones_find(body: &Body, name: *const c_char) -> u16 {
    if name.is_null() {
        return NONE;
    }
    find(&body.skeleton.names, CStr::from_ptr(name).to_bytes_with_nul()).unwrap_or(NONE)
}
/// `LL_GetBindTransform`: where the bones from the root on are before anything moves them
///
/// # Safety
/// `out` has a matrix for each bone.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_bones_bind(body: &Body, out: *mut Matrix) {
    let s = &*body.skeleton;
    bind_poses(&s.tree, &s.parents, &s.bind, body.root(), core::slice::from_raw_parts_mut(out, s.parents.len()));
}
/// `LL_SetBoneVisible`. The mask of what is seen changes before the bones do, because another thread may be calculating them.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_bones_show(body: &Body, bone: u16, show: bool, branch: bool) {
    if bone >= body.shown.count() {
        return;
    }
    body.skeleton.show(&mut body.pose(), &body.visible, bone, show, branch);
    if show {
        body.invalidate();
    }
    body.parts_due.store(1, SeqCst);
}
/// `LL_SetBonesVisible`
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_bones_show_only(body: &Body, wanted: u64) {
    body.skeleton.show_only(&mut body.pose(), &body.visible, wanted);
    body.invalidate();
    body.parts_due.store(1, SeqCst);
}
/// `CopyBonesFrom`. Returns false if there is nothing to do.
///
/// # Safety
/// See the note above. `from` may be null.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bones_copy_pose(body: &Body, from: *const Body) -> bool {
    let Some(from) = from.as_ref().filter(|&from| !core::ptr::eq(from, body)) else { return false };
    // Now, so that the renderer does not calculate them in this frame and overwrite the copy.
    body.invalidate();
    body.calculate(true);
    body.copy_pose(from);
    let (bounds, sphere) = (*from.visual).bounds();
    (*body.visual).set_bounds(bounds, sphere);
    true
}
#[no_mangle]
pub extern "C" fn xr_rs_bones_invalidate(body: &Body) {
    body.invalidate();
}
/// See [`Body::calculate`].
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bones_calculate(body: &Body, exact: bool) {
    body.calculate(exact);
}
/// `CalculateBBox`. Unless `always`, once in a picture
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_bones_bounds(body: &Body, always: bool) {
    let frame = Moment::now().frame;
    if always || frame != body.bounds_frame.get() {
        body.make_bounds(frame);
    }
}
/// `Bone_Calculate`: this bone and all below it. Calls the game for those that have a callback.
///
/// # Safety
/// See the note above. The caller holds the lock. `parent` is not one of the matrices of `bone` and those below it.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bones_branch(body: &Body, bone: u16, parent: &Matrix) {
    Walk::new(body, body.plays).run(bone, parent);
}
/// `Bone_GetAnimPos`: where a bone is if only these channels count. The bone and those above it stay as they are.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bones_alone(body: &Body, bone: u16, channels: u8, without_calls: bool, out: &mut Matrix) {
    assert!(bone < body.shown.count(), "a bone that the model '{}' does not have", body.name().to_string_lossy());
    let _held = body.hold();
    *out = Walk::new(body, body.plays).alone(bone, channels, without_calls).expect("a bone that is not below the root");
}
/// The part of the model that a bone moves, among those that are drawn. Null if there is none.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_bones_part(body: &Body, bone: u16) -> *mut Visual {
    (*body.visual).part_of_bone(bone)
}
/// About how many bytes it has for itself
#[no_mangle]
pub extern "C" fn xr_rs_bones_memory(body: &Body) -> u32 {
    let plays = if body.plays.is_null() { 0 } else { size_of::<Plays>() };
    (size_of::<Body>() + body.numbers().len() * size_of::<Instance>() + plays) as u32
}

/// Only for `oracle/skeleton`: what [`Body::calculate`] does about the parts
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_bones_sort_for_rigs(body: &Body) {
    body.sort_parts();
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::offset_of;

    #[test]
    fn the_c_side_reads_the_first_fields() {
        assert_eq!([offset_of!(Body, shown), offset_of!(Bones, bones), offset_of!(Bones, visible), offset_of!(Bones, count), offset_of!(Bones, root)], [0, 0, 8, 16, 20]);
        assert_eq!(size_of::<Instance>(), 360);
        assert_eq!([offset_of!(Body, data), offset_of!(Body, lock), offset_of!(Body, time), offset_of!(Body, is_bounds_new)], [32, 72, 96, 112]);
    }
}

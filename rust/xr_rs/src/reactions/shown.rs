//! Particles in the world: how long they play, where they are, and the lists of those that play, wait or are over. `CParticlesObject`,
//! `CPS_Instance`, `CParticlesAsync` and the lists of `IGame_Persistent`. The renderer knows each by its
//! address, where it begins as an `IRenderable` does. It is alive as long as anybody counts on it ([`Ref`]).
//!
//! A worker changes them all once in every frame, between the steps of the frame that use the lists. Particles may be made meanwhile: those catch
//! up when they are played ([`Shown::is_late`]).

use super::effects::{self, Ball};
use crate::drawn;
use crate::engine_device::data;
use crate::engine_settings::{flags::mtParticles, psDeviceFlags};
use crate::graphics::model::Visual;
use crate::graphics::model_pool::give_back_if_there;
use crate::graphics::particle_model::{
    xr_rs_particle_model_frame, xr_rs_particle_model_mode, xr_rs_particle_model_new, xr_rs_particle_model_play, xr_rs_particle_model_stop, ParticleModel,
};
use crate::math::{Matrix, Vec3};
use crate::level_space;
use crate::object::{Form, Object, FORM_OF_DRAWN};
use crate::shader_bus_ffi::{self, xr_rs_sb_copy_mask, xr_rs_sb_forget};
use crate::spatial::{self, Shared, Space};
use core::cell::UnsafeCell;
use core::ffi::{c_void, CStr};
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::AcqRel, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// `STYPE_PARTICLE`
const PARTICLE: u32 = 1 << 10;

/// The time, and how much of it has passed since the last frame, both in milliseconds
pub(super) fn now() -> (u32, u32) {
    // SAFETY: it stays, and only numbers are read.
    unsafe {
        let time = &raw const (*data()).time;
        ((&raw const (*time).global_ms).read_volatile(), (&raw const (*time).delta_ms).read_volatile())
    }
}

/// Particles in the world. Two threads may use one at the same time.
#[repr(C)]
pub struct Shown {
    /// Where an `IRenderable` has its functions. Nobody calls any.
    _functions: usize,
    /// Where it is, for those who look for things
    thing: Shared,
    form: UnsafeCell<Form>,
    /// What runs. Null if there is none in the visual
    model: *mut ParticleModel,
    /// When it was changed last
    last: AtomicU32,
    /// Milliseconds until its end, if it has one
    left: AtomicI32,
    by_themselves: AtomicBool,
    /// It is not in the world any more, and goes from the lists.
    is_over: AtomicBool,
    goes_with_game: bool,
    is_looped: bool,
    /// Made while the worker changed all others
    is_late: AtomicBool,
}

const _: () = assert!(offset_of!(Shown, thing) == drawn::PLACE && offset_of!(Shown, form) == FORM_OF_DRAWN);

// SAFETY: what changes while others look is atomic, or it is a place, of which they may see an old part.
unsafe impl Send for Shown {}
unsafe impl Sync for Shown {}

impl Shown {
    fn new(name: &CStr, by_themselves: bool, goes_with_game: bool) -> Arc<Shown> {
        // SAFETY: the renderer is there, and the space of the level stays.
        unsafe {
            let visual = xr_rs_particle_model_new(name.as_ptr());
            let model = visual.as_ref().map_or(null_mut(), |visual| visual.particles());
            let limit = model.as_ref().map_or(0.0, |m| m.time_limit());
            if limit <= 0.0 && by_themselves {
                panic!("Can't set auto-remove flag for looped particle system '{}'", name.to_string_lossy());
            }
            let form = Form {
                place: Matrix::IDENTITY,
                visual: visual.cast(),
                light: null_mut(),
                may_have_light: 0,
                bus_mask: 0,
                bus_values: null_mut(),
            };
            let it = Arc::new(Shown {
                _functions: 0,
                thing: spatial::new_thing(0, level_space::of_things(), null_mut()), // nobody finds it before it plays
                form: UnsafeCell::new(form),
                model,
                last: AtomicU32::new(now().0),
                left: AtomicI32::new(effects::plays_for(limit)),
                by_themselves: AtomicBool::new(by_themselves),
                is_over: AtomicBool::new(false),
                goes_with_game,
                is_looped: limit <= 0.0,
                is_late: AtomicBool::new(runs()),
            });
            spatial::set_drawn(&it.thing, Arc::as_ptr(&it).cast_mut().cast());
            it
        }
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        // SAFETY: nobody has it any more but those who may have found its place in the level. They see that nothing is there.
        unsafe {
            Space::leave(self.thing.thing());
            spatial::set_drawn(&self.thing, null_mut());
            give_back_if_there(self.form.get_mut().visual.cast(), false);
            xr_rs_sb_forget(shader_bus_ffi::game(), (&raw mut *self).cast());
        }
    }
}

/// Who has one. Dropped, they go on without anybody, except for [`Ref::end`].
pub struct Ref(Arc<Shown>);

impl Ref {
    /// What the renderer knows it by
    pub(crate) fn face(&self) -> *mut c_void {
        self.it().cast()
    }
    fn it(&self) -> *mut Shown {
        Arc::as_ptr(&self.0).cast_mut()
    }
    /// They are in the world from now on, but not seen before they play. `by_themselves`: they go at their end, and nobody needs to look after them.
    pub fn new(name: &CStr, by_themselves: bool, goes_with_game: bool) -> Ref {
        let it = Shown::new(name, by_themselves, goes_with_game);
        lock(&NEW).push(Ref(it.clone()));
        Ref(it)
    }

    pub fn play(&self, for_hands: bool) {
        unsafe { Shown::play(self.it(), for_hands) }
    }
    /// Where they are, how they are turned and how fast that moves. This changes only those particles that are still to come.
    pub fn follow(&self, place: &Matrix, speed: &Vec3) {
        unsafe { Shown::follow(self.it(), place, speed) }
    }
    /// The same, but all of them move with it.
    pub fn put(&self, place: &Matrix) {
        unsafe { Shown::put(self.it(), place) }
    }
    /// No more come. Those that are there stay to their end if they `fade`.
    pub fn stop(&self, fade: bool) {
        self.model(|m| unsafe { xr_rs_particle_model_stop(m, fade) });
    }
    pub fn plays(&self) -> bool {
        self.model(|m| m.plays()).unwrap_or(false)
    }
    pub fn is_looped(&self) -> bool {
        unsafe { (*self.it()).is_looped }
    }
    pub fn set_for_hands(&self, on: bool) {
        self.model(|m| unsafe { xr_rs_particle_model_mode(m, false, on) });
    }
    pub fn is_named(&self, name: &CStr) -> bool {
        self.model(|m| unsafe { m.name() } == name).unwrap_or(false)
    }
    /// They go on changing where nobody looks.
    pub fn stay_live(&self) {
        self.model(|m| unsafe { xr_rs_particle_model_mode(m, true, true) });
    }
    /// They get the mask bits for shaders that an object has, or none with null.
    ///
    /// # Safety
    /// `like` is an object of the game or null.
    pub unsafe fn mask(&self, like: *mut c_void) {
        let want = Object::new(like).map_or(0, |like| (*like.form()).bus_mask);
        let face = self.face();
        let have = (*self.0.form.get()).bus_mask;
        if want != have {
            xr_rs_sb_copy_mask(shader_bus_ffi::game(), face, have, want);
        }
    }
    /// Whether they have an end and it is still to come
    pub fn has_time(&self) -> bool {
        unsafe { (*self.it()).left.load(Relaxed) > 0 }
    }
    /// They go by themselves from now on when their time is over.
    pub fn go_by_themselves(&self) {
        unsafe { (*self.it()).by_themselves.store(true, Relaxed) }
    }
    /// They are gone at once.
    pub fn end(&self) {
        unsafe { Shown::end(self.it()) }
    }

    fn model<R>(&self, of: impl FnOnce(&ParticleModel) -> R) -> Option<R> {
        unsafe { (*self.it()).model.as_ref().map(of) }
    }
    fn is_over(&self) -> bool {
        unsafe { (*self.it()).is_over.load(Acquire) }
    }
}

/// Shows an effect that nobody needs to look after, now or in the next frame.
pub fn burst(name: &CStr, place: &Matrix, by_themselves: bool, at_once: bool) {
    let it = Ref::new(name, by_themselves, true);
    it.follow(place, &Vec3::ZERO);
    if at_once {
        it.play(false);
    } else {
        lock(&WAITING).push(it);
    }
}

impl Shown {
    unsafe fn play(it: *mut Shown, for_hands: bool) {
        if let Some(model) = (*it).model.as_ref() {
            if for_hands {
                xr_rs_particle_model_mode(model, false, true);
            }
            xr_rs_particle_model_play(model);
        }
        let now = now().0;
        (*it).last.store(now.wrapping_sub(33), Relaxed);
        Shown::told_where(it);
        if (*it).is_late.swap(false, Relaxed) && runs() {
            Shown::change(it, now);
        }
    }

    unsafe fn follow(it: *mut Shown, place: &Matrix, speed: &Vec3) {
        if let Some(model) = (*it).model.as_ref() {
            model.follow(place, speed, false);
        }
        Shown::told_where(it);
    }

    unsafe fn put(it: *mut Shown, place: &Matrix) {
        if let Some(model) = (*it).model.as_ref() {
            model.follow(place, &Vec3::ZERO, true);
        }
        (*(*it).form.get()).place = *place;
        Shown::told_where(it);
    }

    unsafe fn change(it: *mut Shown, now: u32) {
        if !(*it).model.is_null() {
            let passed = now.wrapping_sub((*it).last.load(Relaxed));
            xr_rs_particle_model_frame((*it).model, passed);
            (*it).last.store(now, Relaxed);
        }
    }

    /// `UpdateSpatial`
    unsafe fn told_where(it: *mut Shown) {
        let (s, thing) = ((*it).form.get(), (*it).thing.thing());
        let (sphere, before) = ((*(*s).visual.cast::<Visual>()).sphere(), (*thing).body());
        let mut ball = Ball {
            place: (*s).place,
            center: sphere.p,
            radius: sphere.r,
            was_told: (before.kind != 0) as u32,
            old_center: before.sphere.p,
            old_radius: before.sphere.r,
            what: effects::NOTHING,
        };
        ball.decide();
        if ball.what == effects::NOTHING {
            return;
        }
        (*thing).set_sphere(ball.center, ball.radius);
        if ball.what == effects::APPEARS {
            *(*thing).kind_mut() = PARTICLE;
            Space::enter(thing);
        } else {
            Space::moved(thing);
        }
    }

    /// `PSI_destroy`
    unsafe fn end(it: *mut Shown) {
        (*it).left.store(0, Relaxed);
        (*it).is_over.store(true, Release);
        Space::leave((*it).thing.thing());
    }

    /// Time passes. Whether it is over now and goes by itself
    fn ages(&self, delta: u32) -> bool {
        let left = self.left.load(Relaxed).wrapping_sub(delta as i32);
        self.left.store(left, Relaxed);
        !self.is_over.load(Relaxed) && self.by_themselves.load(Relaxed) && left <= 0
    }
}

// ---- the lists ----

/// `ps_active`
static ALL: Mutex<Vec<Ref>> = Mutex::new(Vec::new());
/// `ps_active_deffer`: those that are new in this frame
static NEW: Mutex<Vec<Ref>> = Mutex::new(Vec::new());
/// `ps_needtoplay`: they play from the next frame on.
static WAITING: Mutex<Vec<Ref>> = Mutex::new(Vec::new());
/// What is done about them in this frame: nothing (more), it is to be done, somebody is at it
static STATE: AtomicU32 = AtomicU32::new(IDLE);
const IDLE: u32 = 0;
const QUEUED: u32 = 1;
const RUNS: u32 = 2;

fn runs() -> bool {
    STATE.load(Acquire) == RUNS
}

fn lock(list: &Mutex<Vec<Ref>>) -> MutexGuard<'_, Vec<Ref>> {
    list.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lets go of those that are `gone`, in their order, when nobody has the list any more.
fn sweep(gone: impl Fn(&Ref) -> bool) {
    let removed: Vec<Ref> = lock(&ALL).extract_if(.., |it| gone(it)).collect();
    drop(removed);
}

/// Changes all by the time that has passed. The worker and whoever waits for it both come here; the first one does it.
fn work() {
    if STATE.compare_exchange(QUEUED, RUNS, AcqRel, Relaxed).is_err() {
        return;
    }
    let (now, delta) = now();
    let all = lock(&ALL);
    // SAFETY: the list has them.
    unsafe {
        for it in all.iter().filter(|it| !it.is_over()) {
            Shown::change(it.it(), now);
        }
        for it in all.iter().map(|it| it.it()) {
            if (*it).ages(delta) {
                Shown::end(it);
            }
            if !(*it).is_over.load(Relaxed) {
                Shown::told_where(it);
            }
        }
    }
    drop(all);
    STATE.store(IDLE, Release);
}

fn has_worker() -> bool {
    psDeviceFlags.get() & mtParticles != 0
}

// ---- C interface, declared for C++ in src/xrEngine/xr_rs_persistent.h ----

/// A step of the frame: those that wait play, and those that are over go.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_shown_frame() {
    loop {
        // Not in the head of the loop: the list would stay locked.
        let Some(next) = lock(&WAITING).pop() else { break };
        next.play(false);
    }
    let new = core::mem::take(&mut *lock(&NEW));
    lock(&ALL).extend(new);
    sweep(Ref::is_over);
    STATE.store(QUEUED, Release);
    if !has_worker() {
        work();
    }
}

/// On the worker
#[no_mangle]
pub extern "C-unwind" fn xr_rs_shown_work() {
    if has_worker() {
        work();
    }
}

/// Until they are done. Nobody waits for a worker that has not begun yet.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_shown_wait() {
    work();
    let mut turns = 0u32;
    while runs() {
        turns += 1;
        if turns < 64 {
            core::hint::spin_loop();
        } else {
            std::thread::yield_now();
        }
    }
}

/// `destroy_particles`: `all` at the end of the game, or else those that do not outlive the loading of another one
pub(crate) fn clear_shown(all: bool) {
    drop(core::mem::take(&mut *lock(&WAITING)));
    if all {
        drop(core::mem::take(&mut *lock(&NEW)));
        drop(core::mem::take(&mut *lock(&ALL)));
    } else {
        // SAFETY: the lists have them.
        let goes = |it: &Ref| unsafe { (*it.it()).goes_with_game };
        let new: Vec<Ref> = lock(&NEW).extract_if(.., |it| goes(it)).collect();
        drop(new);
        sweep(goes);
    }
}

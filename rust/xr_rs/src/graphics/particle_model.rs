//! Effects and groups of particles as models of the game: `IParticleCustom` for C++. How they run is in
//! [`crate::particles::run`]; this has who may touch them when, and what there is to draw. Ported from `ParticleRust.cpp`,
//! `ParticleEffect.cpp` and `ParticleGroup.cpp`.
//!
//! A group has a model for each effect and child that runs in it, where the renderer looks for them.

use super::model::{host, kind, Visual};
use super::model_pool;
use super::particle_library::{self, Loaded};
use crate::math;
use crate::particles::def::EffectDef;
use crate::particles::draw::{Draw, Scene, Sprite};
use crate::particles::ffi::lock;
use crate::particles::run::{run_flags as rf, Bounds, EffectRun, Fault, Role, System};
use crate::particles::run_ffi::{run_frame, XrRsParticleFrame};
use crate::particles::{Matrix, Particle, Vec3};
use core::cell::{Cell, RefCell};
use core::ffi::{c_char, c_void, CStr};
use core::mem::MaybeUninit;
use core::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// `XrRsParticleModelHost`: what only C++ can do
#[repr(C)]
pub struct Host {
    /// What a frame needs from the game
    pub(crate) frame: unsafe extern "C" fn(to: *mut MaybeUninit<XrRsParticleFrame>),
    /// Calls `call` once, before the next picture is drawn and while no other thread uses models.
    pub(crate) before_drawing: unsafe extern "C" fn(call: unsafe extern "C-unwind" fn()),
    /// Writes a file. The game says itself if it cannot.
    pub(super) write: unsafe extern "C" fn(path: *const c_char, data: *const u8, size: u32),
    /// Deletes all loose files of particles.
    pub(super) delete_files: unsafe extern "C" fn(),
}
static HOST: AtomicPtr<Host> = AtomicPtr::new(null_mut());
pub(super) fn particle_host() -> &'static Host {
    // SAFETY: C++ sets it once, with one that stays, before it loads any particles.
    unsafe { HOST.load(Relaxed).as_ref() }.expect("particles before the renderer is there")
}

/// `IParticleCustom`
///
/// Whoever changes one, or looks at the parts of a group, has its lock. The game asks for the rest without it, as it always did.
#[repr(C)]
pub struct ParticleModel {
    visual: *mut Visual,
    name: *const c_char,
    /// `onframe_lock`, an `xrCriticalSection`: a thread may take it twice.
    lock: *mut c_void,
    /// Of a group: a model for each effect in it, each followed by its children. Null for one that cannot be drawn
    parts: Cell<*const *mut Visual>,
    part_count: Cell<u32>,
    /// `GetTimeLimit`: negative if it does not end
    time_limit: f32,
    /// `flRT_`, see [`rf`]. A group has those of its first effect.
    flags: Cell<u32>,
    /// How many particles there are now
    count: Cell<u32>,
    // From here on only for Rust
    /// [`EffectRun::id`] of the effect that this shows
    shows: Cell<u64>,
    particles: Cell<*mut Particle>,
    xform: Cell<Matrix>,
    /// Of an effect. The system has it.
    look: *const EffectDef,
    /// The parts of a group have it too: they may still be drawn when the group is gone.
    system: Arc<Mutex<System>>,
    /// None for a part of a group
    runs: Option<Runs>,
}

const _: () = assert!(core::mem::offset_of!(ParticleModel, shows) == 48);

/// What the game has asked for
#[derive(Clone, Copy)]
enum Call {
    Play,
    Stop(bool),
    Parent(Matrix, Vec3, bool),
    Hud(bool),
    Live(bool),
}

struct Runs {
    is_group: bool,
    library: Arc<Loaded>,
    /// These are under the lock. A frame may be interrupted by its own thread, if an answer of the level leads back to the
    /// same particles. So calls during a frame do not wait for it: they are put off until it ends.
    is_in_frame: Cell<bool>,
    put_off: RefCell<Vec<Call>>,
    /// Finished children were to be removed during a frame.
    is_removal_due: AtomicBool,
    parts: RefCell<Vec<Part>>,
    models: RefCell<Vec<*mut Visual>>,
}

/// What there is to draw of one effect
#[derive(Clone, Copy)]
struct Part {
    effect: usize,
    id: u64,
    role: Role,
    flags: u32,
    particles: *mut Particle,
    count: u32,
    time_limit: f32,
    bounds: Bounds,
    xform: Matrix,
}
impl Part {
    fn of(role: Role, e: &mut EffectRun) -> Self {
        let particles = e.particles_mut();
        let (particles, count) = (particles.as_mut_ptr(), particles.len() as u32);
        Self { effect: e.index(), id: e.id(), role, flags: e.flags().into(), particles, count, time_limit: e.time_limit(), bounds: *e.bounds(), xform: *e.xform() }
    }
}

/// The lock, until this is dropped
pub(super) struct Held(*mut c_void);
impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: this thread has it.
        unsafe { (host().leave)(self.0) };
    }
}

/// Groups that have finished children, which go when the renderer does not use them. Who has this may take the lock of one of
/// them, but not the other way round.
static FINISHED: Mutex<Vec<usize>> = Mutex::new(Vec::new());
fn finished() -> MutexGuard<'static, Vec<usize>> {
    FINISHED.lock().unwrap_or_else(PoisonError::into_inner)
}

// Safety, for all of these: the particles are those of a living model, and C++ keeps its promises.
impl ParticleModel {
    /// # Safety
    /// The library is still loaded.
    pub unsafe fn name(&self) -> &CStr {
        CStr::from_ptr(self.name)
    }
    /// Seconds. Not positive if it has no end
    pub fn time_limit(&self) -> f32 {
        self.time_limit
    }
    /// `UpdateParent`: where what they belong to is and how fast it moves. All of them move with it if it `is_place`, or else those to come.
    ///
    /// # Safety
    /// It is alive.
    pub unsafe fn follow(&self, place: &math::Matrix, speed: &math::Vec3, is_place: bool) {
        // SAFETY: the same numbers in the same order
        let (place, speed) = (&*(&raw const *place).cast::<Matrix>(), &*(&raw const *speed).cast::<Vec3>());
        self.call(Call::Parent(*place, *speed, is_place));
    }
    pub fn plays(&self) -> bool {
        self.flags.get() & u32::from(rf::PLAYING) != 0
    }

    /// How many particles there are now
    pub(super) fn count(&self) -> u32 {
        self.count.get()
    }
    pub(super) fn in_hands(&self) -> bool {
        self.flags.get() & u32::from(rf::HUD) != 0
    }
    /// `CPEDef::m_Flags` of an effect
    pub(super) fn effect_flags(&self) -> u32 {
        // SAFETY: it stays as long as the library.
        unsafe { self.look.as_ref() }.map_or(0, |look| look.flags)
    }
    /// The effect with this name, or else the group. The game ends if there is none.
    pub(super) unsafe fn create(name: &CStr) -> *mut Visual {
        let library = particle_library::loaded();
        let mut system = System::new(&library.all, &Some(name.to_owned())).unwrap_or_else(|fault| stop_for(&fault));
        let is_group = matches!(system, System::Group(_));
        let v = (host().make)(if is_group { kind::EFFECTS } else { kind::EFFECT });
        let (mut look, mut first) = (null(), 0);
        let name = match &system {
            System::Effect(e) => {
                (look, first) = (&raw const library.all.effects[e.index()], e.id());
                &e.def().name
            }
            System::Group(g) => &g.def().name,
        };
        let name = name.as_ref().map_or(null(), |n| n.as_ptr());
        let time_limit = system.time_limit();
        if !is_group {
            let mut effect = 0;
            system.for_each_run(|_, _, e| effect = e.index());
            library.dress(v, effect);
        }
        let runs = Runs {
            is_group,
            library,
            is_in_frame: Cell::new(false),
            put_off: RefCell::default(),
            is_removal_due: AtomicBool::new(false),
            parts: RefCell::default(),
            models: RefCell::default(),
        };
        let me = Self::put(v, name, time_limit, first, look, Arc::new(Mutex::new(system)), Some(runs));
        let _held = (*me).held();
        (*me).show();
        v
    }
    unsafe fn put(v: *mut Visual, name: *const c_char, time_limit: f32, shows: u64, look: *const EffectDef, system: Arc<Mutex<System>>, runs: Option<Runs>) -> *mut Self {
        let me = Box::into_raw(Box::new(Self {
            visual: v,
            name,
            lock: (host().new_lock)(),
            parts: Cell::new(null()),
            part_count: Cell::new(0),
            time_limit,
            flags: Cell::new(0),
            count: Cell::new(0),
            shows: Cell::new(shows),
            particles: Cell::new(null_mut()),
            xform: Cell::new(Matrix::IDENTITY),
            look,
            system,
            runs,
        }));
        (*v).particles = me;
        me
    }
    /// The model goes. The renderer may still be drawing its parts, so those go later, and the last of them takes the
    /// particles with it.
    pub(super) unsafe fn free(this: *mut Self) {
        if (*this).runs.as_ref().is_some_and(|runs| runs.is_group) {
            // Not with the lock, see FINISHED.
            finished().retain(|&one| one != this as usize);
        }
        let me = Box::from_raw(this);
        if let Some(runs) = &me.runs {
            let _held = me.held();
            for part in runs.models.take().into_iter().filter(|part| !part.is_null()) {
                model_pool::delete_later(part);
            }
        }
        (host().drop_lock)(me.lock);
    }

    /// The models of a group. They stay while somebody has it [`held`](Self::held).
    pub(super) unsafe fn parts(&self) -> &[*mut Visual] {
        let count = self.part_count.get() as usize;
        if count == 0 { &[] } else { core::slice::from_raw_parts(self.parts.get(), count) }
    }
    pub(super) unsafe fn held(&self) -> Held {
        (host().enter)(self.lock);
        Held(self.lock)
    }
    fn system(&self) -> MutexGuard<'_, System> {
        lock(&self.system)
    }

    // ---- what the game asks for

    unsafe fn call(&self, call: Call) {
        let Some(runs) = &self.runs else { return };
        let _held = self.held();
        if runs.is_in_frame.get() {
            runs.put_off.borrow_mut().push(call);
            if matches!(call, Call::Play) {
                self.flags.set(self.flags.get() | u32::from(rf::PLAYING)); // for whoever asks before then
            }
            return;
        }
        let children_went = self.catch_up(runs);
        self.apply(call);
        match call {
            // Every frame, so without showing everything again
            Call::Parent(xform, _, is_place) if !children_went => {
                if !runs.is_group {
                    self.show_parent(&xform, is_place);
                }
                for (&part, about) in runs.models.borrow().iter().zip(runs.parts.borrow().iter()) {
                    // Children stay where they were born.
                    if !part.is_null() && about.role == Role::Own {
                        (*(*part).particles).show_parent(&xform, is_place);
                    }
                }
            }
            _ => self.show(),
        }
    }
    fn apply(&self, call: Call) {
        let mut system = self.system();
        match call {
            Call::Play => system.play(),
            Call::Stop(is_soft) => system.stop(is_soft),
            Call::Parent(xform, velocity, is_place) => system.update_parent(&xform, velocity, is_place),
            Call::Hud(on) => system.set_hud(on),
            Call::Live(on) => system.set_live(on),
        }
    }
    fn show_parent(&self, xform: &Matrix, is_place: bool) {
        let flag = u32::from(rf::XFORM);
        self.flags.set(if is_place { self.flags.get() | flag } else { self.flags.get() & !flag });
        if is_place {
            self.xform.set(*xform);
        }
    }

    /// `OnFrame`. A group keeps its lock during it. An effect does not: a frame asks the level about rays, and a thread that
    /// holds a lock of the level may be calling here.
    unsafe fn frame(this: *mut Self, ms: u32) {
        let me = &*this;
        let Some(runs) = &me.runs else { return };
        let mut held = Some(me.held());
        if runs.is_in_frame.replace(true) {
            return;
        }
        if !runs.is_group {
            held = None;
        }
        let children_went = me.catch_up(runs);
        let mut frame = MaybeUninit::uninit();
        (particle_host().frame)(&mut frame);
        let (result, has_finished) = run_frame(&mut me.system(), ms, frame.assume_init_ref());
        let is_changed = result.unwrap_or_else(|fault| stop_for(&fault));
        let held = held.unwrap_or_else(|| me.held());

        runs.is_in_frame.set(false);
        let put_off = runs.put_off.take();
        for &call in &put_off {
            me.catch_up(runs);
            me.apply(call);
        }
        if is_changed || children_went || !put_off.is_empty() {
            me.show();
        }
        drop(held);
        if has_finished {
            Self::remove_later(this);
        }
    }

    // ---- finished children

    /// Before anything else happens to the system. True if children are gone, which are shown until [`Self::show`].
    fn catch_up(&self, runs: &Runs) -> bool {
        // looking first: exchange takes a while even if there is nothing
        if !runs.is_removal_due.load(Relaxed) || !runs.is_removal_due.swap(false, Relaxed) {
            return false;
        }
        self.system().remove_finished();
        true
    }
    unsafe fn remove_later(this: *mut Self) {
        let mut all = finished();
        if all.contains(&(this as usize)) {
            return;
        }
        let is_first = all.is_empty();
        all.push(this as usize);
        drop(all);
        if is_first {
            (particle_host().before_drawing)(xr_rs_particle_models_remove_finished);
        }
    }
    unsafe fn remove_now(&self) {
        let Some(runs) = &self.runs else { return };
        let _held = self.held();
        if runs.is_in_frame.get() {
            runs.is_removal_due.store(true, Relaxed);
            return;
        }
        self.system().remove_finished();
        self.show();
    }

    // ---- what there is to draw

    /// After any change of the system, with the lock
    unsafe fn show(&self) {
        let runs = self.runs.as_ref().expect("only what runs changes");
        let mut parts = runs.parts.borrow_mut();
        parts.clear();
        let mut system = self.system();
        system.for_each_run(|_, role, e| parts.push(Part::of(role, e)));
        let (is_playing, bounds) = (system.is_playing(), *system.bounds());
        drop(system);
        if !runs.is_group {
            return self.show_part(&parts[0]);
        }
        Self::show_bounds(self.visual, &bounds);

        let mut models = runs.models.borrow_mut();
        let is_it = |model: *mut Visual, part: &Part| !model.is_null() && (*(*model).particles).shows.get() == part.id;
        if models.len() != parts.len() || !models.iter().zip(parts.iter()).all(|(&model, part)| is_it(model, part)) {
            // Children came, went or changed places.
            let mut before = core::mem::take(&mut *models);
            for (i, part) in parts.iter().enumerate() {
                let same = Some(i).filter(|&i| i < before.len() && is_it(before[i], part));
                let found = same.or_else(|| before.iter().position(|&model| is_it(model, part)));
                models.push(match found {
                    Some(at) => core::mem::replace(&mut before[at], null_mut()),
                    None => self.new_part(runs, part),
                });
            }
            for gone in before.into_iter().filter(|model| !model.is_null()) {
                let p = &*(*gone).particles;
                p.count.set(0);
                p.particles.set(null_mut());
                model_pool::delete_later(gone);
            }
        }
        (self.parts.set(models.as_ptr()), self.part_count.set(models.len() as u32));

        let mut count = 0;
        for (&model, part) in models.iter().zip(parts.iter()).filter(|(model, _)| !model.is_null()) {
            (*(*model).particles).show_part(part);
            count += part.count;
        }
        self.count.set(count);
        let modes = models.first().filter(|first| !first.is_null()).map_or(0, |_| parts[0].flags & u32::from(rf::HUD | rf::LIVE));
        self.flags.set(modes | if is_playing { rf::PLAYING.into() } else { 0 });
    }
    /// Null if the library was loaded again since: its shaders are gone.
    unsafe fn new_part(&self, runs: &Runs, part: &Part) -> *mut Visual {
        if !runs.library.has_shaders() {
            return null_mut();
        }
        let v = (host().make)(kind::EFFECT);
        runs.library.dress(v, part.effect);
        let effect = &runs.library.all.effects[part.effect];
        let name = effect.name.as_ref().map_or(null(), |n| n.as_ptr());
        Self::put(v, name, part.time_limit, part.id, effect, self.system.clone(), None);
        v
    }
    unsafe fn show_part(&self, part: &Part) {
        self.particles.set(part.particles);
        self.count.set(part.count);
        self.flags.set(part.flags);
        self.xform.set(part.xform);
        Self::show_bounds(self.visual, &part.bounds);
    }
    unsafe fn show_bounds(v: *mut Visual, bounds: &Bounds) {
        let [min, max, center] = [bounds.min, bounds.max, bounds.center].map(|v| math::Vec3::new(v.x, v.y, v.z));
        (*v).set_bounds(math::Box3 { min, max }, math::Sphere { p: center, r: bounds.radius });
    }

    /// Writes the corners of the sprites and smooths the particles. False if it is not to be drawn, since a particle is beyond
    /// the fog.
    pub(super) unsafe fn sprites(&self, scene: &mut Scene, to: *mut Sprite) -> bool {
        (scene.run_flags, scene.xform) = (self.flags.get(), self.xform.get());
        let (particles, count) = (self.particles.get(), self.count.get() as usize);
        if particles.is_null() || count == 0 {
            return false;
        }
        let mut to = to;
        Draw::new(&*self.look, scene).fill(core::slice::from_raw_parts_mut(particles, count), |corners| {
            to.write_unaligned(corners);
            to = to.add(1);
        }) == count
    }
}

/// What the C++ said when it stopped the game
fn stop_for(fault: &Fault) -> ! {
    let text = |name: &crate::particles::def::Name| name.as_ref().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    match fault {
        Fault::Unknown(name) => panic!("Particle effect or group doesn't exist: '{}'", text(name)),
        Fault::Looped(name) => panic!("Can't use looped effect '{}' as 'On Birth' child for group.", text(name)),
        Fault::BadActions(name) => panic!("The actions of particle effect '{}' are damaged", text(name)),
    }
}

// ---- C interface, declared for C++ in src/Include/xrRender/ParticleCustom.h ----

/// # Safety
/// `host` stays, and its functions do what is said there. Before the first library is loaded.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_particle_models_begin(host: *const Host) {
    HOST.store(host.cast_mut(), Relaxed);
}
/// `model_CreateParticles`
///
/// # Safety
/// `name` ends with a zero. The library is loaded.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_particle_model_new(name: *const c_char) -> *mut Visual {
    ParticleModel::create(CStr::from_ptr(name))
}
/// # Safety
/// The model is alive, here and below.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_particle_model_play(p: &ParticleModel) {
    p.call(Call::Play);
}
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_particle_model_stop(p: &ParticleModel, is_soft: bool) {
    p.call(Call::Stop(is_soft));
}
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_particle_model_mode(p: &ParticleModel, is_live: bool, on: bool) {
    p.call(if is_live { Call::Live(on) } else { Call::Hud(on) });
}
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_particle_model_frame(p: *mut ParticleModel, ms: u32) {
    ParticleModel::frame(p, ms);
}
unsafe extern "C-unwind" fn xr_rs_particle_models_remove_finished() {
    // Kept until the end, so that none of them is deleted meanwhile
    let mut all = finished();
    for p in all.drain(..) {
        (*(p as *const ParticleModel)).remove_now();
    }
}

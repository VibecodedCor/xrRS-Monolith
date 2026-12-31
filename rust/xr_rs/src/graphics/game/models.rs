//! What models and particles ask of the engine, and the models that the game asks for.

use super::face;
use super::screen::Shared;
use super::{beside, Face};
use crate::area;
use crate::engine_core::configs::{ini_drop, ini_of_text, Ini};
use crate::engine_core::files::write_whole;
use crate::engine_core::lock::GameLock;
use crate::engine_core::{memory, program};
use crate::engine_cpp::the;
use crate::engine_device::{data, has_level, is_level_ready};
use crate::file_system::{game::files, system};
use crate::graphics::animation::{plays::Plays, Blend};
use crate::graphics::model::{ffi::xr_rs_models_engine, real, Visual};
use crate::graphics::{model_pool, models_of_hands};
use crate::graphics::model_pool::{xr_rs_pool_clear, xr_rs_pool_create, xr_rs_pool_end, xr_rs_pool_exists, xr_rs_pool_prefetch};
use crate::graphics::particle_library::{xr_rs_particle_library_export, xr_rs_particle_library_import, xr_rs_particle_library_load, xr_rs_particle_library_unload};
use crate::graphics::particle_model::{self, xr_rs_particle_model_new, xr_rs_particle_models_begin};
use crate::graphics::settings::flags::{rsClearAllResources, rsClearModels};
use crate::graphics::settings::{ps_particle_update_coeff, psDeviceFlags2};
use crate::particles::ffi::XrRsParticleHost;
use crate::particles::run_ffi::{XrRsParticleFrame, XrRsRayHit};
use crate::math;
use crate::particles::Vec3;
use core::ffi::{c_char, c_void, CStr};
use core::mem::MaybeUninit;
use core::ptr::null_mut;
use core::sync::atomic::Ordering::Relaxed;
use std::sync::OnceLock;

extern "C" {
    fn rand() -> i32;
    fn srand(seed: u32);
}

unsafe extern "C-unwind" fn make() -> *mut Visual {
    let model = memory::alloc(size_of::<Visual>()).cast::<Visual>();
    Visual::begin(model);
    model
}
unsafe extern "C-unwind" fn remove(model: *mut Visual) {
    if !model.is_null() {
        Visual::end(&mut *model);
        memory::free(model.cast());
    }
}
unsafe extern "C-unwind" fn know(model: *mut Visual) {
    crate::materials::xr_rs_materials_know_model(model);
}
/// The settings in a model: a `CInifile`
unsafe extern "C-unwind" fn settings(text: *const u8, size: u32) -> *mut c_void {
    let text = if size == 0 { &[] } else { core::slice::from_raw_parts(text, size as usize) };
    memory::new(ini_of_text(text, &files().path_in(c"$game_config$", b""))).cast()
}
unsafe extern "C" fn drop_settings(settings: *mut c_void) {
    let settings = settings.cast::<Ini>();
    if !settings.is_null() {
        ini_drop(&mut *settings);
        memory::free(settings.cast());
    }
}
unsafe extern "C" fn new_lock() -> *mut c_void {
    memory::new(GameLock::new()).cast()
}
unsafe extern "C" fn drop_lock(lock: *mut c_void) {
    memory::free(lock.cast());
}
unsafe extern "C" fn enter(lock: *mut c_void) {
    (*lock.cast::<GameLock>()).enter();
}
unsafe extern "C" fn leave(lock: *mut c_void) {
    (*lock.cast::<GameLock>()).leave();
}
/// The first virtual function of an object of the game
unsafe fn first(object: *mut c_void) -> *const c_void {
    **object.cast::<*const *const c_void>()
}
/// `IUpdateTracksCallback`: the game moves the bones itself.
unsafe extern "C-unwind" fn instead(callback: *mut c_void, seconds: f32, plays: *mut Plays) -> bool {
    let call: unsafe extern "C-unwind" fn(*mut c_void, f32, *mut Plays) -> bool = core::mem::transmute(first(callback));
    call(callback, seconds, plays)
}
/// `IBlendDestroyCallback`
unsafe extern "C-unwind" fn ended(callback: *mut c_void, blend: *mut Blend) {
    let call: unsafe extern "C-unwind" fn(*mut c_void, *mut Blend) = core::mem::transmute(first(callback));
    call(callback, blend);
}

// ---- particles ----

unsafe extern "C" fn ray(_: *mut c_void, start: *const Vec3, dir: *const Vec3, range: f32, objects: bool, hit: *mut XrRsRayHit) -> bool {
    /// `collide::rqtStatic` and `rqtBoth`
    const LEVEL: u32 = 2;
    const BOTH: u32 = 3;
    let known = |v: &Vec3| math::Vec3::new(v.x, v.y, v.z);
    let Some(found) = area::pick(known(&*start), known(&*dir), range, if objects { BOTH } else { LEVEL }, &[]) else { return false };
    (*hit).range = found.range;
    (*hit).object = u32::from(!found.object.is_null());
    if found.object.is_null() {
        if let Some((corners, _)) = area::triangle(found.element) {
            (*hit).triangle = corners.map(|p| Vec3 { x: p.x, y: p.y, z: p.z });
        }
    }
    true
}
unsafe extern "C" fn in_view(_: *mut c_void, center: *const Vec3, radius: f32) -> bool {
    (*super::view()).test_sphere_dirty(math::Vec3::new((*center).x, (*center).y, (*center).z), radius)
}
unsafe extern "C" fn frame(to: *mut MaybeUninit<XrRsParticleFrame>) {
    /// Where C++ left the order of two draws of random numbers to the compiler: Microsoft's gave this, in every log of the game.
    const DRAW_ORDER: u32 = 1;
    (*to).write(XrRsParticleFrame {
        host: XrRsParticleHost {
            random: &raw mut program::RANDOM,
            crt_rand: rand,
            crt_srand: srand,
            draw_order: DRAW_ORDER,
            update_coeff: ps_particle_update_coeff.get(),
        },
        time_delta: (*data()).time.delta,
        ctx: null_mut(),
        ray_pick: ray,
        in_view,
    });
}
unsafe extern "C" fn write(path: *const c_char, data: *const u8, size: u32) {
    let data = if size == 0 { &[] } else { core::slice::from_raw_parts(data, size as usize) };
    write_whole(CStr::from_ptr(path).to_bytes(), false, data);
}
/// All loose files of particles
unsafe extern "C" fn delete_files() {
    if let Some(all) = system::of_the_game() {
        all.delete_folder(&files().path_in(c"$game_particles$", b""), true);
    }
}
static PARTICLES: particle_model::Host = particle_model::Host { frame, before_drawing: beside::before, write, delete_files };

/// With the renderer
pub(super) unsafe fn begin() {
    static ALL: OnceLock<Shared<real::Engine>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let d = data();
        Shared(real::Engine {
            make,
            remove,
            know,
            settings,
            drop_settings,
            new_lock,
            drop_lock,
            enter,
            leave,
            instead,
            ended,
            hands: models_of_hands::now,
            random: program::random(),
            time: (&raw const (*d).time.global_ms).cast(),
            frame: (&raw const (*d).frame).cast(),
            is_drawing: the().is_rendering,
        })
    });
    xr_rs_models_engine(&all.0);
    xr_rs_particle_models_begin(&PARTICLES);
    model_pool::IS_THERE.store(true, Relaxed);
    xr_rs_particle_library_load();
}
/// The models go before the renderer, what particles are like after it.
pub(super) unsafe fn end() {
    xr_rs_pool_end();
    model_pool::IS_THERE.store(false, Relaxed);
}
pub(super) unsafe fn forget_particles() {
    xr_rs_particle_library_unload();
}
pub(crate) unsafe fn export_particles() {
    // Effects that play point at what is read anew.
    if super::has_drawn_level() {
        return crate::engine_core::say::say("! part_export needs the main menu without a level loaded");
    }
    crate::engine_core::say::say("Export particles with R4");
    xr_rs_particle_library_export();
}
pub(crate) unsafe fn import_particles() {
    // Effects that play point at what is read anew.
    if super::has_drawn_level() {
        return crate::engine_core::say::say("! part_import needs the main menu without a level loaded");
    }
    crate::engine_core::say::say("Import particles with R4");
    xr_rs_particle_library_import();
}

/// `model_Delete`: into the pool for the next one who wants such a model, or for good
pub(crate) unsafe fn give_back(model: *mut Visual, for_good: bool) {
    model_pool::give_back_if_there(model, for_good);
}

for_cpp! {
    "?model_Delete@IRender_interface@@QEAAXAEAPEAVIRenderVisual@@H@Z" fn delete(_me: *mut Face, model: *mut *mut Visual, is_final: i32) {
        give_back(model.replace(null_mut()), is_final != 0);
    }
    "?models_Exists@IRender_interface@@QEAA_NPEBD_N@Z" fn exists(_me: *mut Face, name: *const c_char, only_look: bool) -> bool { xr_rs_pool_exists(name, only_look) }
}
pub(crate) unsafe fn clear(_me: *mut Face, is_complete: i32) {
    // When the things of a level go, models that nobody has are kept as patterns. If the level then forgets all of them, they are
    // left to it.
    let level_goes = super::has_drawn_level() && has_level() && !is_level_ready();
    if is_complete == 0 && level_goes && psDeviceFlags2.get() & (rsClearModels | rsClearAllResources) != 0 {
        return;
    }
    xr_rs_pool_clear(is_complete != 0);
}


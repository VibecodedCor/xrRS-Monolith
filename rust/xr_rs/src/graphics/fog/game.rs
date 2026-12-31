//! Volumes of fog in the game. Ported from `FogVolumes.cpp`, where only the look at things and people nearby is left.
//!
//! Nothing here does anything without the option for volumetric smoke. Only the thread that loads and draws comes here.

use super::host::World;
use super::numbers::Lamp;
use super::{xr_rs_fog_new, xr_rs_fog_screen, xr_rs_fog_volume_draw, xr_rs_fog_volume_load, Fog};
use crate::file_system::game::files;
use crate::graphics::engine::engine;
use crate::graphics::model::{self, kind, Visual};
use crate::graphics::painter::ShaderRef;
use crate::graphics::passes::canvas::Scope;
use crate::graphics::renderer;
use crate::graphics::target;
use crate::math::{Matrix, Vec3};
use core::cell::UnsafeCell;
use core::ffi::CStr;
use core::mem::MaybeUninit;
use std::ffi::CString;

/// Along each side of a volume. Shaders are told, too.
pub(in crate::graphics) const CELLS: u32 = 70;

struct Mine(UnsafeCell<Option<Box<Fog>>>);
// SAFETY: only the thread that loads and draws comes here.
unsafe impl Sync for Mine {}
static FOG: Mine = Mine(UnsafeCell::new(None));

/// The old code looked for them among the things, where there is none: lamps have a list of their own.
extern "C-unwind" fn no_lamps(_: &Vec3, _: &Vec3, count: &mut u32) -> *const Lamp {
    *count = 0;
    core::ptr::null()
}
/// The numbers of the C runtime, which the game has started
extern "C-unwind" fn chance() -> f32 {
    extern "C" {
        fn rand() -> i32;
    }
    const MOST: i32 = if cfg!(windows) { 0x7fff } else { i32::MAX };
    // SAFETY: it only touches the runtime's own state.
    unsafe { rand() as f32 / MOST as f32 }
}
extern "C-unwind" fn targets(to: &mut MaybeUninit<target::Host>) {
    to.write(renderer::target_host());
}

/// The option was on when the renderer began.
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_fog_begin() {
    if !engine().options().volumetricfog {
        return;
    }
    let fog = FOG.0.get();
    *fog = None;
    let world = World { bodies: renderer::bodies_near(), lamps: no_lamps, chance, targets };
    *fog = xr_rs_fog_new(&world, &renderer::only_card(), &[CELLS; 3]);
    if (*fog).is_none() {
        engine().say("! No memory for volumes of fog");
    }
    xr_rs_fog_new_screen();
}
/// It has another size.
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_fog_new_screen() {
    if let Some(fog) = &mut *FOG.0.get() {
        xr_rs_fog_screen(fog, &renderer::moment().screen);
    }
}
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_fog_end() {
    *FOG.0.get() = None;
}

/// A volume of `level.fog_vol`, which goes into the room it is in.
/// # Safety
/// `place` is one matrix, `obstacles` are `count`, at any address.
pub(in crate::graphics) unsafe fn load(profile: &CStr, place: *const Matrix, obstacles: *const Matrix, count: u32) {
    let volume = (*FOG.0.get()).as_ref().and_then(|fog| make(fog, profile, place, obstacles, count));
    let Some(volume) = volume else { return engine().say("! No memory for a volume of fog") };
    let root = renderer::room_of((*volume).middle());
    if root.is_null() {
        return engine().stop("A volume of fog is outside of the level");
    }
    model::add_to_level(root, volume);
}
unsafe fn make(fog: &Fog, profile: &CStr, place: *const Matrix, obstacles: *const Matrix, count: u32) -> Option<*mut Visual> {
    // Only so that it is drawn in the right order. A name can't start with a digit.
    let shader = ShaderRef::make_with(c"fluid3d_stub", Some(c"water\\water_ryaska1"));
    let volume = model::new_one(kind::FOG, shader);
    let path = files().path_in(c"$game_config$", profile.to_bytes());
    engine().say([b"Reading fog volume config: ".as_slice(), &path].concat());
    let path = CString::new(path).unwrap_or_default();
    if xr_rs_fog_volume_load(fog, &renderer::only_card(), &mut *volume, place, obstacles, count, path.as_ptr()) {
        return Some(volume);
    }
    model::remove(volume);
    None
}

/// # Safety
/// It is one of [`load`].
pub(in crate::graphics) unsafe fn draw(volume: *mut Visual) {
    renderer::scope(Scope::fog_volume, &mut || {
        if let Some(fog) = &mut *FOG.0.get() {
            xr_rs_fog_volume_draw(fog, &renderer::for_fog(), &mut *volume);
        }
    });
}

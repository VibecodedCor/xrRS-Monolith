//! `CPHObject`: an object of the world with its place in the grid of all objects, `g_SpatialSpacePhysic`, where those that are near each
//! other are looked for.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::stats::counted;
use super::contacts::Material;
use super::objects::{flag, GameObject, Object};
use super::ode::shapes::dxComputeAABB;
use super::ode::spaces::Geom;
use super::kinds::xr_rs_ph_object_shape;
use super::objects::xr_rs_ph_object_init;
use super::world::Game;
use crate::level_space::{self, xr_rs_level_solid};
use crate::materials;
use crate::math::Vec3;
use crate::spatial::{self, Shared, Space};
use core::ffi::c_void;
use core::mem::{offset_of, size_of};
use core::ptr::null_mut;

/// `STYPE_PHYSIC`
const PHYSIC: u32 = 1 << 5;

/// `CPHObject`. It must stay where it is, for the grid and the world know it.
#[repr(C)]
pub struct Placed {
    pub(super) object: Object,
    /// Null before [`Placed::begin`]
    thing: Option<Shared>,
    /// `AABB`: half of the box around all its shapes
    half: Vec3,
    /// In the grid
    pub(super) most_radius: f32,
}
const _: () = assert!(size_of::<Placed>() == 152 && offset_of!(Placed, object) == 0 && offset_of!(Placed, most_radius) == 148);

impl Placed {
    /// Its own memory. Its kind is still to be said.
    pub(super) unsafe fn begin(me: *mut Placed) {
        xr_rs_ph_object_init(&raw mut (*me).object, me.cast());
        (&raw mut (*me).thing).write(Some(spatial::new_thing(PHYSIC, level_space::of_bodies(), me.cast())));
        (&raw mut (*me).half).write(Vec3::ZERO);
        (&raw mut (*me).most_radius).write(f32::INFINITY);
    }
    /// It goes.
    pub(super) unsafe fn end(me: *mut Placed) {
        if let Some(thing) = (*me).thing.take() {
            Space::leave(thing.thing());
            spatial::owner_goes(&thing);
        }
    }
    fn thing(&self) -> *mut spatial::Thing {
        self.thing.as_ref().map_or(null_mut(), Shared::thing)
    }

    /// The box and the sphere around its shapes, as they are now
    unsafe fn measure(&mut self) {
        let all: *mut Geom = xr_rs_ph_object_shape(&mut self.object);
        dxComputeAABB(all);
        let b = (*all).bounds;
        let center = Vec3::new((b[0] + b[1]) / 2.0, (b[2] + b[3]) / 2.0, (b[4] + b[5]) / 2.0);
        self.half = Vec3::new(b[1] - center.x, b[3] - center.y, b[5] - center.z);
        let larger = |a: f32, b: f32| if a > b { a } else { b };
        let radius = larger(self.half.x, larger(self.half.y, self.half.z));
        let radius = if radius > self.most_radius { self.most_radius } else { radius };
        (*self.thing()).set_sphere(center, radius);
    }
    /// `spatial_move`: it has gone somewhere else, or has another size.
    pub(super) unsafe fn shift(&mut self) {
        self.measure();
        Space::moved(self.thing());
        self.object.flags |= flag::DIRTY;
    }
    /// `spatial_register`, `spatial_unregister`
    pub(super) unsafe fn enter(&mut self, is: bool) {
        if !is {
            return Space::leave(self.thing());
        }
        self.measure();
        Space::enter(self.thing());
        self.object.flags |= flag::DIRTY;
    }
    /// `collision_enable`, `collision_disable`
    pub(super) unsafe fn collides(&mut self, is: bool) {
        self.enter(is);
        if is {
            self.object.flags &= !flag::COLLIDES_NOT;
        } else {
            self.object.flags |= flag::COLLIDES_NOT;
        }
    }
}

/// What the last question to the grid has found
static mut FOUND: Vec<Shared> = Vec::new();

unsafe fn found() -> &'static mut Vec<Shared> {
    &mut *&raw mut FOUND
}

unsafe extern "C-unwind" fn shift(o: *mut GameObject) {
    (*o.cast::<Placed>()).shift();
}
unsafe extern "C-unwind" fn enter(o: *mut GameObject, is: bool) {
    (*o.cast::<Placed>()).enter(is);
}
unsafe extern "C-unwind" fn near_box(o: *mut GameObject) -> u32 {
    let o = &*o.cast::<Placed>();
    near(|space, to| space.in_box(PHYSIC, (*o.thing()).body().sphere.p, o.half, to))
}
unsafe extern "C-unwind" fn near_ray(from: *const Vec3, dir: *const Vec3, length: f32) -> u32 {
    near(|space, to| space.ray(PHYSIC, *from, *dir, length, to))
}
/// As long as there is no level the list stays as it is.
unsafe fn near(ask: impl FnOnce(&Space, &mut Vec<Shared>)) -> u32 {
    let to = found();
    if let Some(space) = level_space::bodies().filter(|space| spatial::xr_rs_space_has_begun(space)) {
        to.clear();
        ask(space, to);
    }
    to.len() as u32
}
unsafe extern "C-unwind" fn one_found(i: u32) -> *mut Object {
    found().get(i as usize).map_or(null_mut(), |thing| spatial::owner_of(thing).cast())
}
unsafe extern "C-unwind" fn forget_found() {
    found().clear();
}
unsafe extern "C-unwind" fn material(index: u16) -> *mut Material {
    materials::at(index).map_or(null_mut(), |m| core::ptr::from_ref(m).cast_mut().cast())
}
/// All that is told about steps belongs to Rust: see [`super::objects::Own`]. Only the comparison with the old physics has others.
unsafe extern "C-unwind" fn updates(_: *mut super::objects::GameUpdated, _: f32) {}
unsafe extern "C-unwind" fn forget_shell(_: *mut super::objects::GameUpdated, _: *mut c_void) {}
unsafe extern "C-unwind" fn timer(is_solver: bool, begins: bool) {
    let counted = &mut *counted();
    let timer = if is_solver { &mut counted.solver } else { &mut counted.collision };
    if begins { timer.start() } else { timer.stop() }
}

/// How the world asks for its objects and all the rest
pub(super) static GAME: Game = Game {
    shift,
    enter,
    object_at: offset_of!(Placed, object),
    tune_updated: updates,
    update_updated: updates,
    forget_shell,
    near_box,
    near_ray,
    found: one_found,
    forget_found,
    level,
    material,
    timer,
};
unsafe extern "C-unwind" fn level() -> *const crate::cdb::LevelModel {
    xr_rs_level_solid()
}

/// Nothing found is kept any longer.
pub(super) unsafe fn end() {
    *found() = Vec::new();
}

// ---- for src/xrPhysics/PHObject.h: `o` is one of these.

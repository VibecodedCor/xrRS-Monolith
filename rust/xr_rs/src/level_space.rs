//! What stands still in a level, and the lists of what moves: `CObjectSpace`, `g_SpatialSpace` and `g_SpatialSpacePhysic` of `src/xrCDB`.
//! The queries are in [`crate::area`], [`crate::cdb`] and [`crate::spatial`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::area::{self, Found, RayDefs};
use crate::cdb::{LevelModel, Tri};
use crate::math::{boxes::Box3, Vec3};
use crate::spatial::{self, Space};
use crate::{crash, level_mesh};
use core::ptr::{null, null_mut};
use std::sync::{Arc, PoisonError, RwLock};

/// `CObjectSpace`
#[repr(C)]
pub struct LevelSpace {
    /// From an [`Arc`], which the thread that makes the tree has too. Null before the level is loaded
    model: *const LevelModel,
    // Where it keeps them, for C++
    tris: *const Tri,
    corners: *const Vec3,
    tri_count: u32,
    bounds: Box3,
}
const _: () = assert!(size_of::<LevelSpace>() == 56);

/// `ISpatial_DB`
#[repr(C)]
pub struct Things(*mut Space);

/// The corners of the level that is played
static BOUNDS: RwLock<Box3> = RwLock::new(Box3::EMPTY);
static mut OBJECTS: Things = Things(null_mut());
static mut BODIES: Things = Things(null_mut());

variables_for_cpp! {
    /// Everything that has a place in the level
    "?g_SpatialSpace@@3PEAVISpatial_DB@@EA" OF_OBJECTS: *mut Things = null_mut();
}

/// The lists are there before the first thing that has a place.
///
/// # Safety
/// The main thread, at the start of the game
pub unsafe fn begin() {
    OBJECTS = Things(spatial::new_space());
    BODIES = Things(spatial::new_space());
    OF_OBJECTS = &raw mut OBJECTS;
}

/// Things may outlive the lists: they forget them.
///
/// # Safety
/// As with [`begin`], and nobody asks the lists any more.
pub unsafe fn end() {
    OF_OBJECTS = null_mut();
    for things in [&raw mut BODIES, &raw mut OBJECTS] {
        spatial::xr_rs_space_free(core::mem::replace(&mut (*things).0, null_mut()));
    }
}

/// `g_SpatialSpace`
pub fn things<'a>() -> Option<&'a Space> {
    // SAFETY: from `begin` to `end`
    unsafe { (&raw const OBJECTS.0).read_volatile().as_ref() }
}

/// The box around the level
pub fn bounds() -> Box3 {
    *BOUNDS.read().unwrap_or_else(PoisonError::into_inner)
}

/// `g_SpatialSpacePhysic`
pub fn bodies<'a>() -> Option<&'a Space> {
    // SAFETY: from `begin` to `end`
    unsafe { (&raw const BODIES.0).read_volatile().as_ref() }
}
/// The same as [`crate::spatial::Thing`]s know their list
/// `g_SpatialSpace` for [`spatial::new_thing`]
pub(crate) fn of_objects() -> *const *const Space {
    // SAFETY: only its place
    unsafe { (&raw const OBJECTS.0).cast() }
}
pub(crate) fn of_things() -> *const *const Space {
    // SAFETY: only its place
    unsafe { (&raw const OBJECTS.0).cast() }
}
pub(crate) fn of_bodies() -> *const *const Space {
    // SAFETY: only its place
    unsafe { (&raw const BODIES.0).cast() }
}

impl LevelSpace {
    pub(crate) fn bounds(&self) -> &Box3 {
        &self.bounds
    }
    pub(crate) const EMPTY: Self = Self { model: null(), tris: null(), corners: null(), tri_count: 0, bounds: Box3::EMPTY };

    pub(crate) unsafe fn forget(&mut self) {
        area::set_level(null());
        if !self.model.is_null() {
            drop(Arc::from_raw(self.model));
        }
        *self = Self::EMPTY;
    }

    /// `level.cform`. `prepare` changes the triangles of the file to those of the game.
    pub(crate) unsafe fn load(&mut self, prepare: impl FnOnce(*mut Tri, u32)) {
        let files = crate::file_system::game::files();
        let file = files.open(&files.path_in(c"$level$", b"level.cform")).unwrap_or_else(|| crash::fatal("level.cform is not there"));
        let level = level_mesh::layout(&file).unwrap_or_else(|error| {
            crash::fatal(match error {
                level_mesh::Error::Version => "level.cform cannot be used: wrong version",
                level_mesh::Error::Empty => "level.cform cannot be used: it is empty",
                level_mesh::Error::TooShort => "level.cform cannot be used: it is cut short",
            })
        });
        self.forget();
        self.bounds = Box3 { min: level.min, max: level.max };
        *BOUNDS.write().unwrap_or_else(PoisonError::into_inner) = self.bounds;
        for things in [&raw const OBJECTS, &raw const BODIES] {
            if let Some(space) = (*things).0.as_ref() {
                spatial::xr_rs_space_begin(space);
            }
        }
        let at = |from: u64| file.as_ptr().add(from as usize);
        let model = Arc::new(LevelModel::from_file(
            at(level.verts_at).cast(),
            level.vert_count as usize,
            at(level.tris_at).cast(),
            level.tri_count as usize,
        ));
        drop(file);
        (self.tris, self.corners, self.tri_count) = (model.tris().as_ptr(), model.verts().as_ptr(), level.tri_count);
        prepare(self.tris.cast_mut(), self.tri_count);
        self.model = Arc::into_raw(model.clone());
        area::set_level(self.model);
        // The tree takes longest, and loading goes on meanwhile. Who asks for it waits.
        crate::engine_core::threads::spawn(c"X-Ray level.cform", 0, move || {
            let damaged = model.build_tree();
            if damaged > 0 {
                crate::engine_core::say::say(format!(
                    "! xrCDB: {damaged} of {} triangles have a corner that is not there, nothing collides with them",
                    model.tris().len()
                ));
            }
        });
    }
}

/// The level for what is Rust itself, with its tree. Null if there is none
#[no_mangle]
pub extern "C-unwind" fn xr_rs_level_solid() -> *const LevelModel {
    area::level().map_or(null(), core::ptr::from_ref)
}

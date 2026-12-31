//! What keeps the camera of the player out of walls and people: `ActorCameraCollision.cpp`.
//!
//! The camera has an object with two shapes, a box against walls and an upright cylinder against people. C++ makes it. The C interface is
//! `src/xrPhysics/xr_rs_ph_holders.h`.

#![allow(clippy::missing_safety_doc)] // All of it works on that object and on the one world.

use super::contacts::{material, Material, Meeting};
use super::elements::camera_shapes;
use super::geometry::{xr_rs_ph_geom_put, xr_rs_ph_geom_set_size, xr_rs_ph_geom_size, GameShape};
use super::holders::{holders, Holder};
use super::islands;
use super::kinds::{figure_of, object_of};
use super::movement::clamp_change;
use super::objects::{flag, xr_rs_ph_object_collide, xr_rs_ph_object_reinit, xr_rs_ph_object_step};
use super::ode::bodies::attach;
use super::ode::joints::dJointCreateContactSpecial;
use super::ode::shapes::dGeomGetBody;
use super::parts::{history, xr_rs_ph_part_put, xr_rs_ph_part_set_pose, Part};
use super::shapes::data_of;
use super::shells::{xr_rs_ph_shell_disable, xr_rs_ph_shell_set_speed, Shell};
use super::world::world;
use crate::math::{Matrix, Quat, Vec3, EPS};
use std::ffi::c_void;
use std::ptr::{addr_of_mut, null, null_mut};

/// What the contacts of the camera do. The world has it.
#[derive(Clone, Copy)]
pub(super) struct Contacts {
    /// They push it, else they only tell.
    pub(super) push: bool,
    /// It is in something.
    pub(super) found: bool,
}

impl Contacts {
    pub(super) const NEW: Contacts = Contacts { push: false, found: false };
}

/// `camera_collision_sckin_depth`
const SKIN: f32 = 0.04;
/// Of contacts with the level and things, and with people
const SOFT: f32 = 0.01;
const SOFTER: f32 = 0.05;

/// `cammera_shell_collide_callback_common`
unsafe fn meets(collides: *mut bool, is_first: bool, c: *mut Meeting, materials: [*mut c_void; 2]) {
    if !*collides {
        return;
    }
    *collides = false;
    let shapes = (*c).geom.shapes;
    let (own, other) = if is_first { (0, 1) } else { (1, 0) };
    if (*materials[own].cast::<Material>()).is(material::PASSABLE) {
        return;
    }
    let mine = data_of(shapes[own]);
    if let Some(data) = data_of(shapes[other]).as_ref() {
        let [holder, hangs] = data.others;
        if holder == (*mine).others[0] || !hangs.is_null() && !(*hangs.cast::<crate::attached::Thing>()).whole.seen.stops_camera {
            return;
        }
    }
    let w = world();
    if (*c).geom.depth > SKIN / 2.0 {
        (*w).camera.found = true;
    }
    if !(*w).camera.push {
        return;
    }
    (*c).friction = 0.0;
    let joint = dJointCreateContactSpecial(null_mut(), (*w).contacts, c.cast()).cast();
    let object = object_of((*mine).callback_data.cast());
    islands::connect_joint(islands::active(addr_of_mut!((*object).island)), joint);
    let mut bodies = [null_mut(); 2];
    bodies[own] = dGeomGetBody(shapes[own]);
    attach(joint, bodies[0], bodies[1]);
}

/// `cammera_shell_collide_callback`: of the box
pub(crate) unsafe extern "C-unwind" fn xr_rs_ph_camera_meets(collides: *mut bool, is_first: bool, c: *mut Meeting, first: *mut c_void, second: *mut c_void) {
    let other = data_of((*c).geom.shapes[usize::from(is_first)]);
    let is_somebody = !other.is_null() && !figure_of((*other).object).is_null();
    (*c).soft_cfm = if is_somebody { SOFTER } else { SOFT };
    meets(collides, is_first, c, [first, second]);
}

/// `cammera_shell_character_collide_callback`: of the cylinder, which meets only people
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_camera_meets_people(
    collides: *mut bool,
    is_first: bool,
    c: *mut Meeting,
    first: *mut c_void,
    second: *mut c_void,
) {
    *collides = false;
    let Some(other) = data_of((*c).geom.shapes[usize::from(is_first)]).as_ref() else { return };
    let holder: *mut Holder = other.others[0].cast();
    if figure_of(other.object).is_null() || holder.is_null() || !(holders().is_stalker)(holder) {
        return;
    }
    *collides = true;
    (*c).soft_cfm = SOFTER;
    meets(collides, is_first, c, [first, second]);
}

/// `XrRsPhCamera`
#[repr(C)]
pub struct Camera {
    pub(super) shell: *mut Shell,
    /// The player
    pub(super) holder: *mut Holder,
    /// Half of its box
    pub(super) size: Vec3,
    pub(super) pose: Matrix,
    /// `g_clamp_actor_camera_collision`
    pub(super) clamp: bool,
    /// `camera_collision_character_skin_depth`, `camera_collision_character_shift_z`
    pub(super) skin: f32,
    pub(super) shift: f32,
}

impl Camera {
    unsafe fn part(&self) -> *mut Part {
        (&(*self.shell).parts)[0]
    }

    unsafe fn shape(&self, i: u16) -> &mut GameShape {
        &mut *(*(*self.part()).shapes).game_shape(i).expect("the camera has two shapes")
    }

    /// `get_old_camera_box`
    unsafe fn before(&self) -> (Vec3, Matrix) {
        let mut size = Vec3::ZERO;
        xr_rs_ph_geom_size(self.shape(0), &mut size);
        (size, (*self.part()).pose_now())
    }

    /// `set_camera_collision`
    unsafe fn put(&self, size: Vec3, pose: &Matrix) {
        let shapes = camera_shapes(size, pose, self.clamp, self.skin, self.shift);
        let walls = self.shape(0);
        xr_rs_ph_geom_set_size(walls, &shapes.size);
        xr_rs_ph_geom_put(walls, &Matrix { c: shapes.place, ..Matrix::IDENTITY });
        let people = self.shape(1);
        let mut round = Vec3::ZERO;
        xr_rs_ph_geom_size(people, &mut round);
        xr_rs_ph_geom_set_size(people, &Vec3::new(shapes.radius, round.y, 0.0));
        xr_rs_ph_geom_put(people, &shapes.pose);
        xr_rs_ph_part_set_pose(&mut *self.part(), pose, history::WHERE_IT_IS);
    }

    /// Is it in something? If `moves`, it is pushed out.
    unsafe fn collide(&self, moves: bool) -> bool {
        const TRIES: usize = 100;
        let (w, o) = (world(), (*self.shell).object);
        (*w).camera = Contacts::NEW;
        (holders().collides)(self.holder, false);
        (*o).set(flag::COLLIDES_NOT, false);
        xr_rs_ph_object_collide(o);
        xr_rs_ph_object_reinit(o);
        let found = (*w).camera.found;
        if found && moves {
            (*w).camera.push = true;
            let turn = Quat::from_matrix(&self.pose).unwrap_or(Quat::new(0.0, 0.0, 0.0, 0.0));
            for _ in 0..TRIES {
                xr_rs_ph_shell_set_speed(&*self.shell, false, &Vec3::ZERO);
                xr_rs_ph_shell_set_speed(&*self.shell, true, &Vec3::ZERO);
                xr_rs_ph_part_put(&mut *self.part(), null(), &turn);
                (*w).camera.found = false;
                xr_rs_ph_object_step(o);
                if !(*w).camera.found {
                    break;
                }
            }
            (*w).camera.push = false;
        }
        (*o).set(flag::COLLIDES_NOT, true);
        (holders().collides)(self.holder, true);
        xr_rs_ph_shell_disable(&*self.shell);
        found
    }
}

/// `test_camera_box`: would it be in something?
pub(crate) unsafe fn xr_rs_ph_camera_is_stuck(c: &Camera) -> bool {
    let (size, pose) = c.before();
    c.put(c.size, &c.pose);
    let is_stuck = c.collide(false);
    c.put(size, &pose);
    is_stuck
}

/// `collide_camera`: where it can be. False: it has not moved since the last time.
pub(crate) unsafe fn xr_rs_ph_camera_move(c: &Camera, place: *mut Vec3) -> bool {
    let (size, pose) = c.before();
    if clamp_change(&pose, &c.pose, EPS, EPS, EPS, EPS).is_none() && size.sub(c.size).magnitude() < EPS {
        return false;
    }
    c.put(c.size, &c.pose);
    c.collide(true);
    let part = &*c.part();
    if part.is_active() {
        *place = super::ode::step::vector(&(*part.body).pos);
    }
    true
}

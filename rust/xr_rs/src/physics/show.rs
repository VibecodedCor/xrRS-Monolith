//! What a body in the physics looks like, for those who look for a fault: `rs_ph_shapes` and `rs_ph_bones`.
#![allow(clippy::missing_safety_doc)]

use super::geometry::{xr_rs_ph_geom_box, xr_rs_ph_geom_pose, xr_rs_ph_geom_size, GameShape};
use super::hands::{self, Shell};
use crate::collide_form::kind;
use crate::graphics::hands::{bone, bone_count, Bones};
use crate::debug_shapes::{ball, cube, cylinder};
use crate::engine_settings::flags;
use crate::graphics::settings::psDeviceFlags2;
use crate::math::{Matrix, Vec3};

const CENTER: u32 = 0xffd53da5;
const CUBE: u32 = 0xffff0000;
const BALL: u32 = 0xff0000ff;
const CYLINDER: u32 = 0xffff00ff;
const BONE: u32 = 0xff00ff00;
/// How large a point is
const POINT: f32 = 0.025;

fn sized(place: &Matrix, size: f32) -> Matrix {
    place.mul_43(&Matrix { i: Vec3::new(size, 0.0, 0.0), j: Vec3::new(0.0, size, 0.0), k: Vec3::new(0.0, 0.0, size), ..Matrix::IDENTITY })
}

/// The solids of a body, and where the weight of each part is
unsafe fn show_solids(body: Shell) {
    for part in (0..hands::part_count(body)).map(|i| hands::part(body, i)) {
        ball(&sized(&Matrix { c: *hands::center(part), ..Matrix::IDENTITY }, POINT), CENTER, false);
        for i in 0..hands::solid_count(part) {
            show_solid(&mut *hands::solid(part, i));
        }
    }
}

unsafe fn show_solid(solid: &mut GameShape) {
    let (mut place, mut size) = (Matrix::IDENTITY, Vec3::ZERO);
    match solid.kind() as u16 {
        kind::BOX => {
            xr_rs_ph_geom_box(solid, &mut place, &mut size);
            cube(&place, size.mul(0.5), CUBE, false);
        }
        kind::SPHERE => {
            xr_rs_ph_geom_pose(solid, &mut place);
            xr_rs_ph_geom_size(solid, &mut size);
            ball(&sized(&place, size.x), BALL, false);
        }
        kind::CYLINDER => {
            xr_rs_ph_geom_box(solid, &mut place, &mut size);
            xr_rs_ph_geom_size(solid, &mut size);
            cylinder(&place, size.y, size.x, CYLINDER, false);
        }
        _ => {}
    }
}

/// Where the bones are of a model that is at `place`
unsafe fn show_bones(bones: Bones, place: &Matrix) {
    for i in 0..bone_count(bones) {
        ball(&sized(&place.mul_43(&*bone(bones, i)), POINT), BONE, false);
    }
}

/// Whether anybody wants to see bodies
pub fn is_wanted() -> bool {
    psDeviceFlags2.get() & (flags::rsDBGDrawPHShapes | flags::rsDBGDrawPHBones) != 0
}
/// The solids of a body and the bones of its model, which can be null, as far as somebody wants to see them
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_debug_shapes_body(body: Shell, bones: Bones, place: &Matrix) {
    if psDeviceFlags2.get() & flags::rsDBGDrawPHShapes != 0 {
        show_solids(body);
    }
    if !bones.is_null() && psDeviceFlags2.get() & flags::rsDBGDrawPHBones != 0 {
        show_bones(bones, place);
    }
}

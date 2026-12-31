//! What rays hit of something attached: the bones of its model.

use super::host;
use super::T;
use crate::collide_form::{self, Form, Solid};
use crate::debug_shapes::{xr_rs_debug_shapes_ball, xr_rs_debug_shapes_box, xr_rs_debug_shapes_cylinder};
use crate::engine_settings::flags;
use crate::graphics::settings::psDeviceFlags2;
use crate::math::{color, Matrix, Vec3};
use crate::text_and_console::settings::say;

/// The bone's box is flat at this place in the world, so it was switched off.
unsafe extern "C" fn unusable(form: *const Form, bone: u32, at: *const Vec3) {
    let t = host::of_form((*form).look());
    let Vec3 { x, y, z } = *at;
    say("! ERROR: invalid bone xform . Bone disabled.");
    say(format!("! ERROR: bone_id=[{bone}], world_pos[{x:.6},{y:.6},{z:.6}]"));
    say(format!("visual name {}", (*t).model.shown()));
    say(format!("object name {}", (*t).name.shown()));
}

/// On request, the shapes of the bones are drawn.
unsafe extern "C" fn placed(form: *const Form) {
    const COLOR: u32 = color::argb(255, 150, 0, 150);
    if psDeviceFlags2.get() & flags::rsDBGDrawAttCForms == 0 {
        return;
    }
    (*form).each_solid(|solid| match solid {
        Solid::Box { to_box, half_size } => xr_rs_debug_shapes_box(&to_box.invert(), &half_size, COLOR, false),
        Solid::Sphere(ball) => {
            let size = Matrix::scale(Vec3::splat(ball.r));
            xr_rs_debug_shapes_ball(&Matrix { c: ball.p, ..size }, COLOR, false);
        }
        Solid::Cylinder(it) => xr_rs_debug_shapes_cylinder(&Matrix { c: it.center, ..Matrix::IDENTITY }, it.height, it.radius, COLOR, false),
    });
}

static FACE: collide_form::Face = collide_form::Face { calculates: true, unusable, placed: Some(placed) };

/// It has its model.
pub unsafe fn new(t: T) -> *mut Form {
    collide_form::of_attachment(host::form(t).cast(), &FACE)
}

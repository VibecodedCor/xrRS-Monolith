//! The two bones that turn a gun, a light or a camera: one up and down, and below it one left and right.

use crate::graphics::hands::{self as models, Bones, Callback, Instance, CUSTOM};
use crate::math::{Matrix, Vec2};
use crate::physics::hands::{self as bodies, Shell};
use crate::weather_config::Section;

/// `BI_NONE`
const NO_BONE: u16 = u16::MAX;

/// Those that a config names. [`NO_BONE`] where the model has none with this name
pub unsafe fn named(model: Bones, from: &Section) -> [u16; 2] {
    [c"rotate_x_bone", c"rotate_y_bone"].map(|key| models::find(model, from.ask_text(key, true).unwrap_or_default().as_ptr()))
}

/// Whether the model has both
pub fn are_there(bones: [u16; 2]) -> bool {
    !bones.contains(&NO_BONE)
}

/// How far they turn
pub unsafe fn limits(model: Bones, [up, aside]: [u16; 2]) -> [Vec2; 2] {
    let of = |bone| {
        let mut limits = [Vec2::ZERO; 3];
        models::limits(model, bone, &mut limits);
        limits
    };
    [of(up)[0], of(aside)[1]]
}

/// Where they are in the model before anything moves them
pub unsafe fn binds(model: Bones, bones: [u16; 2]) -> [Matrix; 2] {
    let all = models::all_binds(model);
    bones.map(|bone| all[usize::from(bone)])
}

/// `BoneCallbackX`, `BoneCallbackY`
unsafe extern "C-unwind" fn turn_up(bone: *mut Instance) {
    let up = (*(*bone).callback_param().cast::<Vec2>()).x;
    let turned = (*(*bone).transform()).mul_43(&Matrix::rotate_x(up));
    Instance::put(bone, &turned);
}
unsafe extern "C-unwind" fn turn_aside(bone: *mut Instance) {
    let aside = (*(*bone).callback_param().cast::<Vec2>()).y;
    let turned = (*(*bone).transform()).mul_43(&Matrix::rotate_y(aside));
    Instance::put(bone, &turned);
}

/// From now on they turn as `angles` say, which stay where they are until [`give_back`].
pub unsafe fn take(model: Bones, bones: [u16; 2], angles: *const Vec2) {
    for (bone, call) in bones.into_iter().zip([turn_up as Callback, turn_aside]) {
        models::tie(model, bone, CUSTOM, call, angles.cast_mut().cast(), false);
    }
}

/// They turn as the shell does again.
pub unsafe fn give_back(shell: Shell, model: Bones, bones: [u16; 2]) {
    for bone in bones {
        bodies::give_bone_back(shell, model, bone);
    }
}

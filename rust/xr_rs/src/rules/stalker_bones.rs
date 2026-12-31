//! How the head, shoulders and spine of a stalker turn to what he looks at. From
//! `stalker_animation_callbacks.cpp`. Where he looks is in [`super::sight`].

use crate::math::{angle, Matrix, Quat, Vec3};

/// Turns a bone and leaves it where it is.
fn turn_in_place(bone: &mut Matrix, rotation: &Matrix) {
    let position = bone.c;
    *bone = rotation.mul_43(bone);
    bone.c = position;
}

/// `callback_rotation`. `recoil`: the angles by which a shot throws his aim off. Behind a smart cover
/// it does not.
pub fn turn(bone: &mut Matrix, rotation: &Matrix, recoil: Option<Vec3>, is_in_smart_cover: bool) {
    let position = bone.c;
    *bone = rotation.mul_43(bone);
    if let Some(angles) = recoil {
        let angles = Vec3::new(
            angle::normalize_signed(angles.x),
            angle::normalize_signed(angles.y),
            angle::normalize_signed(angles.z),
        );
        let angles = angles.mul(if is_in_smart_cover { 0.0 } else { 0.1 });
        *bone = Matrix::from_xyz(angles).mul_43(bone);
    }
    bone.c = position;
}

/// `callback_rotation_blend`: turns it by a share of the way, while an animation of the whole body starts
/// or ends. `time`: how far that is, of how much.
pub fn turn_partly(bone: &mut Matrix, rotation: &Matrix, time: Option<(f32, f32)>, is_forward: bool) {
    let share = time.map_or(1.0, |(now, whole)| now / whole);
    let share = if is_forward { share } else { 1.0 - share };
    // What is no rotation at all does not turn it
    let whole = Quat::from_matrix(rotation).unwrap_or(Quat::IDENTITY);
    let none = Quat::from_matrix(&Matrix::IDENTITY).unwrap_or(Quat::IDENTITY);
    turn_in_place(bone, &Matrix::from_quat(none.slerp(whole, share)));
}

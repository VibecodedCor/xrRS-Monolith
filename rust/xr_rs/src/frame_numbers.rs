//! The numbers of a frame that the whole game reads: camera, matrices and those of the frame before. They are the
//! members of the engine's `Device` from `vCameraPosition` to `ViewportNear`, and stay where they are, because
//! game, renderer and scripts read them there. The C++ side is `src/xrEngine/xr_rs_frame_numbers.h`.

use crate::math::scalar::deg2rad;
use crate::math::{crt, Matrix, Vec3, Vec4, PI_MUL_2};

/// `CRenderDeviceData`, from `vCameraPosition` to `ViewportNear`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameNumbers {
    pub position: Vec3,
    pub direction: Vec3,
    pub top: Vec3,
    pub right: Vec3,

    pub view: Matrix,
    pub view_hud: Matrix,
    pub view_cam: Matrix,
    pub project: Matrix,
    pub project_hud: Matrix,
    pub project_cam: Matrix,
    pub full: Matrix,
    pub full_hud: Matrix,
    pub full_cam: Matrix,
    pub project_cam_attached: Matrix,
    pub project_icons: Matrix,
    pub full_cam_attached: Matrix,
    pub full_icons: Matrix,

    pub view_prev: Matrix,
    pub view_hud_prev: Matrix,
    pub view_cam_prev: Matrix,
    pub project_prev: Matrix,
    pub project_hud_prev: Matrix,
    pub project_cam_prev: Matrix,
    pub full_prev: Matrix,
    pub full_hud_prev: Matrix,
    pub full_cam_prev: Matrix,

    pub wind_prev: Vec4,
    pub wind_saved: Vec4,

    pub position_saved: Vec3,
    pub view_saved: Matrix,
    pub project_saved: Matrix,
    pub full_saved: Matrix,

    pub fov: f32,
    pub aspect: f32,
    pub near: f32,
}

/// What a frame needs besides
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Asked {
    /// Frames of loading that are left, and how many there were. 0: the game runs
    pub precache_left: u32,
    pub precache_total: u32,
    /// In degrees
    pub fov_hud: f32,
    pub fov_cam: f32,
    /// `R_VIEWPORT_NEAR`
    pub near: f32,
    /// Of the weather
    pub far: f32,
    pub wind: Vec4,
}

const _: () = assert!(size_of::<FrameNumbers>() == 1704 && size_of::<Asked>() == 40);

/// The matrices of a frame, once its camera is known. `mInvFullTransform` is not among them.
///
/// # Safety
/// `at` must be valid. Other threads may read meanwhile what does not change here: outside of loading that is the
/// camera itself, `view` and `project`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_frame_matrices(at: *mut FrameNumbers, asked: &Asked) {
    let mut n = at.read();
    macro_rules! set {
        ($($name:ident = $value:expr;)*) => {$(
            n.$name = $value;
            (&raw mut (*at).$name).write(n.$name);
        )*};
    }

    // While a level loads the camera turns once round, so that everything is drawn once
    if asked.precache_left != 0 {
        let angle = PI_MUL_2 * (asked.precache_left as f32 / asked.precache_total as f32);
        set! {
            direction = Vec3::new(crt::sinf(angle), 0.0, crt::cosf(angle)).normalize();
            top = Vec3::new(0.0, 1.0, 0.0);
            right = n.top.cross(n.direction);
            view = Matrix::camera_dir(n.position, n.direction, n.top);
        }
    }

    set! {
        full = n.project.mul(&n.view);

        view_hud_prev = n.view_hud;
        project_hud_prev = n.project_hud;
        // The engine takes the projection of the frame before and the view of this one
        full_hud_prev = n.project_hud.mul(&n.view);
        view_cam_prev = n.view_cam;
        project_cam_prev = n.project_cam;
        full_cam_prev = n.project_cam.mul(&n.view);
        full_icons = n.project_icons.mul(&n.view);

        view_prev = n.view_saved;
        project_prev = n.project_saved;
        full_prev = n.full_saved;

        project_hud = Matrix::projection(deg2rad(asked.fov_hud), n.aspect, asked.near, asked.far);
        project_cam = Matrix::projection(deg2rad(asked.fov_cam), n.aspect, asked.near, asked.far);
        project_cam_attached = n.project_cam;
        view_hud = n.view;
        view_cam = n.view;
        full_hud = n.project_hud.mul(&n.view_hud);
        full_cam = n.project_cam.mul(&n.view_cam);
        full_cam_attached = n.full_cam;

        wind_prev = n.wind_saved;
        wind_saved = asked.wind;

        position_saved = n.position;
        view_saved = n.view;
        project_saved = n.project;
        full_saved = n.full;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_remembers_the_one_before() {
        let asked = |left| Asked { precache_left: left, precache_total: 4, fov_hud: 37.0, fov_cam: 83.0, near: 0.2, far: 300.0, wind: Vec4::default() };
        let mut n = FrameNumbers { aspect: 0.75, position: Vec3::new(1.0, 2.0, 3.0), project: Matrix::projection(1.0, 0.75, 0.2, 300.0), ..Default::default() };
        unsafe { xr_rs_frame_matrices(&mut n, &asked(1)) };
        assert!((n.direction.x - 1.0).abs() < 1e-6); // a quarter round
        let first = n;
        n.position.x = 9.0;
        n.view = Matrix::camera_dir(n.position, n.direction, n.top);
        unsafe { xr_rs_frame_matrices(&mut n, &asked(0)) };
        assert_eq!((n.view_prev, n.full_prev, n.view_hud_prev), (first.view, first.full, first.view_hud));
        assert_eq!((n.direction, n.position_saved.x), (first.direction, 9.0));
        assert_ne!(n.view, n.view_prev);
    }
}

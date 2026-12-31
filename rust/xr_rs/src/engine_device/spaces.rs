//! Things in the hands are drawn as if by another camera. From their space to the world and back, and how large something is seen.
//! Port of `hud_to_world` and the like of `CRenderDevice` (`src/xrEngine/device.h`).

use super::device::Back;
use crate::frame_numbers::FrameNumbers;
use crate::math::{Matrix, Vec3};

/// `XrRsHandsSpace`
#[repr(C)]
pub struct Space {
    view: *const Matrix,
    /// Of the hands, or another one
    projection: *const Matrix,
    from_view: *const Matrix,
    from_projection: *const Matrix,
    /// `ViewportNear`
    nearest: f32,
    /// From the world to the hands
    back: bool,
    spare: [bool; 3],
}

impl Space {
    /// `Device.hands_space`, for the projection of the hands
    pub(crate) fn of(n: &FrameNumbers, back: &Back) -> Space {
        Space {
            view: &n.view,
            projection: &n.project_hud,
            from_view: &back.view,
            from_projection: &back.project,
            nearest: n.near,
            back: false,
            spare: [false; 3],
        }
    }
    fn matrices(&self) -> [&Matrix; 4] {
        // SAFETY: see `xr_rs_hands_point`
        unsafe { [&*self.view, &*self.projection, &*self.from_view, &*self.from_projection] }
    }
    /// `mInvView`
    pub(crate) fn camera(&self) -> Matrix {
        *self.matrices()[2]
    }
    pub(crate) fn matrix(&self, m: &mut Matrix) {
        m.c = self.point(m.c);
        for axis in [&mut m.i, &mut m.j, &mut m.k] {
            *axis = self.direction(*axis).normalize();
        }
    }
    pub(crate) fn point(&self, v: Vec3) -> Vec3 {
        let [view, projection, from_view, from_projection] = self.matrices();
        if self.back {
            let mut v = from_projection.transform_tiny(from_view.transform_tiny(v));
            v.z += self.nearest;
            view.transform_tiny(projection.transform_tiny(v))
        } else {
            let mut v = projection.transform_tiny(view.transform_tiny(v));
            v.z -= self.nearest;
            from_view.transform_tiny(from_projection.transform_tiny(v))
        }
    }
    pub(crate) fn direction(&self, v: Vec3) -> Vec3 {
        let [view, projection, from_view, from_projection] = self.matrices();
        if self.back {
            view.transform_dir(projection.transform_dir(from_projection.transform_dir(from_view.transform_dir(v))))
        } else {
            from_view.transform_dir(from_projection.transform_dir(projection.transform_dir(view.transform_dir(v))))
        }
    }
}

// ---- C interface, declared in src/xrEngine/device.h ----

/// # Safety
/// The matrices of `space` are there.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_hands_point(space: &Space, v: &mut Vec3) {
    *v = space.point(*v);
}
fn space(projection: *const Matrix, back: bool) -> Space {
    // SAFETY: the numbers of the device stay where they are.
    let (n, back_now) = unsafe { (&raw const (*super::data()).numbers, &raw const (*super::device()).back) };
    unsafe {
        Space {
            view: &raw const (*n).view,
            projection: if projection.is_null() { &raw const (*n).project_hud } else { projection },
            from_view: &raw const (*back_now).view,
            from_projection: &raw const (*back_now).project,
            nearest: (*n).near,
            back,
            spare: [false; 3],
        }
    }
}
/// From the picture of the hands to the world, or the other way. Not to be kept
pub(crate) fn hands_space(back: bool) -> Space {
    space(core::ptr::null(), back)
}
/// From the picture of what is attached to the camera to the world
pub(crate) fn attached_space() -> Space {
    // SAFETY: as in `space`
    space(unsafe { &raw const (*super::data()).numbers.project_cam_attached }, false)
}
/// From another picture with this projection
pub(crate) fn space_of(projection: *const Matrix) -> Space {
    space(projection, false)
}

/// # Safety
/// See above. `m` is none of them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_hands_matrix(space: &Space, m: &mut Matrix) {
    space.matrix(m);
}

/// `CalcSSADynamic`: how large a ball is seen
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_seen_size(full_transform: &Matrix, camera_right: &Vec3, at: &Vec3, radius: f32) -> f32 {
    let (a, b) = (full_transform.transform_w(*at), full_transform.transform_w(at.mad(*camera_right, radius)));
    a.sub(b).magnitude()
}

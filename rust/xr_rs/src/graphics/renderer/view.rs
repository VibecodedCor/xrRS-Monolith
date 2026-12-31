//! Through which camera things are seen, and how near they are to it.

use super::{card, kept, made, numbers, weather, Mine};
use crate::graphics::backend::Transform;
use crate::graphics::painter::Range;
use crate::graphics::scene::draw::View;
use crate::math::scalar::deg2rad;
use crate::math::Matrix;

/// `R_VIEWPORT_NEAR`
pub(super) const NEAR: f32 = 0.005;

/// All of the target is drawn to.
pub(super) unsafe fn range(range: Range) {
    let (near, far) = match range {
        Range::All => (0.0, 1.0),
        Range::Near => (0.0, 0.02),
        Range::Far => (0.99999, 1.0),
    };
    if !made().is_null() {
        card().orders().depths((*kept()).size, near, far);
    }
}

/// As the numbers of the frame say
unsafe fn tell(before: [&Matrix; 2]) {
    let n = numbers();
    card().transform(Transform::View, &(*n).view);
    card().transform(Transform::Project, &(*n).project);
    card().transform(Transform::ViewBefore, before[0]);
    card().transform(Transform::ProjectBefore, before[1]);
}

/// `CHudInitializer`: what is in the hands and what is fixed to the camera have cameras of their own, also for the game itself
/// (`Device.mView` and so on). This is the camera of the scene, meanwhile.
pub(super) struct Camera {
    view: Matrix,
    project: Matrix,
    full: Matrix,
}
impl Camera {
    pub unsafe fn now() -> Self {
        let n = numbers();
        Self { view: (*n).view, project: (*n).project, full: (*n).full }
    }
    pub unsafe fn hands() -> Self {
        let scene = Self::now();
        see(View::Hands);
        scene
    }
    pub unsafe fn fixed() -> Self {
        let scene = Self::now();
        see(View::Camera);
        scene
    }
    pub unsafe fn back(self) {
        let n = numbers();
        ((*n).view, (*n).project, (*n).full) = (self.view, self.project, self.full);
        tell([&(*n).view_prev, &(*n).project_prev]);
    }
}
unsafe fn see(through: View) {
    let n = numbers();
    match through {
        View::Scene => {}
        View::Hands => {
            ((*n).view, (*n).project, (*n).full) = ((*n).view_hud, (*n).project_hud, (*n).full_hud);
            tell([&(*n).view_hud_prev, &(*n).project_hud_prev]);
        }
        View::Camera => {
            ((*n).view, (*n).project, (*n).full) = ((*n).view_cam, (*n).project_cam, (*n).full_cam);
            tell([&(*n).view_cam_prev, &(*n).project_cam_prev]);
        }
    }
}
/// That of the scene, while a list is drawn through another one
static SCENE: Mine<Option<Camera>> = Mine::new(None);
pub(super) unsafe extern "C-unwind" fn through(which: View) {
    let scene = SCENE.at();
    if let View::Scene = which {
        if let Some(camera) = (*scene).take() {
            camera.back();
        }
        return;
    }
    if (*scene).is_none() {
        *scene = Some(Camera::now());
    }
    see(which);
}

/// Before one thing has its own field of view
struct Before {
    near: bool,
    project: Matrix,
    full: Matrix,
}
static BEFORE: Mine<Option<Before>> = Mine::new(None);
pub(super) unsafe extern "C-unwind" fn fov_begin(fov: f32, is_near: bool) {
    let n = numbers();
    fov_end();
    *BEFORE.at() = Some(Before { near: is_near, project: card().transform_now(Transform::Project), full: (*n).full });
    let project = Matrix::projection(deg2rad(fov), (*n).aspect, NEAR, weather().far);
    if is_near {
        range(Range::Near);
    }
    (*n).full = project.mul(&(*n).view);
    card().transform(Transform::Project, &project);
}
pub(super) unsafe extern "C-unwind" fn fov_end() {
    if let Some(before) = (*BEFORE.at()).take() {
        if before.near {
            range(Range::All);
        }
        (*numbers()).full = before.full;
        card().transform(Transform::Project, &before.project);
    }
}
pub(super) unsafe extern "C-unwind" fn is_near(on: bool) {
    range(if on { Range::Near } else { Range::All });
}

/// The world as this camera sees it
pub(super) unsafe fn world_from(view: &Matrix, project: &Matrix) {
    card().transform(Transform::World, &Matrix::IDENTITY);
    card().transform(Transform::View, view);
    card().transform(Transform::Project, project);
}
pub(super) unsafe fn world() {
    world_from(&(*numbers()).view, &(*numbers()).project);
}

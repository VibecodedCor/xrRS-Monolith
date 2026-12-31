//! The camera: how it follows the place that the game wants, the matrices for the renderer, and how
//! post-process effects are blended. From `src/xrEngine/CameraManager.cpp`. The lists of
//! effects are in `camera_lists.rs`.

use crate::math::scalar::{clamp, deg2rad, max};
use crate::math::{Matrix, Vec3};

/// `CCameraBase::flPositionRigid`, `flDirectionRigid`
const POSITION_RIGID: u32 = 1 << 1;
const DIRECTION_RIGID: u32 = 1 << 2;
/// `R_VIEWPORT_NEAR`
const HUD_NEAR: f32 = 0.005;
/// `UI_3D_ICON_ORTHO_HEIGHT`, `UI_3D_ICON_NEAR_PLANE`, `UI_3D_ICON_FAR_PLANE`
const ICON_HEIGHT: f32 = 2.0;
const ICON_PLANES: (f32, f32) = (0.01, 100.0);

/// The numbers of `SCamEffectorInfo`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Camera {
    pub at: Vec3,
    pub dir: Vec3,
    pub up: Vec3,
    pub right: Vec3,
    /// Degrees
    pub fov: f32,
    pub far: f32,
    pub aspect: f32,
}

/// `XrRsCameraGoal`: what the game wants.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Goal {
    pub at: Vec3,
    pub dir: Vec3,
    pub up: Vec3,
    pub fov: f32,
    pub aspect: f32,
    pub far: f32,
    /// `CCameraBase::m_Flags`
    pub flags: u32,
    /// `psCamInert`: 0 follows at once, 1 never
    pub inertia: f32,
    pub dt: f32,
    /// Height by width
    pub screen: f32,
}

impl Camera {
    /// The first part of `Update`
    pub fn follow(&mut self, g: &Goal) {
        self.at = if g.flags & POSITION_RIGID != 0 { g.at } else { self.at.inertion(g.at, g.inertia) };
        if g.flags & DIRECTION_RIGID != 0 {
            self.dir = g.dir;
            self.up = g.up;
        } else {
            self.dir = self.dir.inertion(g.dir, g.inertia);
            self.up = self.up.inertion(g.up, g.inertia);
        }
        self.straighten();

        let new = clamp(10.0 * g.dt, 0.0, 1.0);
        let old = 1.0 - new;
        self.fov = self.fov * old + g.fov * new;
        self.far = self.far * old + g.far * new;
        self.aspect = self.aspect * old + (g.aspect * g.screen) * new;
    }

    /// Makes the axes unit vectors at right angles again. The direction counts most.
    pub fn straighten(&mut self) {
        self.dir = self.dir.normalize();
        self.up = self.up.normalize();
        self.right = self.up.cross(self.dir);
        self.up = self.dir.cross(self.right);
    }
}

/// `XrRsCameraMatrices`: the matrices of `Device` that `ApplyDevice` sets.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrices {
    pub view: Matrix,
    pub inv_view: Matrix,
    pub project: Matrix,
    pub project_hud: Matrix,
    pub project_attached: Matrix,
    pub project_icons: Matrix,
    pub inv_project: Matrix,
    pub inv_project_hud: Matrix,
}

/// `ApplyDevice`. `fov` is that of the second viewport while that one is drawn. `hud_fov` and
/// `attached_fov` are `psHUD_FOV` and `psCAM_ATTACHED_FOV`.
pub fn matrices(c: &Camera, fov: f32, near: f32, hud_fov: f32, attached_fov: f32) -> Matrices {
    let view = Matrix::camera_dir(c.at, c.dir, c.up);
    let project = Matrix::projection(deg2rad(fov), c.aspect, near, c.far);
    let project_hud = Matrix::projection(deg2rad(hud_fov * 83.0), c.aspect, HUD_NEAR, c.far);
    Matrices {
        view,
        inv_view: view.invert(),
        project,
        project_hud,
        project_attached: Matrix::projection(deg2rad(attached_fov * 83.0), c.aspect, HUD_NEAR, c.far),
        project_icons: Matrix::projection_ortho(ICON_HEIGHT / c.aspect, ICON_HEIGHT, ICON_PLANES.0, ICON_PLANES.1),
        inv_project: project.invert(),
        inv_project_hud: project_hud.invert(),
    }
}

/// The numbers of `SPPInfo`: one post-process effect or all of them together.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Effect {
    pub blur: f32,
    pub gray: f32,
    /// How far apart the picture is seen twice, across and down
    pub duality: [f32; 2],
    /// Strength, size, and pictures per second
    pub noise: [f32; 3],
    pub color_base: [f32; 3],
    pub color_gray: [f32; 3],
    pub color_add: [f32; 3],
    /// Of the colour map, and how far it is on the way to the second one
    pub map_influence: f32,
    pub map_blend: f32,
}

/// What `add` does with the names of the colour maps, which stay C++.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Map {
    Keep = 0,
    /// The other effect's becomes the first
    First = 1,
    /// The other effect's becomes the second
    Second = 2,
}

fn zip<const N: usize>(a: [f32; N], b: [f32; N], f: impl Fn(f32, f32) -> f32) -> [f32; N] {
    core::array::from_fn(|i| f(a[i], b[i]))
}

impl Effect {
    /// Everything that is simply added
    fn combine(&mut self, o: &Effect, f: impl Fn(f32, f32) -> f32) {
        self.blur = f(self.blur, o.blur);
        self.gray = f(self.gray, o.gray);
        self.duality = zip(self.duality, o.duality, &f);
        self.color_base = zip(self.color_base, o.color_base, &f);
        self.color_gray = zip(self.color_gray, o.color_gray, &f);
        self.color_add = zip(self.color_add, o.color_add, &f);
    }

    /// `SPPInfo::add`. `has_map` and `other_has_map` tell whether each has a colour map.
    pub fn add(&mut self, o: &Effect, has_map: bool, other_has_map: bool) -> Map {
        self.combine(o, |a, b| a + b);
        self.noise = zip(self.noise, o.noise, max);
        if !other_has_map {
            return Map::Keep;
        }
        let map = if has_map {
            self.map_blend = 1.0 - self.map_influence / (self.map_influence + o.map_influence);
            Map::Second
        } else {
            self.map_influence = o.map_influence;
            self.map_blend = 0.0;
            Map::First
        };
        self.map_influence = max(self.map_influence, o.map_influence);
        map
    }

    /// `SPPInfo::sub`: noise and colour map stay.
    pub fn sub(&mut self, o: &Effect) {
        self.combine(o, |a, b| a - b);
    }

    /// `SPPInfo::lerp`: `factor` of the way from `def` to `to`. Some of it replaces what was there,
    /// some is added. The noise is there at once.
    pub fn lerp(&mut self, def: &Effect, to: &Effect, factor: f32) {
        let factor = clamp(factor, 0.0, 1.0);
        let mix = |a: f32, b: f32| a + (b - a) * factor;
        self.blur += mix(def.blur, to.blur);
        self.gray += mix(def.gray, to.gray);
        self.duality = zip(self.duality, zip(def.duality, to.duality, mix), |a, b| a + b);
        self.noise = to.noise;
        self.color_base = zip(def.color_base, to.color_base, mix);
        self.color_gray = zip(def.color_gray, to.color_gray, mix);
        self.color_add = zip(def.color_add, to.color_add, mix);
        self.map_influence += mix(def.map_influence, to.map_influence);
        self.map_blend += mix(def.map_blend, to.map_blend);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!([size_of::<Camera>(), size_of::<Goal>(), size_of::<Matrices>(), size_of::<Effect>()], [60, 64, 512, 72]);
    }

    #[test]
    fn follows() {
        let mut c = Camera { fov: 50.0, ..Camera::default() };
        let (dir, up) = (Vec3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 1.0, 1.0));
        c.follow(&Goal { dir, up, fov: 90.0, flags: POSITION_RIGID | DIRECTION_RIGID, dt: 0.05, ..Goal::default() });
        assert_eq!((c.dir, c.fov), (Vec3::new(0.0, 0.0, 1.0), 70.0));
        assert!(c.up.dot(c.dir) == 0.0 && c.right.x > 0.0, "{c:?}");
    }

    #[test]
    fn effects_come_and_go() {
        let some = Effect { blur: 1.0, noise: [0.5, 1.0, 30.0], map_influence: 1.0, ..Effect::default() };
        let mut e = Effect::default();
        assert_eq!((e.add(&some, false, true), e), (Map::First, some));
        assert_eq!((e.add(&some, true, true), e.map_blend, e.blur), (Map::Second, 0.5, 2.0));
        e.sub(&some);
        assert_eq!((e.blur, e.noise), (1.0, some.noise));
        let mut e = Effect::default();
        e.lerp(&Effect::default(), &some, 0.25);
        assert_eq!((e.blur, e.noise[0]), (0.25, 0.5));
    }
}

//! Lights, as far as it is only numbers: the space they reach, the matrices that shadows are drawn with, where the sun
//! is, light that bounces off walls, and the lights in the files of a level. Ported from `light.cpp`, `Light_DB.cpp` and
//! `light_GI.cpp` of the renderer. What a lamp is and does is in [`super::lamp`].

use crate::cdb::{self, LevelModel, OPT_CULL, OPT_ONLYNEAREST};
use super::lamp::Map;
use super::lighting::Kind;
use crate::frustum::{P_BOTTOM, P_FAR, P_LEFT, P_RIGHT, P_TOP};
use crate::math::scalar::{clamp, is_valid};
use crate::math::{crt, Matrix, Random, Sphere, Vec3, EPS, EPS_S, PI_DIV_2, SQRT1_2};

/// Where a light is and how far it reaches
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Light {
    pub kind: Kind,
    /// Shadows without perspective
    pub ortho: bool,
    pub position: Vec3,
    pub direction: Vec3,
    pub right: Vec3,
    pub range: f32,
    /// The whole angle of a spot light
    pub cone: f32,
    /// How near to the light shadows start
    pub nearest: f32,
}

impl Light {
    /// `spatial_move`: a sphere around everything the light reaches. None for the sun.
    pub(super) fn bounds(&self) -> Option<Sphere> {
        let ahead = |distance: f32, r: f32| Sphere::new(self.position.mad(self.direction, distance), r);
        Some(match self.kind {
            Kind::Point | Kind::Reflected => Sphere::new(self.position, self.range),
            Kind::Spot if self.cone >= PI_DIV_2 => ahead(self.range, self.range * crt::tanf(self.cone / 2.0)),
            Kind::Spot => {
                let cos = crt::cosf(self.cone / 2.0);
                let r = self.range / (2.0 * (cos * cos));
                ahead(r, r)
            }
            Kind::Side => {
                let r = self.range * SQRT1_2;
                ahead(r, r)
            }
            _ => return None,
        })
    }

    /// Ahead, up and right of the light, at right angles.
    fn axes(&self) -> (Vec3, Vec3, Vec3) {
        let length = self.direction.magnitude();
        let dir = if is_valid(length) && length > EPS_S { self.direction.div(length) } else { Vec3::new(0.0, 0.0, 1.0) };
        if self.right.square_magnitude() > EPS {
            let up = dir.cross(self.right.normalize()).normalize();
            (dir, up, up.cross(dir).normalize())
        } else {
            let mut up = Vec3::new(0.0, 1.0, 0.0);
            if up.dot(dir).abs() > 0.99 {
                up = Vec3::new(0.0, 0.0, 1.0);
            }
            let right = up.cross(dir).normalize();
            (dir, dir.cross(right).normalize(), right)
        }
    }

    /// A lamp that stands for what a wall gives back
    pub(super) fn reflected(position: Vec3, direction: Vec3, right: Vec3, range: f32) -> Self {
        Self { kind: Kind::Reflected, ortho: false, position, direction, right, range, cone: 0.0, nearest: 0.0 }
    }
    /// `xform_calc`: from the volume that is drawn to the world. That has size 1, or 0.5 for a side of a point light.
    pub(super) fn place(&self) -> Matrix {
        let (dir, up, right) = self.axes();
        let size = match self.kind {
            Kind::Point | Kind::Reflected => Vec3::splat(self.range),
            Kind::Spot => {
                let s = 2.0 * self.range * crt::tanf(self.cone / 2.0);
                Vec3::new(s, s, self.range)
            }
            Kind::Side => Vec3::splat(2.0 * self.range),
            _ => return Matrix::IDENTITY,
        };
        Matrix::from_axes(right, up, dir, self.position).mul_43(&Matrix::scale(size))
    }
    /// `xform_calc`: what the shadow map shows
    pub(super) fn look(&self, map: &mut Map) {
        if !matches!(self.kind, Kind::Spot | Kind::Side) {
            return;
        }
        let (dir, up, _) = self.axes();
        // A little wider than the light, for the pixels beside its edge.
        let angle = self.cone + if self.kind == Kind::Side { 0.3 } else { 0.061_086_5 };
        let far = self.range + EPS_S;
        map.view = Matrix::camera_dir(self.position, dir, up);
        map.project = if self.ortho {
            Matrix::projection_ortho(angle, angle, self.nearest, far)
        } else {
            Matrix::projection(angle, 1.0, self.nearest, far)
        };
        map.combine = map.project.mul(&map.view);
        map.frustum.create_from_matrix(&map.combine, P_LEFT | P_RIGHT | P_TOP | P_BOTTOM | P_FAR);
    }
}

// ---- fading and the sun ---------------------------------------------------------------------

/// `get_LOD`: how strong a light with shadows still is, far away: 0 to 1. And the distance squared.
pub(super) struct Fade {
    pub lod: f32,
    pub distance: f32,
}

pub(super) fn fade(camera: Vec3, bounds: &Sphere, scale: f32, start: f32, end: f32) -> Fade {
    let distance = camera.distance_to_sqr(bounds.p) + EPS;
    let ssa = scale * bounds.r / distance;
    Fade { lod: clamp((ssa - end) / (start - end), 0.0, 1.0).sqrt(), distance }
}

/// `CLight_DB::Update`: the sun as it is, and a steeper one.
pub(super) struct Sun {
    pub dir: Vec3,
    pub position: Vec3,
    pub steep_dir: Vec3,
    pub steep_position: Vec3,
}

pub(super) fn sun(sun_dir: Vec3, camera: Vec3) -> Sun {
    let dir = sun_dir.normalize();
    let mut steep = Vec3::new(0.0, -0.75, 0.0).add(sun_dir);
    // The sun can come from below, just so that nothing is left
    for _ in 0..10 {
        if f64::from(steep.magnitude()) >= 0.001 || steep.magnitude().is_nan() {
            break;
        }
        steep = steep.add(sun_dir);
    }
    let steep_dir = steep.normalize();
    Sun { dir, position: camera.mad(dir, -500.0), steep_dir, steep_position: camera.mad(steep_dir, -500.0) }
}

// ---- light that bounces ------------------------------------------------------------------

/// `light_indirect`: a place on a wall that a lamp shines on, as a light of its own
#[derive(Clone, Copy, Default)]
pub struct Bounce {
    pub(super) position: Vec3,
    pub(super) dir: Vec3,
    pub(super) energy: f32,
}

/// `gi_generate`: at most so many. Weaker ones than `clip` do not count, and all together have the strength `total`.
pub(super) fn bounce(light: &Light, level: &LevelModel, photons: u32, clip: f32, total: f32) -> Vec<Bounce> {
    let mut random = Random::new(0x1207_1980);
    let mut found = Vec::new();
    let Some(model) = level.view() else { return found };
    let at = light.position;
    if !(at.x.is_finite() && at.y.is_finite() && at.z.is_finite()) {
        return found;
    }
    for _ in 0..photons.wrapping_mul(8) as i32 {
        let dir = match light.kind {
            Kind::Point => Vec3::random_dir(&mut random),
            Kind::Spot | Kind::Side => Vec3::random_dir_in_cone(light.direction, light.cone, &mut random),
            _ => return found,
        };
        let dir = dir.normalize();
        // The nearest triangle of the level that faces the ray
        let mut hit = None;
        cdb::ray_query(model, at, dir, light.range, OPT_CULL | OPT_ONLYNEAREST, &mut |h| hit = Some((h.verts, h.range)));
        let Some(([a, b, c], away)) = hit else { continue };
        let normal = Vec3::normal_of(a, b, c);
        let energy = normal.dot(dir.neg()) * (1.0 - away / light.range);
        if energy < clip {
            continue;
        }
        found.push(Bounce { position: at.mad(dir, away), dir: dir.reflect(normal), energy });
    }
    // The strongest. Equal ones stay as found; NaN gets some place, where C++ leaves it open.
    found.sort_by(|a, b| b.energy.total_cmp(&a.energy));
    found.truncate(photons as usize);
    let scale = total / found.iter().fold(0.0, |sum, b| sum + b.energy);
    for b in &mut found {
        b.energy *= scale;
    }
    found
}

// ---- the lights of a level ----------------------------------------------------------------

/// `Flight` and the number of its controller before it, and `R_Light`
const LIGHT_BYTES: usize = 108;
const HEMI_BYTES: usize = 104;
/// `D3DLIGHTTYPE`
const FILE_POINT: u32 = 1;
const FILE_DIRECT: u32 = 3;

/// A light of the files. Those of `build.lights` that are not used are not [`Kind::Point`].
pub(super) struct LevelLight {
    pub kind: Kind,
    pub position: Vec3,
    pub direction: Vec3,
    pub right: Vec3,
    pub range: f32,
    pub color: Vec3,
    pub alpha: f32,
    pub attenuation: [f32; 3],
    pub falloff: f32,
}

impl LevelLight {
    /// `CLight_DB::Load`, or `LoadHemi` for the light of the sky
    pub fn all(chunk: &[u8], hemi: bool) -> impl Iterator<Item = Self> + '_ {
        chunk.chunks_exact(if hemi { HEMI_BYTES } else { LIGHT_BYTES }).map(move |bytes| Self::read(bytes, hemi))
    }
    fn read(bytes: &[u8], hemi: bool) -> Self {
        let float = |at: usize| f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        let vector = |at: usize| Vec3::new(float(at), float(at + 4), float(at + 8));
        let still = Vec3::new(0.0, 0.0, -1.0);
        let right = Vec3::new(1.0, 0.0, 0.0);
        if hemi {
            let kind = if u16::from_le_bytes([bytes[0], bytes[1]]) == FILE_POINT as u16 { Kind::Point } else { Kind::Direct };
            let attenuation = [float(52), float(56), float(60)];
            return Self { kind, position: vector(16), direction: still, right, range: float(40), color: vector(4), alpha: 1.0, attenuation, falloff: float(48) };
        }
        // Everything that is not the sun is a point light.
        let sun = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) == FILE_DIRECT;
        let (kind, direction) = if sun { (Kind::Direct, vector(68)) } else { (Kind::Point, still) };
        Self { kind, position: vector(56), direction, right, range: float(80), color: vector(8), alpha: float(20), attenuation: [0.0; 3], falloff: 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spot_light_ahead() {
        let mut light = Light {
            kind: Kind::Spot,
            ortho: false,
            position: Vec3::new(1.0, 2.0, 3.0),
            direction: Vec3::new(0.0, 0.0, 2.0),
            right: Vec3::ZERO,
            range: 10.0,
            cone: 1.0,
            nearest: 0.1,
        };
        let mut map = Map::default();
        light.look(&mut map);
        assert_eq!(map.frustum.planes().len(), 5);
        assert!(map.combine.transform(Vec3::new(1.0, 2.0, 8.0)).x.abs() < 1e-6);
        assert!((light.place().transform_tiny(Vec3::new(0.0, 0.0, 1.0)).z - 13.0).abs() < 1e-5);
        light.kind = Kind::Direct;
        assert!(light.bounds().is_none() && light.place().is_identity());
    }
}

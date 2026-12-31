//! Which spot of a body others look at: `CEntityAlive::get_new_local_point_on_mesh`. A bone by the size of its shape, and
//! then somewhere on it. Whoever looks may do so on a thread of their own.

use crate::collide_form::{kind, BoneShape};
use crate::graphics::hands::{self as models, Bones};
use crate::math::random::{random_dir, Shared};
use crate::math::{Matrix, Vec3, PI};
use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::{PoisonError, RwLock};

/// The bones of a model, which is there as long as this
pub struct Shapes<'a> {
    bones: Bones,
    random: &'a Shared,
}

// SAFETY of all: whoever makes one says that the bones are there.
impl<'a> Shapes<'a> {
    /// # Safety
    /// The bones stay as long as this.
    pub unsafe fn new(bones: Bones, random: &'a Shared) -> Self {
        Self { bones, random }
    }
    fn shape(&self, bone: u16) -> &BoneShape {
        unsafe { &*models::shape(self.bones, bone) }
    }
    fn is_visible(&self, bone: u16) -> bool {
        unsafe { models::is_seen(self.bones, bone) }
    }
}

#[derive(Debug)]
pub struct Spots {
    /// `m_hit_bone_surface_areas`: the bones that can be hit and how large they are, the largest first
    areas: RwLock<Vec<(u16, f32)>>,
    is_known: AtomicBool,
    /// Bones are chosen with dice of their own.
    dice: Shared,
}

impl Default for Spots {
    fn default() -> Self {
        Self { areas: RwLock::default(), is_known: AtomicBool::new(false), dice: Shared::new(1) }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    /// On the bone
    pub place: Vec3,
    pub bone: u16,
    /// What was chosen and how far the visible bones went, if they did not reach it
    pub chosen: f32,
    pub sum: f32,
    pub count: u32,
}

/// What came of it
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Search {
    /// Nothing on this body can be hit.
    Nothing,
    Found,
    /// The sum of the sizes did not reach what was chosen.
    Missed,
}

impl Spots {
    /// The body has another model.
    pub fn forget(&self) {
        self.is_known.store(false, Ordering::SeqCst);
    }

    /// `fill_hit_bone_surface_areas`
    fn measure(&self, shapes: &Shapes) {
        let mut areas = self.areas.write().unwrap_or_else(PoisonError::into_inner);
        areas.clear();
        areas.extend((0..unsafe { models::bone_count(shapes.bones) }).filter_map(|bone| {
            let shape = shapes.shape(bone);
            (shape.kind != kind::NONE && !shape.is_no_pickable()).then(|| (bone, area(shape)))
        }));
        // `std::sort` puts up to 32 in order by insertion, which keeps the order of equal ones, and so does this for any length.
        areas.sort_by(|a, b| b.1.total_cmp(&a.1));
        self.is_known.store(true, Ordering::SeqCst);
    }

    pub fn find(&self, shapes: &Shapes, spot: &mut Spot) -> Search {
        if !self.is_known.load(Ordering::SeqCst) {
            self.measure(shapes);
        }
        let areas = self.areas.read().unwrap_or_else(PoisonError::into_inner);
        if areas.is_empty() {
            return Search::Nothing;
        }
        let visible = || areas.iter().filter(|(bone, _)| shapes.is_visible(*bone));
        spot.chosen = self.dice.rand_f_max(visible().fold(0.0, |sum, (_, area)| sum + area));
        spot.count = areas.len() as u32;
        spot.sum = 0.0;
        for &(bone, area) in visible() {
            spot.sum += area;
            if spot.sum >= spot.chosen {
                spot.bone = bone;
                spot.place = somewhere_on(shapes.shape(bone), shapes.random);
                return Search::Found;
            }
        }
        Search::Missed
    }
}

/// For a box this is a quarter of its surface, so boxes are looked at less than they should be, as always.
fn area(shape: &BoneShape) -> f32 {
    match shape.kind {
        kind::BOX => {
            let half = shape.obb.halfsize;
            2.0 * (half.x * (half.y + half.z) + half.y * half.z)
        }
        kind::SPHERE => 4.0 * PI * (shape.sphere.r * shape.sphere.r),
        _ => 2.0 * PI * shape.cylinder.radius * (shape.cylinder.radius + shape.cylinder.height),
    }
}

fn somewhere_on(shape: &BoneShape, random: &Shared) -> Vec3 {
    let up_to = |max| random.rand_f_range(0.0, max);
    match shape.kind {
        kind::BOX => {
            let side = random.rand_i_range(0, 6);
            let x = if side & 1 != 0 { -1.0 } else { 1.0 };
            let y = up_to(2.0) - 1.0;
            let z = up_to(2.0) - 1.0;
            let Vec3 { x, y, z } = Vec3::new(x, y, z).normalize();
            let spot = match side {
                0 | 1 => Vec3::new(x, y, z),
                2 | 3 => Vec3::new(z, x, y),
                _ => Vec3::new(y, z, x),
            };
            shape.obb.xform_full().transform_tiny(spot)
        }
        kind::SPHERE => random_dir(random).mul(shape.sphere.r).add(shape.sphere.p),
        _ => {
            let c = shape.cylinder;
            // Along the side, then across both ends
            let way = up_to(c.height + c.radius);
            let turn = up_to(2.0 * PI);
            let Vec3 { x, y, z } = c.direction;
            let axes = Matrix::from_dir_norm(c.direction, Vec3::new(y - z, z - x, x - y));
            let outwards = axes.mul_43(&Matrix::rotate_y(turn)).transform_dir(Vec3::new(0.0, 0.0, 1.0));
            let (height, radius) = if way < c.height {
                (way - c.height / 2.0, c.radius)
            } else {
                let across = way - c.height;
                let height = c.height / 2.0 * if across < c.radius / 2.0 { -1.0 } else { 1.0 };
                (height, if height > 0.0 { across - c.radius / 2.0 } else { across })
            };
            c.direction.mul(height).add(outwards.mul(radius)).add(c.center)
        }
    }
}


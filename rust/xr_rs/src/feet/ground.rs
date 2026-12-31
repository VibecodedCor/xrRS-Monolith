//! `ik_foot_collider.cpp`: three rays down from a foot, and the plane that it stands on.

use super::world::World;
use crate::math::{scalar, Plane, Vec3, EPS, EPS_L};

/// `ik_foot_geom::e_collide_point`
pub const TOE: u32 = 0;
pub const HEEL: u32 = 1;
pub const SIDE: u32 = 2;
const NONE: u32 = u32::MAX;

/// `collide_dist`: how far a foot is moved to be on the ground. The rays start that much higher.
pub const REACH: f32 = 0.5;
/// `reach_dist`: how far below the foot the rays go on
const BELOW: f32 = 1.5;

/// `SIKCollideData`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub point: u32,
    pub plane: Plane,
    /// The direction of the rays
    pub pick: Vec3,
    pub collided: u32,
}

impl Hit {
    pub const NONE: Hit = Hit { point: TOE, plane: Plane::new(Vec3::ZERO, 0.0), pick: Vec3::new(0.0, -1.0, 0.0), collided: 0 };
}

/// `ik_pick_query`
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub pos: Vec3,
    pub dir: Vec3,
    pub range: f32,
    pub point: u32,
}

const NOWHERE: Vec3 = Vec3::new(-f32::MAX, -f32::MAX, -f32::MAX);

impl Ray {
    const NONE: Ray = Ray { pos: NOWHERE, dir: NOWHERE, range: -f32::MAX, point: NONE };

    /// `Pick`: the plane that it ends on, and where. It goes on through what feet go through. The last thing that it
    /// went through counts if it does not end, though nothing uses that.
    fn find(&self, world: &World) -> (bool, Plane, Vec3) {
        let mut found = Found::new(self);
        while world.ray(&mut found) {
            found.decide();
            if found.ends != 0 {
                return (true, found.plane, found.place);
            }
            (found.pos, found.range) = (found.next, found.left);
            if found.range < EPS {
                break;
            }
        }
        (false, found.plane, found.place)
    }
    /// `is_equal`: close enough to use the last answer again
    fn is_like(&self, new: &Ray) -> bool {
        self.point != NONE
            && new.point == self.point
            && scalar::similar(new.range, self.range, EPS)
            && new.pos.similar(self.pos, EPS_L)
            && new.dir.similar(self.dir, EPS_L)
    }
}

/// `collide`: the rays of this frame.
#[derive(Clone, Copy, Debug)]
pub struct Rays {
    /// Toe, heel and side in the world
    pub points: [Vec3; 3],
    pub dir: Vec3,
    /// Of the frame before
    pub before: [Ray; 3],
    /// Answer
    pub rays: [Ray; 3],
    /// Answer: they find what they found before.
    pub same: u32,
    /// Answer: points further from the toe than this are on something else.
    pub length: f32,
}

impl Rays {
    fn new(points: &[Vec3; 3], dir: Vec3, before: &[Ray; 3]) -> Rays {
        Rays { points: *points, dir, before: *before, rays: [Ray::NONE; 3], same: 0, length: 0.0 }
    }
    pub fn decide(&mut self) {
        for (i, ray) in self.rays.iter_mut().enumerate() {
            let pos = self.points[i].sub(self.dir.mul(REACH));
            *ray = Ray { pos, dir: self.dir, range: REACH + BELOW, point: i as u32 };
        }
        self.same = self.before.iter().zip(&self.rays).all(|(before, ray)| before.is_like(ray)) as u32;
        self.length = self.rays[0].pos.sub(self.rays[1].pos).magnitude() * 1.5;
    }
}

/// `ik_foot_collider`: what the last rays under a foot have found
#[derive(Clone, Copy, Debug)]
pub struct Sole {
    before: [Ray; 3],
    last: Hit,
}

impl Sole {
    pub const NEW: Sole = Sole { before: [Ray::NONE; 3], last: Hit::NONE };

    /// `collide`: what is under toe, heel and side
    pub fn look(&mut self, hit: &mut Hit, points: &[Vec3; 3], world: &World) {
        let mut rays = Rays::new(points, hit.pick, &self.before);
        rays.decide();
        if rays.same != 0 {
            *hit = self.last;
            return;
        }
        self.before = rays.rays;
        let mut choice = Choice { length: rays.length, ..Default::default() };
        for (i, ray) in self.before.iter().enumerate() {
            let (is_hit, plane, place) = ray.find(world);
            (choice.hit[i], choice.planes[i], choice.places[i]) = (is_hit as u32, plane, place);
        }
        choice.decide();
        (hit.collided, hit.plane, hit.point) = (choice.collided, choice.plane, choice.point);
        self.last = *hit;
    }
}

/// `tri_plane`
fn plane_of(v: [Vec3; 3]) -> Plane {
    let n = Vec3::normal_of(v[0], v[1], v[2]).neg();
    Plane::new(n, -n.dot(v[0]))
}

/// What a ray found: `get_plane_static`, `get_plane_dynamic`. C++ sees it up to `bone_normal` as `XrRsLegsRay`, and fills
/// in what follows after `range`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub pos: Vec3,
    pub dir: Vec3,
    /// Of the ray
    pub range: f32,
    /// Of the level
    pub triangle: [Vec3; 3],
    /// How far away the level is, or the box around a bone
    pub at: f32,
    /// Feet go through a triangle like this one.
    pub passes: bool,
    /// It is a bone.
    pub is_bone: bool,
    /// The ray meets the bone itself.
    pub meets: bool,
    pub bone_at: f32,
    pub bone_normal: Vec3,
    /// Also an answer
    pub plane: Plane,
    /// Also an answer
    pub place: Vec3,
    /// Answer: the ray ends here.
    pub ends: u32,
    /// Answer: where it goes on
    pub next: Vec3,
    /// Answer: how far it still goes
    pub left: f32,
}

impl Found {
    fn new(ray: &Ray) -> Found {
        Found {
            pos: ray.pos,
            dir: ray.dir,
            range: ray.range,
            triangle: [Vec3::ZERO; 3],
            at: 0.0,
            passes: false,
            is_bone: false,
            meets: false,
            bone_at: 0.0,
            bone_normal: Vec3::ZERO,
            plane: Plane::new(NOWHERE, -f32::MAX),
            place: NOWHERE,
            ends: 0,
            next: ray.pos,
            left: ray.range,
        }
    }
    pub fn decide(&mut self) {
        if self.is_bone {
            self.bone();
        } else {
            self.level();
        }
    }
    fn level(&mut self) {
        self.plane = plane_of(self.triangle);
        self.place = self.pos.add(self.dir.mul(self.at));
        self.next = self.place;
        self.left = self.range - self.at;
        self.ends = !self.passes as u32;
        if self.passes {
            self.next = self.next.add(self.dir.mul(EPS_L));
            if 0.0 < self.dir.dot(self.plane.n) {
                self.next = self.next.add(self.plane.n.mul(EPS_L));
            }
            self.left -= EPS_L;
        }
    }
    fn bone(&mut self) {
        self.ends = self.meets as u32;
        if !self.meets {
            self.next = self.pos.add(self.dir.mul(self.at + EPS_L));
            self.left = self.range - self.at - EPS_L;
            return;
        }
        self.place = self.pos.add(self.dir.mul(self.bone_at));
        let n = self.bone_normal.neg();
        self.plane = Plane::new(n, -n.dot(self.place));
        self.next = self.place;
        self.left = self.range - self.bone_at;
    }
}

/// `collide`: the plane that the foot stands on.
#[derive(Clone, Copy, Debug)]
pub struct Choice {
    /// Of toe, heel and side
    pub planes: [Plane; 3],
    pub places: [Vec3; 3],
    pub hit: [u32; 3],
    /// [`Rays::length`]
    pub length: f32,
    /// Answer
    pub point: u32,
    /// Answer
    pub plane: Plane,
    /// Answer
    pub collided: u32,
}

impl Default for Choice {
    fn default() -> Choice {
        let plane = Plane::new(Vec3::ZERO, 0.0);
        Choice { planes: [plane; 3], places: [Vec3::ZERO; 3], hit: [0; 3], length: 0.0, point: 0, plane, collided: 0 }
    }
}

impl Choice {
    pub fn decide(&mut self) {
        let [toe, heel, side] = self.places;
        (self.point, self.plane, self.collided) = (TOE, self.planes[0], self.hit[0]);
        let near = |i: usize, place: Vec3| self.hit[0] != 0 && self.hit[i] != 0 && place.sub(toe).magnitude() < self.length;
        if near(1, heel) && near(2, side) {
            let mut plane = plane_of(self.places);
            if plane.n.dot(self.planes[0].n) < 0.0 {
                plane = Plane::new(plane.n.neg(), -plane.d);
            }
            self.plane = plane;
            return;
        }
        let mut height = if self.hit[0] != 0 { toe.y } else { -f32::MAX };
        for i in [1, 2] {
            if self.hit[i] != 0 && self.places[i].y > height {
                height = self.places[i].y;
                (self.point, self.plane, self.collided) = (i as u32, self.planes[i], 1);
            }
        }
    }
}

//! The grass that bends around characters, shots, explosions and anomalies. Port of the grass
//! benders of `src/xrEngine/IGame_Persistent.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.


use crate::engine_device::data;
use crate::graphics::{painter::random, renderer, settings::ps_ssfx_grass_interactive};
use crate::math::crt::{cosf, sinf};
use crate::math::{vec3::Vec3, Vec4};
use crate::rules::ffi::exports;
use crate::weather::Curve;

const PLACES: usize = 16;

// `GrassBenders_Anim`
const EXPLOSION: i8 = 0;
const DEFAULT: i8 = 1;
const WAVY: i8 = 2;
const SUCK: i8 = 3;
const BLOW: i8 = 4;
const PULSE: i8 = 5;

const DOWN: Vec3 = Vec3::new(0.0, -99.0, 0.0);

/// A vector anywhere in memory: the engine's vectors need no alignment, so there is no gap before them.
#[repr(C, packed)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loose(pub Vec3);

/// Place 0 is the camera's.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grass {
    /// The place that was given away last
    pub last: u8,
    pub kind: [i8; PLACES],
    /// Whose place it is, 0 is nobody's
    pub object: [u16; PLACES],
    pub at: [Loose; PLACES],
    pub direction: [Loose; PLACES],
    pub radius: [f32; PLACES],
    pub radius_now: [f32; PLACES],
    pub strength: [f32; PLACES],
    /// What the strength goes to
    pub strength_goal: [f32; PLACES],
    pub time: [f32; PLACES],
    pub fade: [f32; PLACES],
    pub speed: [f32; PLACES],
}

/// Who bends the grass where and how
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Bend {
    pub at: Vec3,
    pub direction: Vec3,
    pub fade: f32,
    pub speed: f32,
    pub strength: f32,
    pub radius: f32,
    pub object: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Scene {
    pub camera: Vec3,
    /// How many places may be used, up to 15. A setting of the console, which has only floats there.
    pub places: f32,
    /// How far the grass bends, squared
    pub distance: f32,
    pub frame: u32,
}

impl Scene {
    /// Places 1 to `places`
    fn places(&self) -> impl Iterator<Item = usize> + use<> {
        let end = self.places + 1.0;
        (1..PLACES).take_while(move |&i| (i as f32) < end)
    }

    fn off(&self) -> bool {
        self.places < 1.0
    }

    fn far(&self, at: Vec3) -> bool {
        at.distance_to_xz_sqr(self.camera) > self.distance
    }
}

/// `std::min` and `std::max` with their first argument for NaN
fn min(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}
fn max(a: f32, b: f32) -> f32 {
    if a < b { b } else { a }
}

/// `clampr`
fn clamp(v: f32, low: f32, high: f32) -> f32 {
    if v < low {
        low
    } else if v > high {
        high
    } else {
        v
    }
}

/// `GrassBenderToValue`: moves `now` towards `goal`, more slowly near it.
fn towards(now: f32, goal: f32, speed: f32, dt: f32) -> f32 {
    let off = (now - goal).abs();
    let step = dt * speed * min(0.5, off);
    if off - step <= 0.0 {
        goal + 0.0
    } else if now < goal {
        now + step
    } else {
        now + -step
    }
}

impl Grass {
    /// `GrassBendersSet`
    fn set(&mut self, i: usize, b: &Bend, kind: i8, anew: bool) {
        self.kind[i] = kind;
        self.at[i] = Loose(b.at);
        self.object[i] = b.object as u16;
        self.radius[i] = b.radius;
        self.strength[i] = b.strength;
        self.fade[i] = b.fade;
        self.speed[i] = b.speed;
        self.direction[i] = Loose(b.direction);
        if anew {
            self.radius_now[i] = 0.01;
            self.time[i] = 0.0;
        }
    }

    /// `GrassBendersReset`
    fn reset(&mut self, i: usize) {
        let none = Bend { at: Vec3::ZERO, direction: DOWN, fade: 0.0, speed: 0.0, strength: 0.0, radius: 0.0, object: 0 };
        self.set(i, &none, DEFAULT, true);
        self.strength_goal[i] = 0.0;
    }

    /// `GrassBendersRemoveByIndex`
    pub fn remove(&mut self, place: &mut u8) {
        if *place != 0 {
            if (*place as usize) < PLACES {
                self.reset(*place as usize);
            }
            *place = 0;
        }
    }

    /// `GrassBendersRemoveById`
    pub fn remove_object(&mut self, object: u16, scene: &Scene) {
        for i in scene.places() {
            if self.object[i] == object {
                self.reset(i);
            }
        }
    }

    /// `GrassBendersUpdate`: a character or an anomaly at `at`, whose `place` is 0 if it has none. The
    /// next check is in frame `next`. `random` gives 10 to 34 frames, `visible` tells whether the
    /// camera sees a sphere of a radius there.
    pub fn update(
        &mut self,
        who: &Bend,
        check_distance: bool,
        place: &mut u8,
        next: &mut u32,
        scene: &Scene,
        mut random: impl FnMut() -> i32,
        visible: impl FnOnce(f32) -> bool,
    ) {
        if scene.off() {
            return;
        }
        // Explosions take places from others.
        let i = *place as usize;
        if i != 0 {
            if self.object.get(i) != Some(&(who.object as u16)) {
                *place = 0;
                *next = scene.frame.wrapping_add(random() as u32);
            } else {
                self.at[i] = Loose(who.at);
            }
        }
        if scene.frame < *next {
            return;
        }
        *next = scene.frame.wrapping_add(random() as u32);
        if check_distance && scene.far(who.at) {
            return self.remove(place);
        }
        let i = *place as usize;
        if !visible(if i == 0 { 1.0 } else { max(1.0, self.radius_now[i] + 0.5) }) {
            return self.remove(place);
        }
        if i != 0 {
            *next = next.wrapping_add(60);
            self.at[i] = Loose(who.at);
            return;
        }
        let new = self.last.wrapping_add(1);
        if self.object.get(new as usize) == Some(&0) {
            let i = new as usize;
            *place = new;
            self.set(i, &Bend { direction: DOWN, fade: 0.0, speed: 0.0, strength: 0.0, ..*who }, DEFAULT, true);
            self.strength_goal[i] = who.strength;
            self.radius_now[i] = who.radius;
        }
        self.last = if (new as f32) < scene.places { new } else { 0 };
    }

    /// `GrassBendersAddExplosion`: in the first place that no other explosion has
    pub fn explosion(&mut self, b: &Bend, scene: &Scene) {
        if scene.off() {
            return;
        }
        if let Some(i) = scene.places().find(|&i| self.kind[i] != EXPLOSION) {
            // Another number than the object has when it only stands there
            self.set(i, &Bend { object: b.object.wrapping_add(99), ..*b }, EXPLOSION, true);
            self.strength_goal[i] = b.strength;
        }
    }

    /// `GrassBendersAddShot`: bends the grass at the shooter's place more, or takes the first free one
    pub fn shot(&mut self, b: &Bend, scene: &Scene) {
        if scene.off() || b.strength <= 0.0 || scene.far(b.at) {
            return;
        }
        if let Some(i) = scene.places().find(|&i| self.object[i] == b.object as u16) {
            self.set(i, &Bend { strength: self.strength[i], ..*b }, EXPLOSION, false);
            self.strength_goal[i] += b.strength;
        } else if let Some(i) = scene.places().find(|&i| self.radius[i] == 0.0) {
            self.set(i, &Bend { strength: 0.001, ..*b }, EXPLOSION, true);
            self.strength_goal[i] = b.strength;
        }
    }

    /// `GrassBendersUpdateAnimations`. `noise` is the noise at a time, which goes on with each call.
    pub fn animate(&mut self, dt: f32, scene: &Scene, mut noise: impl FnMut(f32) -> f32) {
        for i in scene.places().filter(|&i| self.object[i] != 0).collect::<Vec<_>>() {
            let (speed, goal) = (self.speed[i], self.strength_goal[i]);
            let (time, strength) = (&mut self.time[i], &mut self.strength[i]);
            match self.kind[i] {
                EXPLOSION => {
                    *time += dt * speed;
                    self.radius_now[i] = self.radius[i] * min(1.0, *time);
                    let goal = min(1.0, goal);
                    self.strength_goal[i] = goal;
                    let off = max(0.1, (*strength - goal).abs());
                    if goal <= *strength {
                        *strength -= dt * self.fade[i] * off;
                    } else {
                        *strength += dt * speed * off;
                        if *strength >= goal {
                            self.strength_goal[i] = 0.0;
                        }
                    }
                    if *strength < 0.0 {
                        self.reset(i);
                    }
                }
                WAVY => {
                    *time += dt * 1.5 * speed;
                    let curve = sinf(*time);
                    *strength = curve * cosf(curve * 1.4) * 1.8 * goal;
                }
                SUCK => {
                    *time += dt * speed;
                    *strength = -clamp(noise(*time) + 0.5, 0.0, 1.0) * goal;
                }
                BLOW => {
                    *time += dt * 1.2 * speed;
                    *strength = clamp(noise(*time) + 1.0, 0.0, 2.0) * 0.25 * goal;
                }
                PULSE => {
                    *time += dt * speed;
                    self.radius_now[i] = self.radius[i] * min(1.0, *time);
                    if self.radius_now[i] >= self.radius[i] {
                        *strength = towards(*strength, 0.0, speed * 0.6, dt);
                    }
                    if *strength <= 0.0 {
                        *strength = goal;
                        self.radius_now[i] = 0.0;
                        *time = 0.0;
                    }
                }
                DEFAULT => *strength = towards(*strength, goal, 2.0, dt),
                _ => {}
            }
        }
    }
}

// ---- the grass of the game ----------------------------------------------------------------------

/// Everything that bends grass now, and where it was bent in the picture before
pub struct Bent {
    pub now: Grass,
    /// As it is in this picture: the game goes on with `now` while the picture is drawn.
    pub drawn: Grass,
    pub places_before: [Vec4; PLACES],
    pub directions_before: [Vec4; PLACES],
    noise: Option<Curve>,
}

static mut BENT: Bent = Bent {
    // SAFETY: numbers
    now: unsafe { core::mem::zeroed() },
    // SAFETY: numbers
    drawn: unsafe { core::mem::zeroed() },
    places_before: [Vec4::new(0.0, 0.0, 0.0, 0.0); PLACES],
    directions_before: [Vec4::new(0.0, 0.0, 0.0, 0.0); PLACES],
    noise: None,
};

/// As in C++, the main thread writes it, and who draws reads it meanwhile. No reference to it may be kept.
pub fn game() -> *mut Bent {
    &raw mut BENT
}

fn scene() -> Scene {
    // SAFETY: the engine's data stay where they are.
    let (camera, frame) = unsafe { ((*data()).numbers.position, (*data()).frame) };
    let [_, places, distance, _] = ps_ssfx_grass_interactive.get();
    Scene { camera, places, distance, frame }
}

/// In each frame of a level
fn move_on() {
    // SAFETY: only here and in what follows, on the main thread
    let (bent, dt) = unsafe { (&mut *game(), (*data()).time.delta) };
    let noise = bent.noise.get_or_insert_with(|| Curve::new(random().rand_i_range(0, 0xffff), 2, 0.66666));
    bent.now.animate(dt, &scene(), |time| noise.go_on(time));
}

// For src/xrEngine/xr_rs_grass.h. All of it on the main thread
exports! {
    fn xr_rs_grass() -> *mut Grass { &raw mut (*game()).now }
    fn xr_rs_grass_frame() { move_on() }
    /// `GrassBendersUpdate`. `place` and `next` belong to who walks there, and are 0 at first.
    fn xr_rs_grass_follow(object: u16, place: &mut u8, next: &mut u32, at: &Vec3, radius: f32, strength: f32, check_distance: bool) {
        let who = Bend { at: *at, direction: Vec3::ZERO, fade: 0.0, speed: 0.0, strength, radius, object: object.into() };
        (*xr_rs_grass()).update(&who, check_distance, place, next, &scene(), || random().rand_i_range(10, 35), |r| renderer::camera_sees(*at, r));
    }
    fn xr_rs_grass_blast(object: u16, at: &Vec3, direction: &Vec3, fade: f32, speed: f32, strength: f32, radius: f32) {
        (*xr_rs_grass()).explosion(&Bend { at: *at, direction: *direction, fade, speed, strength, radius, object: object.into() }, &scene());
    }
    fn xr_rs_grass_shot(object: u16, at: &Vec3, direction: &Vec3, fade: f32, speed: f32, strength: f32, radius: f32) {
        (*xr_rs_grass()).shot(&Bend { at: *at, direction: *direction, fade, speed, strength, radius, object: object.into() }, &scene());
    }
    fn xr_rs_grass_leave(object: u16) { (*xr_rs_grass()).remove_object(object, &scene()) }
}

/// `Fvector4`, anywhere in memory
type Four = [[u8; 4]; 4];

fn four(v: Vec3, w: f32) -> Four {
    [v.x, v.y, v.z, w].map(f32::to_ne_bytes)
}

/// Writes what the shaders of grass and trees are told, for the first `count` places: where they are and how far they reach,
/// and from 16 on which way and how strongly they bend. Then the same as it was in the last frame.
///
/// # Safety
/// `now` and `before` are null, or have room for 32 vectors, which are only written.
pub unsafe fn for_shader(
    bent: *const Bent,
    player: Option<&Loose>,
    count: u32,
    now: *mut Four,
    before: *mut Four,
) {
    let (g, at_before, direction_before) = unsafe { (&(*bent).drawn, (&raw const (*bent).places_before).cast::<Four>(), (&raw const (*bent).directions_before).cast::<Four>()) };
    let count = (count as usize).min(PLACES);
    let put = |to: *mut Four, i: usize, first: Four, second: Four| unsafe {
        to.add(i).write(first);
        to.add(PLACES + i).write(second);
    };
    if !now.is_null() && count != 0 {
        put(now, 0, player.map_or(four(Vec3::ZERO, 0.0), |p| four(p.0, -1.0)), four(DOWN, 1.0));
        for i in 1..count {
            put(now, i, four(g.at[i].0, g.radius_now[i]), four(g.direction[i].0, g.strength[i]));
        }
    }
    if !before.is_null() {
        for i in 0..count {
            unsafe { put(before, i, at_before.add(i).read(), direction_before.add(i).read()) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grass() -> Grass {
        let mut g: Grass = unsafe { core::mem::zeroed() };
        (0..PLACES).for_each(|i| g.reset(i));
        g
    }

    const SCENE: Scene = Scene { camera: Vec3::ZERO, places: 3.0, distance: 100.0, frame: 50 };

    fn bend(object: u32) -> Bend {
        Bend { at: Vec3::new(1.0, 0.0, 1.0), direction: DOWN, fade: 1.0, speed: 2.0, strength: 0.5, radius: 4.0, object }
    }

    #[test]
    fn a_character_gets_and_loses_a_place() {
        let mut g = grass();
        let (mut place, mut next) = (0, 0);
        g.update(&bend(7), true, &mut place, &mut next, &SCENE, || 20, |_| true);
        assert_eq!((place, next, g.object[1], g.strength_goal[1]), (1, 70, 7, 0.5));
        g.animate(0.1, &SCENE, |_| 0.0);
        assert!(g.strength[1] > 0.0);
        g.update(&bend(7), true, &mut place, &mut next, &Scene { frame: 71, ..SCENE }, || 20, |_| false);
        assert_eq!((place, g.object[1]), (0, 0));
    }

    #[test]
    fn explosions_and_shots() {
        let mut g = grass();
        g.shot(&bend(5), &SCENE);
        g.explosion(&bend(5), &SCENE);
        assert_eq!((g.object[1], g.object[2]), (5, 104));
        g.shot(&bend(5), &SCENE);
        assert_eq!((g.strength_goal[1], g.object[3]), (1.0, 0));
        (0..200).for_each(|_| g.animate(0.05, &SCENE, |_| 0.0));
        assert_eq!((g.object[1], g.object[2]), (0, 0));
        g.explosion(&bend(9), &Scene { places: 0.0, ..SCENE });
        assert_eq!(g.object[1], 0);
    }
}

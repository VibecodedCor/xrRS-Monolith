//! What the sound manager works out for all sounds together, ported from
//! `SoundRender_Core.cpp`, `_Core_Processor.cpp`, `_Core_StartStop.cpp`, `_CoreA.cpp` and
//! `_TargetA.cpp`.

use super::emitter::smooth_velocity;
use crate::cdb::{ray_tri, Hit, Tri, Vec3};

const EPS: f32 = 0.00001;
const EPS_S: f32 = 0.0000001;
const EPS_L: f32 = 0.001;

fn clamp(v: f32, low: f32, high: f32) -> f32 {
    if v < low {
        low
    } else if v > high {
        high
    } else {
        v
    }
}

// ---- voices ------------------------------------------------------------------------------

/// The voice with the lowest priority, the first one if there are several (`i_start`).
pub fn lowest_voice(priorities: impl Iterator<Item = f32>) -> Option<usize> {
    let mut best = None;
    let mut lowest = f32::MAX;
    for (i, p) in priorities.enumerate() {
        if p < lowest {
            best = Some(i);
            lowest = p;
        }
    }
    best
}

/// Whether a sound of this priority would get a voice (`i_allow_play`).
pub fn can_get_voice(mut priorities: impl Iterator<Item = f32>, priority: f32) -> bool {
    priorities.any(|p| p < priority)
}

/// What a voice was last told, and what decides whether it has to be told something new.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Voice {
    pub gain: f32,
    pub pitch: f32,
}

impl Voice {
    /// New gain for OpenAL, if it changed enough to matter.
    pub fn set_volume(&mut self, volume: f32) -> bool {
        let gain = clamp(volume, EPS_S, 1.0);
        let changed = !((gain - self.gain).abs() < 0.01);
        if changed {
            self.gain = gain;
        }
        changed
    }

    /// New pitch for OpenAL, if it changed.
    pub fn set_pitch(&mut self, freq: f32, speed_of_sound: f32) -> bool {
        let pitch = clamp(freq, EPS_L, 2.0) * speed_of_sound;
        let changed = !((self.pitch - pitch).abs() < EPS);
        if changed {
            self.pitch = pitch;
        }
        changed
    }

    /// When a sound that is not looped ends at the current pitch.
    pub fn time_to_stop(&self, now: f32, started: f32, length_sec: f32) -> f32 {
        now + ((length_sec - (now - started)) / self.pitch)
    }
}

// ---- occlusion ---------------------------------------------------------------------------

/// Ray casts into the level, answered by the engine.
pub trait Level {
    /// The nearest triangle of the level's own geometry; `None` also if there is none loaded.
    fn nearest(&mut self, start: Vec3, dir: Vec3, range: f32) -> Option<[Vec3; 3]>;
    /// All sound walls (`.som` file) on the way. The `dummy` of each is the part of the sound that
    /// gets through, as the bits of a float.
    fn walls(&mut self, start: Vec3, dir: Vec3, range: f32) -> &[Hit];
}

fn through_walls(volume: f32, walls: &[Hit]) -> f32 {
    walls.iter().fold(volume, |v, wall| v * f32::from_bits(wall.dummy))
}

fn ray_to(start: Vec3, end: Vec3) -> (Vec3, f32) {
    let way = end.sub(start);
    let range = way.square_magnitude().sqrt();
    (Vec3::new(way.x / range, way.y / range, way.z / range), range)
}

/// `get_occlusion`: how much of a sound at `position` gets to the listener. `jitter` is a random
/// direction, so that a sound at a corner fades instead of switching. `cached` is the triangle
/// that was in the way last time and is tried first.
#[allow(clippy::too_many_arguments)]
pub fn occlusion(
    listener: Vec3,
    position: Vec3,
    jitter: Vec3,
    radius: f32,
    scale: f32,
    has_geometry: bool,
    cached: &mut [Vec3; 3],
    level: &mut dyn Level,
) -> f32 {
    let (dir, range) = ray_to(listener, jitter.mul(radius).add(position));
    let mut volume = 1.0;
    if has_geometry {
        let [a, b, c] = &*cached;
        if ray_tri(listener, dir, [a, b, c], true).is_some_and(|hit| hit.range > 0.0 && hit.range < range) {
            volume = scale;
        } else if let Some(tri) = level.nearest(listener, dir, range) {
            *cached = tri;
            volume = scale;
        }
    }
    through_walls(volume, level.walls(listener, dir, range))
}

/// `get_occlusion_to`: the same for the ears of the game's AI, sound walls only.
pub fn occlusion_to(ear: Vec3, position: Vec3, jitter: Vec3, dispersion: f32, level: &mut dyn Level) -> f32 {
    let (dir, range) = ray_to(ear, jitter.mul(dispersion).add(position));
    through_walls(1.0, level.walls(ear, dir, range))
}

// ---- reverb ------------------------------------------------------------------------------

/// How far the reverb moves to its new setting in one frame: 95% of the way in `change_time`
/// seconds.
pub fn reverb_blend(dt: f32, change_time: f32) -> f32 {
    /// `std::log(1.0f - 0.95f)`
    const LOG: f32 = f32::from_bits(0xc03f_ba13);
    clamp(1.0 - (LOG * dt / change_time).exp(), 0.0, 1.0)
}

/// Which side of a triangle of `level.snd_env` faces a listener who looks straight down on it.
/// The two sides belong to different environments.
pub fn sees_front(verts: [Vec3; 3]) -> bool {
    let normal = verts[1].sub(verts[0]).cross(verts[2].sub(verts[1]));
    let m = normal.square_magnitude();
    let normal = if m > f32::MIN_POSITIVE { normal.mul((1.0 / m).sqrt()) } else { normal };
    Vec3::new(0.0, -1.0, 0.0).dot(normal) < 0.0
}

/// Environment of the side of a triangle: front in the low half of `dummy`, back in the high one.
pub fn environment_of(verts: [Vec3; 3], dummy: u32) -> u16 {
    if sees_front(verts) {
        dummy as u16
    } else {
        (dummy >> 16) as u16
    }
}

/// `level.snd_env` numbers its environments by its own list of names. Changes that to numbers of
/// the library. False if a triangle names an environment that is not in the list.
pub fn renumber_environments(tris: &mut [Tri], ids: &[u16]) -> bool {
    tris.iter_mut().all(|t| {
        let new = |id: u32| ids.get(id as usize).map(|&id| id as u32);
        let (Some(front), Some(back)) = (new(t.dummy & 0xffff), new(t.dummy >> 16)) else { return false };
        t.dummy = back << 16 | front;
        true
    })
}

/// One wall of a `.som` file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wall {
    pub verts: [Vec3; 3],
    pub two_sided: bool,
    /// The part of the sound that gets through, as the bits of a float.
    pub lets_through: u32,
}

/// Size of a wall in the file.
pub const WALL_BYTES: usize = 44;

/// The walls in chunk 1 of a `.som` file. Without the last one if it is cut off.
pub fn read_walls(data: &[u8]) -> impl Iterator<Item = Wall> + '_ {
    data.chunks_exact(WALL_BYTES).map(|w| {
        let int = |i: usize| u32::from_le_bytes([w[i * 4], w[i * 4 + 1], w[i * 4 + 2], w[i * 4 + 3]]);
        let vec = |i: usize| Vec3::new(f32::from_bits(int(i)), f32::from_bits(int(i + 1)), f32::from_bits(int(i + 2)));
        Wall { verts: [vec(0), vec(3), vec(6)], two_sided: int(9) != 0, lets_through: int(10) }
    })
}

// ---- listener ----------------------------------------------------------------------------

/// `CSoundRender_CoreA::SListener`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Listener {
    pub position: Vec3,
    pub prev_velocity: Vec3,
    pub cur_velocity: Vec3,
    pub acc_velocity: Vec3,
    pub orientation: [Vec3; 2],
}

impl Listener {
    /// `update_listener`. True if the listener moved, so that the reverb has to be looked up again.
    pub fn update(&mut self, position: Vec3, dir: Vec3, up: Vec3, dt: f32, power: f32, alpha: f32) -> bool {
        self.cur_velocity = position.sub(self.position);
        self.acc_velocity = smooth_velocity(self.cur_velocity, self.acc_velocity, power, alpha, dt);
        self.prev_velocity = self.acc_velocity;

        let moved = !self.position.similar(position, EPS_L);
        if moved {
            self.position = position;
        }
        // OpenAL's z axis points the other way.
        self.orientation = [Vec3::new(dir.x, dir.y, -dir.z), Vec3::new(up.x, up.y, -up.z)];
        moved
    }
}

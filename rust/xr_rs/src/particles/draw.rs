//! Port of the drawing half of `src/Layers/xrRender/ParticleEffect.cpp`, up to the point where the
//! graphics card takes over: every particle becomes the four corners of a small picture, a sprite.
//! The interface for C++ is in [`draw_ffi`](super::draw_ffi).
//!
//! This runs for every particle in every frame, so it works on whole vectors ([`F4`]). Every step
//! rounds like the one in C++, in the same order.

use super::def::{effect_flags as df, EffectDef};
use super::run::run_flags as rf;
use super::simd::{turn, word, F4};
use super::{v3, Matrix, Particle, Vec3, EPS_S};
use std::arch::x86_64::*;
use std::cell::OnceCell;

/// `FVF::LIT`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub pos: Vec3,
    pub color: u32,
    pub u: f32,
    pub v: f32,
}

const _: () = assert!(size_of::<Vertex>() == 24);

/// What drawing an effect depends on, besides its particles.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Draw {
    /// `CPEDef::m_Flags`
    pub flags: u32,
    /// `CParticleEffect::m_RT_Flags`
    pub run_flags: u32,
    /// `SFrame::m_fTexSize`: how much of the texture one picture of an animation takes.
    pub frame_size: [f32; 2],
    /// `SFrame::m_iFrameDimX`
    pub frames_per_row: i32,
    pub velocity_scale: Vec3,
    /// `CPEDef::m_APDefaultRotation`: for particles that do not move.
    pub path_rotation: Vec3,
    pub xform: Matrix,
    pub camera_position: Vec3,
    pub camera_direction: Vec3,
    pub camera_top: Vec3,
    pub camera_right: Vec3,
    pub fog_distance: f32,
    /// `Device.fTimeDelta`
    pub time_delta: f32,
    /// Not 0 when these particles were already drawn in this frame, so that they stay where they were.
    pub redraw: u32,
    /// Not 0 to multiply the colours by `tint`: red, green, blue and alpha.
    pub tinted: u32,
    pub tint: [f32; 4],
}

/// What drawing an effect depends on besides its particles and what its definition says.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Scene {
    /// `CParticleEffect::m_RT_Flags`
    pub run_flags: u32,
    pub xform: Matrix,
    pub camera_position: Vec3,
    pub camera_direction: Vec3,
    pub camera_top: Vec3,
    pub camera_right: Vec3,
    pub fog_distance: f32,
    /// See [`Draw`] for these.
    pub time_delta: f32,
    pub redraw: u32,
    pub tinted: u32,
    pub tint: [f32; 4],
}

/// The four corners of a sprite: `[Vertex; 4]` in pieces that the processor writes at once.
pub type Sprite = [__m128; 6];

const _: () = assert!(size_of::<Sprite>() == size_of::<[Vertex; 4]>());

/// How drawing moves a particle towards the simulated one, so that it glides between two steps.
#[derive(Clone, Copy)]
enum Smooth {
    /// Not at all: it was drawn in this frame already.
    Stay,
    /// All the way.
    Jump,
    /// `inertion`: this much of the old value, the rest of the new one.
    Keep(f32),
}

type Axes = (F4, F4);

/// `setHP`: the direction for a heading and a pitch.
fn direction(h: f32, p: f32) -> Vec3 {
    v3(-p.cos() * h.sin(), p.sin(), p.cos() * h.cos())
}

/// The axes `k` and `i` of `setXYZ`.
fn rotated_axes(angles: Vec3) -> (Vec3, Vec3) {
    let (sh, ch) = (angles.y.sin(), angles.y.cos());
    let (sp, cp) = (angles.x.sin(), angles.x.cos());
    let (sb, cb) = (angles.z.sin(), angles.z.cos());
    (v3(-cp * sh, sp, cp * ch), v3(ch * cb - sp * (sh * sb), -cp * sb, sp * (ch * sb) + sh * cb))
}

/// `CalculateTC`: where the pictures of an animation are in the texture.
struct Pictures {
    size: [f32; 2],
    per_row: i32,
    /// The last one asked for and its left, top, right and bottom.
    last: (u32, [f32; 4]),
}

impl Pictures {
    #[inline(always)]
    fn get(&mut self, m: &Particle) -> [f32; 4] {
        // the same as the C++'s floor of the frame divided by 255.0
        let frame = m.frame as u32 / 255;
        if self.last.0 != frame {
            // The C++ stops at a row of no pictures.
            // Dividing floats is quicker, and exact enough: the frame is below 258.
            let row = if self.per_row != 0 { (frame as f32 / self.per_row as f32) as i32 as f32 } else { 0.0 };
            let column = if self.per_row != 0 { frame as f32 - row * self.per_row as f32 } else { 0.0 };
            let [w, h] = self.size;
            let (left, top) = (column * w, row * h);
            self.last = (frame, [left, top, left + w, top + h]);
        }
        self.last.1
    }
}

impl Draw {
    pub fn new(def: &EffectDef, scene: &Scene) -> Draw {
        Draw {
            flags: def.flags,
            run_flags: scene.run_flags,
            frame_size: def.frame.tex_size,
            frames_per_row: def.frame.dim_x,
            velocity_scale: def.velocity_scale,
            path_rotation: def.path_rotation,
            xform: scene.xform,
            camera_position: scene.camera_position,
            camera_direction: scene.camera_direction,
            camera_top: scene.camera_top,
            camera_right: scene.camera_right,
            fog_distance: scene.fog_distance,
            time_delta: scene.time_delta,
            redraw: scene.redraw,
            tinted: scene.tinted,
            tint: scene.tint,
        }
    }

    fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    fn smoothing(&self) -> Smooth {
        if self.run_flags & rf::LIVE as u32 != 0 {
            Smooth::Jump
        } else if self.redraw == 0 {
            Smooth::Keep((1.0 - 10.0 * self.time_delta).clamp(0.0, 0.99))
        } else {
            Smooth::Stay
        }
    }

    /// `ParticleRenderStream`: smooths the particles and gives the four corners of each to `put`, in
    /// the order the index buffer for sprites expects.
    ///
    /// Returns how many particles that were. The first one beyond the fog ends it, and then the
    /// whole effect is not drawn.
    #[inline]
    pub fn fill(&self, particles: &mut [Particle], mut put: impl FnMut(Sprite)) -> usize {
        // the C++ starts with this number, and never rotates a particle that has it for an angle
        let mut angle = u32::MAX as f32;
        let (mut sin, mut cos) = (F4::all(0.0), F4::all(0.0));

        let smoothing = self.smoothing();
        let fog = self.fog_distance * self.fog_distance;
        let camera = F4::vec(self.camera_position);
        let view = F4::vec(self.camera_direction);
        let to_camera = (F4::vec(self.camera_top), F4::vec(self.camera_right));
        let rows = self.xform.0.map(|[x, y, z, w]| F4::new(x, y, z, w));
        let moved = self.run_flags & rf::XFORM as u32 != 0;
        let place = |v: F4| if moved { turn(&rows, v) } else { v };
        let place_both = |(a, b)| (place(a), place(b));
        let (scaled, aligned) = (self.has(df::VELOCITY_SCALE), self.has(df::ALIGN_TO_PATH));
        let (on_world, on_face) = (self.has(df::WORLD_ALIGN), self.has(df::FACE_ALIGN));
        // turned around its path towards the camera
        let toward = |t: F4| {
            let r = t.cross(view);
            let length2 = r.length2();
            (t, if length2 > f32::MIN_POSITIVE { r * F4::inverse_sqrt(length2) } else { r })
        };
        // the same for all particles that do not move
        let (resting_placed, resting_turned) = (OnceCell::<Axes>::new(), OnceCell::<Axes>::new());
        let tint = if self.tinted != 0 { self.tint } else { [1.0; 4] };
        let tint = F4::new(tint[0], tint[1], tint[2], tint[3]);
        let framed = self.has(df::FRAMED);
        let mut pictures = Pictures { size: self.frame_size, per_row: self.frames_per_row, last: (u32::MAX, [0.0; 4]) };

        for (index, m) in particles.iter_mut().enumerate() {
            let (pos, vel, size) = match smoothing {
                Smooth::Stay => (F4::of::<{ word::POS_I }>(m), F4::of::<{ word::VEL_I }>(m), F4::of::<{ word::SIZE_I }>(m)),
                Smooth::Jump => {
                    m.rot_i = m.rot;
                    (F4::of::<{ word::POS }>(m), F4::of::<{ word::VEL }>(m), F4::of::<{ word::SIZE }>(m))
                }
                Smooth::Keep(keep) => {
                    m.rot_i = keep * m.rot_i + (1.0 - keep) * m.rot;
                    let (old, new) = (F4::all(keep), F4::all(1.0 - keep));
                    (
                        F4::of::<{ word::POS_I }>(m) * old + F4::of::<{ word::POS }>(m) * new,
                        F4::of::<{ word::VEL_I }>(m) * old + F4::of::<{ word::VEL }>(m) * new,
                        F4::of::<{ word::SIZE_I }>(m) * old + F4::of::<{ word::SIZE }>(m) * new,
                    )
                }
            };
            if !matches!(smoothing, Smooth::Stay) {
                pos.store::<{ word::POS_I }>(m);
                vel.store::<{ word::VEL_I }>(m);
                size.store::<{ word::SIZE_I }>(m);
            }

            let placed = turn(&rows, pos) + rows[3];
            if (camera - placed).length2() > fog {
                return index;
            }
            if angle != m.rot_i {
                angle = m.rot_i;
                (sin, cos) = (F4::all(angle.sin()), F4::all(angle.cos()));
            }

            let mut half_width = size.first() * 0.5;
            let mut half_height = size.yyyy().first() * 0.5;
            let speed = if scaled || aligned { vel.length2().sqrt() } else { 0.0 };
            if scaled {
                half_width += speed * self.velocity_scale.x;
                half_height += speed * self.velocity_scale.y;
            }

            // the directions of the height and of the width, before the particle's own rotation
            let (up, right) = if !aligned {
                to_camera
            } else if speed >= EPS_S {
                let along = vel / F4::all(speed);
                if on_face {
                    let steep = along.yyyy().first().abs() > 0.99;
                    let up = if steep { F4::new(0.0, 0.0, 1.0, 0.0) } else { F4::new(0.0, 1.0, 0.0, 0.0) };
                    let i = up.cross(along).normalize();
                    place_both((along.cross(i).normalize(), i))
                } else {
                    toward(place(along))
                }
            } else if on_world && speed < EPS_S {
                *resting_placed.get_or_init(|| {
                    let (k, i) = rotated_axes(self.path_rotation);
                    place_both((F4::vec(k), F4::vec(i)))
                })
            } else {
                // or NaN
                *resting_turned.get_or_init(|| {
                    toward(place(F4::vec(direction(-self.path_rotation.y, -self.path_rotation.x))))
                })
            };
            let to_right = (up * sin + right * cos) * F4::all(half_width);
            let to_top = (up * cos - right * sin) * F4::all(half_height);
            let (a, b) = (to_top - to_right, to_top + to_right);
            let center = if moved { placed } else { pos };

            let color = (F4::of::<{ word::COLOR }>(m) * tint).color();
            let [left, top, right, bottom] = if framed { pictures.get(m) } else { [0.0, 0.0, 1.0, 1.0] };
            let corner = |pos: F4| (pos + center).with(color);
            let zero = F4::all(0.0);
            put(sprite(
                [corner(zero - b), corner(a), corner(zero - a), corner(b)],
                F4::new(left, bottom, left, top).0,
                F4::new(right, bottom, right, top).0,
            ));
        }
        particles.len()
    }
}

/// Puts the corners, each a position and a colour, and their places in the texture, two for the left
/// and two for the right, in the order of [`Vertex`].
#[inline(always)]
fn sprite([a, b, c, d]: [__m128; 4], left: __m128, right: __m128) -> Sprite {
    #[allow(unused_unsafe)]
    unsafe {
        [
            a,
            _mm_movelh_ps(left, b),
            _mm_shuffle_ps::<0b11_10_11_10>(b, left),
            c,
            _mm_movelh_ps(right, d),
            _mm_shuffle_ps::<0b11_10_11_10>(d, right),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw() -> Draw {
        Draw {
            flags: df::SPRITE,
            run_flags: 0,
            frame_size: [0.25, 0.5],
            frames_per_row: 4,
            velocity_scale: Vec3::default(),
            path_rotation: Vec3::default(),
            xform: Matrix::IDENTITY,
            camera_position: v3(0.0, 0.0, -10.0),
            camera_direction: v3(0.0, 0.0, 1.0),
            camera_top: v3(0.0, 1.0, 0.0),
            camera_right: v3(1.0, 0.0, 0.0),
            fog_distance: 100.0,
            time_delta: 0.1,
            redraw: 0,
            tinted: 0,
            tint: [1.0; 4],
        }
    }

    fn particle(x: f32) -> Particle {
        Particle {
            pos: v3(x, 0.0, 0.0),
            size: v3(2.0, 4.0, 0.0),
            color_r: 1.0,
            color_a: 1.0,
            ..Default::default()
        }
    }

    fn corners(d: &Draw, particles: &mut [Particle]) -> (usize, Vec<Vertex>) {
        let mut out = Vec::new();
        // SAFETY: both are 24 floats or bits of a colour
        let n = d.fill(particles, |v| out.extend(unsafe { std::mem::transmute::<Sprite, [Vertex; 4]>(v) }));
        (n, out)
    }

    #[test]
    fn faces_the_camera() {
        let (n, v) = corners(&draw(), &mut [particle(5.0)]);
        assert_eq!(n, 1);
        let at = |x, y, u, v| Vertex { pos: v3(x, y, 0.0), color: 0xffff_0000, u, v };
        assert_eq!(v, [at(4.0, -2.0, 0.0, 1.0), at(4.0, 2.0, 0.0, 0.0), at(6.0, -2.0, 1.0, 1.0), at(6.0, 2.0, 1.0, 0.0)]);
    }

    #[test]
    fn stops_at_the_fog() {
        let mut particles = [particle(0.0), particle(1000.0), particle(0.0)];
        let (n, v) = corners(&draw(), &mut particles);
        assert_eq!((n, v.len()), (1, 4));
        assert_eq!(particles[2].size_i, Vec3::default(), "not smoothed any more");
    }

    #[test]
    fn picks_the_picture_of_an_animation() {
        let mut m = particle(0.0);
        m.frame = 6 * 255;
        let mut d = draw();
        d.flags |= df::FRAMED;
        let v = corners(&d, &mut [m]).1;
        assert_eq!((v[1].u, v[1].v, v[2].u, v[2].v), (0.5, 0.5, 0.75, 1.0));
        d.frames_per_row = 0;
        corners(&d, &mut [m]);
    }

    #[test]
    fn every_picture_is_the_one_of_the_integer_division() {
        for per_row in [-300, -3, -1, 1, 2, 3, 7, 10, 16, 255, 256, 257, 258, 1 << 20, i32::MAX, i32::MIN] {
            let mut pictures = Pictures { size: [1.0, 1.0], per_row, last: (u32::MAX, [0.0; 4]) };
            for frame in 0..=u16::MAX {
                let n = crate::particles::i_floor(frame as f32 / 255.0);
                let [left, top, ..] = pictures.get(&Particle { frame, ..Default::default() });
                assert_eq!((left, top), ((n % per_row) as f32, (n / per_row) as f32), "{frame} of {per_row}");
            }
        }
    }

    #[test]
    fn a_second_drawing_does_not_smooth_again() {
        let mut d = draw();
        d.time_delta = 0.05;
        let mut m = [particle(8.0)];
        corners(&d, &mut m);
        assert_eq!(m[0].pos_i.x, 4.0);
        d.redraw = 1;
        corners(&d, &mut m);
        assert_eq!(m[0].pos_i.x, 4.0);
    }
}

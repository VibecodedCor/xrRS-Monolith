//! The numbers for the shaders of fog.

use crate::math::{crt, Box3, Matrix, Vec3, Vec4};

// ---- The slices -------------------------------------------------------------------------------------

/// `VS_INPUT_FLUIDSIM_STRUCT`: where on the slice, and which cell
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Vertex {
    pos: [f32; 3],
    tex: [f32; 3],
}

/// `InitSlice`: two triangles for each slice but the first and the last, without the cells at the edges
pub fn slices([w, h, depth]: [u32; 3]) -> Vec<Vertex> {
    let (w, h) = (w as f32, h as f32);
    let slice = |z: u32| {
        let corner = |x: f32, y: f32| Vertex { pos: [x * 2.0 / w - 1.0, -y * 2.0 / h + 1.0, 0.0], tex: [x, y, z as f32] };
        let c = [corner(1.0, 1.0), corner(w - 1.0, 1.0), corner(w - 1.0, h - 1.0), corner(1.0, h - 1.0)];
        [0, 1, 2, 0, 2, 3].map(|i| c[i])
    };
    (1..depth - 1).flat_map(slice).collect()
}

// ---- What stands and moves in the fog -----------------------------------------------------------------

/// `UnitClipPlanes`: the sides of a box from -0.5 to 0.5
const SIDES: [Vec4; 6] = [
    Vec4::new(-1.0, 0.0, 0.0, 0.5),
    Vec4::new(1.0, 0.0, 0.0, 0.5),
    Vec4::new(0.0, -1.0, 0.0, 0.5),
    Vec4::new(0.0, 1.0, 0.0, 0.5),
    Vec4::new(0.0, 0.0, -1.0, 0.5),
    Vec4::new(0.0, 0.0, 1.0, 0.5),
];

/// From the world to the cells of the grid, whose y goes down. `volume`: from the box of 1 around 0 to the world.
pub fn to_grid(volume: &Matrix, dim: Vec3) -> Matrix {
    let scale = Matrix::scale(Vec3::new(dim.x, -dim.y, dim.z));
    scale.mul(&Matrix::translate(Vec3::new(0.5, -0.5, 0.5))).mul(&volume.invert())
}
/// `RenderStaticOOBB` and `RenderDynamicOOBB`: the sides of a box, in the grid
pub fn sides(grid: &Matrix, place: &Matrix, size: Vec3) -> [Vec4; 6] {
    let to = grid.mul(place).invert().transpose();
    let size = [size.x, size.y, size.z];
    core::array::from_fn(|i| {
        let mut p = SIDES[i];
        p.w *= size[i / 2];
        let p = to.transform_4(p);
        let by = 1.0 / (p.x * p.x + p.y * p.y + p.z * p.z).sqrt();
        Vec4::new(p.x * by, p.y * by, p.z * by, p.w * by)
    })
}
/// `RenderPhysicsElement`: a speed in the units of the simulation. It is 6 times as large as it should be, to
/// see something of it.
pub fn speed(v: Vec3, step: f32) -> Vec4 {
    let by = 1.0 / step / (30.0 * 2.0) * 6.0;
    Vec4::new(v.x * by, v.y * by, v.z * by, 0.0 * by)
}
/// The box around a volume: its middle and half its size
pub fn bounds(volume: &Matrix) -> (Vec3, Vec3) {
    let b = Box3::new(Vec3::new(-0.5, -0.5, -0.5), Vec3::new(0.5, 0.5, 0.5)).xform(volume);
    (b.center(), b.half_size())
}

// ---- Where the fog comes from ---------------------------------------------------------------------------

/// `CEmitter`: a cloud that is added all the time, thinner towards its edge
#[derive(Clone, Copy)]
pub struct Emitter {
    /// In the cells of the grid
    pub position: Vec3,
    pub radius: f32,
    pub flow: Vec3,
    pub density: f32,
    pub draught: Option<Draught>,
    pub apply_density: bool,
    pub apply_flow: bool,
}
/// `m_DraughtParams`: how the flow comes and goes
#[derive(Clone, Copy)]
pub struct Draught {
    pub period: f32,
    pub phase: f32,
    pub amplitude: f32,
}
const PI: f32 = core::f32::consts::PI;

impl Emitter {
    /// `ApplyVelocity`
    pub fn flow_at(&self, time: f32) -> Vec3 {
        let Some(d) = self.draught else { return self.flow };
        let period = if d.period < 0.0001 { 0.0001 } else { d.period };
        self.flow.mul(1.0 + d.amplitude * crt::sinf((time + d.phase) * (2.0 * PI) / period))
    }
}

// ---- Drawing it -------------------------------------------------------------------------------------------

/// A lamp near the fog
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Lamp {
    position: Vec3,
    range: f32,
    color: Vec3,
}
/// `CalculateLighting`: the light of the sky, and that of the lamps
pub fn light(sky: Vec3, volume: &Matrix, lamps: &[Lamp]) -> Vec3 {
    lamps.iter().fold(sky, |sum, l| {
        let distance = l.position.distance_to(volume.c);
        let near = (1.0 - distance / (l.range + 0.00001)).clamp(0.0, 1.0);
        sum.add(l.color.mul(near * 2.0))
    })
}
/// `CalculateRenderTextureSize`: no more than a volume can cover, `largest` its longest side in cells
pub fn picture_size([width, height]: [u32; 2], largest: f32) -> [u32; 2] {
    let side = (3.0 * 3f64.sqrt() * f64::from(largest)) as u32;
    let aspect = width as f32 / height as f32;
    if width.max(height) <= side {
        [width, height]
    } else if height > width {
        [(aspect * side as f32) as u32, side]
    } else {
        [side, (1.0 / aspect * side as f32) as u32]
    }
}
/// `CreateHHGGTexture`: where to look between four cells, and how much of each, for a cubic b-spline
pub fn spline(samples: &mut [[f32; 4]]) {
    let last = samples.len() as i32 - 1;
    for (i, s) in samples.iter_mut().enumerate() {
        let a = i as f32 / last as f32;
        let w0 = 1.0 / 6.0 * (-(a * a * a) + (3.0 * a * a) - (3.0 * a) + 1.0);
        let w1 = 1.0 / 6.0 * ((3.0 * a * a * a) - (6.0 * a * a) + 4.0);
        let w2 = 1.0 / 6.0 * (-(3.0 * a * a * a) + (3.0 * a * a) + (3.0 * a) + 1.0);
        let w3 = 1.0 / 6.0 * a * a * a;
        *s = [-(1.0 + a - w1 / (w0 + w1)), 1.0 - a + w3 / (w2 + w3), 1.0 - (w0 + w1), w0 + w1];
    }
}

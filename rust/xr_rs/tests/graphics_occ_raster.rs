//! Tests for the software occlusion buffer (`graphics::occ_raster`).
//!
//! The plain tests always run. `golden_scenes` compares with hashes that came out of the C++.

use xr_rs::graphics::occ_raster::*;

type Tri = [[f32; 3]; 3];

/// SplitMix64: small, and the same everywhere, so the golden hashes stay valid.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u32) -> u32 {
        ((self.next() >> 32) * n as u64 >> 32) as u32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * ((self.next() >> 40) as f32 / (1u32 << 24) as f32)
    }
    fn bits(&mut self) -> f32 {
        f32::from_bits(self.next() as u32)
    }
}

struct Scene {
    adjacency: Vec<[u32; 3]>,
    draws: Vec<(u32, Tri)>,
    rects: Vec<[f32; 5]>,
}

const KINDS: u32 = 8;

/// A grid of triangles with true neighbours, its corners moved about at random.
fn mesh(r: &mut Rng) -> (Vec<[u32; 3]>, Vec<(u32, Tri)>) {
    let n = 2 + r.below(9);
    let size = r.range(10.0, 90.0);
    let (ox, oy) = (r.range(-20.0, 40.0), r.range(-20.0, 40.0));
    let cell = size / n as f32;
    let jitter = if r.below(3) == 0 { 0.0 } else { cell * 0.4 };
    let (z0, zx, zy) = (r.range(0.1, 0.9), r.range(-0.005, 0.005), r.range(-0.005, 0.005));
    let mut corners = Vec::new();
    for y in 0..=n {
        for x in 0..=n {
            let px = ox + x as f32 * cell + r.range(-jitter, jitter);
            let py = oy + y as f32 * cell + r.range(-jitter, jitter);
            corners.push([px, py, z0 + zx * px + zy * py]);
        }
    }
    let at = |x: u32, y: u32| corners[(y * (n + 1) + x) as usize];
    let tri = |x: i64, y: i64, k: i64| {
        let n = n as i64;
        if x < 0 || y < 0 || x >= n || y >= n { NO_NEIGHBOUR } else { ((y * n + x) * 2 + k) as u32 }
    };
    let (mut adjacency, mut draws) = (Vec::new(), Vec::new());
    for y in 0..n {
        for x in 0..n {
            let (i, j) = (x as i64, y as i64);
            adjacency.push([tri(i, j - 1, 1), tri(i, j, 1), tri(i - 1, j, 1)]);
            draws.push((tri(i, j, 0), [at(x, y), at(x + 1, y), at(x, y + 1)]));
            adjacency.push([tri(i + 1, j, 0), tri(i, j + 1, 0), tri(i, j, 0)]);
            draws.push((tri(i, j, 1), [at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)]));
        }
    }
    for i in (1..draws.len()).rev() {
        draws.swap(i, r.below(i as u32 + 1) as usize);
    }
    (adjacency, draws)
}

fn scene(seed: u64) -> Scene {
    let mut r = Rng(seed);
    let kind = (seed % KINDS as u64) as u32;
    let (adjacency, draws) = if kind == 7 {
        mesh(&mut r)
    } else {
        let count = 1 + r.below(40);
        let adjacency = (0..count)
            .map(|_| std::array::from_fn(|_| if r.below(2) == 0 { NO_NEIGHBOUR } else { r.below(count) }))
            .collect();
        let draws = (0..1 + r.below(60))
            .map(|_| {
                let (cx, cy) = (r.range(-5.0, 69.0), r.range(-5.0, 69.0));
                let t = std::array::from_fn(|_| match kind {
                    // Anywhere on the screen
                    0 => [r.range(0.0, 64.0), r.range(0.0, 64.0), r.range(0.0, 1.0)],
                    // Whole and half pixels: flat edges, equal heights, points
                    1 => [
                        r.below(140) as f32 * 0.5 - 3.0,
                        r.below(140) as f32 * 0.5 - 3.0,
                        r.below(9) as f32 / 8.0,
                    ],
                    // Small
                    2 => [cx + r.range(-2.0, 2.0), cy + r.range(-2.0, 2.0), r.range(0.3, 0.7)],
                    // Partly or fully off screen
                    3 => [r.range(-300.0, 300.0), r.range(-300.0, 300.0), r.range(-0.5, 1.5)],
                    // Huge, up to where the integer conversions overflow
                    4 => {
                        let s = 10f64.powi(r.below(22) as i32) as f32;
                        [r.range(-s, s), r.range(-s, s), r.range(-3.0, 3.0)]
                    }
                    // Any bit pattern at all: NaN, infinity, denormals
                    5 => std::array::from_fn(|_| if r.below(3) == 0 { r.bits() } else { r.range(-4.0, 70.0) }),
                    // Nearly flat, and depths so small they are denormal
                    _ => [
                        r.range(-2.0, 66.0),
                        cy + r.range(-1.0, 1.0) * 10f64.powi(-(r.below(8) as i32)) as f32,
                        r.range(-1.0, 1.0) * 10f64.powi(-(r.below(44) as i32)) as f32,
                    ],
                });
                (r.below(count), t)
            })
            .collect();
        (adjacency, draws)
    };
    let rects = (0..32)
        .map(|i| {
            if i < 4 {
                return std::array::from_fn(|_| r.bits());
            }
            let (x, y) = (r.range(-0.1, 1.0), r.range(-0.1, 1.0));
            [x, y, x + r.range(-0.02, 0.3), y + r.range(-0.02, 0.3), r.range(0.0, 1.0)]
        })
        .collect();
    Scene { adjacency, draws, rects }
}

/// Everything the rasterizer shows to the outside after one frame.
#[derive(PartialEq)]
struct Output {
    pixels: Vec<u32>,
    before: Vec<u32>,
    after: Vec<u32>,
    tests: Vec<bool>,
}

impl Output {
    fn hash(&self) -> u64 {
        let tests = self.tests.iter().map(|&t| t as u32);
        let words = self.pixels.iter().chain(&self.before).chain(&self.after).copied().chain(tests);
        words.fold(0xcbf2_9ce4_8422_2325, |h, w| (h ^ w as u64).wrapping_mul(0x0100_0000_01b3))
    }
}

fn dump(r: &OccRasterizer) -> Vec<u32> {
    let mut out = r.frame().to_vec();
    out.extend(r.depth().iter().map(|d| d.to_bits()));
    for level in 0..4 {
        out.extend(r.depth_level(level).unwrap().iter().map(|&d| d as u32));
    }
    out
}

fn run_rust(s: &Scene) -> Output {
    let mut r = OccRasterizer::new(s.adjacency.clone()).unwrap();
    r.clear();
    let pixels = s.draws.iter().map(|(id, t)| r.rasterize(*id, t).unwrap()).collect();
    let before = dump(&r);
    r.propagate();
    let after = dump(&r);
    let tests = s.rects.iter().map(|q| r.test(q[0], q[1], q[2], q[3], q[4])).collect();
    Output { pixels, before, after, tests }
}

/// Runs `f` with the SSE control word the engine sets on its threads
/// (`_initialize_cpu_thread`: denormals are zero), then puts the old one back.
#[cfg(target_arch = "x86_64")]
fn with_engine_fpu<T>(f: impl FnOnce() -> T) -> T {
    use std::arch::asm;
    let mut old = 0u32;
    unsafe { asm!("stmxcsr [{}]", in(reg) &mut old) };
    let new = old | 0x8040;
    unsafe { asm!("ldmxcsr [{}]", in(reg) &new) };
    let out = f();
    unsafe { asm!("ldmxcsr [{}]", in(reg) &old) };
    out
}

#[test]
fn an_occluder_hides_what_is_behind_it() {
    let mut r = OccRasterizer::new(vec![[1, NO_NEIGHBOUR, NO_NEIGHBOUR], [0, NO_NEIGHBOUR, NO_NEIGHBOUR]]).unwrap();
    r.clear();
    let (a, b, c, d) = ([8.0, 8.0, 0.5], [56.0, 8.0, 0.5], [8.0, 56.0, 0.5], [56.0, 56.0, 0.5]);
    assert!(r.rasterize(0, &[a, b, c]).unwrap() > 500);
    assert!(r.rasterize(1, &[b, d, c]).unwrap() > 500);
    r.propagate();
    assert!(!r.test(0.3, 0.3, 0.6, 0.6, 0.9), "behind the square");
    assert!(r.test(0.3, 0.3, 0.6, 0.6, 0.1), "in front of the square");
    assert!(r.test(0.3, 0.3, 0.99, 0.6, 0.9), "sticks out at the side");
}

#[test]
fn bad_input_is_declined() {
    assert!(OccRasterizer::new(vec![[0, 1, NO_NEIGHBOUR]]).is_none());
    assert!(OccRasterizer::new(vec![[EMPTY, 0, 0]]).is_none());
    let mut r = OccRasterizer::new(vec![[NO_NEIGHBOUR; 3]]).unwrap();
    assert_eq!(r.rasterize(1, &[[0.0; 3]; 3]), None);
    assert_eq!(r.rasterize(EMPTY, &[[0.0; 3]; 3]), None);
    assert!(r.depth_level(4).is_none());
}

#[test]
fn rounding_matches_floor_and_ceil_in_range() {
    let mut r = Rng(1);
    for _ in 0..1_000_000 {
        let x = r.bits();
        if x.abs() < 2147483648.0 && x.is_normal() {
            assert_eq!(i_floor(x), x.floor() as i32, "{x}");
            assert_eq!(i_ceil(x), x.ceil() as i32, "{x}");
        }
    }
    assert_eq!((i_floor(0.0), i_ceil(0.0)), (0, 0));
}

/// Printed by `golden_hashes_come_from_cpp`, that is, by the C++ code.
const GOLDEN: [(u64, u64); KINDS as usize] = [
    (0x119c058ab735fb26, 0x119c058ab735fb26),
    (0x6418c9a9cf114dc3, 0x6418c9a9cf114dc3),
    (0x33fa791e64bd5e9b, 0x33fa791e64bd5e9b),
    (0x517e892f5bcd5b4b, 0x517e892f5bcd5b4b),
    (0xd63177b97fd1ee20, 0xd63177b97fd1ee20),
    (0xaae1a86ed11827a9, 0x6b8e6a72f94d3c99),
    (0x0870c1c5fee078a9, 0x0870c1c5fee078a9),
    (0x761ab2de51414f06, 0x761ab2de51414f06),
];

/// Hashes over 200 scenes of each kind: (default float mode, the engine's float mode).
#[cfg(target_arch = "x86_64")]
fn golden(run: impl Fn(&Scene) -> Output) -> Vec<(u64, u64)> {
    let all = |kind: u64| {
        (0..200).fold(0u64, |h, i| h.rotate_left(5) ^ run(&scene(i * KINDS as u64 + kind)).hash())
    };
    (0..KINDS as u64).map(|k| (all(k), with_engine_fpu(|| all(k)))).collect()
}

#[test]
#[cfg(target_arch = "x86_64")]
fn golden_scenes() {
    let got = golden(run_rust);
    assert_eq!(got, GOLDEN, "\n{got:#x?}");
}

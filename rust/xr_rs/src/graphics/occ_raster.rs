//! Software occlusion buffer: draws a level's occluder triangles into a 64x64 depth buffer on
//! the CPU, then answers "could this screen rectangle be visible?".
//!
//! A port of `Layers/xrRender/occRasterizer.cpp` and `occRasterizer_core.cpp`, called by
//! `CHOM` in `HOM.cpp`. Every float operation keeps the order and precision of the C++, quirks
//! included. Two parts are left out: `i_test`/`i_edge` (nothing calls them) and
//! `on_dbg_render` (empty outside DEBUG builds).
//!
//! The C++ stores `occTri*` in its frame buffer. Here a triangle is its index in the level's
//! occluder list, which is the same thing: the C++ pointers all point into one array.

/// Side of the depth buffer in pixels (`occ_dim_0`).
pub const DIM_0: usize = 64;
pub const DIM_1: usize = DIM_0 / 2;
pub const DIM_2: usize = DIM_1 / 2;
pub const DIM_3: usize = DIM_2 / 2;
/// Side of the working buffers: the frame plus a border of 2 pixels (`occ_dim`).
pub const DIM: usize = DIM_0 + 4;

/// No triangle in this pixel (a null `occTri*`).
pub const EMPTY: u32 = u32::MAX;
/// No neighbour across this edge (`(occTri*)(-1)` in the C++).
pub const NO_NEIGHBOUR: u32 = u32::MAX - 1;

const IDIM: i32 = DIM as i32;
/// `occQ_s32`: depth -2..2 as a 32-bit integer.
pub const Q_S32: f32 = 0x4000_0000 as f32;

/// `iFloor` from `xrCore/_bitwise.h`. Equal to a true floor for |x| < 2^31. Outside that, and
/// for infinities and NaN, it returns whatever the bit tricks give (`floor(inf)` is 1), and
/// the rasterizer does reach those cases. The shifts wrap at 32 as they do on x86.
#[inline]
pub fn i_floor(x: f32) -> i32 {
    let mut a = x.to_bits() as i32;
    let mut exponent = (127 + 31) - ((a >> 23) & 0xFF);
    let mut r = (((a as u32) << 8) | (1 << 31)).wrapping_shr(exponent as u32) as i32;
    exponent += 31 - 127;
    let imask = ((1i32.wrapping_shl(exponent as u32).wrapping_sub(1) >> 8) & a == 0) as i32;
    exponent -= (31 - 127) + 32;
    exponent >>= 31;
    a >>= 31;
    r = r.wrapping_sub(imask & a);
    r &= exponent;
    r ^ a
}

/// `iCeil` from `xrCore/_bitwise.h`; see [`i_floor`].
#[inline]
pub fn i_ceil(x: f32) -> i32 {
    let mut a = x.to_bits() as i32;
    let mut exponent = (127 + 31) - ((a >> 23) & 0xFF);
    let mut r = (((a as u32) << 8) | (1 << 31)).wrapping_shr(exponent as u32) as i32;
    exponent += 31 - 127;
    let imask = ((1i32.wrapping_shl(exponent as u32).wrapping_sub(1) >> 8) & a == 0) as i32;
    exponent -= (31 - 127) + 32;
    exponent >>= 31;
    a = !(a.wrapping_sub(1) >> 31);
    r = r.wrapping_sub(imask & a);
    r &= exponent;
    r ^= a;
    r.wrapping_neg()
}

/// `Vclamp`: into `a..b`, upper bound exclusive.
#[inline]
fn vclamp(v: i32, a: i32, b: i32) -> i32 {
    if v < a {
        a
    } else if v >= b {
        b - 1
    } else {
        v
    }
}

/// The engine's `clamp`: a NaN passes through.
#[inline]
fn clamp<T: PartialOrd>(v: T, low: T, high: T) -> T {
    if v < low {
        low
    } else if v > high {
        high
    } else {
        v
    }
}

/// `__max(a, b)`: the second one unless the first is greater.
#[inline]
fn max(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Bottom,
    Top,
}

/// The triangle being drawn, corners ordered by Y and moved past the border
/// (`currentTri`, `currentA`, `currentB`, `currentC`).
struct Current {
    id: u32,
    adjacent: [u32; 3],
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
}

impl Current {
    fn shared(&self, other: u32) -> bool {
        self.id == other || self.adjacent.contains(&other)
    }
}

/// The depth buffers and the occluders' neighbour table (`occRasterizer`).
pub struct OccRasterizer {
    adjacency: Vec<[u32; 3]>,
    /// Which triangle owns each pixel. Every entry is `EMPTY` or an index into `adjacency`.
    frame: Box<[u32; DIM * DIM]>,
    depth: Box<[f32; DIM * DIM]>,
    level0: Box<[i32; DIM_0 * DIM_0]>,
    level1: Box<[i32; DIM_1 * DIM_1]>,
    level2: Box<[i32; DIM_2 * DIM_2]>,
    level3: Box<[i32; DIM_3 * DIM_3]>,
}

impl OccRasterizer {
    /// `adjacency[t]` lists the triangles across the three edges of triangle `t`, or
    /// [`NO_NEIGHBOUR`]. Returns `None` if an index is out of range.
    ///
    /// Buffers start as zeros, like the global C++ object; call [`clear`](Self::clear) before
    /// drawing a frame.
    pub fn new(adjacency: Vec<[u32; 3]>) -> Option<Self> {
        let count = adjacency.len();
        if count >= NO_NEIGHBOUR as usize {
            return None;
        }
        if adjacency.iter().flatten().any(|&n| n != NO_NEIGHBOUR && n as usize >= count) {
            return None;
        }
        Some(OccRasterizer {
            adjacency,
            frame: Box::new([EMPTY; DIM * DIM]),
            depth: Box::new([0.0; DIM * DIM]),
            level0: Box::new([0; DIM_0 * DIM_0]),
            level1: Box::new([0; DIM_1 * DIM_1]),
            level2: Box::new([0; DIM_2 * DIM_2]),
            level3: Box::new([0; DIM_3 * DIM_3]),
        })
    }

    /// `occRasterizer::clear`. The integer levels keep the last frame, as in the C++.
    pub fn clear(&mut self) {
        self.frame.fill(EMPTY);
        self.depth.fill(1.0);
    }

    /// Owner of each pixel, `DIM` x `DIM`, border included.
    pub fn frame(&self) -> &[u32] {
        &self.frame[..]
    }

    /// Working depth, `DIM` x `DIM`, border included.
    pub fn depth(&self) -> &[f32] {
        &self.depth[..]
    }

    /// `get_depth_level`: the finished integer depth, level 0 (64x64) to 3 (8x8).
    pub fn depth_level(&self, level: usize) -> Option<&[i32]> {
        match level {
            0 => Some(&self.level0[..]),
            1 => Some(&self.level1[..]),
            2 => Some(&self.level2[..]),
            3 => Some(&self.level3[..]),
            _ => None,
        }
    }

    /// `occRasterizer::rasterize`: draws triangle `id` with the given corners (x and y in
    /// pixels, z as depth). Returns how many pixel writes it made, or `None` for an unknown
    /// `id`. Any float is accepted, infinities and NaN included.
    pub fn rasterize(&mut self, id: u32, raster: &[[f32; 3]; 3]) -> Option<u32> {
        let adjacent = *self.adjacency.get(id as usize)?;
        let (a, b, c) = order(raster);
        let t = Current { id, adjacent, a, b, c };
        let middle = t.b[1] - i_floor(t.b[1]) as f32 > 0.5;
        let mut pixels = 0;
        self.section(&t, Section::Bottom, middle, &mut pixels);
        self.section(&t, Section::Top, !middle, &mut pixels);
        Some(pixels)
    }

    /// `i_section`: the part of the triangle below or above its middle corner.
    fn section(&mut self, t: &Current, sect: Section, middle: bool, pixels: &mut u32) {
        let edge = |to: &[f32; 3], from: &[f32; 3]| [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        let (mut start_y, mut end_y);
        let (p1, p2, e1, e2);
        if sect == Section::Bottom {
            start_y = i_ceil(t.a[1]);
            end_y = i_floor(t.b[1]).wrapping_sub(1);
            p1 = &t.a;
            p2 = &t.a;
            if middle {
                end_y = end_y.wrapping_add(1);
            }
            if end_y >= i_floor(t.c[1]) {
                end_y = end_y.wrapping_sub(1);
            }
            e1 = edge(&t.b, &t.a);
            e2 = edge(&t.c, &t.a);
        } else {
            start_y = i_ceil(t.b[1]);
            end_y = i_floor(t.c[1]);
            p1 = &t.a;
            p2 = &t.b;
            if middle {
                start_y = start_y.wrapping_sub(1);
            }
            if start_y < i_ceil(t.a[1]) {
                start_y = start_y.wrapping_add(1);
            }
            e1 = edge(&t.c, &t.a);
            e2 = edge(&t.c, &t.b);
        }
        start_y = vclamp(start_y, 0, IDIM);
        end_y = vclamp(end_y, 0, IDIM);
        if start_y >= end_y {
            return;
        }

        // Slopes. An edge can be flat here, which makes these infinite or NaN.
        let m1 = e1[0] / e1[1];
        let m2 = e2[0] / e2[1];
        let dy1 = start_y as f32 - p1[1];
        let dy2 = start_y as f32 - p2[1];

        // X, X step, Z and Z step along one edge.
        let along = |p: &[f32; 3], e: &[f32; 3], dy: f32, m: f32| {
            let t = dy / e[1];
            (p[0] + e[0] * t, m, p[2] + e[2] * t, e[2] / e[1])
        };
        let first = along(p1, &e1, dy1, m1);
        let second = along(p2, &e2, dy2, m2);
        let first_is_left = (m1 < m2 && sect == Section::Bottom) || (m1 > m2 && sect == Section::Top);
        let (left, right) = if first_is_left { (first, second) } else { (second, first) };
        let (mut left_x, left_dx, mut left_z, left_dz) = left;
        let (mut right_x, right_dx, mut right_z, right_dz) = right;

        let lhx = left_dx / 2.0;
        left_x += lhx;
        let rhx = right_dx / 2.0;
        right_x += rhx;
        for y in start_y..=end_y {
            self.scan(t, y, left_x, lhx, right_x, rhx, left_z, right_z, pixels);
            left_x += left_dx;
            right_x += right_dx;
            left_z += left_dz;
            right_z += right_dz;
        }
    }

    /// `i_scan`: one scan line.
    #[allow(clippy::too_many_arguments)]
    fn scan(
        &mut self,
        t: &Current,
        y: i32,
        left_x: f32,
        lhx: f32,
        right_x: f32,
        rhx: f32,
        start_z: f32,
        end_z: f32,
        pixels: &mut u32,
    ) {
        let start_c = left_x + lhx;
        let end_c = right_x + rhx;
        let start_r = left_x - lhx;
        let end_r = right_x - rhx;

        let (mut start_t, mut end_t) = (start_r, end_c);
        let (mut start_x, mut end_x) = (start_c, end_r);
        if start_c < start_r {
            start_t = start_c;
            start_x = start_r;
        }
        if end_c < end_r {
            end_t = end_r;
            end_x = end_c;
        }

        // These clamps are what keeps every index below inside the row.
        let min_t = vclamp(i_floor(start_t).wrapping_sub(1), 1, IDIM - 1);
        let max_t = vclamp(i_ceil(end_t).wrapping_add(1), 1, IDIM - 1);
        if min_t >= max_t {
            return;
        }
        let min_x = vclamp(i_ceil(start_x), 0, IDIM);
        let max_x = vclamp(i_floor(end_x), 0, IDIM);
        let (lim_left, lim_right) = if min_x > max_x { (max_x, min_x) } else { (min_x, max_x) };

        let len_r = end_r - start_r;
        let z_len = end_z - start_z;
        let mut z = start_z + (min_t as f32 - start_r) / len_r * z_len;
        let z_end = start_z + (max_t as f32 - start_r) / len_r * z_len;
        let dz = (z_end - z) / (max_t - min_t) as f32;
        // Moves the surface back half a step, so objects just behind an occluder stay visible.
        z += 0.5 * dz.abs();

        let row = y as usize * DIM;
        let frame = &mut self.frame[row..row + DIM];
        let depth = &mut self.depth[row..row + DIM];

        // Left connector: pixels the edge only touches, if the pixel before belongs to this
        // triangle or a neighbour.
        let mut i = min_t;
        while i < lim_left {
            let p = i as usize;
            if t.shared(frame[p - 1]) && z < depth[p] {
                frame[p] = t.id;
                depth[p] = max(z, depth[p - 1]);
                *pixels += 1;
            }
            i += 1;
            z += dz;
        }

        // Pixels inside. The end is `max_x`, not the ordered limit, as in the C++.
        while i < max_x {
            let p = i as usize;
            if z < depth[p] {
                frame[p] = t.id;
                depth[p] = z;
                *pixels += 1;
            }
            i += 1;
            z += dz;
        }

        // Right connector, from the far end back.
        i = max_t - 1;
        z = z_end - dz;
        while i >= lim_right {
            let p = i as usize;
            if t.shared(frame[p + 1]) && z < depth[p] {
                frame[p] = t.id;
                depth[p] = max(z, depth[p + 1]);
                *pixels += 1;
            }
            i -= 1;
            z -= dz;
        }
    }

    /// `shared` for two pixels that both have an owner.
    fn neighbours(&self, t1: u32, t2: u32) -> bool {
        t1 == t2 || self.adjacency[t1 as usize].contains(&t2)
    }

    /// `occRasterizer::propagade`: closes one and two pixel gaps between neighbouring
    /// triangles, then fills the integer levels.
    ///
    /// The row checks compare against 64 * 64 although the buffer is 68 * 68, so the last rows
    /// look at themselves instead of the row below. That is what the C++ does.
    pub fn propagate(&mut self) {
        self.propagate_level0();
        shrink(&mut self.level1[..], &self.level0[..], DIM_1);
        shrink(&mut self.level2[..], &self.level1[..], DIM_2);
        shrink(&mut self.level3[..], &self.level2[..], DIM_3);
    }

    /// [`propagate`](Self::propagate) without levels 1 to 3, which no test reads.
    pub fn propagate_level0(&mut self) {
        const END: usize = DIM_0 * DIM_0;
        for y in 0..DIM_0 {
            for x in 0..DIM_0 {
                let pos = (y + 2) * DIM + x + 2;
                let up = pos - DIM;
                let down = if pos + DIM >= END { pos } else { pos + DIM };
                let down2 = if down + DIM >= END { down } else { down + DIM };

                let above = self.frame[up];
                if above != EMPTY {
                    let joins = |at: usize| self.frame[at] != EMPTY && self.neighbours(above, self.frame[at]);
                    let below = if joins(down) {
                        Some(down)
                    } else if joins(down2) {
                        Some(down2)
                    } else {
                        None
                    };
                    if let Some(below) = below {
                        let z = (self.depth[up] + self.depth[below]) / 2.0;
                        if z < self.depth[pos] {
                            self.frame[pos] = above;
                            self.depth[pos] = z;
                        }
                    }
                }

                let d = clamp(self.depth[pos], -1.99, 1.99);
                self.level0[y * DIM_0 + x] = i_floor(d * Q_S32);
            }
        }
    }

    /// `occRasterizer::test`: true if anything at depth `z` could be seen inside the
    /// rectangle, given in screen units 0..1. Only level 0 is looked at, as in the C++.
    pub fn test(&self, x0: f32, y0: f32, x1: f32, y1: f32, z: f32) -> bool {
        let level0 = &self.level0;
        test_level0(x0, y0, x1, y1, z, |x, y, z| {
            level0[y * DIM_0 + x.start()..=y * DIM_0 + x.end()].iter().any(|&d| z < d)
        })
    }
}

/// The body of `occRasterizer::test`, for level 0 wherever it is kept. `farther(x, y, z)`
/// says whether any of these pixels of row `y`, all inside the 64x64, is farther than `z`.
pub fn test_level0(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    z: f32,
    mut farther: impl FnMut(core::ops::RangeInclusive<usize>, usize, i32) -> bool,
) -> bool {
    const LAST: i32 = DIM_0 as i32 - 1;
    let z = i_ceil(z * Q_S32).wrapping_add(1);
    let pixel = |v: f32| i_floor(v * DIM_0 as f32 + 0.5);
    let x0 = clamp(pixel(x0), 0, LAST);
    let x1 = clamp(pixel(x1), x0, LAST);
    let y0 = clamp(pixel(y0), 0, LAST);
    let y1 = clamp(pixel(y1), y0, LAST);
    (y0..=y1).any(|y| farther(x0 as usize..=x1 as usize, y as usize, z))
}

/// `i_order`: corners by Y, with x and y moved past the 2 pixel border.
fn order(raster: &[[f32; 3]; 3]) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let [a, b, c] = raster;
    // Written as the C++ comparisons, so equal and NaN heights are ordered the same way.
    let (min, mid, max) = if a[1] <= b[1] {
        if b[1] <= c[1] {
            (a, b, c)
        } else if a[1] <= c[1] {
            (a, c, b)
        } else {
            (c, a, b)
        }
    } else if a[1] <= c[1] {
        (b, a, c)
    } else if b[1] <= c[1] {
        (b, c, a)
    } else {
        (c, b, a)
    };
    let shift = |p: &[f32; 3]| [p[0] + 2.0, p[1] + 2.0, p[2]];
    (shift(min), shift(mid), shift(max))
}

/// `propagade_depth`: each pixel is the farthest of the four it covers.
fn shrink(dest: &mut [i32], src: &[i32], dim: usize) {
    for y in 0..dim {
        for x in 0..dim {
            let base0 = y * 2 * (dim * 2) + x * 2;
            let base1 = base0 + dim * 2;
            dest[y * dim + x] = src[base0].max(src[base0 + 1]).max(src[base1]).max(src[base1 + 1]);
        }
    }
}

//! Occlusion culling with a level's hand-made occluders (`level.hom`), ported from
//! `Layers/xrRender/HOM.cpp`.
//!
//! Once per frame the occluders in view are drawn, nearest first, into the small depth buffer of
//! [`occ_raster`](super::occ_raster). Until the next frame, any thread can ask whether a box
//! could be seen past them.
//!
//! The one of the game is [`game`], drawn by [`draw_frame`].
//!
//! Occluders at exactly the same distance are drawn in the order of the search.

use super::occ_raster::{test_level0, OccRasterizer, DIM_0, NO_NEIGHBOUR, Q_S32};
use crate::cdb::{self, Hit, LevelModel};
use crate::collector::{self, calc_adjacency, Collector};
use crate::core_code::stream::Reader;
use crate::file_system::game;
use crate::frame_numbers::FrameNumbers;
use crate::frustum::{Frustum, Poly, P_BOTTOM, P_FAR, P_LEFT, P_NEAR, P_RIGHT, P_TOP};
use crate::math::random::Shared;
use crate::math::{Box3, Matrix, Plane, Sphere, Vec2, Vec3, EPS, EPS_L};
use crate::graphics::settings::{flags::R2FLAG_EXP_MT_CALC, ps_r2_ls_flags};
use core::arch::x86_64::*;
use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering, Ordering::Relaxed};
use std::ffi::CString;
use std::sync::{LazyLock, Mutex, MutexGuard};

/// Numbers are kept in pairs, which SSE can read two at a time.
const PIXEL_PAIRS: usize = DIM_0 * DIM_0 / 2;

fn pair(a: u32, b: u32) -> u64 {
    a as u64 | (b as u64) << 32
}

/// Four numbers from two pairs.
#[inline(always)]
fn four(a: &AtomicU64, b: &AtomicU64) -> __m128i {
    // SAFETY: every x86-64 has SSE2.
    unsafe { _mm_unpacklo_epi64(_mm_cvtsi64_si128(a.load(Relaxed) as i64), _mm_cvtsi64_si128(b.load(Relaxed) as i64)) }
}

/// `occTri`, without what only the rasterizer needs.
struct Occluder {
    plane: Plane,
    center: Vec3,
    /// Not 0: also hides what is behind its back side.
    flags: u32,
    /// Left out until this frame, because it was no use when last looked at.
    skip: u32,
}

/// `Area`, by Heron's formula.
fn area(v0: Vec3, v1: Vec3, v2: Vec3) -> f32 {
    let e1 = v0.distance_to(v1);
    let e2 = v0.distance_to(v2);
    let e3 = v1.distance_to(v2);
    let p = (e1 + e2 + e3) / 2.0;
    (p * (p - e1) * (p - e2) * (p - e3)).sqrt()
}

/// What one frame is drawn from.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    /// `Device.mFullTransform`: world to screen.
    pub full_transform: &'a Matrix,
    /// `Device.vCameraPosition`
    pub camera: Vec3,
    /// `Device.dwFrame`
    pub number: u32,
}

/// `vis_data`: what is known of something that may be drawn.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    pub sphere: Sphere,
    pub bounds: Box3,
    /// Visible without asking until this frame
    pub hom_frame: u32,
    /// When it was last asked
    pub hom_tested: u32,
    pub skip_marker: bool,
}

/// What only the thread that draws touches.
struct Drawing {
    /// The occluders where they stand, and the tree to find them
    model: LevelModel,
    raster: OccRasterizer,
    occluders: Vec<Occluder>,
    /// Squared distance and number, kept to save the allocation.
    order: Vec<(f32, u32)>,
    /// `MT_frame_rendered`
    last: u32,
}

/// One corner after the other, then the flags: `HOM_poly` in the file.
const POLY_BYTES: usize = 40;

/// `CHOM` and its `occRasterizer`.
///
/// C++ writes the buffer while other threads may be testing against it. So here the finished
/// depths and their matrix are atomics: a test during a change sees some of each, as in C++.
pub struct Hom<'r> {
    /// `::Random`, which others draw from too
    random: &'r Shared,
    /// There is a level with occluders. Without, everything is visible.
    enabled: AtomicBool,
    drawing: Mutex<Drawing>,
    /// Level 0 of the rasterizer, as of the last finished frame.
    depth: Box<[AtomicU64; PIXEL_PAIRS]>,
    /// `m_xform_01`: world to the screen as 0..1. The bits of the floats.
    xform_01: [AtomicU64; 8],
}

impl<'r> Hom<'r> {
    /// Without occluders: everything is visible.
    pub fn new(random: &'r Shared) -> Self {
        let raster = OccRasterizer::new(Vec::new()).expect("an empty list is valid");
        let model = LevelModel::new(&[], &[]);
        Hom {
            random,
            enabled: AtomicBool::new(false),
            drawing: Mutex::new(Drawing { model, raster, occluders: Vec::new(), order: Vec::new(), last: 0 }),
            depth: Box::new([const { AtomicU64::new(0) }; PIXEL_PAIRS]),
            xform_01: [const { AtomicU64::new(0) }; 8],
        }
    }

    fn drawing(&self) -> MutexGuard<'_, Drawing> {
        self.drawing.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `CHOM::Load`: takes the triangles of the file and joins their corners. Reports triangles
    /// without area to `invalid`. Returns the number of occluders.
    pub fn load(&self, file: &[u8], invalid: &mut dyn FnMut(&[Vec3; 3])) -> usize {
        let mut mesh = Collector::default();
        for poly in file.chunks_exact(POLY_BYTES) {
            let word = |i: usize| u32::from_le_bytes([poly[i * 4], poly[i * 4 + 1], poly[i * 4 + 2], poly[i * 4 + 3]]);
            let corner = |i: usize| Vec3::new(f32::from_bits(word(i)), f32::from_bits(word(i + 1)), f32::from_bits(word(i + 2)));
            mesh.add_face_packed([corner(0), corner(3), corner(6)], word(9), 0.01);
        }
        let mut adjacency = vec![0; mesh.faces.len() * 3];
        calc_adjacency(&mesh.faces, &mut adjacency);
        let neighbour = |n: u32| if n == collector::NO_NEIGHBOUR { NO_NEIGHBOUR } else { n };
        let neighbours = adjacency.chunks_exact(3).map(|a| [neighbour(a[0]), neighbour(a[1]), neighbour(a[2])]).collect();
        let Some(raster) = OccRasterizer::new(neighbours) else { return 0 };

        let occluders = mesh.faces.iter().map(|t| {
            let [v0, v1, v2] = t.verts.map(|v| mesh.verts[v as usize]);
            if area(v0, v1, v2) < EPS_L {
                invalid(&[v0, v1, v2]);
            }
            Occluder { plane: Plane::from_points(v0, v1, v2), center: v0.add(v1).add(v2).div(3.0), flags: t.dummy, skip: 0 }
        });
        let occluders: Vec<_> = occluders.collect();
        let model = LevelModel::new(&mesh.verts, &mesh.faces);
        model.build_tree();

        let count = occluders.len();
        let mut d = self.drawing();
        *d = Drawing { model, raster, occluders, order: Vec::new(), last: d.last };
        self.enabled.store(true, Relaxed);
        count
    }

    /// `CHOM::Unload`
    pub fn unload(&self) {
        let mut d = self.drawing();
        self.enabled.store(false, Relaxed);
        d.model = LevelModel::new(&[], &[]);
        d.occluders = Vec::new();
    }

    /// `CHOM::MT_RENDER`: draws the occluders if this frame does not have them yet, unless a `menu` hides the level. Whoever comes while
    /// another thread draws waits for the picture. `timed` runs what it gets.
    pub fn draw(&self, frame: &Frame, menu: bool, timed: impl FnOnce(&mut dyn FnMut())) {
        let mut d = self.drawing();
        if menu {
            d.last = frame.number;
        }
        if d.last != frame.number && self.enabled.load(Relaxed) {
            timed(&mut || self.render(&mut d, frame));
        }
    }

    /// `CHOM::Render`
    fn render(&self, drawing: &mut Drawing, frame: &Frame) {
        let half = DIM_0 as f32 / 2.0;
        let viewport = |x: f32, y: f32| {
            Matrix::from_rows([[x, 0.0, 0.0, 0.0], [0.0, -y, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [x, y, 0.0, 1.0]])
        };
        let xform = viewport(half, half).mul(frame.full_transform);
        let xform_01 = viewport(0.5, 0.5).mul(frame.full_transform);

        let Drawing { model, raster, occluders, order, last } = drawing;
        *last = frame.number;
        raster.clear();
        order.clear();
        let mut view = Frustum::default();
        view.create_from_matrix(frame.full_transform, P_LEFT | P_RIGHT | P_TOP | P_BOTTOM | P_FAR);
        let mut found = |hit: &Hit| {
            let t = &occluders[hit.id as usize];
            if t.skip <= frame.number {
                order.push((frame.camera.distance_to_sqr(t.center), hit.id as u32));
            }
        };
        if let Some(model) = model.view() {
            cdb::frustum_query(model, &view, 0, &mut found);
        }
        // Squares are never negative, so apart from NaN this is `<`.
        order.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut near = Frustum::default();
        near.create_from_matrix(frame.full_transform, P_NEAR);
        for &(_, id) in order.iter() {
            let t = &mut occluders[id as usize];
            // For how many frames to leave it out if it turns out to be useless. The number is drawn
            // even if not needed: everybody shares these.
            let next = frame.number.wrapping_add(self.random.rand_i_range(3, 10) as u32);
            if !(t.flags != 0 || t.plane.classify(frame.camera) > 0.0) {
                t.skip = next;
                continue;
            }
            let corners = model.tris()[id as usize].verts.map(|v| model.verts()[v as usize]);
            let (mut src, mut dst) = (Poly::new(&corners), Poly::default());
            let Some(poly) = near.clip_poly(&mut src, &mut dst) else {
                t.skip = next;
                continue;
            };
            let at = |p: Vec3| {
                let p = xform.transform(p);
                [p.x, p.y, p.z]
            };
            let mut pixels = 0;
            if let [first, rest @ ..] = poly.points() {
                for edge in rest.windows(2) {
                    pixels += raster.rasterize(id, &[at(*first), at(edge[0]), at(edge[1])]).unwrap_or(0);
                }
            }
            if pixels == 0 {
                t.skip = next;
            }
        }
        raster.propagate_level0();

        // Both at the end, so that a test on another thread rarely sees one without the other.
        for (to, from) in self.xform_01.iter().zip(xform_01.rows().as_flattened().chunks_exact(2)) {
            to.store(pair(from[0].to_bits(), from[1].to_bits()), Relaxed);
        }
        if let Some(level0) = raster.depth_level(0) {
            for (to, from) in self.depth.iter().zip(level0.chunks_exact(2)) {
                to.store(pair(from[0] as u32, from[1] as u32), Relaxed);
            }
        }
    }

    #[inline(always)]
    fn rows(&self) -> [__m128; 4] {
        let m = &self.xform_01;
        // SAFETY: every x86-64 has SSE2.
        [0, 2, 4, 6].map(|i| unsafe { _mm_castsi128_ps(four(&m[i], &m[i + 1])) })
    }

    /// Whether any of these pixels is farther than `z`: columns `x0..=x1` and rows `y0..=y1`, all
    /// of them 0..64 and in order.
    #[inline(always)]
    fn farther(&self, [x0, x1, y0, y1]: [usize; 4], z: i32) -> bool {
        let (first, last) = (x0 / 4, x1 / 4);
        // Four pixels at a time, without those of the first and last four that are outside.
        let (from, to) = (0xF << (x0 % 4), 0xF >> (3 - x1 % 4));
        // SAFETY: every x86-64 has SSE2.
        let z = unsafe { _mm_set1_epi32(z) };
        (y0..=y1).any(|y| {
            (first..=last).any(|x| {
                let Some([a, b]) = self.depth.get(y * (DIM_0 / 2) + x * 2..).and_then(|d| d.first_chunk::<2>()) else { return false };
                // SAFETY: as above.
                let mut bits = unsafe { _mm_movemask_ps(_mm_castsi128_ps(_mm_cmpgt_epi32(four(a, b), z))) };
                if x == first {
                    bits &= from;
                }
                if x == last {
                    bits &= to;
                }
                bits != 0
            })
        })
    }

    /// `CHOM::visible(Fbox2&, float)`: a rectangle on the screen, 0..1, at this depth.
    pub fn rect_visible(&self, min: Vec2, max: Vec2, depth: f32) -> bool {
        if !self.enabled.load(Relaxed) {
            return true;
        }
        // SAFETY: every x86-64 has SSE2.
        self.screen_visible(unsafe { _mm_setr_ps(min.x, max.x, min.y, max.y) }, depth)
    }

    /// The same, for left, right, top and bottom.
    #[inline(always)]
    fn screen_visible(&self, sides: __m128, depth: f32) -> bool {
        // SAFETY: every x86-64 has SSE2.
        unsafe {
            // `iFloor` of all four. Cutting off is the same here: it only differs below 0, which
            // the clamp makes 0. Numbers that do not fit, and NaN, become `i32::MIN`.
            let v = _mm_add_ps(_mm_mul_ps(sides, _mm_set1_ps(DIM_0 as f32)), _mm_set1_ps(0.5));
            let cut = _mm_cvttps_epi32(v);
            let bad = _mm_movemask_epi8(_mm_cmpeq_epi32(cut, _mm_set1_epi32(i32::MIN)));
            // `iCeil`, likewise.
            let z = depth * Q_S32;
            let z_cut = _mm_cvttss_si32(_mm_set_ss(z));
            if bad != 0 || z_cut == i32::MIN {
                return self.odd_rect_visible(sides, depth);
            }
            let z = z_cut + (z > z_cut as f32) as i32;
            // The clamps, with 16 bits each. Too large a number becomes the largest or smallest.
            let p = _mm_max_epi16(_mm_min_epi16(_mm_packs_epi32(cut, cut), _mm_set1_epi16(DIM_0 as i16 - 1)), _mm_setzero_si128());
            let p = _mm_cvtsi128_si64(p) as usize;
            let [x0, x1, y0, y1] = [p & 0xFFFF, p >> 16 & 0xFFFF, p >> 32 & 0xFFFF, p >> 48];
            self.farther([x0, x1.max(x0), y0, y1.max(y0)], z.wrapping_add(1))
        }
    }

    /// For NaN and enormous numbers: what the bit tricks of the C++ make of them.
    #[cold]
    fn odd_rect_visible(&self, sides: __m128, depth: f32) -> bool {
        let mut s = [0.0; 4];
        // SAFETY: there is room for four floats.
        unsafe { _mm_storeu_ps(s.as_mut_ptr(), sides) };
        test_level0(s[0], s[2], s[1], s[3], depth, |x, y, z| self.farther([*x.start(), *x.end(), y, y], z))
    }

    /// `CHOM::visible(Fbox3&)`: whether any of the box could be seen from the camera.
    #[inline]
    pub fn box_visible(&self, b: &Box3, camera: Vec3) -> bool {
        !self.enabled.load(Relaxed) || b.contains(camera) || self.box_shows(b)
    }

    /// `CHOM::visible(Fsphere&)`
    #[inline]
    pub fn sphere_visible(&self, s: &Sphere, camera: Vec3) -> bool {
        self.box_visible(&Box3::from_center(s.p, Vec3::splat(s.r)), camera)
    }

    /// `CHOM::visible(vis_data&)`: what was visible is not asked about again for some frames, what was
    /// hidden is asked about in every one.
    #[inline]
    pub fn object_visible(&self, seen: &mut Seen, frame: u32) -> bool {
        if frame < seen.hom_frame || !self.enabled.load(Relaxed) {
            return true;
        }
        let visible = self.box_shows(&seen.bounds);
        let delay = if visible { self.random.rand_i_range(5 * 2, 5 * 5) } else { 1 };
        seen.hom_frame = frame.wrapping_add(delay as u32);
        seen.hom_tested = frame;
        visible
    }

    /// `_visible`: whether any of the box could be seen. The camera must not be inside it.
    fn box_shows(&self, b: &Box3) -> bool {
        let (a, z) = (b.min, b.max);
        // SAFETY: every x86-64 has SSE.
        unsafe {
            let [i, j, k, c] = self.rows();
            // Four corners at once, in each of these: a component of `v.x * i + v.y * j + v.z * k + c`,
            // with the additions in the order of `xform_b0`. Four corners have one height.
            let part = |i: __m128, j: __m128, k: __m128, c: __m128| {
                let x = _mm_mul_ps(_mm_setr_ps(a.x, z.x, a.x, z.x), i);
                let depth = _mm_mul_ps(_mm_setr_ps(a.z, a.z, z.z, z.z), k);
                [a.y, z.y].map(|y| _mm_add_ps(_mm_add_ps(_mm_add_ps(x, _mm_mul_ps(_mm_set1_ps(y), j)), depth), c))
            };
            macro_rules! component {
                ($n:literal) => {
                    part(
                        _mm_shuffle_ps::<$n>(i, i),
                        _mm_shuffle_ps::<$n>(j, j),
                        _mm_shuffle_ps::<$n>(k, k),
                        _mm_shuffle_ps::<$n>(c, c),
                    )
                };
            }
            let [z0, z1] = component!(0xAA);
            let near = _mm_set1_ps(EPS);
            if _mm_movemask_ps(_mm_or_ps(_mm_cmplt_ps(z0, near), _mm_cmplt_ps(z1, near))) != 0 {
                return true;
            }
            let [w0, w1] = component!(0xFF);
            let one = _mm_set1_ps(1.0);
            let (iw0, iw1) = (_mm_div_ps(one, w0), _mm_div_ps(one, w1));
            let ([x0, x1], [y0, y1]) = (component!(0x00), component!(0x55));
            let (x0, x1) = (_mm_mul_ps(x0, iw0), _mm_mul_ps(x1, iw1));
            let (y0, y1) = (_mm_mul_ps(y0, iw0), _mm_mul_ps(y1, iw1));
            let (z0, z1) = (_mm_mul_ps(z0, iw0), _mm_mul_ps(z1, iw1));
            // With a NaN it matters which corner comes first. Without, only the extremes count.
            let nan = _mm_or_ps(_mm_or_ps(_mm_cmpunord_ps(x0, x1), _mm_cmpunord_ps(y0, y1)), _mm_cmpunord_ps(z0, z1));
            if _mm_movemask_ps(nan) != 0 {
                return self.odd_box_shows(b);
            }
            let (min_x, max_x) = (_mm_min_ps(x0, x1), _mm_max_ps(x0, x1));
            let (min_y, max_y) = (_mm_min_ps(y0, y1), _mm_max_ps(y0, y1));
            // Pairs of the four numbers side by side, twice.
            let min = _mm_min_ps(_mm_unpacklo_ps(min_x, min_y), _mm_unpackhi_ps(min_x, min_y));
            let max = _mm_max_ps(_mm_unpacklo_ps(max_x, max_y), _mm_unpackhi_ps(max_x, max_y));
            let min = _mm_min_ps(min, _mm_movehl_ps(min, min));
            let max = _mm_max_ps(max, _mm_movehl_ps(max, max));
            let depth = _mm_min_ps(z0, z1);
            let depth = _mm_min_ps(depth, _mm_movehl_ps(depth, depth));
            let depth = _mm_min_ss(depth, _mm_shuffle_ps::<0x55>(depth, depth));
            self.screen_visible(_mm_unpacklo_ps(min, max), 0.0 + _mm_cvtss_f32(depth))
        }
    }

    #[cold]
    fn odd_box_shows(&self, b: &Box3) -> bool {
        let (a, z) = (b.min, b.max);
        self.points_show(&[
            a,
            Vec3::new(a.x, a.y, z.z),
            Vec3::new(z.x, a.y, z.z),
            Vec3::new(z.x, a.y, a.z),
            Vec3::new(a.x, z.y, a.z),
            Vec3::new(a.x, z.y, z.z),
            z,
            Vec3::new(z.x, z.y, a.z),
        ])
    }

    /// `CHOM::visible(sPoly&)`: the same for the hull of these points, of which there must be one.
    pub fn points_visible(&self, points: &[Vec3]) -> bool {
        !self.enabled.load(Relaxed) || self.points_show(points)
    }

    fn points_show(&self, points: &[Vec3]) -> bool {
        // SAFETY: every x86-64 has SSE.
        unsafe {
            let [i, j, k, c] = self.rows();
            // `xform_b0` and `xform_b1`. `None` if the point is not in front of the camera.
            let project = |v: Vec3| {
                let p = _mm_add_ps(_mm_mul_ps(_mm_set1_ps(v.x), i), _mm_mul_ps(_mm_set1_ps(v.y), j));
                let p = _mm_add_ps(_mm_add_ps(p, _mm_mul_ps(_mm_set1_ps(v.z), k)), c);
                if _mm_comilt_ss(_mm_movehl_ps(p, p), _mm_set_ss(EPS)) != 0 {
                    return None;
                }
                let w = _mm_shuffle_ps::<0xFF>(p, p);
                Some(_mm_mul_ps(p, _mm_div_ps(_mm_set1_ps(1.0), w)))
            };
            let Some((&first, rest)) = points.split_first() else { return true };
            let Some(first) = project(first) else { return true };
            let (mut min, mut max) = (first, first);
            for &v in rest {
                let Some(p) = project(v) else { return true };
                // In this order a NaN changes nothing, as with `if (t < min) min = t;`.
                min = _mm_min_ps(p, min);
                max = _mm_max_ps(p, max);
            }
            self.screen_visible(_mm_unpacklo_ps(min, max), 0.0 + _mm_cvtss_f32(_mm_movehl_ps(min, min)))
        }
    }
}

/// `XrRsHomHost`: what the game lends
#[repr(C)]
pub struct Host {
    /// `::Random`
    pub(crate) random: &'static Shared,
    /// `Device`, from `vCameraPosition` on, and `Device.dwFrame`
    pub(crate) numbers: *const FrameNumbers,
    pub(crate) frame: *const u32,
    /// Whether a menu hides the level
    pub(crate) menu: unsafe extern "C-unwind" fn() -> bool,
    /// Runs a part and takes its time for the statistics.
    pub(crate) timed: unsafe extern "C-unwind" fn(part: unsafe extern "C-unwind" fn(*mut c_void), data: *mut c_void),
    /// From now on [`xr_rs_hom_draw_frame`] is called for each frame beside the main thread, or no longer.
    pub(crate) beside: unsafe extern "C-unwind" fn(on: bool),
    pub(crate) say: unsafe extern "C-unwind" fn(text: *const c_char),
}
// SAFETY: C++ calls these from any thread too.
unsafe impl Sync for Host {}
static HOST: AtomicPtr<Host> = AtomicPtr::new(core::ptr::null_mut());
fn host() -> Option<&'static Host> {
    // SAFETY: it stays once it is given.
    unsafe { HOST.load(Ordering::Acquire).as_ref() }
}

static GAME: AtomicPtr<Hom<'static>> = AtomicPtr::new(core::ptr::null_mut());
/// The one of the game. Before the first level it hides nothing.
pub fn game() -> &'static Hom<'static> {
    static NO_RANDOM: Shared = Shared::new(0); // nothing is drawn from it as long as nothing is hidden
    static NOTHING: LazyLock<Hom<'static>> = LazyLock::new(|| Hom::new(&NO_RANDOM));
    // SAFETY: the game never frees its own.
    unsafe { GAME.load(Ordering::Acquire).as_ref() }.unwrap_or_else(|| &NOTHING)
}

/// `CHOM::MT_RENDER` of the game: draws the occluders if this frame does not have them yet. Any thread can call it.
pub fn draw_frame() {
    unsafe extern "C-unwind" fn run(part: *mut c_void) {
        (*part.cast::<&mut dyn FnMut()>())();
    }
    let Some(host) = host() else { return };
    // SAFETY: `Device` stays, and the camera of this frame is set before anybody draws.
    unsafe {
        let frame = Frame { full_transform: &(*host.numbers).full, camera: (*host.numbers).position, number: *host.frame };
        game().draw(&frame, (host.menu)(), |mut part| (host.timed)(run, (&raw mut part).cast()));
    }
}

/// `CHOM::Load` of the game
fn load_level(host: &Host) {
    // SAFETY: the text is one, and the function stays.
    let say = |text: &[&[u8]]| CString::new(text.concat()).map_or((), |text| unsafe { (host.say)(text.as_ptr()) });
    let files = game::files();
    let path = files.path_in(c"$level$", b"level.hom");
    if !files.exists(None, &path) {
        return say(&[b" WARNING: Occlusion map '", &path, b"' not found."]);
    }
    say(&[b"* Loading HOM: ", &path]);
    let file = files.open(&path);
    let chunk = file.as_ref().and_then(|file| Reader::new(file).ok()?.open_chunk(1).ok()?);
    let Some(chunk) = chunk else { return say(&[b"! Occlusion map '", &path, b"' is damaged."]) };
    self::game().load(chunk.data(), &mut |corners| {
        let [a, b, c] = corners.map(|v| format!("({:.6},{:.6},{:.6})", v.x, v.y, v.z));
        say(&[format!("! Invalid HOM triangle {a}-{b}-{c}").as_bytes()]);
    });
    if ps_r2_ls_flags.get() & R2FLAG_EXP_MT_CALC != 0 {
        // SAFETY: as above.
        unsafe { (host.beside)(true) };
    }
}

// ---- C interface, only for rigs: xr_rs_hom.h of oracle/common/last_layers.sh ----
//
// Loading and drawing wait for each other. Questions can come at any time.

/// The occluders of the level that is being loaded
///
/// # Safety
/// `host` stays, and what it points to.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_hom_load_level(host: &'static Host) {
    HOST.store((host as *const Host).cast_mut(), Ordering::Release);
    if GAME.load(Ordering::Acquire).is_null() {
        xr_rs_hom_new(host.random);
    }
    load_level(host);
}
/// `CHOM::Unload`
#[no_mangle]
pub extern "C-unwind" fn xr_rs_hom_unload_level() {
    if let Some(host) = host() {
        // SAFETY: as in `load_level`.
        unsafe { (host.beside)(false) };
    }
    game().unload();
}
/// [`draw_frame`]
#[no_mangle]
pub extern "C-unwind" fn xr_rs_hom_draw_frame() {
    draw_frame();
}

// For the rigs in `oracle`, which have some of their own

/// The last that was made counts as the one of the game.
///
/// # Safety
/// `random` stays.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_hom_new(random: &'static Shared) -> *mut Hom<'static> {
    let hom = Box::into_raw(Box::new(Hom::new(random)));
    GAME.store(hom, Ordering::Release);
    hom
}

/// `file` is the first chunk of `level.hom`. Returns the number of occluders. `invalid` must not throw.
///
/// # Safety
/// `file` points to `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_hom_load(hom: &Hom, file: *const u8, size: u32, invalid: unsafe extern "C" fn(corners: &[Vec3; 3])) -> u32 {
    let file = if file.is_null() { &[][..] } else { core::slice::from_raw_parts(file, size as usize) };
    hom.load(file, &mut |v| invalid(v)) as u32
}

#[no_mangle]
pub extern "C" fn xr_rs_hom_unload(hom: &Hom) {
    hom.unload();
}

#[no_mangle]
pub extern "C" fn xr_rs_hom_render(hom: &Hom, frame: &Frame) {
    hom.render(&mut hom.drawing(), frame);
}

// ---- for rigs only: C++ of theirs draws and asks ----

/// # Safety
/// `points` points to `count` points.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_hom_points_visible(hom: &Hom, points: *const Vec3, count: u32) -> bool {
    hom.points_visible(if count == 0 { &[] } else { core::slice::from_raw_parts(points, count as usize) })
}

#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_hom_sphere_visible(hom: &Hom, s: &Sphere, camera: &Vec3) -> bool {
    hom.sphere_visible(s, *camera)
}

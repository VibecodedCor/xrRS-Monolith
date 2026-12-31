//! What every draw tells its shaders: where the thing is, seen from the world, the camera and the
//! screen, and where the bones of a character are. Calculates the matrices and writes them into the
//! copies of the constant buffers, which C++ hands to the graphics card if anything in them is new. Ported from
//! `R_Backend_xform.cpp`, `dx10r_constants_cache.*`, `dx10ConstantBuffer_impl.h` and the bones of
//! `CSkeletonX::_Render`, for the renderer for DirectX 11.
//! All other numbers that C++ gives to shaders go through here too.

use super::backend::Transform;
use crate::gpu::dx11::binding::{Numbers, NUMBERS};
use crate::math::matrix::WideRows;
use crate::math::Matrix;
use core::arch::x86_64::*;
use core::ptr::{null, null_mut};

/// `XrRsConstants`: the buffers of numbers that are bound, for each kind of shader in the order pixel, vertex, geometry, hull,
/// domain, compute. Each is a `dx10ConstantBuffer` that is counted, or null.
#[repr(C)]
pub struct Constants(pub(super) [[*mut u8; BUFFERS]; KINDS]);
pub(super) const KINDS: usize = 6;
/// `CBackend::MaxCBuffers`
pub(super) const BUFFERS: usize = 14;

/// Of a bit in `R_constant::destination`: which kind of shader it is for, and where the number of the buffer is in there
const PLACES: [(u8, u8); 7] = [(0, 16), (1, 12), (0, 0), (2, 8), (3, 20), (4, 24), (5, 28)];
/// All those bits. The one that is missing is for samplers.
const ALL: u32 = 0x7B;
/// `R_constant_load`: where the constant is in the buffer, what it is, and how large in bytes
#[repr(C)]
#[derive(Clone, Copy)]
struct Load {
    index: u16,
    class: u16,
    size: u32,
}
/// A `R_constant`, or null
pub type Constant = *const u8;
/// In that, in bytes: `destination`, and a [`Load`] for each kind of shader. See `constant_table::Constant`.
const DESTINATION: usize = 28;
const LOADS: usize = 36;

/// How many rows one of an array of matrices has, 2 or 4, and how large all are in bytes. `None` if shaders of this kind have it not
/// # Safety
/// A living one or null
pub(super) unsafe fn array(constant: Constant, kind: usize) -> Option<(u32, u32)> {
    let bit = PLACES.iter().position(|&(k, _)| usize::from(k) == kind)?;
    if constant.is_null() || constant.add(DESTINATION).cast::<u32>().read() >> bit & 1 == 0 {
        return None;
    }
    let load = constant.add(LOADS).cast::<Load>().add(kind).read();
    Some((if load.class == ROWS_2 { 2 } else { 4 }, load.size))
}

/// The kinds of shaders that use a constant: each with its number, and the buffer
#[inline(always)]
unsafe fn users(constant: Constant, buffers: &Constants, mut work: impl FnMut(usize, *mut Numbers)) {
    let destination = constant.add(DESTINATION).cast::<u32>().read();
    let mut left = destination & ALL;
    while left != 0 {
        let (kind, shift) = PLACES[left.trailing_zeros() as usize];
        left &= left - 1;
        let buffer = *buffers.0.get_unchecked(kind as usize).get_unchecked((destination >> shift & 0xF) as usize);
        work(kind as usize, buffer.add(NUMBERS).cast());
    }
}

/// `RC_2x4`: two rows. The next two have one more each.
const ROWS_2: u16 = 4;
/// `RC_1x1`, `RC_1x2` and `RC_1x3`. Of the classes with one row only `RC_1x4` is left, which is 1.
const NUMBER: u16 = 0;
const NUMBERS_3: u16 = 2;
const NUMBERS_2: u16 = 3;
/// Of a row, in bytes
const ROW: u32 = 16;

impl Constants {
    /// Calls `work` for each kind of shader that uses the constant, with the buffer's data, where the
    /// constant is in it, and its class. It returns what is different there from before: only that is a change.
    #[inline(always)]
    unsafe fn each(&self, constant: Constant, mut work: impl FnMut(*mut u8, u16, u16) -> Other) {
        self.each_load(constant, |data, load| work(data, load.index, load.class));
    }
    #[inline(always)]
    unsafe fn each_load(&self, constant: Constant, mut work: impl FnMut(*mut u8, Load) -> Other) {
        if constant.is_null() {
            return;
        }
        users(constant, self, |kind, buffer| {
            let load = constant.add(LOADS).cast::<Load>().add(kind).read();
            if work((*buffer).data, load).is_some() {
                (*buffer).changed = true;
            }
        });
    }
    /// `CBackend::set_c(R_constant*, const Fmatrix&)`
    #[inline(always)]
    pub(super) unsafe fn set(&self, constant: Constant, m: &WideRows) {
        if constant.is_null() {
            return;
        }
        let columns = columns(m);
        self.each(constant, |data, index, class| {
            let rows = class.wrapping_sub(ROWS_2) + 2;
            let to = data.add(index as usize).cast::<f32>();
            debug_assert!((2..=4).contains(&rows));
            let mut other = Other::none();
            other.store(to, columns[0]);
            other.store(to.add(4), columns[1]);
            if rows > 2 {
                other.store(to.add(8), columns[2]);
            }
            if rows > 3 {
                other.store(to.add(12), columns[3]);
            }
            other
        });
    }
    /// `CBackend::set_c(R_constant*, const Fvector4&)`: as many of the four as the constant has
    #[inline(always)]
    pub(super) unsafe fn set_row(&self, constant: Constant, row: [f32; 4]) {
        self.each(constant, |data, index, class| {
            let to = data.add(index as usize).cast::<f32>();
            let mut other = Other::none();
            match class {
                NUMBER => other.store_words(to, &row[..1]),
                NUMBERS_2 => other.store_words(to, &row[..2]),
                NUMBERS_3 => other.store_words(to, &row[..3]),
                _ => other.store(to, _mm_loadu_ps(row.as_ptr())),
            }
            other
        });
    }
    /// `CBackend::set_c(R_constant*, float)`
    #[inline(always)]
    pub(super) unsafe fn set_number(&self, constant: Constant, number: f32) {
        self.each(constant, |data, index, _| {
            let mut other = Other::none();
            other.store_words(data.add(index as usize).cast(), &[number]);
            other
        });
    }
    /// A row of an array
    pub(super) unsafe fn set_row_at(&self, constant: Constant, at: u32, row: [f32; 4]) {
        self.each_load(constant, |data, load| {
            let mut other = Other::none();
            let from = at.saturating_mul(ROW);
            let to = data.add(load.index as usize).cast::<f32>().add(from.min(load.size) as usize / 4);
            // Nothing beyond the array. Its last row may have fewer numbers.
            match load.size.saturating_sub(from) {
                ROW.. => other.store(to, _mm_loadu_ps(row.as_ptr())),
                left => other.store_words(to, &row[..left as usize / 4]),
            }
            other
        });
    }
    /// Where the constant is in the buffer of one kind of shader, for as many bytes. Counts as a change, whatever is written there.
    /// Null if that kind does not use it, or has less room for it.
    pub(super) unsafe fn memory(&self, constant: Constant, kind: usize, bytes: u32) -> *mut u8 {
        let mut found = null_mut();
        if !constant.is_null() {
            users(constant, self, |k, buffer| {
                let load = constant.add(LOADS).cast::<Load>().add(k).read();
                if k == kind && bytes <= load.size && load.index as u32 + bytes <= (*buffer).size {
                    (*buffer).changed = true;
                    found = (*buffer).data.add(load.index as usize);
                }
            });
        }
        found
    }
    /// `CBackend::set_c_bytes`: rows as they are, with 0 for what the constant has beyond them
    pub(super) unsafe fn set_rows(&self, constant: Constant, rows: &[[f32; 4]]) {
        let from = core::slice::from_raw_parts(rows.as_ptr().cast::<u8>(), size_of_val(rows));
        self.each_load(constant, |data, load| {
            let to = core::slice::from_raw_parts_mut(data.add(load.index as usize), load.size as usize);
            let (filled, rest) = to.split_at_mut(from.len().min(load.size as usize));
            let from = &from[..filled.len()];
            let other = filled != from || rest.iter().any(|&b| b != 0);
            filled.copy_from_slice(from);
            rest.fill(0);
            Other(_mm_cvtsi32_si128(other as i32))
        });
    }
    /// The first three columns of `count` matrices, `stride` bytes apart, into an array
    pub(super) unsafe fn set_bones(&self, constant: Constant, first: *const u8, stride: usize, count: u32) {
        self.each_load(constant, |data, load| {
            let mut other = Other::none();
            // As many as the shader has room for
            for i in 0..count.min(load.size / (3 * ROW)) {
                let bone = WideRows::of(&*first.add(i as usize * stride).cast::<Matrix>());
                let columns = columns(&bone);
                let place = load.index as u32 + i * 3 * ROW;
                for (k, column) in columns[..3].iter().enumerate() {
                    other.store(data.add((place + k as u32 * ROW) as usize).cast(), *column);
                }
            }
            other
        });
    }
}

/// The bits in which what was written differs from what was there before
struct Other(__m128i);

impl Other {
    #[inline(always)]
    fn none() -> Self {
        // SAFETY: SSE2 is always there.
        Other(unsafe { _mm_setzero_si128() })
    }
    #[inline(always)]
    unsafe fn store(&mut self, to: *mut f32, row: __m128) {
        let before = _mm_castps_si128(_mm_loadu_ps(to));
        self.0 = _mm_or_si128(self.0, _mm_xor_si128(before, _mm_castps_si128(row)));
        _mm_storeu_ps(to, row);
    }
    #[inline(always)]
    unsafe fn store_words(&mut self, to: *mut f32, words: &[f32]) {
        let mut other = 0;
        for (i, w) in words.iter().enumerate() {
            let to = to.add(i).cast::<u32>();
            other |= to.read_unaligned() ^ w.to_bits();
            to.write_unaligned(w.to_bits());
        }
        self.0 = _mm_or_si128(self.0, _mm_cvtsi32_si128(other as i32));
    }
    #[inline(always)]
    fn is_some(&self) -> bool {
        // SAFETY: SSE2 is always there.
        unsafe { _mm_movemask_epi8(_mm_cmpeq_epi32(self.0, _mm_setzero_si128())) != 0xFFFF }
    }
}

#[inline(always)]
fn columns(m: &WideRows) -> [__m128; 4] {
    let (mut a, mut b, mut c, mut d) = (m.i, m.j, m.k, m.c);
    // SAFETY: SSE is always there.
    unsafe { _MM_TRANSPOSE4_PS(&mut a, &mut b, &mut c, &mut d) };
    [a, b, c, d]
}

/// `R_xforms`
#[repr(C)]
pub struct Transforms {
    world: Matrix,
    inverse: Matrix,
    view: Matrix,
    project: Matrix,
    world_view: Matrix,
    view_project: Matrix,
    full: Matrix,
    /// The same of the picture before
    before: Before,
    c_world: Constant,
    c_inverse: Constant,
    c_view: Constant,
    c_project: Constant,
    c_world_view: Constant,
    c_view_project: Constant,
    c_full: Constant,
    c_before: [Constant; 6],
    /// Whether `inverse` is that of `world`
    inverted: bool,
}
#[repr(C)]
pub struct Before {
    world: Matrix,
    view: Matrix,
    project: Matrix,
    world_view: Matrix,
    view_project: Matrix,
    full: Matrix,
}
const WORLD: usize = 0;
const VIEW: usize = 1;
const PROJECT: usize = 2;
const WORLD_VIEW: usize = 3;
const VIEW_PROJECT: usize = 4;
const FULL: usize = 5;

/// A matrix that shaders ask for by name
#[derive(Clone, Copy)]
pub(super) enum Which {
    World,
    Inverse,
    View,
    Project,
    WorldView,
    ViewProject,
    Full,
    ViewBefore,
    ProjectBefore,
    WorldViewBefore,
    ViewProjectBefore,
    FullBefore,
}

impl Transforms {
    /// Where nothing is moved, and no shader asks
    pub(super) const NONE: Self = {
        const I: Matrix = Matrix::IDENTITY;
        let before = Before { world: I, view: I, project: I, world_view: I, view_project: I, full: I };
        Self {
            world: I,
            inverse: I,
            view: I,
            project: I,
            world_view: I,
            view_project: I,
            full: I,
            before,
            c_world: null(),
            c_inverse: null(),
            c_view: null(),
            c_project: null(),
            c_world_view: null(),
            c_view_project: null(),
            c_full: null(),
            c_before: [null(); 6],
            inverted: true,
        }
    };
    /// Of now
    pub(super) fn now(&self, which: Transform) -> &Matrix {
        match which {
            Transform::World => &self.world,
            Transform::View => &self.view,
            Transform::Project => &self.project,
            Transform::WorldBefore => &self.before.world,
            Transform::ViewBefore => &self.before.view,
            Transform::ProjectBefore => &self.before.project,
        }
    }
    /// The shaders in use have none of them any more.
    pub(super) fn forget(&mut self) {
        (self.c_world, self.c_inverse, self.c_view, self.c_project) = (null(), null(), null(), null());
        (self.c_world_view, self.c_view_project, self.c_full) = (null(), null(), null());
        self.c_before = [null(); 6];
    }
    #[inline(always)]
    pub(super) unsafe fn change(&mut self, which: Transform, m: &WideRows, to: &Constants) {
        match which {
            Transform::World => self.set_world(m, to),
            Transform::View => self.set_view(m, to),
            Transform::Project => self.set_project(m, to),
            Transform::WorldBefore => self.set_before(WORLD, m, to),
            Transform::ViewBefore => self.set_before(VIEW, m, to),
            Transform::ProjectBefore => self.set_before(PROJECT, m, to),
        }
    }
    /// `set_W`
    #[inline(always)]
    pub(super) unsafe fn set_world(&mut self, m: &WideRows, to: &Constants) {
        m.store(&mut self.world);
        let world_view = WideRows::of(&self.view).mul_43(m);
        world_view.store(&mut self.world_view);
        let full = WideRows::of(&self.project).mul(&world_view);
        full.store(&mut self.full);
        to.set(self.c_world, m);
        to.set(self.c_world_view, &world_view);
        to.set(self.c_full, &full);
        self.inverted = false;
        if !self.c_inverse.is_null() {
            self.tell_inverse(to);
        }
    }
    /// `apply_invw`
    unsafe fn tell_inverse(&mut self, to: &Constants) {
        if !self.inverted {
            if let Some(inverse) = self.world.try_invert() {
                self.inverse = inverse;
            }
            self.inverted = true;
        }
        to.set(self.c_inverse, &WideRows::of(&self.inverse));
    }
    /// `set_c_w` and so on: the constant gets the matrix, now and whenever that changes
    pub(super) unsafe fn keep(&mut self, which: Which, constant: Constant, to: &Constants) {
        let b = &self.before;
        let (place, m) = match which {
            Which::World => (&mut self.c_world, &self.world),
            Which::Inverse => {
                self.c_inverse = constant;
                return self.tell_inverse(to);
            }
            Which::View => (&mut self.c_view, &self.view),
            Which::Project => (&mut self.c_project, &self.project),
            Which::WorldView => (&mut self.c_world_view, &self.world_view),
            Which::ViewProject => (&mut self.c_view_project, &self.view_project),
            Which::Full => (&mut self.c_full, &self.full),
            Which::ViewBefore => (&mut self.c_before[VIEW], &b.view),
            Which::ProjectBefore => (&mut self.c_before[PROJECT], &b.project),
            Which::WorldViewBefore => (&mut self.c_before[WORLD_VIEW], &b.world_view),
            Which::ViewProjectBefore => (&mut self.c_before[VIEW_PROJECT], &b.view_project),
            Which::FullBefore => (&mut self.c_before[FULL], &b.full),
        };
        *place = constant;
        to.set(constant, &WideRows::of(m));
    }
    pub(super) fn world(&self) -> &Matrix {
        &self.world
    }
    /// The camera and the screen of the picture before
    pub(super) fn camera_before(&self) -> (&Matrix, &Matrix) {
        (&self.before.view, &self.before.project)
    }
    pub(super) fn full(&self) -> &Matrix {
        &self.full
    }
    pub(super) fn view_project(&self) -> &Matrix {
        &self.view_project
    }
    /// `set_V`
    unsafe fn set_view(&mut self, m: &WideRows, to: &Constants) {
        m.store(&mut self.view);
        let world_view = m.mul_43(&WideRows::of(&self.world));
        world_view.store(&mut self.world_view);
        let project = WideRows::of(&self.project);
        let view_project = project.mul(m);
        view_project.store(&mut self.view_project);
        let full = project.mul(&world_view);
        full.store(&mut self.full);
        to.set(self.c_view, m);
        to.set(self.c_view_project, &view_project);
        to.set(self.c_world_view, &world_view);
        to.set(self.c_full, &full);
    }
    /// `set_P`
    unsafe fn set_project(&mut self, m: &WideRows, to: &Constants) {
        m.store(&mut self.project);
        let view_project = m.mul(&WideRows::of(&self.view));
        view_project.store(&mut self.view_project);
        let full = m.mul(&WideRows::of(&self.world_view));
        full.store(&mut self.full);
        to.set(self.c_project, m);
        to.set(self.c_view_project, &view_project);
        to.set(self.c_full, &full);
    }
    /// `set_W_prev`, `set_V_prev` and `set_P_prev`
    unsafe fn set_before(&mut self, which: usize, m: &WideRows, to: &Constants) {
        let (b, c) = (&mut self.before, &self.c_before);
        let place = match which {
            WORLD => &mut b.world,
            VIEW => &mut b.view,
            _ => &mut b.project,
        };
        m.store(place);
        to.set(c[which], m);
        let (view, project) = (WideRows::of(&b.view), WideRows::of(&b.project));
        if which != WORLD {
            let view_project = project.mul(&view);
            view_project.store(&mut b.view_project);
            to.set(c[VIEW_PROJECT], &view_project);
        }
        if which != PROJECT {
            let world_view = view.mul_43(&WideRows::of(&b.world));
            world_view.store(&mut b.world_view);
            to.set(c[WORLD_VIEW], &world_view);
        }
        let full = project.mul(&WideRows::of(&b.world_view));
        full.store(&mut b.full);
        to.set(c[FULL], &full);
    }
}

// ---- for rigs only: C++ of theirs draws and asks ----

/// For the rig in `oracle/values`, as C++ called it. `which`: 0 the world, 1 the camera, 2 the screen, and 3 to 5 those of the picture before
///
/// # Safety
/// The constants are null or `R_constant`s, and the buffers they name are there, as `to` says.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_constants_transform(x: &mut Transforms, which: u32, m: *const Matrix, to: &Constants) {
    use Transform::*;
    x.change([World, View, Project, WorldBefore, ViewBefore, ProjectBefore][which as usize], &WideRows::of(&*m), to);
}

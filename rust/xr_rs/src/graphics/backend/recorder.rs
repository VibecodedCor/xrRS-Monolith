//! Other threads that draw. Direct3D 11 lets a thread write down what is to be drawn, as a list of commands, and the thread that
//! draws has the graphics card do all of it at once.
//!
//! While a [`Recorder`] works on a thread, [`Renderer::game`] is the recorder's own state there: other textures, states, matrices and
//! counts, and buffers of numbers of its own for every shader. So all that draws can be used as it is. What is not in here is read by
//! several threads and must not change meanwhile.
//!
//! What a recorder can't do: textures that are not loaded or that are films, and vertices that are filled anew all the time.
//! [`crate::graphics::scene::shares`] leaves such things to the thread that draws.
//!
//! X-Ray Monolith has something else for this in `docs/mt_renderer.md`; only the idea is from there.

use super::*;
use crate::frame_numbers::FrameNumbers;
use crate::gpu::dx11::binding::{BufferRecord, Numbers, NUMBERS};
use crate::graphics::model_file::Wind;
use crate::graphics::values::World;
use crate::math::Vec3;
use core::cell::Cell;
use core::sync::atomic::AtomicU32;
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

/// A recorder's own `dx10ConstantBuffer`, so far as [`binding`] knows it. It is counted once more than anybody asks for it, so that
/// nobody frees it.
#[repr(C)]
struct OwnBuffer {
    count: AtomicU32,
    _rest: [u32; 9],
    numbers: Numbers,
    /// What `numbers` points to, twice its size
    _data: Box<[u128]>,
}
const _: () = assert!(core::mem::offset_of!(OwnBuffer, numbers) == NUMBERS);
impl OwnBuffer {
    /// With the numbers that the other one has now. None if Direct3D refuses
    unsafe fn like(other: *const u8, device: crate::gpu::dx11::objects::Device1) -> Option<Box<Self>> {
        let size = (*other.add(NUMBERS).cast::<Numbers>()).size;
        let mut d3d = null_mut();
        let answer = buffers::xr_rs_buffers_make(device, Kind::Numbers, size, null(), &mut d3d);
        (answer >= 0).then(|| Self::with(d3d, other))
    }
    /// Null: it is written to, but never sent.
    unsafe fn with(d3d: Object, other: *const u8) -> Box<Self> {
        let from = &*other.add(NUMBERS).cast::<Numbers>();
        let mut data = vec![0u128; (from.size as usize * 2).div_ceil(16)].into_boxed_slice();
        core::ptr::copy_nonoverlapping(from.data, data.as_mut_ptr().cast(), from.size as usize);
        let numbers = Numbers { d3d, size: from.size, data: data.as_mut_ptr().cast(), changed: true, kept: false };
        Box::new(Self { count: 1.into(), _rest: [0; 9], numbers, _data: data })
    }
}
impl Drop for OwnBuffer {
    fn drop(&mut self) {
        // SAFETY: it is its own.
        unsafe {
            if !self.numbers.d3d.is_null() {
                Any(self.numbers.d3d).Release();
            }
        }
    }
}
unsafe extern "C-unwind" fn nobody_frees(_: *mut u8) {}

/// To what something is recorded: a new list knows nothing of what is bound now.
#[derive(Clone, Copy)]
pub(in crate::graphics) struct Onto {
    pub colours: [Object; 4],
    pub depth: Object,
    /// Left, top, width and height
    pub part: [f32; 4],
}
/// From where it is seen: the view and the projection. None: as the thread that draws did when the recorder was lent
pub(in crate::graphics) type SeenFrom = Option<(Matrix, Matrix)>;

/// What a picture has that does not change while it is recorded
pub(in crate::graphics) struct Moment {
    pub wind: Wind,
    /// The camera's numbers. The thread that draws changes them for a while when it draws what is in the hands.
    pub numbers: *const FrameNumbers,
    pub shadows: bool,
}

/// A thread's own state of the graphics card. The first member is that state.
#[repr(C)]
pub(in crate::graphics) struct Recorder {
    backend: Backend,
    host: MaybeUninit<Host>,
    screen: MaybeUninit<Screen>,
    samplers: Bound,
    world: MaybeUninit<World>,
    numbers: FrameNumbers,
    /// Those of the thread that draws, when it was lent
    before: MaybeUninit<Transforms>,
    states: MaybeUninit<Now>,
    lit: MaybeUninit<Lit>,
    wind: Wind,
    shadows: bool,
    /// See `Renderer::trees_share`
    shared_camera: Vec3,
    /// By the address of the one that all others use
    own: HashMap<usize, Box<OwnBuffer>>,
    /// Direct3D refused a buffer, so what is recorded can't be used.
    failed: bool,
    /// `ID3D11DeviceContext`
    context: Object,
}
// SAFETY: one thread at a time has it. Its objects of Direct3D may be used by any thread, one at a time.
unsafe impl Send for Recorder {}

thread_local! {
    static NOW: Cell<*mut Recorder> = const { Cell::new(null_mut()) };
}
/// Those that nobody uses now
static FREE: Mutex<Vec<Box<Recorder>>> = Mutex::new(Vec::new());
fn free() -> std::sync::MutexGuard<'static, Vec<Box<Recorder>>> {
    FREE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The state of the graphics card on this thread, if it records
#[inline(always)]
pub(super) fn backend_now() -> *mut Backend {
    // It is the first member.
    NOW.get().cast()
}
/// What shaders are told, if this thread records
pub(in crate::graphics) fn world_now() -> Option<*mut World> {
    let r = NOW.get();
    // SAFETY: it is there as long as it is in `NOW`.
    (!r.is_null()).then(|| unsafe { (*r).world.as_mut_ptr() })
}
/// Whether this thread records what throws shadows, where trees were shared from, and the wind in them, if it records
pub(in crate::graphics) fn trees_now() -> Option<(bool, *mut Vec3, Wind)> {
    let r = NOW.get();
    // SAFETY: as above
    (!r.is_null()).then(|| unsafe { ((*r).shadows, &raw mut (*r).shared_camera, (*r).wind) })
}
/// The device goes, or its buffers.
pub(super) fn forget_all() {
    free().clear();
}

impl Recorder {
    unsafe fn new(context: Object) -> Box<Self> {
        let mut new = Box::<Self>::new_uninit();
        let r = new.as_mut_ptr();
        // SAFETY of the zeroes: they are values of all members but those that are written after them.
        r.write_bytes(0, 1);
        (&raw mut (*r).backend.transforms).write(Transforms::NONE);
        (&raw mut (*r).own).write(HashMap::new());
        (*r).context = context;
        new.assume_init()
    }
    /// One for another thread, which sees all as this one does now. None if Direct3D has none. Only the thread that draws may lend.
    pub unsafe fn lend(moment: &Moment) -> Option<Box<Recorder>> {
        let game = &*Renderer::game().0;
        let host = game.host.as_ref()?;
        let found = free().pop();
        let mut r = match found {
            Some(r) => r,
            None => {
                let mut context = null_mut();
                if (*host.screen).device.CreateDeferredContext(0, &mut context) < 0 || context.is_null() {
                    return None;
                }
                Self::new(context)
            }
        };
        let to = &raw mut *r;
        // Copies of what others own: `MaybeUninit` never drops them.
        core::ptr::copy_nonoverlapping(host.screen, (*to).screen.as_mut_ptr(), 1);
        (*(*to).screen.as_mut_ptr()).context = Any((*to).context);
        core::ptr::copy_nonoverlapping(host, (*to).host.as_mut_ptr(), 1);
        let own = (*to).host.as_mut_ptr();
        ((*own).screen, (*own).samplers, (*own).delete_buffer) = ((*to).screen.as_ptr(), &raw mut (*to).samplers, nobody_frees);
        (*to).backend.host = own;

        core::ptr::copy_nonoverlapping(&raw const game.transforms, (*to).before.as_mut_ptr(), 1);
        core::ptr::copy_nonoverlapping(&raw const game.states, (*to).states.as_mut_ptr(), 1);
        core::ptr::copy_nonoverlapping(&raw const game.lit, (*to).lit.as_mut_ptr(), 1);
        (*to).numbers = *moment.numbers;
        (*to).wind = moment.wind;
        (*to).shadows = moment.shadows;

        let world = (*to).world.as_mut_ptr();
        core::ptr::copy_nonoverlapping((*(engine().world)()).with_settings(), world, 1);
        let (constants, transforms, tree, light, detail) = Renderer(to.cast()).told();
        (*world).constants = constants;
        (*world).transforms = transforms;
        (*world).tree = tree.cast();
        (*world).model = light.cast();
        (*world).detail = detail.cast();
        (*world).frame.camera_from(&raw const (*to).numbers);
        Some(r)
    }
    /// For the next one that needs it
    pub fn give_back(self: Box<Self>) {
        free().push(self);
    }

    /// Writes down what `draw` draws on this thread. None if that can't be used.
    pub unsafe fn record(&mut self, onto: &Onto, from: &SeenFrom, draw: impl FnOnce()) -> Option<Recording> {
        struct Leave;
        impl Drop for Leave {
            fn drop(&mut self) {
                NOW.set(null_mut());
                states::plain_samplers(false);
            }
        }
        let r = Renderer((&raw mut *self).cast());
        r.forget(false);
        (*r.0).counts = zeroed();
        (*r.0).lanes = zeroed();
        core::ptr::copy_nonoverlapping(self.lit.as_ptr(), &raw mut (*r.0).lit, 1);
        core::ptr::copy_nonoverlapping(self.before.as_ptr(), &raw mut (*r.0).transforms, 1);
        (*r.0).transforms.forget();
        self.failed = false;
        // Nothing that an earlier list has sent is known to be there.
        for own in self.own.values_mut() {
            (own.numbers.changed, own.numbers.kept) = (true, false);
        }

        NOW.set(&raw mut *self);
        let leave = Leave;
        if self.shadows {
            // As maps of shadows are drawn: see `Act::NoAnisotropy` of a picture
            states::plain_samplers(true);
        }
        if !self.shadows {
            core::ptr::copy_nonoverlapping(self.states.as_ptr(), &raw mut (*r.0).states, 1);
            (*r.0).states.nothing_is_set();
        }
        for (i, &to) in onto.colours.iter().enumerate() {
            r.target(i as u32, to);
        }
        r.depth(onto.depth);
        r.orders().part(onto.part);
        if self.shadows {
            r.stencil(&Stencil::OFF);
        }
        if let Some((view, project)) = from {
            r.transform(Transform::World, &Matrix::IDENTITY);
            r.transform(Transform::View, view);
            r.transform(Transform::Project, project);
        }
        draw();
        drop(leave);

        let mut list: Object = null_mut();
        let answer = (functions(self.context).FinishCommandList)(self.context, 0, (&raw mut list).cast());
        let made = (answer >= 0 && !list.is_null()).then(|| Recording { list, counts: core::ptr::read(&(*r.0).counts) });
        made.filter(|_| !self.failed)
    }

    /// The same places with buffers of its own
    unsafe fn own_buffers(&mut self, all: &[BufferRecord]) -> Vec<BufferRecord> {
        let device = (*self.screen.as_ptr()).device;
        let mut own = Vec::with_capacity(all.len());
        for record in all {
            let of = record.buffer();
            if of.is_null() {
                continue;
            }
            let size = (*of.add(NUMBERS).cast::<Numbers>()).size;
            let known = self.own.get(&(of as usize)).filter(|own| own.numbers.size == size);
            if known.is_none() {
                match OwnBuffer::like(of, device) {
                    Some(new) => _ = self.own.insert(of as usize, new),
                    None => {
                        self.failed = true;
                        _ = self.own.insert(of as usize, OwnBuffer::with(null_mut(), of));
                    }
                }
            }
            let buffer = &raw mut **self.own.get_mut(&(of as usize)).unwrap_unchecked();
            own.push(record.with(buffer.cast()));
        }
        own
    }
}
impl Drop for Recorder {
    fn drop(&mut self) {
        // SAFETY: its own
        unsafe {
            binding::forget_buffers(&raw mut self.backend.constants.0, nobody_frees);
            self.own.clear();
            Any(self.context).Release();
        }
    }
}

impl Renderer {
    /// `None` for the thread that draws, which uses those of the shaders themselves
    pub(super) unsafe fn own_buffers_of(self, table: *const Table) -> Option<Vec<BufferRecord>> {
        let recorder = NOW.get();
        (!recorder.is_null() && self.0 == recorder.cast()).then(|| (*recorder).own_buffers((*table).buffers()))
    }
    /// Has the graphics card do what another thread has written down. Everything is bound afterwards as it was.
    pub(in crate::graphics) unsafe fn replay(self, r: &Recording) {
        const AS_BEFORE: i32 = 1;
        (functions(self.context()).ExecuteCommandList)(self.context(), r.list, AS_BEFORE);
        (*self.0).counts.add(&r.counts);
    }
}
impl Counts {
    fn add(&mut self, other: &Counts) {
        let sum = |a: &mut u32, b: u32| *a = a.wrapping_add(b);
        sum(&mut self.triangles, other.triangles);
        sum(&mut self.vertices, other.vertices);
        sum(&mut self.draws, other.draws);
        sum(&mut self.vertex_shaders, other.vertex_shaders);
        sum(&mut self.pixel_shaders, other.pixel_shaders);
        sum(&mut self.transforms, other.transforms);
        sum(&mut self.targets, other.targets);
        sum(&mut self.depths, other.depths);
        for (to, from) in self.of_kinds.iter_mut().flatten().zip(other.of_kinds.iter().flatten()) {
            sum(&mut to.vertices, from.vertices);
            sum(&mut to.draws, from.draws);
        }
    }
}

/// What a thread has written down: `ID3D11CommandList`
pub(in crate::graphics) struct Recording {
    list: Object,
    counts: Counts,
}
// SAFETY: a list does not change any more, and any thread may have it.
unsafe impl Send for Recording {}
impl Drop for Recording {
    fn drop(&mut self) {
        // SAFETY: its own
        unsafe { Any(self.list).Release() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_of_other_threads_are_added() {
        // SAFETY: only numbers
        let [mut all, mut other]: [Counts; 2] = unsafe { zeroed() };
        (all.draws, other.draws, other.triangles, other.targets) = (2, 3, 100, 1);
        other.of_kinds[1][TREE_SUM] = Sum { vertices: 7, draws: 1 };
        all.add(&other);
        all.add(&other);
        assert_eq!((all.draws, all.triangles, all.targets), (8, 200, 2));
        assert_eq!((all.of_kinds[1][TREE_SUM].vertices, all.of_kinds[1][TREE_SUM].draws, all.of_kinds[0][TREE_SUM].draws), (14, 2, 0));
    }
    #[test]
    fn a_thread_without_a_recorder_draws_for_the_game() {
        assert!(backend_now().is_null() && world_now().is_none() && trees_now().is_none());
        assert_eq!(Renderer::game().0, (&raw const xr_rs_backend).cast_mut().cast());
    }
}

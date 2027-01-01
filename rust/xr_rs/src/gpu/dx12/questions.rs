//! Questions to the graphics card that it answers some frames later: the time, and how much was drawn.

use super::gpu::gpu;
use super::line;
use super::memory::{bytes, committed};
use super::objects::{Answer, Device1, Object};
use super::thing::{self, Body};
use core::cell::Cell;
use windows::core::Result;
use windows::Win32::Graphics::Direct3D12::*;

#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub enum Question {
    /// How many samples were seen: a `u64`
    Seen = 1,
    /// A `u64`, in [`Ticks`]
    Time = 2,
    /// [`Ticks`]
    Ticks = 3,
    /// What the parts of the card did: `D3D12_QUERY_DATA_PIPELINE_STATISTICS`
    Counts = 4,
}
/// Ticks a second, and whether times of this stretch are worth nothing
#[repr(C)]
#[derive(Default)]
pub struct Ticks {
    pub frequency: u64,
    pub disjoint: i32,
}

/// One question, with a heap of its own. They are few and live long.
pub struct Asked {
    kind: Question,
    heap: Option<ID3D12QueryHeap>,
    /// Where the answer goes, and its place for the processor
    to: Option<(ID3D12Resource, *const u8)>,
    /// The batch that it ended in
    batch: Cell<u64>,
}
impl Asked {
    unsafe fn new(kind: Question) -> Result<Self> {
        let heap_kind = match kind {
            Question::Seen => D3D12_QUERY_HEAP_TYPE_OCCLUSION,
            Question::Time => D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
            Question::Counts => D3D12_QUERY_HEAP_TYPE_PIPELINE_STATISTICS,
            Question::Ticks => return Ok(Self { kind, heap: None, to: None, batch: Cell::new(0) }),
        };
        let mut heap = None;
        gpu().device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: heap_kind, Count: 1, NodeMask: 0 }, &mut heap)?;
        let resource = committed(&gpu().device, D3D12_HEAP_TYPE_READBACK, &bytes(256, D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_COPY_DEST, None)?;
        let mut at = core::ptr::null_mut();
        resource.Map(0, None, Some(&mut at))?;
        Ok(Self { kind, heap, to: Some((resource, at.cast())), batch: Cell::new(0) })
    }
    fn of(&self) -> D3D12_QUERY_TYPE {
        match self.kind {
            Question::Seen => D3D12_QUERY_TYPE_OCCLUSION,
            Question::Counts => D3D12_QUERY_TYPE_PIPELINE_STATISTICS,
            _ => D3D12_QUERY_TYPE_TIMESTAMP,
        }
    }
}
impl Drop for Asked {
    fn drop(&mut self) {
        if let Some((resource, _)) = self.to.take() {
            gpu().retire(resource);
        }
        if let Some(heap) = self.heap.take() {
            gpu().retire(super::memory::Gone::Questions(heap));
        }
    }
}

/// False if Direct3D refuses
/// # Safety
/// For all of these: the objects are living ones from here.
pub unsafe fn make(_device: Device1, kind: Question, to: &mut Object) -> bool {
    let Ok(asked) = Asked::new(kind) else { return false };
    *to = thing::new(Body::Asked(asked));
    true
}
/// Not for the time, which only ends
/// # Safety
/// See [`make`]
pub unsafe fn begin(context: Object, question: Object) {
    if let Some(Asked { heap: Some(heap), .. }) = thing::asked(question) {
        let line = line::line(context);
        line.list().BeginQuery(heap, thing::asked(question).unwrap().of(), 0);
        line.begin_question(question);
    }
}
/// # Safety
/// See [`make`]
pub unsafe fn end(context: Object, question: Object) {
    let Some(asked) = thing::asked(question) else { return };
    let line = line::line(context);
    if asked.kind == Question::Time || line.end_question(question) {
        end_in(line.list(), question);
    } else if asked.heap.is_none() {
        asked.batch.set(gpu().draws.now());
    }
}
/// # Safety
/// See [`make`]. It began in this list, if it is a question that begins.
pub unsafe fn end_in(list: &ID3D12GraphicsCommandList, question: Object) {
    let Some(asked) = thing::asked(question) else { return };
    asked.batch.set(gpu().draws.now());
    if let (Some(heap), Some((to, _))) = (&asked.heap, &asked.to) {
        list.EndQuery(heap, asked.of(), 0);
        list.ResolveQueryData(heap, asked.of(), 0, 1, to, 0);
    }
}
/// `Ok(false)`: not known yet. It does not hurry the card.
/// # Safety
/// See [`make`]. `T` is what this kind of question is answered with.
pub unsafe fn answer<T>(_context: Object, question: Object, to: &mut T) -> core::result::Result<bool, Answer> {
    const WRONG: Answer = 0x8007_0057_u32 as i32; // E_INVALIDARG
    let asked = thing::asked(question).ok_or(WRONG)?;
    if gpu().draws.done() < asked.batch.get() {
        return Ok(false);
    }
    if asked.kind == Question::Ticks {
        let ticks = Ticks { frequency: gpu().queue.GetTimestampFrequency().map_err(|e| e.code().0)?, disjoint: 0 };
        core::ptr::copy_nonoverlapping((&raw const ticks).cast::<u8>(), (to as *mut T).cast(), size_of::<T>().min(size_of::<Ticks>()));
    } else if let Some((_, from)) = &asked.to {
        core::ptr::copy_nonoverlapping(*from, (to as *mut T).cast(), size_of::<T>().min(256));
    }
    Ok(true)
}
/// The card gets all orders so far right now.
/// # Safety
/// See [`make`]. No question is open.
pub unsafe fn flush(context: Object) {
    line::line(context).send();
}

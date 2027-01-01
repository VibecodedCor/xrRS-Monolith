//! Questions to the graphics card that it answers some frames later: the time, and how much was drawn.

use super::gpu::{gpu, Result};
use super::line;
use super::memory::Gone;
use super::objects::{Answer, Device1, Object};
use super::thing::{self, Body};
use ash::vk;
use core::cell::Cell;

#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub enum Question {
    /// How many samples were seen: a `u64`
    Seen = 1,
    /// A `u64`, in [`Ticks`]
    Time = 2,
    /// [`Ticks`]
    Ticks = 3,
    /// What the parts of the card did: `D3D11_QUERY_DATA_PIPELINE_STATISTICS`, eleven `u64`
    Counts = 4,
}
/// Ticks a second, and whether times of this stretch are worth nothing
#[repr(C)]
#[derive(Default)]
pub struct Ticks {
    pub frequency: u64,
    pub disjoint: i32,
}
const COUNTS: usize = 11;

/// One question, with a pool of its own. They are few and live long.
pub struct Asked {
    kind: Question,
    pool: Option<vk::QueryPool>,
    /// The batch that it ended in
    batch: Cell<u64>,
}
impl Asked {
    unsafe fn new(kind: Question) -> Result<Self> {
        let info = match kind {
            Question::Seen => vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::OCCLUSION),
            Question::Time => vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP),
            // All eleven, in the same order as Direct3D has them
            Question::Counts if gpu().has.counts => vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::PIPELINE_STATISTICS).pipeline_statistics(vk::QueryPipelineStatisticFlags::from_raw((1 << COUNTS) - 1)),
            Question::Counts => return Err(vk::Result::ERROR_FEATURE_NOT_PRESENT.into()),
            Question::Ticks => return Ok(Self { kind, pool: None, batch: Cell::new(0) }),
        };
        Ok(Self { kind, pool: Some(gpu().device.create_query_pool(&info.query_count(1), None)?), batch: Cell::new(0) })
    }
}
impl Drop for Asked {
    fn drop(&mut self) {
        if let Some(pool) = self.pool.take() {
            gpu().retire(Gone::Questions(pool));
        }
    }
}

/// False if Vulkan refuses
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
    let Some(Asked { kind, pool: Some(pool), .. }) = thing::asked(question) else { return };
    let line = line::line(context);
    line.stop_drawing();
    gpu().device.cmd_reset_query_pool(line.list(), *pool, 0, 1);
    let how = if *kind == Question::Seen { vk::QueryControlFlags::PRECISE } else { vk::QueryControlFlags::empty() };
    gpu().device.cmd_begin_query(line.list(), *pool, 0, how);
    line.question = Some(*pool);
}
/// # Safety
/// See [`make`]
pub unsafe fn end(context: Object, question: Object) {
    let Some(asked) = thing::asked(question) else { return };
    asked.batch.set(gpu().draws.now());
    let Some(pool) = asked.pool else { return };
    let (line, device) = (line::line(context), &gpu().device);
    line.stop_drawing();
    if asked.kind == Question::Time {
        device.cmd_reset_query_pool(line.list(), pool, 0, 1);
        device.cmd_write_timestamp2(line.list(), vk::PipelineStageFlags2::ALL_COMMANDS, pool, 0);
    } else if line.question.take().is_some() {
        device.cmd_end_query(line.list(), pool, 0);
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
    let to = (to as *mut T).cast::<u8>();
    if let Some(pool) = asked.pool {
        let mut all = [0u64; COUNTS];
        let count = if asked.kind == Question::Counts { COUNTS } else { 1 };
        // One answer of so many numbers
        let all = core::slice::from_raw_parts_mut(all.as_mut_ptr().cast::<[u64; COUNTS]>(), 1);
        match gpu().device.get_query_pool_results(pool, 0, all, vk::QueryResultFlags::TYPE_64) {
            Ok(()) => core::ptr::copy_nonoverlapping(all.as_ptr().cast::<u8>(), to, size_of::<T>().min(count * 8)),
            Err(_) => return Ok(false),
        }
    } else {
        let ticks = Ticks { frequency: (1e9 / f64::from(gpu().limits.timestamp_period)) as u64, disjoint: 0 };
        core::ptr::copy_nonoverlapping((&raw const ticks).cast::<u8>(), to, size_of::<T>().min(size_of::<Ticks>()));
    }
    Ok(true)
}
/// The card gets all orders so far right now.
/// # Safety
/// See [`make`]. No question is open.
pub unsafe fn flush(context: Object) {
    line::line(context).send();
}

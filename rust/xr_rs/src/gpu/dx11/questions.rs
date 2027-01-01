//! Questions to the graphics card that it answers some frames later: the time, and how much was drawn.

use super::buffers::functions;
use super::objects::{Answer, Device1, Object, QueryDesc};

/// `D3D11_QUERY`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub enum Question {
    /// How many samples were seen: a `u64`
    Seen = 1,
    /// A `u64`, in [`Ticks`]
    Time = 2,
    /// [`Ticks`]
    Ticks = 3,
    /// What the parts of the card did: `D3D11_QUERY_DATA_PIPELINE_STATISTICS`
    Counts = 4,
}
/// `D3D11_QUERY_DATA_TIMESTAMP_DISJOINT`: ticks a second, and whether times of this stretch are worth nothing
#[repr(C)]
#[derive(Default)]
pub struct Ticks {
    pub frequency: u64,
    pub disjoint: i32,
}

/// False if Direct3D refuses
/// # Safety
/// For all of these: the objects are living ones of one graphics card.
pub unsafe fn make(device: Device1, kind: Question, to: &mut Object) -> bool {
    device.CreateQuery(&QueryDesc { kind: kind as u32, misc: 0 }, to) >= 0
}
/// Not for the time, which only ends
/// # Safety
/// See [`make`]
pub unsafe fn begin(context: Object, question: Object) {
    (functions(context).Begin)(context, question);
}
/// # Safety
/// See [`make`]
pub unsafe fn end(context: Object, question: Object) {
    (functions(context).End)(context, question);
}
/// `Ok(false)`: not known yet. It does not hurry the card.
/// # Safety
/// See [`make`]. `T` is what this kind of question is answered with.
pub unsafe fn answer<T>(context: Object, question: Object, to: &mut T) -> Result<bool, Answer> {
    const DO_NOT_FLUSH: u32 = 1; // D3D11_ASYNC_GETDATA_DONOTFLUSH
    match (functions(context).GetData)(context, question, (to as *mut T).cast(), size_of::<T>() as u32, DO_NOT_FLUSH) {
        0 => Ok(true),
        1 => Ok(false),
        error => Err(error),
    }
}
/// The card gets all orders so far right now.
/// # Safety
/// See [`make`]
pub unsafe fn flush(context: Object) {
    (functions(context).Flush)(context);
}

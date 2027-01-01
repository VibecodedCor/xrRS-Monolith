//! Orders that other threads write down, for the one that draws: `ID3D11CommandList`.

use super::buffers::functions;
use super::objects::{Device1, Object};
use core::ptr::null_mut;

/// What a thread writes its orders to. None if Direct3D has none
/// # Safety
/// For all of these: the objects are living ones of one graphics card.
pub unsafe fn new(device: Device1) -> Option<Object> {
    let mut context = null_mut();
    let answer = device.CreateDeferredContext(0, &mut context);
    (answer >= 0 && !context.is_null()).then_some(context)
}
/// All orders since the last time. Nothing is bound there afterwards.
/// # Safety
/// See [`new`]
pub unsafe fn finish(context: Object) -> Option<Object> {
    let mut list: Object = null_mut();
    let answer = (functions(context).FinishCommandList)(context, 0, (&raw mut list).cast());
    (answer >= 0 && !list.is_null()).then_some(list)
}
/// Has the graphics card do them. Everything is bound afterwards as it was.
/// # Safety
/// See [`new`]
pub unsafe fn replay(context: Object, list: Object) {
    const AS_BEFORE: i32 = 1;
    (functions(context).ExecuteCommandList)(context, list, AS_BEFORE);
}

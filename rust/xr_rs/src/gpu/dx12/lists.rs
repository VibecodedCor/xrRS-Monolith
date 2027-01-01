//! Orders that other threads write down, for the one that draws. How is in the line of each back end.

use super::line;
use super::objects::{Device1, Object};

/// What a thread writes its orders to. None if there can be none
/// # Safety
/// For all of these: the objects are living ones of one graphics card.
pub unsafe fn new(_device: Device1) -> Option<Object> {
    line::line_new()
}
/// All orders since the last time. Nothing is bound there afterwards.
/// # Safety
/// See [`new`]
pub unsafe fn finish(context: Object) -> Option<Object> {
    line::line_finish(context)
}
/// Has the graphics card do them. Everything is bound afterwards as it was.
/// # Safety
/// See [`new`]
pub unsafe fn replay(context: Object, list: Object) {
    line::line_replay(context, list);
}

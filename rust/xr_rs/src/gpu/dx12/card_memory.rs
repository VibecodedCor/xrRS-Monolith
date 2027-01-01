//! How much memory of the graphics card vertices, indices and render targets take, for the command `stat_memory`.

use super::objects::{Any, Object};
use super::thing;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// `XrRsCardMemory`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Vertices,
    Indices,
    Targets,
}
static USED: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];

/// Of a DXGI_FORMAT. 0 for those that no render target has.
pub fn pixel_bytes(format: u32) -> u32 {
    match format {
        1..=4 => 16,
        5..=8 => 12,
        9..=22 => 8,
        23..=47 | 87..=93 => 4,
        48..=59 | 85 | 86 | 115 => 2,
        60..=65 => 1,
        _ => 0,
    }
}
/// Without smaller sizes and samples
unsafe fn size(object: Object) -> u32 {
    match (thing::picture(object), thing::buffer(object)) {
        (Some(p), _) => p.form.size[0] * p.form.size[1] * pixel_bytes(p.form.format),
        (_, Some(b)) => b.size,
        _ => 0,
    }
}
/// Counts an object that was just made.
/// # Safety
/// `object` must be a living one of that kind, or null.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_card_memory_add(kind: Kind, object: Object) {
    USED[kind as usize].fetch_add(size(object), Relaxed);
}
/// The caller is about to give up an object. It counts until the last one does.
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_card_memory_remove(kind: Kind, object: Object) {
    if object.is_null() {
        return;
    }
    Any(object).AddRef();
    if Any(object).Release() <= 1 {
        USED[kind as usize].fetch_sub(size(object), Relaxed);
    }
}
/// In bytes
#[no_mangle]
pub extern "C" fn xr_rs_card_memory_used(kind: Kind) -> u32 {
    USED[kind as usize].load(Relaxed)
}

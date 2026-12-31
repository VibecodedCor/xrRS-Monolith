//! How much memory of the graphics card vertices, indices and render targets take, for the command `stat_memory`.
//!
//! X-Ray had this in `stats_manager.cpp`, where threads that load at the same time could lose some of it.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::context::Object;
use super::objects::{Any, Buffer, BufferDesc, Texture2d, Texture2dDesc};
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
fn pixel_bytes(format: u32) -> u32 {
    match format {
        1..=4 => 16,
        5..=8 => 12,
        9..=22 => 8,
        23..=47 => 4,
        48..=59 => 2,
        60..=65 => 1,
        _ => 0,
    }
}
/// Without smaller sizes and samples
unsafe fn size(kind: Kind, object: Object) -> u32 {
    if kind == Kind::Targets {
        let mut desc = Texture2dDesc::default();
        Texture2d(object).GetDesc(&mut desc);
        desc.width * desc.height * pixel_bytes(desc.format)
    } else {
        let mut desc = BufferDesc::default();
        Buffer(object).GetDesc(&mut desc);
        desc.size
    }
}

// ---- C interface, only for rigs: xr_rs_card_memory.h of oracle/common/last_layers.sh ----

/// Counts an object that was just made.
/// # Safety
/// `object` must be a living one of that kind, or null.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_card_memory_add(kind: Kind, object: Object) {
    if !object.is_null() {
        USED[kind as usize].fetch_add(size(kind, object), Relaxed);
    }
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
        USED[kind as usize].fetch_sub(size(kind, object), Relaxed);
    }
}
/// In bytes
#[no_mangle]
pub extern "C" fn xr_rs_card_memory_used(kind: Kind) -> u32 {
    USED[kind as usize].load(Relaxed)
}

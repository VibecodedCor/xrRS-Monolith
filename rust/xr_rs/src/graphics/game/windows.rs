//! The windows of Dear ImGui over the picture: when what [`editor_windows`](crate::gpu::api::editor_windows) draws is made, and goes.

use super::screen::{forget_bound, screen, Foreign};
use crate::dear_imgui as ui;
use crate::gpu::api::editor_windows::{xr_rs_windows_draw, xr_rs_windows_forget, xr_rs_windows_free, xr_rs_windows_make, xr_rs_windows_new};
use crate::gpu::api::Object;
use crate::gpu::marks::wide;
use crate::gpu::timeline::{xr_rs_timeline_scope_begin, xr_rs_timeline_scope_end, NO_SCOPE};
use crate::graphics::editor_windows::Host;
use crate::graphics::settings::ps_r__gpu_timeline;

use crate::graphics::editor_windows::Blob;
use core::ffi::{c_char, c_void};
type Answer = i32;
#[allow(clashing_extern_declarations)]
extern "system" {
    fn D3DCompile(
        text: *const u8, size: usize, name: *const c_char, macros: *const c_void, includes: *const c_void, entry: *const c_char, target: *const c_char, flags: u32, more_flags: u32,
        to: *mut Blob, errors: *mut Blob,
    ) -> Answer;
}

unsafe extern "C-unwind" fn letters(size: &mut [u32; 2]) -> *const u8 {
    ui::letters(size)
}
unsafe extern "C-unwind" fn named(picture: Object) {
    ui::picture(picture);
}
/// The graphics card is there, or goes.
pub(crate) unsafe fn card(on: bool) {
    ui::has_card(on);
    if on {
        // The driver keeps the context.
        let _foreign = Foreign::begin();
        let s = screen();
        xr_rs_windows_new((*s).device, (*s).context.0, &Host { compile: D3DCompile, letters, named });
    } else {
        xr_rs_windows_free();
    }
}
/// The screen is about to change, or has.
pub(crate) unsafe fn card_reset(is_over: bool) {
    if is_over { xr_rs_windows_make(true) } else { xr_rs_windows_forget() }
}
pub(crate) unsafe fn frame(seconds: f32) {
    ui::frame(seconds);
    xr_rs_windows_make(false);
}
/// The page of times shows with this name what the windows themselves take.
pub(crate) unsafe fn draw() {
    let scope = if ps_r__gpu_timeline.get() != 0 { xr_rs_timeline_scope_begin(wide!("imgui").as_ptr()) } else { NO_SCOPE };
    xr_rs_windows_draw(&*ui::draw());
    forget_bound();
    if scope != NO_SCOPE {
        xr_rs_timeline_scope_end(scope);
    }
}

//! The marks on the level and on characters that are drawn: bullet holes, blood and the like. They are there as long as a level is.

use super::{numbers, parts, things, Measured};
use crate::graphics::scene::draw::Step;
use crate::graphics::scene::xr_rs_scene_sees;
use crate::graphics::wallmark::{Camera, Marks};
use core::ptr::{null_mut, NonNull};
use core::sync::atomic::{AtomicPtr, Ordering};

static MARKS: AtomicPtr<Marks> = AtomicPtr::new(null_mut());

pub(in crate::graphics) fn game() -> Option<&'static Marks> {
    // SAFETY: they go with the level, when nobody uses it any more.
    unsafe { MARKS.load(Ordering::Acquire).as_ref() }
}
pub(in crate::graphics) fn begin() {
    end();
    MARKS.store(Box::into_raw(Box::default()), Ordering::Release);
}
pub(in crate::graphics) fn end() {
    if let Some(gone) = NonNull::new(MARKS.swap(null_mut(), Ordering::AcqRel)) {
        // SAFETY: made in `begin`; as in `game`
        drop(unsafe { Box::from_raw(gone.as_ptr()) });
    }
}

unsafe extern "C" fn is_sector_visible(sector: u32) -> bool {
    xr_rs_scene_sees(parts().scene, sector)
}
/// Parts of the level and of things that are marks themselves
unsafe extern "C-unwind" fn level() {
    things::draw(parts().scene, Step::Marks);
}
pub(super) unsafe fn draw() {
    let Some(marks) = game() else { return };
    let (p, n) = (parts(), numbers());
    (p.measure)(Measured::Marks, true);
    let mut camera = Camera {
        frustum: &*p.view,
        project: &mut (*n).project,
        view: &mut (*n).view,
        eye: (*n).position,
        direction: (*n).direction,
        top: (*n).top,
        now: *p.time,
        frame: *p.frame,
        is_sector_visible,
        level,
    };
    (p.marks_seen)(&marks.draw(&mut camera));
    (p.measure)(Measured::Marks, false);
}

/// Null without a level
#[no_mangle]
pub extern "C" fn xr_rs_wm_game() -> *const Marks {
    game().map_or(core::ptr::null(), |marks| marks)
}

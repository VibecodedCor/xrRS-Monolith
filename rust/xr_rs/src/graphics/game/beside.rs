//! Work of the renderer that waits for a moment of the frame.

use crate::graphics::model_pool::xr_rs_pool_delete_due;
use std::sync::{Mutex, MutexGuard, PoisonError};

type Work = unsafe extern "C-unwind" fn();

/// For each picture, while the main thread does something else
static BESIDE: Mutex<Vec<Work>> = Mutex::new(Vec::new());
/// Once, before the next picture is drawn and while no other thread uses models
static BEFORE: Mutex<Vec<Work>> = Mutex::new(Vec::new());

fn list(which: &'static Mutex<Vec<Work>>) -> MutexGuard<'static, Vec<Work>> {
    which.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From now on this is done for each picture, or no longer.
pub(in crate::graphics) unsafe extern "C-unwind" fn beside(on: bool, work: Work) {
    let mut all = list(&BESIDE);
    all.retain(|&other| other as usize != work as usize);
    if on {
        all.push(work);
    }
}
pub(super) unsafe extern "C" fn before(work: Work) {
    list(&BEFORE).push(work);
}

/// The thread for that does what there is for this picture.
pub(crate) unsafe fn parallel_render() {
    let all = list(&BESIDE).clone();
    for work in all {
        work();
    }
}
/// What is done here can add to the list.
pub(crate) unsafe fn before_picture() {
    loop {
        let all = core::mem::take(&mut *list(&BEFORE));
        if all.is_empty() {
            return;
        }
        for work in all {
            work();
        }
    }
}
/// Models that the game gave back
pub(crate) unsafe fn delete_models() {
    xr_rs_pool_delete_due(true);
}
/// The renderer has ended.
pub(crate) fn forget() {
    list(&BESIDE).clear();
}

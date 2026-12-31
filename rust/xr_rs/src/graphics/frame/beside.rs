//! The parts of the level in the shadow maps of lamps are found on another thread, and with `r2_mt_render` drawn there too, while this one draws the maps before them.
//! Whoever comes first to a lamp does it, so nobody waits for a thread that has not started.

use super::{Host, Maps};
use crate::graphics::lamp::Lamp;
use crate::graphics::renderer::recording::draws_lamps;
use core::sync::atomic::{AtomicU32, Ordering};

const FREE: u32 = 0;
const TAKEN: u32 = 1;
const DONE: u32 = 2;

pub struct Jobs {
    /// In the order of drawing
    lamps: Vec<(*mut Lamp, AtomicU32)>,
}
// Safety: a lamp stays where it is while its picture is drawn, and only the thread that has taken it touches it.
unsafe impl Sync for Jobs {}

impl Jobs {
    fn take(&self, at: usize) -> bool {
        self.lamps[at].1.compare_exchange(FREE, TAKEN, Ordering::Acquire, Ordering::Acquire).is_ok()
    }
    pub fn count(&self) -> usize {
        self.lamps.len()
    }
    /// What another thread does, or several. `draw`: gets each lamp once all of its level is found
    pub fn work(&self, mut draw: impl FnMut(*mut Lamp)) {
        for (at, (lamp, state)) in self.lamps.iter().enumerate() {
            if self.take(at) {
                // SAFETY: see above
                unsafe {
                    if (**lamp).is_new() {
                        Lamp::find_beside(*lamp);
                    }
                }
                draw(*lamp);
                state.store(DONE, Ordering::Release);
            }
        }
    }
}

pub struct Beside<'a> {
    host: &'a Host,
    jobs: &'a Jobs,
    next: usize,
    runs: bool,
}
impl<'a> Beside<'a> {
    /// `lamps`: the last one is drawn first. That one is not worth a thread, since it is drawn at once.
    ///
    /// # Safety
    /// They are living lamps.
    pub unsafe fn jobs(host: &Host, lamps: &[*mut Lamp]) -> Jobs {
        let mut jobs = Jobs { lamps: Vec::new() };
        if lamps.len() > 1 && (host.may_work_beside)() != 0 {
            // Those that stand still are drawn again too, though nobody has to look what they show.
            let draws = draws_lamps();
            let others = lamps[..lamps.len() - 1].iter().rev();
            jobs.lamps = others.filter(|&&lamp| (draws || (*lamp).is_new()) && Lamp::decor(lamp).next().is_none()).map(|&lamp| (lamp, AtomicU32::new(FREE))).collect();
        }
        jobs
    }
    pub fn begin(host: &'a Host, jobs: &'a Jobs) -> Self {
        let runs = !jobs.lamps.is_empty();
        if runs {
            (host.begin_lamps)(jobs);
        }
        Self { host, jobs, next: 0, runs }
    }
    /// Whether it was found for this lamp. If not, nobody else will do it now. To be asked for every lamp, in the order of drawing,
    /// before its lists are touched.
    pub fn take(&mut self, lamp: *mut Lamp) -> bool {
        let Some(at) = self.jobs.lamps[self.next..].iter().position(|job| job.0 == lamp) else { return false };
        let at = self.next + at;
        self.next = at + 1;
        if self.jobs.take(at) {
            return false;
        }
        let mut tries = 0;
        while self.jobs.lamps[at].1.load(Ordering::Acquire) != DONE {
            tries += 1;
            if tries < 1000 {
                core::hint::spin_loop();
            } else {
                std::thread::yield_now();
            }
        }
        true
    }
}
impl Drop for Beside<'_> {
    fn drop(&mut self) {
        if self.runs {
            (self.host.wait_beside)(Maps::Lamps);
        }
    }
}

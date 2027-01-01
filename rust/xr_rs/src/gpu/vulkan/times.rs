//! Where the time of a frame goes, for the log: with `--gpu-times` on the command line. Without it one flag is looked at.

use core::arch::x86_64::_rdtsc;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;

/// What is measured. The times of `Pipeline` and `Begin` are also in those of `Draw`.
#[derive(Clone, Copy)]
pub enum Of {
    /// Draws of the thread that draws, and of the others
    Draw,
    DrawBeside,
    /// Looking for a pipeline, and making one
    Pipeline,
    /// Barriers, and targets that change
    Begin,
    Replay,
    /// Orders go to the graphics card.
    Send,
    /// The next picture of the window, and showing it
    Take,
    Show,
    /// For the graphics card
    Wait,
}
const NAMES: [&str; 9] = ["draws", "draws by other threads", "pipelines", "barriers and targets", "lists of other threads", "sending", "next picture of the window", "showing it", "waiting for the graphics card"];
const COUNT: usize = NAMES.len();
/// The log gets the averages of so many frames.
const FRAMES: u32 = 1000;

static IS_ON: AtomicBool = AtomicBool::new(false);
pub fn begin() {
    IS_ON.store(std::env::args().any(|a| a.trim_start_matches('-') == "gpu-times"), Relaxed);
}

#[derive(Clone, Copy, Default)]
pub struct Times {
    ticks: [u64; COUNT],
    counts: [u64; COUNT],
}
/// 0 if nobody wants to know
#[inline(always)]
pub fn start() -> u64 {
    // SAFETY: every processor with 64 bits has it.
    if IS_ON.load(Relaxed) { unsafe { _rdtsc() } } else { 0 }
}
impl Times {
    #[inline(always)]
    pub fn end(&mut self, of: Of, start: u64) {
        if start != 0 {
            // SAFETY: see above
            self.ticks[of as usize] += unsafe { _rdtsc() }.saturating_sub(start);
            self.counts[of as usize] += 1;
        }
    }
    /// Those of another thread, which has only drawn
    pub fn add_beside(&mut self, other: &Times) {
        self.ticks[Of::DrawBeside as usize] += other.ticks[Of::Draw as usize];
        self.counts[Of::DrawBeside as usize] += other.counts[Of::Draw as usize];
    }
}

/// Of the thread that draws
#[derive(Default)]
pub struct Report {
    since: Option<(Instant, u64)>,
    frames: u32,
}
impl Report {
    pub fn frame(&mut self, times: &mut Times) {
        let now = start();
        if now == 0 {
            return;
        }
        let &mut (begin, ticks) = self.since.get_or_insert((Instant::now(), now));
        self.frames += 1;
        if self.frames <= FRAMES {
            return;
        }
        let all = begin.elapsed().as_secs_f64() * 1e6;
        let each = all / now.saturating_sub(ticks).max(1) as f64 / f64::from(FRAMES);
        super::events::say(&format!("* Vulkan: {:.0} us for a frame, average of {FRAMES}. Of these:", all / f64::from(FRAMES)));
        for (i, name) in NAMES.iter().enumerate() {
            super::events::say(&format!("*   {:>7.1} us {name}, {:.1} times", times.ticks[i] as f64 * each, times.counts[i] as f64 / f64::from(FRAMES)));
        }
        *times = Times::default();
        *self = Self::default();
    }
}

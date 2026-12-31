//! The clock of Windows, `CPU`, and the clocks of the game, which stand still while it is paused

use super::crt::timeBeginPeriod;
use crate::core_math::start::Clocks;
use crate::frame_time::{Clock, Counter};
use crate::windows_api::QueryPerformanceCounter;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

variables_for_cpp! {
    /// Ticks of Windows' clock in a second
    "?qpc_freq@CPU@@3_KA" TICKS_PER_SECOND: u64 = 0;
    /// Ticks that it takes to ask
    "?qpc_overhead@CPU@@3_KA" TICKS_TO_ASK: u64 = 0;
    "?g_bEnableStatGather@@3HA" MEASURES: i32 = 0;
}
/// Steps of the processor in a second
static STEPS_PER_SECOND: AtomicU64 = AtomicU64::new(0);
static STEPS_TO_ASK: AtomicU64 = AtomicU64::new(0);
/// How often somebody asked. The statistics set it back
pub static ASKED: AtomicU32 = AtomicU32::new(0);

/// `CPU::GetCLK`: the time in steps of the processor
pub fn steps() -> u64 {
    // SAFETY: every processor that the game runs on counts them.
    unsafe { core::arch::x86_64::_rdtsc() }
}
pub fn steps_per_second() -> u64 {
    STEPS_PER_SECOND.load(Relaxed)
}

/// The time in ticks
pub fn now() -> u64 {
    let mut now = 0;
    // SAFETY: it only writes the time.
    unsafe { QueryPerformanceCounter(&mut now) };
    // Threads that count at the same time may lose one.
    ASKED.store(ASKED.load(Relaxed).wrapping_add(1), Relaxed);
    now
}

/// `CPU::Detect`: before there is a second thread
pub(super) fn begin() {
    let clocks = Clocks::read();
    // SAFETY: nobody else runs yet.
    unsafe {
        TICKS_PER_SECOND = clocks.ticks;
        TICKS_TO_ASK = clocks.ticks_to_ask;
        // Windows' clock for sleeping and waiting goes on in steps of 1 ms.
        timeBeginPeriod(1);
    }
    STEPS_PER_SECOND.store(clocks.steps, Relaxed);
    STEPS_TO_ASK.store(clocks.steps_to_ask, Relaxed);
}

pub(super) fn describe_processor() {
    crate::core_math::processor::describe(steps_per_second(), STEPS_TO_ASK.load(Relaxed) as u32);
}

/// `CTimer_paused`: a clock that stands still while the game is paused
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PausedClock {
    base: BaseClock,
    speed: f32,
    spare: [u8; 4],
    changed_real: u64,
    changed: u64,
    /// When it was paused
    since: u64,
}
const _: () = assert!(size_of::<PausedClock>() == 64 && core::mem::offset_of!(PausedClock, speed) == 32);

/// `CTimerBase`. A struct of its own, because Visual Studio puts nothing of the class above into the room behind the last member.
#[repr(C)]
#[derive(Clone, Copy)]
struct BaseClock {
    start: u64,
    paused_at: u64,
    pauses: u64,
    is_paused: bool,
}

impl PausedClock {
    pub const fn new() -> Self {
        PausedClock { base: BaseClock { start: 0, paused_at: 0, pauses: 0, is_paused: false }, speed: 1.0, spare: [0; 4], changed_real: 0, changed: 0, since: 0 }
    }
    /// It begins again with 0, unless it is paused.
    pub fn start(&mut self) {
        if !self.base.is_paused {
            self.base.start = now().wrapping_sub(self.base.pauses);
            (self.changed_real, self.changed) = (0, 0);
        }
    }
    pub fn state(&self) -> Clock {
        Clock {
            start: self.base.start,
            paused_at: self.base.paused_at,
            pauses: self.base.pauses,
            changed_real: self.changed_real,
            changed: self.changed,
            speed: self.speed,
            paused: self.base.is_paused.into(),
        }
    }
    pub fn ms(&self) -> u32 {
        self.state().ms(now(), &counter())
    }
    /// From now on
    pub fn speed(&self) -> f32 {
        self.speed
    }
    pub fn set_speed(&mut self, speed: f32) {
        let mut state = self.state();
        state.set_speed(speed, now(), &counter());
        (self.changed_real, self.changed, self.speed) = (state.changed_real, state.changed, state.speed);
    }
    fn pause(&mut self, on: bool) {
        if self.base.is_paused == on {
            return;
        }
        // SAFETY: it does not change any more.
        let to_ask = unsafe { TICKS_TO_ASK };
        let now = now().wrapping_sub(to_ask);
        if on {
            self.since = now;
            self.base.paused_at = self::now().wrapping_sub(self.base.start).wrapping_sub(to_ask).wrapping_sub(self.base.pauses);
        } else {
            self.base.pauses = self.base.pauses.wrapping_add(now.wrapping_sub(self.since));
        }
        self.base.is_paused = on;
    }
}

/// `CTimer::GetElapsed_ms`
///
/// # Safety
/// It is there.
pub unsafe fn milliseconds(clock: *const PausedClock) -> u32 {
    unsafe { clock.read_volatile() }.ms()
}

fn counter() -> Counter {
    // SAFETY: they do not change any more.
    unsafe { Counter { overhead: TICKS_TO_ASK, per_second: TICKS_PER_SECOND } }
}

static IS_PAUSED: AtomicBool = AtomicBool::new(false);

/// What so many ticks are
pub fn seconds(ticks: u64) -> f32 {
    // SAFETY: it is only set at the start.
    (ticks as f64 / unsafe { TICKS_PER_SECOND } as f64) as f32
}

/// Whether the game is paused
pub fn is_paused() -> bool {
    IS_PAUSED.load(Relaxed)
}
/// These stand still, or go on.
pub(crate) fn pause(on: bool, all: &mut [&mut PausedClock]) {
    if IS_PAUSED.swap(on, Relaxed) != on {
        all.iter_mut().for_each(|one| one.pause(on));
    }
}

for_cpp! {
    "?QPC@CPU@@YA_KXZ" fn qpc() -> u64 { now() }
}

/// As if the clocks had begun
#[cfg(test)]
pub(super) unsafe fn begin_for_tests() {
    TICKS_PER_SECOND = 1000;
}

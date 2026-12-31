//! The time of a frame: game clocks that can be sped up and paused, the time since the last frame and
//! its smoothing, and how long the frame limiter waits. Port of the arithmetic of `CTimer`
//! (`src/xrCore/FTimer.h`) and of `CRenderDevice::FrameMove` (`src/xrEngine/device.cpp`).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

/// `CPU::qpc_freq` and `CPU::qpc_overhead`: the counter of the processor's time
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Counter {
    pub per_second: u64,
    /// What it takes to read it
    pub overhead: u64,
}

/// `CTimer::State`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    pub start: u64,
    /// The time at which it stands while paused
    pub paused_at: u64,
    /// How long it has been paused
    pub pauses: u64,
    /// When the speed was last changed: in ticks of the counter and in ticks of this clock
    pub changed_real: u64,
    pub changed: u64,
    pub speed: f32,
    pub paused: u32,
}

/// (u64) of a double as x64 compilers do it
fn to_u64(v: f64) -> u64 {
    const HALF: f64 = 9_223_372_036_854_775_808.0;
    if v.is_nan() {
        1 << 63
    } else if v < HALF {
        // Below -2^63 there is only the smallest number.
        v as i64 as u64
    } else if v < 2.0 * HALF {
        v as u64
    } else {
        0
    }
}

impl Clock {
    /// `CTimerBase::GetElapsed_ticks`: ticks of the counter since the start, without the pauses
    fn real_ticks(&self, now: u64, c: &Counter) -> u64 {
        if self.paused != 0 {
            self.paused_at
        } else {
            now.wrapping_sub(self.start).wrapping_sub(c.overhead).wrapping_sub(self.pauses)
        }
    }

    fn at_speed(&self, real: u64) -> u64 {
        let time = real.wrapping_sub(self.changed_real) as f64 * self.speed as f64 + 0.5;
        self.changed.wrapping_add(to_u64(time))
    }

    /// `GetElapsed_ticks`: ticks of this clock
    pub fn ticks(&self, now: u64, c: &Counter) -> u64 {
        self.at_speed(self.real_ticks(now, c))
    }

    /// `GetElapsed_ms`
    pub fn ms(&self, now: u64, c: &Counter) -> u32 {
        (self.ticks(now, c).wrapping_mul(1000) / c.per_second) as u32
    }

    /// `GetElapsed_sec`
    pub fn seconds(&self, now: u64, c: &Counter) -> f32 {
        (self.ticks(now, c) as f64 / c.per_second as f64) as f32
    }

    /// `time_factor`: from now on the clock runs `speed` times as fast.
    pub fn set_speed(&mut self, speed: f32, now: u64, c: &Counter) {
        let real = self.real_ticks(now, c);
        self.changed = self.at_speed(real);
        self.changed_real = real;
        self.speed = speed;
    }
}

const EPS_S: f32 = 0.0000001;

/// `XrRsFrameTime`: the times of `CRenderDeviceData`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameTime {
    /// Smoothed, in seconds
    pub delta: f32,
    pub global: f32,
    pub delta_ms: u32,
    pub global_ms: u32,
}

impl FrameTime {
    /// With `rsConstantFPS` every frame lasts as long.
    pub fn step_constant(&mut self) {
        self.delta = 0.033;
        self.global += 0.033;
        self.delta_ms = 33;
        self.global_ms = self.global_ms.wrapping_add(33);
    }

    /// `last` is how long the last frame took, `global` and `global_ms` are the time of the game.
    pub fn step(&mut self, last: f32, global: f32, global_ms: u32, paused: bool) {
        self.delta = 0.1 * self.delta + 0.9 * last;
        if self.delta > 0.1 {
            self.delta = 0.1;
        }
        if self.delta <= 0.0 {
            self.delta = EPS_S + EPS_S;
        }
        if paused {
            self.delta = 0.0;
        }
        self.global = global;
        self.delta_ms = global_ms.wrapping_sub(self.global_ms);
        self.global_ms = global_ms;
    }
}

/// How long a frame has to last at least, in seconds. `limit` is in frames per second, 0 is the
/// monitor's `refresh`.
pub fn frame_length(limit: i32, refresh: f32) -> f32 {
    if limit != 0 { 1.0 / limit as f32 } else { refresh }
}

/// Has the frame lasted long enough?
pub fn long_enough(nanoseconds: i64, seconds: f32) -> bool {
    let time = nanoseconds as f32 / 1e9;
    // NaN ends the loop of the C++ too.
    !(time < seconds)
}

// ---- C interface --------------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_time_step_constant(t: &mut FrameTime) {
    t.step_constant();
}

/// `at`: when the clock of the frame, and that of the game for its seconds and its milliseconds,
/// were read
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_time_step(t: &mut FrameTime, frame: &Clock, game: &Clock, at: &[u64; 3], paused: i32, c: &Counter) {
    t.step(frame.seconds(at[0], c), game.seconds(at[1], c), game.ms(at[2], c), paused != 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Counter = Counter { per_second: 10_000_000, overhead: 0 };

    #[test]
    fn clock_changes_its_speed() {
        let mut k = Clock { start: 1000, speed: 1.0, ..Default::default() };
        assert_eq!(k.ms(10_001_000, &C), 1000);
        k.set_speed(0.5, 10_001_000, &C);
        assert_eq!(k.ms(20_001_000, &C), 1500);
        assert_eq!(k.seconds(20_001_000, &C), 1.5);
        k.paused = 1;
        k.paused_at = 10_000_000;
        assert_eq!(k.ms(99_001_000, &C), 1000);
    }

    #[test]
    fn frames_are_smoothed_and_limited() {
        let mut t = FrameTime { delta: 0.02, ..Default::default() };
        t.step(0.01, 5.0, 5000, false);
        assert!((t.delta - 0.011).abs() < 1e-6);
        t.step(3.0, 8.0, 8000, false);
        assert_eq!((t.delta, t.delta_ms), (0.1, 3000));
        t.step(0.01, 8.0, 8000, true);
        assert_eq!(t.delta, 0.0);
        t.step(0.0, 8.0, 8000, false);
        assert_eq!(t.delta, 2e-7);
        assert!(long_enough(20_000_000, frame_length(60, 1.0)) && !long_enough(16_000_000, frame_length(60, 1.0)));
    }
}

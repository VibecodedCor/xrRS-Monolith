//! Statistics of whole frames: how long they and their waits took, whether that is good, and what holds them back.

use super::Look;

/// So many frames are kept
const KEPT: u32 = 512;
pub const TASKS: usize = 4;
pub const BUCKETS: usize = 48;
/// With less there are no statistics
pub const FEWEST: u32 = 8;

/// `CRenderDevice::FrameRecord`: times of the processor, begin and end
#[repr(C)]
pub struct Record {
    pub frame: u32,
    pub start: u64,
    pub cap: [u64; 2],
    pub present: [u64; 2],
    pub join: [u64; 2],
    pub task: [[u64; 2]; TASKS],
    pub wait: u64,
    pub presented: bool,
}

/// In milliseconds
#[derive(Clone, Default)]
struct Frame {
    frame: u32,
    interval: f32,
    cap: f32,
    present: f32,
    join: f32,
    hub: f32,
    gpu: f32,
    task: [f32; TASKS],
    wait: f32,
    presented: bool,
}
impl Frame {
    /// What is left for the processor without the waits and the window itself
    fn work(&self) -> f32 {
        (self.interval - self.cap - self.present - self.wait - self.join - self.hub).max(0.0)
    }
}

/// Average, median, the 99th of a hundred, the longest
#[derive(Clone, Copy, Default)]
pub struct Stat {
    pub average: f32,
    pub median: f32,
    pub p99: f32,
    pub most: f32,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Rating {
    Good,
    #[default]
    Plain,
    Warning,
    Bad,
}
#[derive(Clone, Copy, PartialEq, Default)]
pub enum Limit {
    #[default]
    Unknown,
    Cap,
    Vsync,
    Gpu,
    Cpu,
}

/// Pictures a second: of the monitor with the window, and what the game keeps to in the pause and in the main menu
#[derive(Clone, Copy)]
pub struct Refresh {
    pub display: f32,
    pub menu: f32,
}
impl Default for Refresh {
    fn default() -> Self {
        Self { display: 60.0, menu: 60.0 }
    }
}

#[derive(Clone, Default)]
pub struct Summary {
    pub frames: u32,
    pub window_ms: f32,
    pub frame: Stat,
    pub cpu: Stat,
    pub gpu: Stat,
    pub cap: Stat,
    pub present: Stat,
    pub join: Stat,
    pub hub: Stat,
    pub task: [Stat; TASKS],
    /// For answers of the graphics card, alone and together with Present
    pub wait: Stat,
    pub vsync_wait: Stat,
    pub deviation: f32,
    pub target_ms: f32,
    pub target_source: &'static str,
    pub hitch_ms: f32,
    pub hitches: u32,
    pub worst_hitch: f32,
    /// Part of the frames
    pub not_presented: f32,
    pub limit: Limit,
    pub rating: Rating,
    pub meets_target: bool,
    pub vsync: bool,
    pub buckets: Vec<u32>,
    /// The first bucket of hitches
    pub hitch_bucket: usize,
    /// Of all buckets together
    pub range: f32,
}

#[derive(Default)]
pub struct Frames {
    kept: Vec<Frame>,
    newest: u32,
    pub refresh: Refresh,
    /// One bit for each task that ran since the window was opened
    pub tasks: u32,
}

/// Over all frames, or only those with a value above zero
fn measure(frames: &[&Frame], only_above_zero: bool, value: impl Fn(&Frame) -> f32) -> Stat {
    let mut sum = 0.0;
    let mut sorted: Vec<f32> = frames.iter().map(|f| value(f)).filter(|&v| !only_above_zero || v > 0.0).inspect(|&v| sum += f64::from(v)).collect();
    let n = sorted.len();
    if n == 0 {
        return Stat::default();
    }
    sorted.sort_by(f32::total_cmp);
    let p99 = ((0.99 * (n - 1) as f32).ceil() as usize).min(n - 1);
    Stat { average: (sum / n as f64) as f32, median: sorted[n / 2], p99: sorted[p99], most: sorted[n - 1] }
}

impl Frames {
    fn place(frame: u32) -> usize {
        (frame % KEPT) as usize
    }
    /// The graphics card's time for a frame, if it is still known
    pub fn set_gpu(&mut self, frame: u32, ms: f32) {
        if let Some(kept) = self.kept.get_mut(Self::place(frame)).filter(|f| f.frame == frame) {
            kept.gpu = ms;
        }
    }

    /// Takes in what the engine recorded about a frame. before: when it began. hub: what the window took
    pub fn add(&mut self, frame: u32, r: &Record, before: u64, hub: f32, look: &Look) {
        let tick = 1000.0 / look.ticks_per_second as f64;
        let span = |&[begin, end]: &[u64; 2]| if end > begin { ((end - begin) as f64 * tick) as f32 } else { 0.0 };
        // Without a new picture the times of the last Present are still there
        let is_drawn = r.present[0] > before;
        for (i, _) in r.task.iter().enumerate().filter(|(_, t)| t[1] > t[0]) {
            self.tasks |= 1 << i;
        }
        self.kept.resize(KEPT as usize, Frame::default());
        self.kept[Self::place(frame)] = Frame {
            frame,
            interval: (r.start.wrapping_sub(before) as f64 * tick) as f32,
            cap: span(&r.cap),
            present: if is_drawn { span(&r.present) } else { 0.0 },
            join: span(&r.join),
            hub,
            gpu: 0.0,
            task: r.task.each_ref().map(span),
            wait: (r.wait as f64 * tick) as f32,
            presented: is_drawn && r.presented,
        };
        self.newest = frame;
    }

    /// Over all frames from this one on
    pub fn summarise(&self, from: u32, look: &Look) -> Summary {
        let known = |&f: &u32| f != 0 && f >= from && u64::from(f) + u64::from(KEPT) > u64::from(self.newest);
        let frames: Vec<&Frame> = (0..=self.newest)
            .rev()
            .take_while(known)
            .filter_map(|f| self.kept.get(Self::place(f)).filter(|kept| kept.frame == f))
            .collect();

        let (target, target_source) = if look.cap > 0 {
            (look.cap as f32, "r__framelimit")
        } else if look.menu_cap {
            (self.refresh.menu, "pause or menu cap")
        } else {
            (self.refresh.display, "display refresh")
        };
        let n = frames.len();
        let mut s = Summary {
            frames: n as u32,
            vsync: look.vsync,
            target_ms: 1000.0 / target,
            target_source,
            buckets: vec![0; BUCKETS],
            ..Summary::default()
        };
        if s.frames < FEWEST {
            return s;
        }

        let all = |value: fn(&Frame) -> f32| measure(&frames, false, value);
        s.frame = all(|f| f.interval);
        s.cpu = all(Frame::work);
        s.gpu = measure(&frames, true, |f| f.gpu);
        s.cap = all(|f| f.cap);
        s.present = all(|f| f.present);
        s.join = all(|f| f.join);
        s.hub = all(|f| f.hub);
        s.wait = all(|f| f.wait);
        s.vsync_wait = all(|f| f.present + f.wait);
        s.task = core::array::from_fn(|t| measure(&frames, false, |f| f.task[t]));

        let mut variance = 0.0;
        let mut skipped = 0;
        for f in &frames {
            s.window_ms += f.interval;
            let off = f64::from(f.interval) - f64::from(s.frame.average);
            variance += off * off;
            skipped += !f.presented as u32;
        }
        s.deviation = (variance / n as f64).sqrt() as f32;
        s.not_presented = skipped as f32 / n as f32;

        // One that is felt: twice as long as usual, and well over the target
        s.hitch_ms = (s.frame.median * 2.0).max(s.target_ms * 1.5);
        // The hitches begin with a bucket, so that none holds both kinds
        let range = (s.frame.p99 * 1.3).max(s.target_ms * 1.4);
        s.hitch_bucket = ((s.hitch_ms / range * BUCKETS as f32) as usize).clamp(1, BUCKETS - 1);
        s.range = s.hitch_ms * BUCKETS as f32 / s.hitch_bucket as f32;
        for f in &frames {
            let bucket = (f.interval / s.range * BUCKETS as f32) as usize;
            if f.interval >= s.hitch_ms {
                s.buckets[bucket.clamp(s.hitch_bucket, BUCKETS - 1)] += 1;
                s.hitches += 1;
                s.worst_hitch = s.worst_hitch.max(f.interval);
            } else {
                s.buckets[bucket.min(s.hitch_bucket - 1)] += 1;
            }
        }
        s.judge(self.refresh.display);
        s
    }
}

impl Summary {
    /// Whether the target is met, and what most likely holds the frames back. It is only concluded from the times.
    fn judge(&mut self, display: f32) {
        let frame = (self.frame.average - self.hub.average).max(0.0);
        let refresh = 1000.0 / display;
        // Vsync holds the average at a whole number of refreshes
        let steps = (self.frame.average / refresh + 0.5).floor();
        let is_paced = self.vsync && steps >= 1.0 && (self.frame.average - steps * refresh).abs() < refresh * 0.05;
        // Without vsync these waits are for the graphics card
        let gpu_wait = if self.vsync { 0.0 } else { self.present.average + self.wait.average };
        self.limit = if self.cap.average > frame * 0.1 {
            Limit::Cap
        } else if is_paced && steps == 1.0 {
            // The times of the graphics card hold the wait for a free picture too
            Limit::Vsync
        } else if is_paced {
            // It is the processor if its work alone takes longer than all but the last of them
            if self.cpu.average + self.join.average > (steps - 1.0) * refresh { Limit::Cpu } else { Limit::Gpu }
        } else if self.gpu.average > 0.0 && self.gpu.average >= frame * 0.85 || gpu_wait > frame * 0.1 {
            Limit::Gpu
        } else {
            Limit::Cpu
        };
        self.meets_target = frame <= self.target_ms * 1.05 || matches!(self.limit, Limit::Cap | Limit::Vsync);
        self.rating = match (self.meets_target, self.hitches) {
            (true, 0) => Rating::Good,
            (true, _) => Rating::Warning,
            _ if frame <= self.target_ms * 1.5 => Rating::Warning,
            _ => Rating::Bad,
        };
    }

    /// display: refreshes a second
    pub fn limit_text(&self, display: f32) -> String {
        match self.limit {
            Limit::Unknown => "not enough frames".into(),
            Limit::Cap => format!("cap, {}", self.target_source),
            Limit::Vsync => format!("vsync {display:.0} Hz"),
            Limit::Gpu => "GPU".into(),
            Limit::Cpu => "CPU".into(),
        }
    }
}

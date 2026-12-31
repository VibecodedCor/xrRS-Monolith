//! What became of the times of a frame: each scope's own part, sums by name, and the values of the last frames.

use super::summary::Frames;
use super::Look;
use std::collections::HashMap;

/// Instead of a scope
pub const NO_SCOPE: u32 = u32::MAX;

// These rows are not scopes. They come before all names of scopes, and no scope has a blank in its name.
pub const FRAME_ROW: u32 = 0;
const GAP_ROW: u32 = 1;
const PRESENT_ROW: u32 = 2;
const BETWEEN_ROW: u32 = 3;
pub const BRACKET_ROWS: u32 = 4;

// Draws with and without those of the scopes inside, triangles, vertices, then what the graphics card counts
pub const DRAWS: usize = 0;
pub const OWN_DRAWS: usize = 1;
pub const POLYS: usize = 2;
pub const VERTS: usize = 3;
pub const VS: usize = 4;
pub const CLIP_IN: usize = 5;
pub const CLIP_OUT: usize = 6;
pub const PS: usize = 7;
pub const CS: usize = 8;
pub const COUNTS: usize = 9;
/// The first that the graphics card counts
pub const FROM_CARD: usize = VS;

/// So many frames are kept
const KEPT: usize = 2048;
const LOGGED_AT_MOST: u32 = 36000;
/// The numbers shown are over so many frames and seconds at least
const WINDOW_FRAMES: usize = 60;
const WINDOW_SECONDS: f64 = 1.0;

/// `D3D11_QUERY_DATA_PIPELINE_STATISTICS`
pub type CardCounts = [u64; 11];

/// A scope as it was recorded
#[derive(Clone)]
pub struct Scope {
    /// The place of the text, the same for each call from there
    pub place: usize,
    pub name: u32,
    pub parent: u32,
    pub cpu_begin: u64,
    pub cpu_end: u64,
    /// At the begin, and once it ended the difference
    pub draws: u32,
    pub polys: u32,
    pub verts: u32,
    /// Number of the question for the counts, or [`NO_SCOPE`]
    pub counted: u32,
}

/// A recorded frame. Without `started` and `ended` its length is unknown.
#[derive(Default)]
pub struct Frame {
    pub frame: u32,
    pub scopes: Vec<Scope>,
    pub cpu_begin: u64,
    pub cpu_end: u64,
    pub started: bool,
    pub ended: bool,
    pub presented: bool,
    pub followed: bool,
}

/// What the graphics card answered: begin and end of each scope; begin and end of the frame, after Present and the begin of
/// the next frame; and the counts
pub struct Answers<'a> {
    pub stamps: &'a [u64],
    pub bracket: [u64; 4],
    pub counts: &'a [CardCounts],
    /// Milliseconds of one of its ticks
    pub tick: f64,
}

/// A scope with its times in milliseconds from the begin of the frame
#[derive(Clone)]
pub struct Event {
    pub name: u32,
    pub parent: u32,
    pub start: f64,
    pub end: f64,
    /// Without the scopes inside
    pub own: f64,
    pub cpu: f64,
    pub cpu_own: f64,
    pub counts: [f64; COUNTS],
    pub from_card: bool,
}

#[derive(Clone)]
pub struct Resolved {
    pub frame: u32,
    /// Length, and the part of it that no scope covers. Negative if it is unknown.
    pub gpu: f64,
    pub gap: f64,
    pub events: Vec<Event>,
}
impl Default for Resolved {
    fn default() -> Self {
        Self { frame: 0, gpu: -1.0, gap: 0.0, events: vec![] }
    }
}

/// All scopes of one name in one frame
#[derive(Clone, Default)]
struct Sum {
    gpu: f64,
    own: f64,
    cpu: f64,
    calls: u32,
    seen: bool,
    cpu_own: f64,
    counts: [f64; COUNTS],
    from_card: bool,
}
#[derive(Clone)]
pub struct Sample {
    pub frame: u32,
    pub gpu: f32,
    pub own: f32,
    pub cpu: f32,
    pub calls: u32,
    pub cpu_own: f32,
    pub counts: [f32; COUNTS],
    pub from_card: bool,
}
#[derive(Default)]
pub struct History {
    pub samples: Vec<Sample>,
    next: usize,
}
impl History {
    fn add(&mut self, sample: Sample) {
        if self.samples.len() < KEPT {
            self.samples.push(sample);
        } else {
            self.samples[self.next] = sample;
        }
        self.next = (self.next + 1) % KEPT;
    }
    /// The last one. There must be one.
    pub fn newest(&self) -> &Sample {
        let count = self.samples.len();
        &self.samples[(self.next + count - 1) % count]
    }
}
/// For the log: from one request to the next
#[derive(Default)]
pub struct Logged {
    pub gpu: Vec<f32>,
    pub own: Vec<f32>,
    pub cpu: Vec<f32>,
    pub calls: u32,
    /// Sums
    pub counts: [f64; COUNTS],
    /// Frames for which the graphics card counted
    pub from_card: u32,
}
/// All that is known by one name
#[derive(Default)]
pub struct Name {
    pub text: String,
    now: Sum,
    pub history: History,
    pub logged: Logged,
}

#[derive(Default)]
pub struct Numbers {
    pub names: Vec<Name>,
    places: HashMap<usize, u32>,
    pub latest: Resolved,
    /// Frame and when it was read
    marks: Vec<(u32, u64)>,
    next_mark: usize,
    pub frames: Frames,
    /// Of the window, see `window_start`
    pub window_frames: u32,
    pub window_seconds: f64,

    pub most_scopes: u32,
    pub frames_dropped: u32,
    pub frames_disjoint: u32,
    pub scopes_dropped: u32,
    pub log_frames: u32,
    pub log_dropped: u32,
    pub is_logging: bool,
}

/// How much of `lo` to `hi` is covered by parts of which each begins no earlier than the one before
#[derive(Clone, Copy, Default)]
struct Cover {
    covered: f64,
    reach: f64,
}
impl Cover {
    fn add(&mut self, part: &Event, lo: f64, hi: f64) {
        let start = part.start.max(self.reach.max(lo));
        let end = part.end.min(hi);
        if end > start {
            self.covered += end - start;
        }
        self.reach = self.reach.max(part.end);
    }
}

/// Median, and the 95th of a hundred. Sorts them.
pub fn spread(values: &mut [f32]) -> (f32, f32) {
    values.sort_by(f32::total_cmp);
    let n = values.len();
    let median = if n % 2 == 1 { values[n / 2] } else { 0.5 * (values[n / 2 - 1] + values[n / 2]) };
    (median, values[(n * 95).div_ceil(100) - 1])
}

/// Milliseconds between two times of the processor, 0 if the second is not later
fn processor_ms(begin: u64, end: u64, tick: f64) -> f64 {
    if end > begin { (end - begin) as f64 * tick } else { 0.0 }
}

impl Numbers {
    pub fn text(&self, name: u32) -> &str {
        &self.names[name as usize].text
    }
    fn add_name(&mut self, text: &str) -> u32 {
        self.names.push(Name { text: text.into(), ..Name::default() });
        self.names.len() as u32 - 1
    }
    /// # Safety
    /// `place` must be a text that ends with a zero.
    unsafe fn name_of(&mut self, place: usize) -> u32 {
        if let Some(&name) = self.places.get(&place) {
            return name;
        }
        let letters = place as *const u16;
        // Names of scopes are identifiers
        let text: String = (0..).map(|i| *letters.add(i)).take_while(|&c| c != 0).map(|c| c as u8 as char).collect();
        let known = self.names.iter().position(|n| n.text == text);
        let name = known.map_or_else(|| self.add_name(&text), |n| n as u32);
        self.places.insert(place, name);
        name
    }

    /// Takes in a frame that the graphics card has finished.
    /// # Safety
    /// The names of its scopes must still be there.
    pub unsafe fn publish(&mut self, frame: &mut Frame, card: &Answers, look: &Look, now: u64) {
        if self.names.is_empty() {
            for text in ["GPU frame", "no scope", "frame present", "between frames"] {
                self.add_name(text);
            }
        }
        let begin_and_end = |i: usize| (card.stamps[2 * i], card.stamps[2 * i + 1]);
        let mut first = if frame.started { card.bracket[0] } else { card.stamps[0] };
        let mut last = if frame.ended { card.bracket[1] } else { first };
        for i in 0..frame.scopes.len() {
            let (begin, end) = begin_and_end(i);
            first = first.min(begin);
            last = last.max(begin).max(end);
        }
        let span = last.wrapping_sub(first) as f64 * card.tick;
        let cpu_tick = 1000.0 / look.ticks_per_second as f64;

        let mut events = core::mem::take(&mut self.latest.events);
        events.clear();
        for (i, scope) in frame.scopes.iter_mut().enumerate() {
            let (begin, end) = begin_and_end(i);
            let cpu = processor_ms(scope.cpu_begin, scope.cpu_end, cpu_tick);
            scope.name = self.name_of(scope.place);
            let mut counts = [0.0; COUNTS];
            counts[..FROM_CARD].copy_from_slice(&[scope.draws, scope.draws, scope.polys, scope.verts].map(f64::from));
            if let Some(c) = card.counts.get(scope.counted as usize) {
                // In the order of Direct3D
                counts[FROM_CARD..].copy_from_slice(&[c[2], c[5], c[6], c[7], c[10]].map(|n| n as f64));
            }
            events.push(Event {
                name: scope.name,
                parent: scope.parent,
                start: (begin - first) as f64 * card.tick,
                end: (begin.max(end) - first) as f64 * card.tick,
                own: 0.0,
                cpu,
                cpu_own: cpu,
                counts,
                from_card: scope.counted != NO_SCOPE,
            });
        }

        // On the graphics card scopes may overlap, so what is covered by those inside is left out. On the processor they come one
        // after another.
        let mut covers = vec![Cover::default(); events.len()];
        let mut top = vec![];
        for i in 0..events.len() {
            let (before, rest) = events.split_at_mut(i);
            let Some(parent) = before.get_mut(rest[0].parent as usize) else {
                top.push(i);
                continue;
            };
            covers[rest[0].parent as usize].add(&rest[0], parent.start, parent.end);
            parent.cpu_own -= rest[0].cpu;
            parent.counts[OWN_DRAWS] -= rest[0].counts[DRAWS];
        }
        for (event, cover) in events.iter_mut().zip(&covers) {
            event.own = (event.end - event.start - cover.covered).max(0.0);
            event.cpu_own = event.cpu_own.max(0.0);
        }
        top.sort_by(|&a, &b| events[a].start.total_cmp(&events[b].start));
        let mut cover = Cover::default();
        top.iter().for_each(|&i| cover.add(&events[i], 0.0, span));

        let is_whole = frame.started && frame.ended;
        let gap = if is_whole { (span - cover.covered).max(0.0) } else { 0.0 };
        if is_whole {
            self.frames.set_gpu(frame.frame, span as f32);
        }

        for event in &events {
            let sum = &mut self.names[event.name as usize].now;
            sum.own += event.own;
            sum.cpu_own += event.cpu_own;
            sum.counts[OWN_DRAWS] += event.counts[OWN_DRAWS];
            sum.seen = true;
            // One inside another of the same name adds only its own part
            let mut above = event.parent;
            while above != NO_SCOPE && events[above as usize].name != event.name {
                above = events[above as usize].parent;
            }
            if above != NO_SCOPE {
                continue;
            }
            sum.gpu += event.end - event.start;
            sum.cpu += event.cpu;
            sum.calls += 1;
            for k in (0..COUNTS).filter(|&k| k != OWN_DRAWS) {
                sum.counts[k] += event.counts[k];
            }
            sum.from_card |= event.from_card;
        }
        if is_whole {
            let mut set = |row: u32, gpu: f64, own: f64, cpu: f64, calls: u32| {
                self.names[row as usize].now = Sum { gpu, own, cpu, calls, seen: true, ..Sum::default() };
            };
            set(FRAME_ROW, span, gap, processor_ms(frame.cpu_begin, frame.cpu_end, cpu_tick), 1);
            set(GAP_ROW, gap, gap, 0.0, 0);
            if frame.presented {
                let present = processor_ms(card.bracket[1], card.bracket[2], card.tick);
                set(PRESENT_ROW, present, present, 0.0, 0);
                if frame.followed {
                    let between = processor_ms(card.bracket[2], card.bracket[3], card.tick);
                    set(BETWEEN_ROW, between, between, 0.0, 0);
                }
            }
        }
        self.latest = Resolved { frame: frame.frame, gpu: if is_whole { span } else { -1.0 }, gap, events };

        if self.marks.len() < KEPT {
            self.marks.push((frame.frame, now));
        } else {
            self.marks[self.next_mark] = (frame.frame, now);
        }
        self.next_mark = (self.next_mark + 1) % KEPT;

        let is_logging = self.is_logging && self.log_frames < LOGGED_AT_MOST;
        for name in self.names.iter_mut().filter(|n| n.now.seen) {
            let sum = core::mem::take(&mut name.now);
            let sample = Sample {
                frame: frame.frame,
                gpu: sum.gpu as f32,
                own: sum.own as f32,
                cpu: sum.cpu as f32,
                calls: sum.calls,
                cpu_own: sum.cpu_own as f32,
                counts: sum.counts.map(|c| c as f32),
                from_card: sum.from_card,
            };
            if is_logging {
                let log = &mut name.logged;
                log.gpu.push(sample.gpu);
                log.own.push(sample.own);
                log.cpu.push(sample.cpu);
                log.calls += sample.calls;
                log.counts.iter_mut().zip(sum.counts).for_each(|(to, count)| *to += count);
                log.from_card += sum.from_card as u32;
            }
            name.history.add(sample);
        }
        self.log_frames += is_logging as u32;
    }

    /// The oldest frame of those that are shown, at least so many frames and seconds back
    pub fn window_start(&mut self, look: &Look, now: u64) -> u32 {
        let count = self.marks.len();
        let mut from = 0;
        (self.window_frames, self.window_seconds) = (0, 0.0);
        for k in 1..=count {
            let (frame, time) = self.marks[(self.next_mark + count - k) % count];
            from = frame;
            self.window_frames = k as u32;
            self.window_seconds = now.wrapping_sub(time) as f64 / look.ticks_per_second as f64;
            if k >= WINDOW_FRAMES && self.window_seconds >= WINDOW_SECONDS {
                break;
            }
        }
        from
    }

    /// After the log was written. From then on it is kept.
    pub fn log_anew(&mut self) {
        self.names.iter_mut().for_each(|n| n.logged = Logged::default());
        (self.log_frames, self.log_dropped, self.is_logging) = (0, 0, true);
    }
}

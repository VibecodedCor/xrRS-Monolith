//! The window "Performance": an overview, the frames of the processor, and the scopes of a frame of the graphics card.

use super::numbers::*;
use super::summary::{Frames, Limit, Rating, Stat, Summary, BUCKETS, FEWEST, TASKS};
use super::ui::*;
use super::{noun, CardMemory, Look, FROZEN};
use std::sync::atomic::Ordering::Relaxed;

const MOST_ROWS: usize = 10;
/// In the lists of what costs most
const TOP: usize = 8;
/// Seconds from one look at the numbers to the next
const UPDATE: f64 = 0.25;
const WARNING: Color = [1.0, 0.67, 0.24, 1.0];
const BACKGROUND: u32 = rgba(24, 26, 30, 255);
const BUTTON: f32 = 72.0;

/// A scope in the picture
struct Bar {
    event: usize,
    row: usize,
    color: u32,
}
/// A line of the table
#[derive(Clone)]
struct Row {
    name: u32,
    median: f32,
    p95: f32,
    most: f32,
    own: f32,
    cpu: f32,
    calls: u32,
    cpu_own: f32,
    counts: [f32; COUNTS],
    from_card: bool,
}

#[derive(Default)]
pub struct Window {
    shown: Resolved,
    bars: Vec<Bar>,
    rows: Vec<Row>,
    /// Name and milliseconds
    top_cpu: Vec<(u32, f32)>,
    top_gpu: Vec<(u32, f32)>,
    summary: Summary,
    pub memory: Option<CardMemory>,
    filter: Filter,
    rows_used: usize,
    hidden_bars: u32,
    /// Milliseconds from left to right
    span: f64,
    next_update: f64,
    /// Where the picture was the last time
    chart: [Point; 2],
    is_gpu_tab: bool,
    /// To be opened
    pub pick: Option<usize>,
    /// Time to make it, in milliseconds
    pub took: f64,
    drawn_frame: Option<i32>,
}

/// By name, always the same
fn bar_color(name: &str) -> u32 {
    #[rustfmt::skip]
    const COLORS: [u32; 10] = [rgba(78, 121, 167, 255), rgba(242, 142, 43, 255), rgba(225, 87, 89, 255), rgba(118, 183, 178, 255),
        rgba(89, 161, 79, 255), rgba(237, 201, 72, 255), rgba(176, 122, 161, 255), rgba(255, 157, 167, 255), rgba(156, 117, 95, 255),
        rgba(186, 176, 172, 255)];
    let hash = name.bytes().fold(2166136261u32, |hash, c| (hash ^ u32::from(c)).wrapping_mul(16777619));
    COLORS[hash as usize % COLORS.len()]
}
fn name_color(name: &str) -> Color {
    to_color(bar_color(name))
}
fn rating_color(ui: Ui, rating: Rating) -> Color {
    match rating {
        Rating::Good => [0.45, 0.82, 0.45, 1.0],
        Rating::Plain => ui.dim(),
        Rating::Warning => WARNING,
        Rating::Bad => [0.94, 0.36, 0.36, 1.0],
    }
}
/// Thousands and millions, so that it needs little room
fn short(count: f32) -> String {
    match count {
        c if c >= 1e7 => format!("{:.1}M", c / 1e6),
        c if c >= 1e5 => format!("{:.0}k", c / 1e3),
        c => format!("{c:.0}"),
    }
}

impl Window {
    /// The objects of the graphics card are given up, and with them what is shown of it.
    pub fn forget(&mut self) {
        self.shown = Resolved::default();
        self.bars.clear();
        self.memory = None;
    }

    /// Takes over the newest numbers from time to time, unless the user looks at some.
    fn update(&mut self, ui: Ui, all: &mut Numbers, look: &Look, is_inspecting: bool, now: &impl Fn() -> u64, memory: impl FnOnce() -> Option<CardMemory>) {
        let time = ui.time();
        if time < self.next_update {
            return;
        }
        self.next_update = time + UPDATE;
        if (FROZEN.load(Relaxed) || is_inspecting) && !self.shown.events.is_empty() {
            return;
        }
        self.memory = memory();
        let from = all.window_start(look, now());
        self.summary = all.frames.summarise(from, look);

        self.rows.clear();
        for (i, name) in all.names.iter().enumerate() {
            let samples: Vec<&Sample> = name.history.samples.iter().filter(|s| s.frame >= from).collect();
            if samples.is_empty() {
                continue;
            }
            let middle = |value: &dyn Fn(&Sample) -> f32| spread(&mut samples.iter().map(|s| value(s)).collect::<Vec<_>>());
            let (median, p95) = middle(&|s| s.gpu);
            // Those of the graphics card only over frames that have them
            let counted: Vec<&Sample> = samples.iter().copied().filter(|s| s.from_card).collect();
            let count = |k: usize| {
                let of = if k < FROM_CARD { &samples } else { &counted };
                if of.is_empty() { 0.0 } else { spread(&mut of.iter().map(|s| s.counts[k]).collect::<Vec<_>>()).0 }
            };
            self.rows.push(Row {
                name: i as u32,
                median,
                p95,
                most: samples.iter().map(|s| s.gpu).fold(f32::MIN, f32::max),
                own: middle(&|s| s.own).0,
                cpu: middle(&|s| s.cpu).0,
                calls: name.history.newest().calls,
                cpu_own: middle(&|s| s.cpu_own).0,
                counts: core::array::from_fn(count),
                from_card: !counted.is_empty(),
            });
        }
        // Their own time, so that nothing is counted twice
        let top = |value: fn(&Row) -> f32| {
            let mut list: Vec<_> = self.rows.iter().filter(|r| r.name >= BRACKET_ROWS).map(|r| (r.name, value(r))).collect();
            list.sort_by(|a, b| b.1.total_cmp(&a.1));
            list.truncate(TOP);
            list
        };
        self.top_cpu = top(|r| r.cpu_own);
        self.top_gpu = top(|r| r.own);

        if all.latest.frame != self.shown.frame || self.shown.events.is_empty() {
            self.shown = all.latest.clone();
            self.place_bars(all);
        }
    }

    /// Each scope goes below the one around it, further down if there is something already.
    fn place_bars(&mut self, all: &Numbers) {
        let events = &self.shown.events;
        self.bars.clear();
        (self.rows_used, self.hidden_bars) = (0, 0);
        self.span = events.iter().fold(self.shown.gpu.max(0.0), |span, e| span.max(e.end));
        if events.is_empty() {
            return;
        }
        self.span = self.span.max(0.001);

        // One around another begins no later and ends no earlier, so it comes first.
        let mut order: Vec<usize> = (0..events.len()).collect();
        order.sort_by(|&a, &b| events[a].start.total_cmp(&events[b].start).then(events[b].end.total_cmp(&events[a].end)));
        let mut rows = vec![None; events.len()];
        let mut ends = [0.0; MOST_ROWS];
        for i in order {
            let event = &events[i];
            let first = if event.parent == NO_SCOPE { Some(0) } else { rows[event.parent as usize].map(|row: usize| row + 1) };
            let Some(row) = first.and_then(|first| (first..MOST_ROWS).find(|&row| ends[row] <= event.start)) else {
                self.hidden_bars += 1;
                continue;
            };
            rows[i] = Some(row);
            ends[row] = event.end;
            self.rows_used = self.rows_used.max(row + 1);
            self.bars.push(Bar { event: i, row, color: bar_color(all.text(event.name)) });
        }
    }

    fn draw_tooltip(&self, ui: Ui, all: &Numbers, bar: &Bar) {
        let e = &self.shown.events[bar.event];
        let mut path = all.text(e.name).to_owned();
        let mut above = e.parent;
        while let Some(parent) = self.shown.events.get(above as usize) {
            path = format!("{} > {path}", all.text(parent.name));
            above = parent.parent;
        }
        let c = &e.counts;
        ui.tooltip();
        ui.colored(to_color(bar.color), all.text(e.name));
        ui.text(&format!("Duration {:.4}ms  |  Self {:.4}ms  |  CPU {:.4}ms", e.end - e.start, e.own, e.cpu));
        ui.text(&format!("Start {:.4}ms  |  End {:.4}ms (from frame start)", e.start, e.end));
        ui.text(&format!("Draws {:.0}  |  Own draws {:.0}  |  Polys {:.0}  |  Verts {:.0}", c[DRAWS], c[OWN_DRAWS], c[POLYS], c[VERTS]));
        if e.from_card {
            ui.text(&format!(
                "Invocations VS {:.0}  |  Clip in {:.0}  |  Clip out {:.0}  |  PS {:.0}  |  CS {:.0}",
                c[VS], c[CLIP_IN], c[CLIP_OUT], c[PS], c[CS]
            ));
        }
        ui.dimmed(&format!("Frame #{}", self.shown.frame));
        ui.wrap(ui.look().letters * 40.0);
        ui.text(&path);
        ui.end(End::Wrap);
        ui.end(End::Tooltip);
    }

    fn freeze_button(&mut self, ui: Ui) {
        if ui.button(if FROZEN.load(Relaxed) { c"Resume" } else { c"Freeze" }, BUTTON) {
            FROZEN.fetch_xor(true, Relaxed);
            self.next_update = 0.0;
        }
    }

    fn draw_timeline(&mut self, ui: Ui, all: &Numbers, look: &Look, is_inspecting: bool) {
        const FILTER: f32 = 140.0;
        // Filter and button stay at the right, and the text before them is cut off there.
        let place = ui.look();
        let controls = place.x + (place.room[0] - FILTER - place.gap - BUTTON).max(0.0);
        ui.clip(place.at, [place.at[0] + controls - place.x - place.gap, place.at[1] + place.field], true);
        let length = if self.shown.gpu >= 0.0 {
            format!("frame {:.3}ms  |  no scope {:.3}ms", self.shown.gpu, self.shown.gap)
        } else {
            "frame unbracketed".into()
        };
        let state = match (look.is_recording, FROZEN.load(Relaxed), is_inspecting) {
            (false, ..) => "RECORDING OFF",
            (_, true, _) => "FROZEN",
            (_, _, true) => "HELD FOR INSPECTION",
            _ => "LIVE (4 Hz)",
        };
        ui.text(&format!("GPU frame #{}  |  {length}  |  {state}", self.shown.frame));
        if self.filter.is_active() {
            let matches = self.shown.events.iter().filter(|e| self.filter.lets_through(all.text(e.name)));
            let own = matches.fold(0.0, |sum, e| sum + e.own);
            ui.same_line();
            ui.text(&format!(" |  matches {own:.3}ms self"));
        }
        ui.end(End::WindowClip);
        ui.same_line_at(controls);
        // What the new text lets through shows with the next picture
        let was_filtering = self.filter.is_active();
        if ui.input(c"##filter", c"filter, -exclude", &mut self.filter.text, FILTER) {
            self.filter.build();
        }
        ui.same_line();
        self.freeze_button(ui);
        if look.vsync || look.cap != 0 || look.menu_cap {
            ui.colored(WARNING, "Vsync or a frame cap is on, waits can land inside scopes");
        }
        if look.vsync {
            ui.dimmed("Under vsync the GPU times include the display hold");
        }

        let place = ui.look();
        let row_height = place.field + 6.0;
        let [left, top] = place.at;
        let all_width = place.room[0];
        let x0 = left + 96.0;
        let width = (all_width - 96.0).max(1.0);
        let y0 = top + place.line;
        let bottom = y0 + self.rows_used.max(2) as f32 * row_height;
        self.chart = [[x0, y0], [x0 + width, bottom]];
        ui.fill([left, y0], self.chart[1], BACKGROUND);
        let ticks = ((width / 140.0) as i32).clamp(2, 10);
        for i in 0..=ticks {
            let x = x0 + width * i as f32 / ticks as f32;
            ui.line([x, y0], [x, bottom], rgba(255, 255, 255, 26));
            let text = format!("{:.3}ms", self.span * f64::from(i) / f64::from(ticks));
            let at = if i == ticks { x - ui.width(&text) } else { x + 2.0 };
            ui.letters([at, top], rgba(255, 255, 255, 166), &text);
        }
        ui.letters([left + place.padding, y0 + (row_height - place.letters) * 0.5], rgba(255, 255, 255, 255), "Graphics");

        let corners = |bar: &Bar| {
            let event = &self.shown.events[bar.event];
            let from = [x0 + (event.start / self.span) as f32 * width, y0 + bar.row as f32 * row_height];
            let right = x0 + (event.end / self.span) as f32 * width;
            (from, [right.max(from[0] + 1.0), from[1] + row_height - 3.0])
        };
        // Very short ones can be pointed at from a little further away.
        let mut pointed_at = None;
        if place.is_mouse_over {
            let mut nearest = 3.0;
            for (i, bar) in self.bars.iter().enumerate() {
                let (from, to) = corners(bar);
                let distance = (from[0] - place.mouse[0]).max(place.mouse[0] - to[0]).max(0.0);
                if place.mouse[1] >= from[1] && place.mouse[1] < to[1] && distance < nearest {
                    nearest = distance;
                    pointed_at = Some(i);
                }
            }
        }

        ui.clip(self.chart[0], self.chart[1], false);
        for (i, bar) in self.bars.iter().enumerate() {
            let (from, to) = corners(bar);
            let event = &self.shown.events[bar.event];
            let name = all.text(event.name);
            let is_pointed_at = pointed_at == Some(i);
            let is_match = !was_filtering || self.filter.lets_through(name);
            let mut color = to_color(bar.color);
            if is_pointed_at {
                color = [color[0] + (1.0 - color[0]) * 0.25, color[1] + (1.0 - color[1]) * 0.25, color[2] + (1.0 - color[2]) * 0.25, 1.0];
            } else {
                color[3] = if is_match { 0.85 } else { 0.2 };
            }
            ui.fill(from, to, to_packed(color));
            if is_pointed_at {
                ui.frame_around(from, to, rgba(255, 255, 255, 255));
            } else if was_filtering && is_match && to[0] - from[0] < 4.0 {
                ui.frame_around([from[0] - 2.0, from[1]], [to[0] + 2.0, to[1]], rgba(255, 255, 255, 230));
            }
            if to[0] - from[0] >= 48.0 {
                let text = format!("{name}  {:.3}ms", event.end - event.start);
                ui.clip([from[0] + 5.0, from[1]], [to[0] - 5.0, to[1]], false);
                let at = [from[0] + 5.0, from[1] + (to[1] - from[1] - place.letters) * 0.5];
                ui.letters(at, rgba(0, 0, 0, if is_match { 255 } else { 90 }), &text);
                ui.end(End::Clip);
            }
        }
        ui.end(End::Clip);
        ui.space([all_width, bottom - top]);
        if let Some(i) = pointed_at {
            self.draw_tooltip(ui, all, &self.bars[i]);
        }

        ui.dimmed("Elapsed GPU scopes, not additive  |  Offsets from frame start  |  Freeze to hold a frame");
        let omitted = self.hidden_bars + all.scopes_dropped;
        if omitted != 0 {
            ui.same_line();
            ui.dimmed(&format!(" |  {omitted} {} omitted", noun(omitted, "event", "events")));
        }
        ui.dimmed(&format!(
            "Stats over {} {}, {:.2}s  |  Peak {} {} per frame  |  {} {} dropped unready  |  Window CPU {:.3}ms",
            all.window_frames,
            noun(all.window_frames, "frame", "frames"),
            all.window_seconds,
            all.most_scopes,
            noun(all.most_scopes, "scope", "scopes"),
            all.frames_dropped,
            noun(all.frames_dropped, "frame", "frames"),
            self.took
        ));
    }

    fn sort_rows(&mut self, all: &Numbers, column: u32, is_up: bool) {
        let value = |r: &Row| match column {
            1 => f64::from(r.median),
            2 => f64::from(r.p95),
            3 => f64::from(r.most),
            4 => f64::from(r.own),
            5 => f64::from(r.cpu),
            6 => f64::from(r.calls),
            _ => r.counts.get(column as usize - 7).copied().map_or(0.0, f64::from),
        };
        self.rows.sort_by(|a, b| {
            let (a, b) = if is_up { (a, b) } else { (b, a) };
            if column == 0 { all.text(a.name).cmp(all.text(b.name)) } else { value(a).total_cmp(&value(b)) }
        });
    }

    fn draw_table(&mut self, ui: Ui, all: &Numbers) {
        const COLUMNS: [&core::ffi::CStr; 6 + COUNTS] = [
            c"Median ms", c"P95 ms", c"Max ms", c"Self ms", c"CPU ms", c"Calls", c"Draws", c"Own draws", c"Polys", c"Verts", c"VS inv",
            c"Clip in", c"Clip out", c"PS inv", c"CS inv",
        ];
        let flags = SORTABLE | STRIPES | BORDERS_OUTER | BORDERS_V | SCROLLS | RESIZABLE | BY_CONTENT | HIDEABLE;
        if !ui.table(c"scopes", 1 + COLUMNS.len(), flags, [0.0, ui.look().room[1].max(120.0)]) {
            return;
        }
        ui.column(c"Scope", STRETCHES, 3.0, 0);
        for (number, name) in (1..).zip(COLUMNS) {
            ui.column(name, if number == 1 { SORTED_FIRST | LARGEST_FIRST } else { LARGEST_FIRST }, 1.0, number);
        }
        ui.headers(true);
        if let Some((column, is_up)) = ui.sorted_by() {
            self.sort_rows(all, column, is_up);
        }

        for r in &self.rows {
            let name = all.text(r.name);
            if !self.filter.lets_through(name) {
                continue;
            }
            ui.row();
            ui.cell();
            ui.colored(name_color(name), name);
            for ms in [r.median, r.p95, r.most, r.own] {
                ui.cell();
                ui.text(&format!("{ms:.3}"));
            }
            let is_gpu_only = r.name != FRAME_ROW && r.name < BRACKET_ROWS;
            ui.cell();
            if is_gpu_only {
                ui.dimmed("-");
            } else if r.cpu > 0.0 && r.cpu >= r.median {
                ui.colored(WARNING, &format!("{:.3}", r.cpu));
                if ui.is_mouse_on_last() {
                    ui.tooltip();
                    ui.text("CPU submit time reaches the GPU time\nGPU time may include idle waiting on submission");
                    ui.end(End::Tooltip);
                }
            } else {
                ui.text(&format!("{:.3}", r.cpu));
            }
            ui.cell();
            if is_gpu_only {
                ui.dimmed("-");
            } else {
                ui.text(&r.calls.to_string());
            }
            for (k, &count) in r.counts.iter().enumerate() {
                ui.cell();
                if r.name < BRACKET_ROWS || k >= FROM_CARD && !r.from_card {
                    ui.dimmed("-");
                } else {
                    ui.text(&short(count));
                }
            }
        }
        ui.end(End::Table);
    }

    /// Above the first two tabs. False if there is nothing to show yet.
    fn draw_header(&mut self, ui: Ui, look: &Look) -> bool {
        let place = ui.look();
        let frames = self.summary.frames;
        ui.text(&format!(
            "{}  |  Stats over {frames} {}, {:.2}s",
            if !look.is_recording { "RECORDING OFF" } else if FROZEN.load(Relaxed) { "FROZEN" } else { "LIVE (4 Hz)" },
            noun(frames, "frame", "frames"),
            self.summary.window_ms / 1000.0
        ));
        ui.same_line_at(place.x + (place.room[0] - BUTTON).max(0.0));
        self.freeze_button(ui);
        if frames < FEWEST {
            ui.text(if look.is_recording { "Waiting for frames..." } else { "Recording is off, r__gpu_timeline 1 starts it" });
        }
        frames >= FEWEST
    }

    fn draw_overview(&mut self, ui: Ui, all: &Numbers, look: &Look) {
        if !self.draw_header(ui, look) {
            return;
        }
        let s = &self.summary;
        ui.text("Limited by");
        ui.same_line();
        ui.colored(rating_color(ui, s.rating), &s.limit_text(all.frames.refresh.display));
        ui.same_line();
        ui.text(&format!(" |  Target {:.2}ms, {:.0} fps from {}  | ", s.target_ms, 1000.0 / s.target_ms, s.target_source));
        ui.same_line();
        if s.hitches != 0 {
            let rating = if s.hitches > 4 || s.worst_hitch > 100.0 { Rating::Bad } else { Rating::Warning };
            let text = format!("{} {}, worst {:.1}ms", s.hitches, noun(s.hitches, "hitch", "hitches"), s.worst_hitch);
            ui.colored(rating_color(ui, rating), &text);
        } else {
            ui.text("No hitches");
        }
        if ui.is_mouse_on_last() {
            ui.tooltip();
            ui.text(&format!("Frames over {:.1}ms, twice the median and half again over the target", s.hitch_ms));
            ui.end(End::Tooltip);
        }

        if begin_stats(ui, c"breakdown", c"Frame breakdown") {
            let work = (s.frame.average - s.hub.average).max(0.0);
            let missed = if s.meets_target { Rating::Plain } else { s.rating };
            let frame = if work > s.target_ms * 1.5 {
                Rating::Bad
            } else if work > s.target_ms * 1.05 {
                Rating::Warning
            } else {
                Rating::Plain
            };
            let if_limit = |limit| if s.limit == limit { missed } else { Rating::Plain };
            // Name, numbers, what the average is worth, whether it is a wait, whether it is shown. With vsync Present and the
            // answers of the graphics card both wait for the monitor.
            let rows = [
                ("Frame", &s.frame, frame, false, true),
                ("CPU work", &s.cpu, if_limit(Limit::Cpu), false, true),
                ("GPU", &s.gpu, if_limit(Limit::Gpu), false, s.gpu.average > 0.0),
                ("Cap wait", &s.cap, Rating::Plain, true, true),
                ("Present wait", &s.present, Rating::Plain, true, !s.vsync),
                ("Readback wait", &s.wait, Rating::Plain, true, !s.vsync),
                ("Vsync wait", &s.vsync_wait, Rating::Plain, true, s.vsync),
                ("Worker join wait", &s.join, Rating::Plain, true, true),
                ("Hub (this window)", &s.hub, Rating::Plain, true, true),
            ];
            for (name, stat, average, is_wait, _) in rows.into_iter().filter(|r| r.4) {
                ui.row();
                ui.cell();
                if is_wait {
                    ui.dimmed(name);
                } else {
                    ui.text(name);
                }
                let p99 = if stat.p99 > s.hitch_ms {
                    Rating::Bad
                } else if stat.p99 > s.target_ms * 1.25 && !is_wait {
                    Rating::Warning
                } else {
                    Rating::Plain
                };
                let most = if stat.most > s.hitch_ms && !is_wait { Rating::Warning } else { Rating::Plain };
                stat_cells(ui, stat, [average, Rating::Plain, p99, most]);
            }
            ui.end(End::Table);
        }

        if ui.table(c"top", 2, ALL_THE_SAME, [0.0; 2]) {
            ui.cell();
            cost_table(ui, all, c"top_cpu", c"Render thread, own CPU", &self.top_cpu);
            ui.cell();
            cost_table(ui, all, c"top_gpu", c"GPU passes, own time", &self.top_gpu);
            ui.end(End::Table);
        }
        ui.dimmed("Own time leaves out nested scopes, so the rows do not overlap  |  The render thread also runs work outside any scope");
    }

    fn draw_distribution(&self, ui: Ui) {
        const HEIGHT: f32 = 120.0;
        let s = &self.summary;
        let place = ui.look();
        let [x0, y0] = place.at;
        let width = place.room[0].max(1.0);
        ui.fill(place.at, [x0 + width, y0 + HEIGHT], BACKGROUND);
        let most = s.buckets.iter().copied().max().unwrap_or(0).max(1);
        let bar = width / BUCKETS as f32;
        for (i, &count) in s.buckets.iter().enumerate().filter(|(_, &count)| count != 0) {
            // By the square root, so that a few slow frames are seen beside hundreds of good ones
            let height = ((count as f32 / most as f32).sqrt() * (HEIGHT - 4.0)).max(1.0);
            let color = if i >= s.hitch_bucket { rgba(240, 92, 92, 255) } else { rgba(78, 121, 167, 220) };
            ui.fill([x0 + i as f32 * bar, y0 + HEIGHT - height], [x0 + (i + 1) as f32 * bar - 1.0, y0 + HEIGHT], color);
        }
        let x = x0 + s.target_ms / s.range * width;
        let mut y = y0;
        while y < y0 + HEIGHT {
            ui.line([x, y], [x, y + 3.0], rgba(255, 255, 255, 160));
            y += 6.0;
        }
        ui.space([width, HEIGHT]);
        ui.dimmed(&format!(
            "0 to {:.1}ms  |  Dashed line at the {:.1}ms target  |  Red past the {:.1}ms hitch line",
            s.range, s.target_ms, s.hitch_ms
        ));
    }

    fn draw_cpu(&mut self, ui: Ui, frames: &Frames, look: &Look) {
        if !self.draw_header(ui, look) {
            return;
        }
        let s = &self.summary;
        ui.text("CPU work");
        ui.same_line();
        let rating = if s.limit == Limit::Cpu && !s.meets_target { s.rating } else { Rating::Plain };
        ui.colored(rating_color(ui, rating), &format!("{:.2}ms", s.cpu.average));
        ui.same_line();
        let waits = if s.vsync {
            format!("Vsync wait {:.2}ms", s.vsync_wait.average)
        } else {
            format!("Present wait {:.2}ms  |  Readback wait {:.2}ms", s.present.average, s.wait.average)
        };
        let (cap, join, hub) = (s.cap.average, s.join.average, s.hub.average);
        ui.text(&format!(" |  Cap wait {cap:.2}ms  |  {waits}  |  Worker join wait {join:.2}ms  |  Hub {hub:.2}ms"));
        ui.text(&format!(
            "Frame p50 {:.2}ms  |  Max {:.1}ms  |  Std dev {:.2}ms  |  Not presented {:.0}%",
            s.frame.median,
            s.frame.most,
            s.deviation,
            s.not_presented * 100.0
        ));

        let capped = if look.cap > 0 {
            format!("r__framelimit {} fps", look.cap)
        } else if look.menu_cap {
            format!("pause or menu, {:.0} fps", frames.refresh.menu)
        } else {
            "nothing".into()
        };
        ui.text(&format!(
            "Capped by {capped}  |  Vsync {}  |  {}  |  Limited by",
            if look.vsync { "on" } else { "off" },
            if look.is_windowed { "Windowed" } else { "Fullscreen" }
        ));
        ui.same_line();
        ui.colored(rating_color(ui, s.rating), &s.limit_text(frames.refresh.display));

        ui.separator(c"Frame time distribution");
        self.draw_distribution(ui);
        if frames.tasks == 0 {
            return;
        }
        ui.separator(c"Worker tasks");
        if begin_stats(ui, c"tasks", c"Task body") {
            const NAMES: [&str; TASKS] = ["Rain and particles", "Parallel render", "Bones", "Game thread"];
            for t in (0..TASKS).filter(|t| frames.tasks & 1 << t != 0) {
                ui.row();
                ui.cell();
                ui.text(NAMES[t]);
                stat_cells(ui, &s.task[t], [Rating::Plain; 4]);
            }
            ui.end(End::Table);
        }
        ui.dimmed("Tasks run beside the render thread, a long one shows as worker join wait");
    }

    fn draw_gpu(&mut self, ui: Ui, all: &Numbers, look: &Look, is_inspecting: bool) {
        self.is_gpu_tab = true;
        if !self.shown.events.is_empty() {
            self.draw_timeline(ui, all, look, is_inspecting);
        } else if look.is_recording {
            ui.text("GPU timeline: waiting for timestamp data...");
        } else {
            ui.text("GPU timeline: recording is off, r__gpu_timeline 1 starts it");
        }
        if let Some(m) = &self.memory {
            // With more than that Windows begins to move things out of it.
            let color = rating_color(ui, if m.local.used > m.local.budget { Rating::Warning } else { Rating::Plain });
            let mb = |bytes: u64| bytes as f32 * (1.0 / 1048576.0);
            let (used, budget) = (mb(m.local.used), mb(m.local.budget));
            let shared = (mb(m.shared.used), mb(m.shared.budget));
            ui.colored(color, &format!("VRAM {used:.0} of {budget:.0} MB budget  |  Shared {:.0} of {:.0} MB", shared.0, shared.1));
        }
        self.draw_table(ui, all);
    }

    /// Once for each picture of ImGui, and only while it makes one. False if the user closed it.
    pub fn draw(&mut self, ui: Ui, all: &mut Numbers, look: &Look, now: impl Fn() -> u64, memory: impl FnOnce() -> Option<CardMemory>) -> bool {
        let frame = ui.frame();
        if frame.is_none() || frame == self.drawn_frame {
            return true;
        }
        self.drawn_frame = frame;
        let begin = now();
        let mut is_open = true;
        if ui.window(c"Performance", [40.0, 60.0], [1240.0, 620.0], &mut is_open) {
            let is_inspecting = self.is_gpu_tab && ui.look().is_mouse_over && ui.is_mouse_in(self.chart[0], self.chart[1]);
            self.update(ui, all, look, is_inspecting, &now, memory);
            self.is_gpu_tab = false;
            if ui.tabs(c"tabs") {
                for (i, name) in [c"Overview", c"CPU", c"GPU"].into_iter().enumerate() {
                    if ui.tab(name, self.pick == Some(i)) {
                        match i {
                            0 => self.draw_overview(ui, all, look),
                            1 => self.draw_cpu(ui, &all.frames, look),
                            _ => self.draw_gpu(ui, all, look, is_inspecting),
                        }
                        ui.end(End::Tab);
                    }
                }
                self.pick = None;
                ui.end(End::Tabs);
            }
        }
        ui.end(End::Window);
        self.took = now().wrapping_sub(begin) as f64 * 1000.0 / look.ticks_per_second as f64;
        is_open
    }
}

/// A table with a name and the four numbers of a [`Stat`]
fn begin_stats(ui: Ui, id: &core::ffi::CStr, name: &core::ffi::CStr) -> bool {
    let is_there = ui.table(id, 5, STRIPES | BORDERS_OUTER | BORDERS_V | BY_CONTENT, [0.0; 2]);
    if is_there {
        ui.column(name, STRETCHES, 3.0, 0);
        for name in [c"Avg ms", c"P50 ms", c"P99 ms", c"Max ms"] {
            ui.column(name, STRETCHES, 1.0, 0);
        }
        ui.headers(false);
    }
    is_there
}
fn stat_cells(ui: Ui, stat: &Stat, ratings: [Rating; 4]) {
    for (value, rating) in [stat.average, stat.median, stat.p99, stat.most].into_iter().zip(ratings) {
        ui.cell();
        let text = format!("{value:.2}");
        if rating == Rating::Plain {
            ui.text(&text);
        } else {
            ui.colored(rating_color(ui, rating), &text);
        }
    }
}
fn cost_table(ui: Ui, all: &Numbers, id: &core::ffi::CStr, title: &core::ffi::CStr, list: &[(u32, f32)]) {
    if !ui.table(id, 2, STRIPES | BORDERS_OUTER | BY_CONTENT, [0.0; 2]) {
        return;
    }
    ui.column(title, STRETCHES, 3.0, 0);
    ui.column(c"Median ms", STRETCHES, 1.0, 0);
    ui.headers(false);
    for &(name, ms) in list {
        ui.row();
        ui.cell();
        ui.colored(name_color(all.text(name)), all.text(name));
        ui.cell();
        ui.text(&format!("{ms:.3}"));
    }
    ui.end(End::Table);
}

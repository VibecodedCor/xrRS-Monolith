//! `gpu_timeline log`: everything since the last one in the log.

use super::numbers::{spread, Numbers, BRACKET_ROWS, CLIP_IN, CLIP_OUT, CS, DRAWS, OWN_DRAWS, POLYS, PS, VERTS, VS};
use super::summary::{FEWEST, TASKS};
use super::{noun, Look, CardMemory, FOREIGN};
use std::fmt::Write;
use std::sync::atomic::Ordering::Relaxed;

pub fn write(
    all: &mut Numbers,
    look: &Look,
    now: impl Fn() -> u64,
    memory: impl FnOnce() -> Option<CardMemory>,
    mut log: impl FnMut(&str),
) -> Option<CardMemory> {
    struct Row {
        name: usize,
        median: f32,
        p95: f32,
        own: f32,
        cpu: f32,
    }
    let mut rows = vec![];
    for (name, n) in all.names.iter_mut().enumerate().filter(|(_, n)| !n.logged.gpu.is_empty()) {
        let (median, p95) = spread(&mut n.logged.gpu);
        rows.push(Row { name, median, p95, own: spread(&mut n.logged.own).0, cpu: spread(&mut n.logged.cpu).0 });
    }
    rows.sort_by(|a, b| b.median.total_cmp(&a.median));

    let foreign = FOREIGN.load(Relaxed);
    log(&format!(
        "* [gpu_timeline] {} {} read since the last log, {} dropped unready, {} disjoint, {} {} dropped, {foreign} {} off the render \
         thread, peak {} {} per frame, {} timestamp queries in the largest slot, {}x{}",
        all.log_frames,
        noun(all.log_frames, "frame", "frames"),
        all.log_dropped,
        all.frames_disjoint,
        all.scopes_dropped,
        noun(all.scopes_dropped, "scope", "scopes"),
        noun(foreign, "scope", "scopes"),
        all.most_scopes,
        noun(all.most_scopes, "scope", "scopes"),
        2 * all.most_scopes + 2,
        look.width,
        look.height
    ));
    for row in &rows {
        let name = &all.names[row.name];
        let l = &name.logged;
        let n = l.gpu.len();
        let per_frame = |k: usize| l.counts[k] / n as f64;
        let of_card = |k: usize| l.counts[k] / f64::from(l.from_card);
        let mut line = format!(
            "* [gpu_timeline] {} median {:.3} p95 {:.3} max {:.3} self {:.3} cpu {:.3} ms, {:.2} calls per frame, in {n} {}",
            name.text,
            row.median,
            row.p95,
            l.gpu[n - 1],
            row.own,
            row.cpu,
            l.calls as f32 / n as f32,
            noun(n as u32, "frame", "frames")
        );
        if row.name as u32 >= BRACKET_ROWS {
            let _ = write!(
                line,
                ", per frame {:.1} draws {:.1} own draws {:.0} polys {:.0} verts",
                per_frame(DRAWS),
                per_frame(OWN_DRAWS),
                per_frame(POLYS),
                per_frame(VERTS)
            );
        }
        if l.from_card != 0 {
            let _ = write!(
                line,
                ", vs {:.0} clip in {:.0} clip out {:.0} ps {:.0} cs {:.0} invocations",
                of_card(VS),
                of_card(CLIP_IN),
                of_card(CLIP_OUT),
                of_card(PS),
                of_card(CS)
            );
        }
        log(&line);
    }
    let memory = memory();
    if let Some(m) = &memory {
        let mb = |bytes: u64| bytes as f64 / 1048576.0;
        log(&format!(
            "* [gpu_timeline] vram local {:.0} of {:.0} MB budget, non-local {:.0} of {:.0} MB",
            mb(m.local.used),
            mb(m.local.budget),
            mb(m.shared.used),
            mb(m.shared.budget)
        ));
    }

    let from = all.window_start(look, now());
    let s = all.frames.summarise(from, look);
    if s.frames >= FEWEST {
        const NAMES: [&str; TASKS] = ["rain and particles", "parallel render", "bones", "game"];
        let mut tasks = String::new();
        for t in (0..TASKS).filter(|t| all.frames.tasks & 1 << t != 0) {
            let _ = write!(tasks, " {} {:.3}", NAMES[t], s.task[t].average);
        }
        if !tasks.is_empty() {
            tasks = format!(", avg tasks{tasks} ms");
        }
        log(&format!(
            "* [gpu_timeline] frames {} over {:.3}s, frame avg {:.3} median {:.3} p99 {:.3} max {:.3} std dev {:.3} ms, avg cpu work {:.3} \
             gpu {:.3} cap wait {:.3} present {:.3} readback wait {:.3} join {:.3} hub {:.3} ms",
            s.frames,
            s.window_ms / 1000.0,
            s.frame.average,
            s.frame.median,
            s.frame.p99,
            s.frame.most,
            s.deviation,
            s.cpu.average,
            s.gpu.average,
            s.cap.average,
            s.present.average,
            s.wait.average,
            s.join.average,
            s.hub.average
        ));
        log(&format!(
            "* [gpu_timeline] limited by {}, target {:.3} ms from {}, {} {} over {:.3} ms worst {:.3}, {:.1}% not presented{tasks}",
            s.limit_text(all.frames.refresh.display),
            s.target_ms,
            s.target_source,
            s.hitches,
            noun(s.hitches, "hitch", "hitches"),
            s.hitch_ms,
            s.worst_hitch,
            s.not_presented * 100.0
        ));
    }
    all.log_anew();
    memory
}

//! Rows of numbers of mods as buffers for shaders. Ported from `bus_buffers_update` and what belongs to it.

use super::host::{string, text, Alias, Host, Lane, LaneNow, Now, WHOLE};
use crate::gpu::api::Object;
use crate::gpu::api::rows::{self, Rows as Made};
use std::ffi::{c_void, CStr, CString};

/// What a buffer has to be made anew for
#[derive(Clone, Copy, PartialEq, Default)]
struct Form {
    rows: u32,
    kind: u32,
    /// By compute shaders
    written: bool,
    /// Compute shaders take their count from it.
    counts: bool,
}
impl Form {
    fn on_card(&self) -> rows::Form {
        rows::Form { rows: self.rows, whole: self.kind == WHOLE, written: self.written, counts: self.counts }
    }
    fn of(lane: &LaneNow) -> Self {
        Self { rows: lane.buffer_bound, kind: lane.buffer_kind, written: lane.buffer_gpu != 0, counts: lane.buffer_args != 0 }
    }
}
struct Buffer {
    lane: Lane,
    id: CString,
    alias: Option<Alias>,
    made: Option<Made>,
    form: Form,
    /// Which change of the lane it holds
    uploaded: u32,
    creates: u32,
}
impl Buffer {
    /// Before another one is there
    fn release(&mut self) {
        if let Some(alias) = &self.alias {
            alias.show_nothing();
        }
        self.made = None;
    }
    fn make(&mut self, host: &'static Host, now: &Now, lane: &LaneNow) {
        self.release();
        self.form = Form::of(lane);
        self.uploaded = lane.changes.wrapping_sub(1);
        self.creates = self.creates.wrapping_add(1);

        let start: &[u8] = if self.form.kind == WHOLE { b"$user$busbufu_" } else { b"$user$busbuf_" };
        let alias = self.alias.insert(Alias::new(host, &string(&[start, self.id.to_bytes()])));
        let Some(made) = Made::new(&now.card, &self.form.on_card()) else {
            host.log(&[b"! [SHADER-BUS] lane '", self.id.to_bytes(), b"' buffer of ", self.form.rows.to_string().as_bytes(), b" rows could not be created"]);
            return;
        };
        alias.show(made.buffer.0, made.view.0);
        if let Some(written) = &made.written {
            now.clear_written(written.0);
        }
        self.made = Some(made);
    }
}

/// Where a compute shader writes rows
pub struct Rows {
    pub view: Object,
    pub count: u32,
    pub texture: *mut c_void,
}

#[derive(Default)]
pub struct Buffers {
    all: Vec<Buffer>,
}
impl Buffers {
    /// Makes those anew that are of another size or kind, and uploads rows that have changed
    ///
    /// # Safety
    /// These are lanes.
    pub unsafe fn update(&mut self, host: &'static Host, now: &Now, lanes: &[Lane]) {
        for &lane in lanes {
            let wish = host.lane_now(lane);
            let at = self.all.iter().position(|b| b.lane == lane).unwrap_or_else(|| {
                self.all.push(Buffer { lane, id: text(wish.id).to_owned(), alias: None, made: None, form: Form::default(), uploaded: 0, creates: 0 });
                self.all.len() - 1
            });
            let buffer = &mut self.all[at];
            if buffer.form != Form::of(&wish) {
                buffer.make(host, now, &wish);
            }
            if let Some(made) = buffer.made.as_ref().filter(|_| !buffer.form.written && buffer.uploaded != wish.changes && wish.row_count > 0) {
                now.upload(made.buffer.0, super::list(wish.rows, wish.row_count.min(wish.buffer_bound)));
                buffer.uploaded = wish.changes;
            }
        }
    }
    pub fn release(&mut self, _host: &Host, forget: bool) {
        for buffer in &mut self.all {
            buffer.release();
            buffer.form.rows = 0;
        }
        if forget {
            self.all.clear();
        }
    }

    fn find(&self, id: &CStr) -> Option<&Buffer> {
        self.all.iter().find(|b| b.id.as_c_str() == id)
    }
    /// Another number each time it is made, when its rows start at zero
    pub fn creates(&self, id: &CStr) -> Option<u32> {
        self.find(id).map(|b| b.creates)
    }
    /// For a compute shader that writes rows, or with `each` single whole numbers. None if it cannot.
    pub fn rows(&self, id: &CStr, each: bool) -> Option<Rows> {
        let buffer = self.find(id).filter(|b| b.form.rows != 0)?;
        let made = buffer.made.as_ref()?;
        let view = if each { &made.each } else { &made.written }.as_ref()?.0;
        Some(Rows { view, count: buffer.form.rows, texture: buffer.alias.as_ref()?.texture })
    }
    /// From which a compute shader of the same mod takes its count
    pub fn counts(&self, host: &Host, id: &CStr, owner: &CStr, row: u32) -> Option<Object> {
        let buffer = self.find(id).filter(|b| b.form.counts && row < b.form.rows && b.form.kind == WHOLE)?;
        // Safe: the owner of a lane is a string.
        (unsafe { text(host.lane_now(buffer.lane).owner) } == owner).then_some(buffer.made.as_ref()?.buffer.0)
    }
    /// The buffer to read rows back from, how many it has, and whether they are whole numbers
    pub fn source(&self, id: &CStr) -> Option<(Object, u32, bool)> {
        let buffer = self.find(id)?;
        Some((buffer.made.as_ref()?.buffer.0, buffer.form.rows, buffer.form.kind == WHOLE))
    }
}

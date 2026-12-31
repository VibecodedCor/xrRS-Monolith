//! Rows of numbers of mods as buffers for shaders. Ported from `bus_buffers_update` and what belongs to it.

use super::host::{string, text, Alias, Host, Lane, LaneNow, Now, Owned, WHOLE};
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::objects::{BufferDesc, UnorderedViewDesc, ViewDesc};
use std::ffi::{c_void, CStr, CString};

/// Four numbers
const ROW: u32 = 16;

/// The buffer, how shaders see it, and how compute shaders write to it: as rows, and a buffer of whole numbers also one by one
struct Made {
    // In the order in which they go
    written: Option<Owned>,
    each: Option<Owned>,
    view: Owned,
    buffer: Owned,
}
impl Made {
    fn new(now: &Now, form: &Form) -> Option<Self> {
        const SHADER_RESOURCE: u32 = 8;
        const UNORDERED_ACCESS: u32 = 128;
        const DRAW_INDIRECT: u32 = 16;
        const BUFFER: u32 = 1; // both of D3D11_SRV_DIMENSION and D3D11_UAV_DIMENSION
        const RGBA32_FLOAT: u32 = 2;
        const RGBA32_UINT: u32 = 3;
        const R32_UINT: u32 = 42;

        let is_whole = form.kind == WHOLE;
        let format = if is_whole { RGBA32_UINT } else { RGBA32_FLOAT };
        let device = now.card.device;
        let buffer = now.make_buffer(&BufferDesc {
            size: form.rows * ROW,
            bind: SHADER_RESOURCE | if form.written { UNORDERED_ACCESS } else { 0 },
            misc: if form.counts { DRAW_INDIRECT } else { 0 },
            ..Default::default()
        })?;
        let desc = ViewDesc { format, dimension: BUFFER, place: [0, form.rows, 0, 0] };
        let view = Owned::make(|to| unsafe { device.CreateShaderResourceView(buffer.0, &desc, to) })?;
        let written_as = |format, count| {
            let desc = UnorderedViewDesc { format, dimension: BUFFER, place: [0, count, 0] };
            Owned::make(|to| unsafe { device.CreateUnorderedAccessView(buffer.0, &desc, to) })
        };
        let written = if form.written { Some(written_as(format, form.rows)?) } else { None };
        let each = if form.written && is_whole { Some(written_as(R32_UINT, form.rows * 4)?) } else { None };
        Some(Self { written, each, view, buffer })
    }
}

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
        let Some(made) = Made::new(now, &self.form) else {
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

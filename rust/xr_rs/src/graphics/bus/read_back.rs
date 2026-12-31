//! Pixels and rows that scripts read back, some frames later. Ported from the `bus_readback_*` functions.

use super::buffers::Buffers;
use super::host::{text, Host, Lane, Now, Owned, Read, Request};
use super::targets::Targets;
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::objects::{BufferDesc, Contents, Texture2dDesc};
use crate::graphics::bus_passes::{block, Block, BlockInput};
use crate::graphics::made_pictures::{read_back, reduce};
use crate::math::Vec4;

/// `ShaderBus::readback_source`
mod source {
    pub const OFF: u32 = 0;
    pub const SHOWN: u32 = 3;
    pub const TARGET: u32 = 4;
    pub const HISTORY: u32 = 5;
    pub const BUFFER: u32 = 6;
}
/// `ShaderBus::readback_state`
mod state {
    pub const NONE: u32 = 0;
    pub const OK: u32 = 1;
    pub const REFUSED: u32 = 2;
    pub const LOST: u32 = 3;
}
/// `ShaderBus::reduce_none`
const EVERY_ONE: u32 = 0;
/// `ShaderBus::readback_ring`
const IN_FLIGHT: usize = 3;
/// Of a copy of rows, `DXGI_FORMAT_UNKNOWN`
const ROWS: u32 = 0;
/// `D3D11_USAGE_STAGING` and `D3D11_CPU_ACCESS_READ`
const STAGING: u32 = 3;
const TO_READ: u32 = 0x2_0000;

/// A copy that the graphics card makes, and what it was asked for
#[derive(Default)]
struct Copy {
    memory: Option<Owned>,
    frame: u32,
    epoch: u32,
    generation: u32,
    busy: bool,
}
/// Copies for one lane, all in one format and size
struct Ring {
    lane: Lane,
    copies: [Copy; IN_FLIGHT],
    format: u32,
    size: [u32; 2],
    /// Said once why it cannot be
    warned: bool,
}
impl Ring {
    fn free(&mut self) {
        for copy in &mut self.copies {
            copy.memory = None;
            copy.busy = false;
        }
    }
    fn refuse(&mut self, host: &Host, now: &Now, why: &[&[u8]]) {
        if !self.warned {
            host.log(&[&[&b"! [SHADER-BUS] lane '"[..]], why].concat());
        }
        self.warned = true;
        host.landed(self.lane, state::REFUSED, now.frame, &[]);
    }
    /// Orders a copy, if not all are still on their way
    fn order(&mut self, now: &Now, request: &Request, format: u32, size: [u32; 2], make: impl FnOnce() -> Option<Owned>, copy_to: impl FnOnce(Object)) {
        if self.format != format || self.size != size {
            self.free();
            (self.format, self.size) = (format, size);
        }
        let Some(copy) = self.copies.iter_mut().find(|c| !c.busy) else { return };
        if copy.memory.is_none() {
            copy.memory = make();
        }
        let Some(memory) = &copy.memory else { return };
        copy_to(memory.0);
        (copy.frame, copy.epoch, copy.generation, copy.busy) = (now.frame, now.epoch, request.generation, true);
    }

    /// All that is finished, the oldest first
    fn finish(&mut self, host: &Host, now: &Now, request: &Request, values: &mut Vec<Vec4>) {
        while let Some(copy) = self.copies.iter_mut().filter(|c| c.busy).min_by_key(|c| c.frame) {
            // For another level, or before the script asked for something else
            if copy.epoch != now.epoch || copy.generation != request.generation {
                copy.busy = false;
                continue;
            }
            let Some(memory) = &copy.memory else { break };
            let there = match now.map(memory.0) {
                Read::NotYet => break,
                Read::Lost => None,
                Read::There(there) => Some(there),
            };
            copy.busy = false;
            let Some(there) = there else {
                host.landed(self.lane, state::LOST, copy.frame, &[]);
                continue;
            };
            // Safe: this is the memory of a copy in that format and size.
            unsafe { decode(host, self.format, &there, self.size, values) };
            now.unmap(memory.0);
            if request.reduce != EVERY_ONE {
                let one = reduce(values, request.reduce);
                values.clear();
                values.push(one);
            }
            host.landed(self.lane, state::OK, copy.frame, values);
        }
        (host.in_flight)(self.lane, self.copies.iter().filter(|c| c.busy).count() as u32);
    }
}

/// Four numbers for each pixel or row
unsafe fn decode(host: &Host, format: u32, from: &Contents, size: [u32; 2], to: &mut Vec<Vec4>) {
    const RG16_FLOAT: u32 = 34;
    const R16_FLOAT: u32 = 54;
    let [w, h] = size.map(|s| s as usize);
    to.clear();
    to.resize(w * h, Vec4::new(0.0, 0.0, 0.0, 0.0));
    if read_back(format, from.data.cast(), from.row, size[0], size[1], to.as_mut_ptr()) {
        return;
    }
    for (y, row) in to.chunks_exact_mut(w.max(1)).enumerate() {
        let from = from.data.cast::<u8>().add(y * from.row as usize);
        let count = match format {
            R16_FLOAT => 1,
            RG16_FLOAT => 2,
            // RGBA16_FLOAT
            _ => {
                host.read_halves(row.as_mut_ptr().cast(), from, size[0] * 4);
                continue;
            }
        };
        for (x, pixel) in row.iter_mut().enumerate() {
            let mut v = [0.0; 2];
            host.read_halves(v.as_mut_ptr(), from.add(2 * count * x), count as u32);
            *pixel = Vec4::new(v[0], v[1], 0.0, 1.0);
        }
    }
}

#[derive(Default)]
pub struct ReadBacks {
    rings: Vec<Ring>,
    values: Vec<Vec4>,
}
impl ReadBacks {
    fn ring(&mut self, lane: Lane) -> &mut Ring {
        let at = self.rings.iter().position(|r| r.lane == lane).unwrap_or_else(|| {
            self.rings.push(Ring { lane, copies: Default::default(), format: 0, size: [0; 2], warned: false });
            self.rings.len() - 1
        });
        &mut self.rings[at]
    }

    /// # Safety
    /// These are lanes that read something back, and the picture is one or null.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn capture(&mut self, host: &Host, now: &Now, lanes: &[Lane], from: u32, picture: Object, targets: &Targets, buffers: &Buffers) {
        if lanes.is_empty() || now.second != 0 || now.second_ready != 0 {
            return;
        }
        let requests: Vec<(Lane, Request)> = lanes.iter().map(|&lane| (lane, host.request_of(lane))).collect();
        let mut asked = requests.iter().filter(|(_, r)| r.source == from).peekable();
        if asked.peek().is_some() {
            let shown = if picture.is_null() { now.screen_picture() } else { None };
            let picture = shown.as_ref().map_or(picture, |p| p.0);
            if !picture.is_null() {
                asked.for_each(|(lane, r)| self.copy_pixels(host, now, *lane, r, picture));
            }
        }
        if from != source::SHOWN {
            return;
        }
        // The other ones too: the last pass of the frame is done
        for (lane, r) in &requests {
            let picture = match r.source {
                source::BUFFER => {
                    self.copy_rows(host, now, *lane, r, buffers);
                    continue;
                }
                source::TARGET => targets.picture(text(r.from)),
                source::HISTORY => targets.picture_before(text(r.from)),
                _ => continue,
            };
            if let Some(picture) = picture.filter(|p| !p.surface.is_null()) {
                self.copy_pixels(host, now, *lane, r, picture.surface);
            }
        }
    }

    unsafe fn copy_pixels(&mut self, host: &Host, now: &Now, lane: Lane, r: &Request, picture: Object) {
        let desc = now.describe(picture);
        let Block { readable, left, top, w, h } =
            block(&BlockInput { format: desc.format, samples: desc.samples[0], width: desc.width, height: desc.height, x: r.middle[0], y: r.middle[1], w: r.size[0], h: r.size[1] });
        let ring = self.ring(lane);
        if readable == 0 {
            let format = desc.format.to_string();
            return ring.refuse(host, now, &[text(r.id).to_bytes(), b"' readback refused, the source is multisampled or in format ", format.as_bytes()]);
        }
        let make = || now.make_texture(&Texture2dDesc { width: w, height: h, mips: 1, slices: 1, format: desc.format, samples: [1, 0], usage: STAGING, cpu_access: TO_READ, ..Default::default() });
        ring.order(now, r, desc.format, [w, h], make, |to| now.copy_part(to, picture, &[left, top, 0, left + w, top + h, 1]));
    }

    unsafe fn copy_rows(&mut self, host: &Host, now: &Now, lane: Lane, r: &Request, buffers: &Buffers) {
        let Some((buffer, rows, is_whole)) = buffers.source(text(r.from)).filter(|&(_, rows, _)| r.first < rows) else { return };
        let count = r.count.min(rows - r.first);
        let ring = self.ring(lane);
        if is_whole && r.reduce != EVERY_ONE {
            return ring.refuse(host, now, &[text(r.id).to_bytes(), b"' readback refused, a reduce of uint rows"]);
        }
        let make = || now.make_buffer(&BufferDesc { size: count * 16, usage: STAGING, cpu_access: TO_READ, ..Default::default() });
        ring.order(now, r, ROWS, [count, 1], make, |to| now.copy_part(to, buffer, &[r.first * 16, 0, 0, (r.first + count) * 16, 1, 1]));
    }

    pub fn poll(&mut self, host: &Host, now: &Now) {
        let values = &mut self.values;
        self.rings.retain_mut(|ring| {
            let request = host.request_of(ring.lane);
            if request.source == source::OFF {
                (host.in_flight)(ring.lane, 0);
                return false;
            }
            ring.finish(host, now, &request, values);
            true
        });
    }
    pub fn release(&mut self, host: &Host, forget: bool) {
        for ring in &mut self.rings {
            ring.free();
            host.landed(ring.lane, state::NONE, 0, &[]);
            (host.in_flight)(ring.lane, 0);
        }
        if forget {
            self.rings.clear();
        }
    }
}

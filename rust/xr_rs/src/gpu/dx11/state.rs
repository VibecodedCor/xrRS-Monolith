//! What is bound to the graphics card, worked out from the calls alone.
//!
//! Two uses: to see which calls change nothing, and to compare with what Direct3D itself says is bound
//! ([`State::read`]). The one difference that is no mistake: Direct3D takes away what would be read and written at the
//! same time, see [`Differences::taken`].

use super::context::{Call, Functions, Object};
use core::ptr::null_mut;

pub const TEXTURES: usize = 128;
pub const SAMPLERS: usize = 16;
pub const BUFFERS: usize = 14;
pub const VERTEX_BUFFERS: usize = 32;
pub const TARGETS: usize = 8;
/// Direct3D 11.1 has 64. Those behind the first 8 are not looked at.
pub const WRITABLE: usize = 8;
const VIEWPORTS: usize = 16;

/// Vertex, pixel, geometry, hull, domain, compute
pub const STAGES: usize = 6;

#[derive(Clone, PartialEq, Debug)]
pub struct Stage {
    pub shader: u64,
    pub textures: [u64; TEXTURES],
    pub samplers: [u64; SAMPLERS],
    /// The buffer, and which part of it: first number and how many, 0 and 0 if nothing was said about it
    pub buffers: [[u64; 3]; BUFFERS],
}

#[derive(Clone, PartialEq, Debug)]
pub struct State {
    pub stages: [Stage; STAGES],
    pub layout: u64,
    pub topology: u64,
    /// Buffer, bytes for each vertex, where it begins
    pub vertices: [[u64; 3]; VERTEX_BUFFERS],
    /// Buffer, format, where it begins
    pub indices: [u64; 3],
    pub targets: [u64; TARGETS],
    pub depth: u64,
    /// Compute shaders write to these
    pub writable: [u64; WRITABLE],
    /// Object, four factors, mask
    pub blend: [u64; 6],
    /// Object, number for the stencil
    pub depth_stencil: [u64; 2],
    pub sides: u64,
    /// So many, and their numbers
    pub viewports: (usize, [u64; 6 * VIEWPORTS]),
    pub scissors: (usize, [u64; 4 * VIEWPORTS]),
}

impl Default for State {
    /// As after `ClearState`
    fn default() -> Self {
        const STAGE: Stage = Stage { shader: 0, textures: [0; TEXTURES], samplers: [0; SAMPLERS], buffers: [[0; 3]; BUFFERS] };
        const ONE: u64 = 0x3F80_0000; // 1.0
        State {
            stages: [STAGE; STAGES],
            layout: 0,
            topology: 0,
            vertices: [[0; 3]; VERTEX_BUFFERS],
            indices: [0; 3],
            targets: [0; TARGETS],
            depth: 0,
            writable: [0; WRITABLE],
            blend: [0, ONE, ONE, ONE, ONE, 0xFFFF_FFFF],
            depth_stencil: [0; 2],
            sides: 0,
            viewports: (0, [0; 6 * VIEWPORTS]),
            scissors: (0, [0; 4 * VIEWPORTS]),
        }
    }
}

/// What a call did to what is bound
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Effect {
    /// Not a call that binds something
    None,
    Changed,
    /// It binds what was bound already
    Same,
    /// Afterwards nobody knows what is bound without asking Direct3D
    Unknown,
}

/// Writes one value over another. True if it was a different one.
fn set<T: PartialEq>(at: &mut T, new: T) -> bool {
    let changed = *at != new;
    *at = new;
    changed
}

/// A list of objects from a number on. What is past the end is ignored, as by Direct3D.
fn set_list(at: &mut [u64], first: u64, new: &[u64]) -> bool {
    let mut changed = false;
    for (i, &x) in new.iter().enumerate() {
        if let Some(to) = at.get_mut(first as usize + i) {
            changed |= set(to, x);
        }
    }
    changed
}

impl State {
    fn set_buffers(&mut self, stage: usize, a: &[u64], parts: bool) -> bool {
        let n = a[1] as usize;
        let (objects, rest) = a[2..].split_at(n.min(a.len() - 2));
        let part = |which: usize, i: usize| {
            // Two lists, each with a word in front that says whether it is there
            let mut at = rest;
            for _ in 0..which {
                at = if at[0] != 0 { &at[1 + n..] } else { &at[1..] };
            }
            if at[0] != 0 { at[1 + i] } else { 0 }
        };
        let mut changed = false;
        for (i, &object) in objects.iter().enumerate() {
            let new = [object, if parts { part(0, i) } else { 0 }, if parts { part(1, i) } else { 0 }];
            if let Some(to) = self.stages[stage].buffers.get_mut(a[0] as usize + i) {
                changed |= set(to, new);
            }
        }
        changed
    }
    /// Targets that are not named are taken away
    fn set_targets(&mut self, objects: &[u64], depth: u64) -> bool {
        let mut all = [0; TARGETS];
        set_list(&mut all, 0, objects);
        set(&mut self.targets, all) | set(&mut self.depth, depth)
    }

    /// `a`: the arguments as `context.rs` writes them down
    pub fn apply(&mut self, call: Call, a: &[u64]) -> Effect {
        use Call::*;
        let changed = match call {
            VSSetShader | PSSetShader | GSSetShader | HSSetShader | DSSetShader | CSSetShader => {
                let stage = [VSSetShader, PSSetShader, GSSetShader, HSSetShader, DSSetShader, CSSetShader].iter().position(|&c| c == call).unwrap();
                set(&mut self.stages[stage].shader, a[0])
            }
            VSSetShaderResources | PSSetShaderResources | GSSetShaderResources | HSSetShaderResources | DSSetShaderResources | CSSetShaderResources => {
                let stage = [VSSetShaderResources, PSSetShaderResources, GSSetShaderResources, HSSetShaderResources, DSSetShaderResources, CSSetShaderResources]
                    .iter().position(|&c| c == call).unwrap();
                set_list(&mut self.stages[stage].textures, a[0], &a[2..])
            }
            VSSetSamplers | PSSetSamplers | GSSetSamplers | HSSetSamplers | DSSetSamplers | CSSetSamplers => {
                let stage = [VSSetSamplers, PSSetSamplers, GSSetSamplers, HSSetSamplers, DSSetSamplers, CSSetSamplers].iter().position(|&c| c == call).unwrap();
                set_list(&mut self.stages[stage].samplers, a[0], &a[2..])
            }
            VSSetConstantBuffers | PSSetConstantBuffers | GSSetConstantBuffers | HSSetConstantBuffers | DSSetConstantBuffers | CSSetConstantBuffers => {
                let stage = [VSSetConstantBuffers, PSSetConstantBuffers, GSSetConstantBuffers, HSSetConstantBuffers, DSSetConstantBuffers, CSSetConstantBuffers]
                    .iter().position(|&c| c == call).unwrap();
                self.set_buffers(stage, a, false)
            }
            VSSetConstantBuffers1 | PSSetConstantBuffers1 | GSSetConstantBuffers1 | HSSetConstantBuffers1 | DSSetConstantBuffers1 | CSSetConstantBuffers1 => {
                let stage = [VSSetConstantBuffers1, PSSetConstantBuffers1, GSSetConstantBuffers1, HSSetConstantBuffers1, DSSetConstantBuffers1, CSSetConstantBuffers1]
                    .iter().position(|&c| c == call).unwrap();
                self.set_buffers(stage, a, true)
            }
            CSSetUnorderedAccessViews => {
                // With a number to count from it is never the same
                let n = (a[1] as usize).min(a.len() - 2);
                let counts = a.get(2 + n).copied().unwrap_or(0) != 0;
                set_list(&mut self.writable, a[0], &a[2..2 + n]) | counts
            }
            IASetInputLayout => set(&mut self.layout, a[0]),
            IASetPrimitiveTopology => set(&mut self.topology, a[0]),
            IASetIndexBuffer => set(&mut self.indices, [a[0], a[1], a[2]]),
            IASetVertexBuffers => {
                let n = a[1] as usize;
                let objects = &a[2..2 + n];
                let strides = &a[2 + n..];
                let offsets = &strides[if strides[0] != 0 { 1 + n } else { 1 }..];
                let mut changed = false;
                for i in 0..n {
                    let number = |list: &[u64]| if list[0] != 0 { list[1 + i] } else { 0 };
                    if let Some(to) = self.vertices.get_mut(a[0] as usize + i) {
                        changed |= set(to, [objects[i], number(strides), number(offsets)]);
                    }
                }
                changed
            }
            OMSetRenderTargets => self.set_targets(&a[1..a.len() - 1], a[a.len() - 1]),
            OMSetRenderTargetsAndUnorderedAccessViews => {
                // What pixel shaders write to is not kept here, so this always counts as a change.
                if a[0] <= TARGETS as u64 {
                    let n = a[0] as usize;
                    self.set_targets(&a[1..1 + n], a[1 + n]);
                }
                true
            }
            OMSetBlendState => {
                const ONE: u64 = 0x3F80_0000;
                let factor = if a[1] != 0 { [a[2], a[3], a[4], a[5]] } else { [ONE; 4] };
                set(&mut self.blend, [a[0], factor[0], factor[1], factor[2], factor[3], a[a.len() - 1]])
            }
            OMSetDepthStencilState => set(&mut self.depth_stencil, [a[0], a[1]]),
            RSSetState => set(&mut self.sides, a[0]),
            RSSetViewports => set_shapes(&mut self.viewports, a[0], &a[2..], 6),
            RSSetScissorRects => set_shapes(&mut self.scissors, a[0], &a[2..], 4),
            ClearState => {
                let before = core::mem::take(self);
                before != *self
            }
            ExecuteCommandList | FinishCommandList | SwapDeviceContextState => return Effect::Unknown,
            _ => return Effect::None,
        };
        if changed { Effect::Changed } else { Effect::Same }
    }

    /// Asks Direct3D what is bound.
    ///
    /// # Safety
    /// `context` must be a live `ID3D11DeviceContext1`, asked on the thread that may use it.
    pub unsafe fn read(context: Object) -> State {
        let f = &**(context as *const *const Functions);
        let mut s = State::default();
        let ways = [
            (f.VSGetShader, f.VSGetShaderResources, f.VSGetSamplers, f.VSGetConstantBuffers1),
            (f.PSGetShader, f.PSGetShaderResources, f.PSGetSamplers, f.PSGetConstantBuffers1),
            (f.GSGetShader, f.GSGetShaderResources, f.GSGetSamplers, f.GSGetConstantBuffers1),
            (f.HSGetShader, f.HSGetShaderResources, f.HSGetSamplers, f.HSGetConstantBuffers1),
            (f.DSGetShader, f.DSGetShaderResources, f.DSGetSamplers, f.DSGetConstantBuffers1),
            (f.CSGetShader, f.CSGetShaderResources, f.CSGetSamplers, f.CSGetConstantBuffers1),
        ];
        for (stage, (shader, textures, samplers, buffers)) in s.stages.iter_mut().zip(ways) {
            let mut one = null_mut();
            let mut instances = [null_mut(); 256];
            let mut n = 256u32;
            shader(context, &mut one, instances.as_mut_ptr(), (&raw mut n).cast());
            instances.iter().for_each(|&x| _ = take(x));
            stage.shader = take(one);
            objects(&mut stage.textures, |n, to| textures(context, 0, n, to));
            objects(&mut stage.samplers, |n, to| samplers(context, 0, n, to));
            let mut found = [0; BUFFERS];
            let (mut first, mut count) = ([0u32; BUFFERS], [0u32; BUFFERS]);
            objects(&mut found, |n, to| buffers(context, 0, n, to, first.as_mut_ptr().cast(), count.as_mut_ptr().cast()));
            for (i, to) in stage.buffers.iter_mut().enumerate() {
                *to = [found[i], first[i] as u64, count[i] as u64];
            }
        }
        let mut one = null_mut();
        (f.IAGetInputLayout)(context, &mut one);
        s.layout = take(one);
        let mut number = 0u32;
        (f.IAGetPrimitiveTopology)(context, (&raw mut number).cast());
        s.topology = number as u64;
        let mut found = [0; VERTEX_BUFFERS];
        let (mut strides, mut offsets) = ([0u32; VERTEX_BUFFERS], [0u32; VERTEX_BUFFERS]);
        objects(&mut found, |n, to| (f.IAGetVertexBuffers)(context, 0, n, to, strides.as_mut_ptr().cast(), offsets.as_mut_ptr().cast()));
        for (i, to) in s.vertices.iter_mut().enumerate() {
            *to = [found[i], strides[i] as u64, offsets[i] as u64];
        }
        let (mut one, mut format, mut offset) = (null_mut(), 0u32, 0u32);
        (f.IAGetIndexBuffer)(context, &mut one, (&raw mut format).cast(), (&raw mut offset).cast());
        s.indices = [take(one), format as u64, offset as u64];
        let mut one = null_mut();
        objects(&mut s.targets, |n, to| (f.OMGetRenderTargets)(context, n, to, &mut one));
        s.depth = take(one);
        objects(&mut s.writable, |n, to| (f.CSGetUnorderedAccessViews)(context, 0, n, to));
        let (mut one, mut factor, mut mask) = (null_mut(), [0u32; 4], 0u32);
        (f.OMGetBlendState)(context, &mut one, factor.as_mut_ptr().cast(), (&raw mut mask).cast());
        s.blend = [take(one), factor[0] as u64, factor[1] as u64, factor[2] as u64, factor[3] as u64, mask as u64];
        let (mut one, mut stencil) = (null_mut(), 0u32);
        (f.OMGetDepthStencilState)(context, &mut one, (&raw mut stencil).cast());
        s.depth_stencil = [take(one), stencil as u64];
        let mut one = null_mut();
        (f.RSGetState)(context, &mut one);
        s.sides = take(one);
        let (mut n, mut shapes) = (VIEWPORTS as u32, [0u32; 6 * VIEWPORTS]);
        (f.RSGetViewports)(context, (&raw mut n).cast(), shapes.as_mut_ptr().cast());
        set_shapes(&mut s.viewports, n as u64, &shapes.map(u64::from), 6);
        let (mut n, mut shapes) = (VIEWPORTS as u32, [0u32; 4 * VIEWPORTS]);
        (f.RSGetScissorRects)(context, (&raw mut n).cast(), shapes.as_mut_ptr().cast());
        set_shapes(&mut s.scissors, n as u64, &shapes.map(u64::from), 4);
        s
    }

    /// `self`: from the calls. `real`: from Direct3D.
    pub fn compare(&self, real: &State) -> Differences {
        let mut d = Differences::default();
        for (i, (a, b)) in self.stages.iter().zip(&real.stages).enumerate() {
            let stage = ["vertex", "pixel", "geometry", "hull", "domain", "compute"][i];
            d.object(|| format!("{stage} shader"), a.shader, b.shader, false);
            (0..TEXTURES).for_each(|t| d.object(|| format!("{stage} shader, texture {t}"), a.textures[t], b.textures[t], true));
            (0..SAMPLERS).for_each(|t| d.object(|| format!("{stage} shader, sampler {t}"), a.samplers[t], b.samplers[t], false));
            for t in 0..BUFFERS {
                let (a, b) = (a.buffers[t], b.buffers[t]);
                d.object(|| format!("{stage} shader, buffer {t}"), a[0], b[0], false);
                // Direct3D has a number for "all of it" that depends on the buffer.
                if a[0] != 0 && a[0] == b[0] && a[1..] != [0, 0] {
                    d.object(|| format!("{stage} shader, part of buffer {t}"), a[1] << 32 | a[2], b[1] << 32 | b[2], false);
                }
            }
        }
        d.object(|| "layout of vertices".into(), self.layout, real.layout, false);
        d.object(|| "topology".into(), self.topology, real.topology, false);
        for i in 0..VERTEX_BUFFERS {
            d.object(|| format!("vertex buffer {i}"), self.vertices[i][0], real.vertices[i][0], false);
            if self.vertices[i][0] != 0 {
                d.object(|| format!("vertex buffer {i}, size and start"), self.vertices[i][1] << 32 | self.vertices[i][2], real.vertices[i][1] << 32 | real.vertices[i][2], false);
            }
        }
        d.object(|| "index buffer".into(), self.indices[0], real.indices[0], false);
        if self.indices[0] != 0 {
            d.object(|| "index buffer, format and start".into(), self.indices[1] << 32 | self.indices[2], real.indices[1] << 32 | real.indices[2], false);
        }
        (0..TARGETS).for_each(|i| d.object(|| format!("target {i}"), self.targets[i], real.targets[i], true));
        d.object(|| "depth".into(), self.depth, real.depth, true);
        (0..WRITABLE).for_each(|i| d.object(|| format!("target {i} of compute shaders"), self.writable[i], real.writable[i], true));
        (0..6).for_each(|i| d.object(|| format!("blending, number {i}"), self.blend[i], real.blend[i], false));
        (0..2).for_each(|i| d.object(|| format!("depth and stencil, number {i}"), self.depth_stencil[i], real.depth_stencil[i], false));
        d.object(|| "sides of triangles".into(), self.sides, real.sides, false);
        d.shapes("viewports", &self.viewports, &real.viewports);
        d.shapes("scissors", &self.scissors, &real.scissors);
        d
    }
}

fn set_shapes<const N: usize>(at: &mut (usize, [u64; N]), n: u64, from: &[u64], size: usize) -> bool {
    let mut new = (n.min((N / size) as u64) as usize, [0; N]);
    let numbers = (new.0 * size).min(from.len());
    new.1[..numbers].copy_from_slice(&from[..numbers]);
    set(at, new)
}

/// Asking for an object makes one more owner of it. It is bound, so it lives on without us.
unsafe fn take(object: Object) -> u64 {
    if !object.is_null() {
        ((**(object as *const *const Functions)).Release)(object);
    }
    object as u64
}
unsafe fn objects<const N: usize>(to: &mut [u64; N], ask: impl FnOnce(u32, *mut Object)) {
    let mut found = [null_mut(); N];
    ask(N as u32, found.as_mut_ptr());
    *to = found.map(|x| unsafe { take(x) });
}

#[derive(Default, Debug)]
pub struct Differences {
    /// Direct3D took it away, because it is read and written at the same time
    pub taken: Vec<String>,
    /// These should not be
    pub wrong: Vec<String>,
}

impl Differences {
    fn object(&mut self, name: impl Fn() -> String, calls: u64, real: u64, may_be_taken: bool) {
        if calls != real {
            if may_be_taken && real == 0 {
                self.taken.push(name());
            } else {
                self.wrong.push(format!("{}: {calls:x} from the calls, {real:x} in Direct3D", name()));
            }
        }
    }
    fn shapes<const N: usize>(&mut self, name: &str, calls: &(usize, [u64; N]), real: &(usize, [u64; N])) {
        if calls != real {
            let floats = |s: &(usize, [u64; N])| s.1.iter().take(6).map(|&x| f32::from_bits(x as u32)).collect::<Vec<_>>();
            self.wrong.push(format!("{name}: {} from the calls {:?}, {} in Direct3D {:?}", calls.0, floats(calls), real.0, floats(real)));
        }
    }
}

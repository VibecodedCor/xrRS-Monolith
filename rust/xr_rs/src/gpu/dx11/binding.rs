//! What is bound to the graphics card for drawing, and drawing itself.
//!
//! X-Ray had this in `CBackend` (`dx10R_Backend_Runtime.h`, `R_Backend_Runtime.cpp`) and in
//! `dx10ShaderResourceStateCache`. Shaders and vertices are bound when they are set. Pictures, targets, layouts of
//! vertices, states and numbers are collected, and Direct3D is told right before something is drawn.
//!
//! Textures of films and those that are not loaded yet bind here again. So the functions work on a
//! raw pointer to [`Binding`], never on a reference that lives across such a call.

use super::bound;
use super::buffers::xr_rs_buffers_send;
use super::context::{Functions, Object};
use super::drawing_states::{self as states, Now};
use super::objects::{function, Answer, Device1};
use crate::graphics::textures;
use core::arch::x86_64::*;
use core::ffi::c_void;
use core::ptr::{addr_of, addr_of_mut, null, null_mut};
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

/// Kinds of shaders in the order of `CTexture::ResourceShaderType`: pixel, vertex, geometry, hull, domain, compute.
pub const KINDS: usize = 6;
pub const PIXEL: usize = 0;
pub const VERTEX: usize = 1;
pub const GEOMETRY: usize = 2;
pub const HULL: usize = 3;
pub const DOMAIN: usize = 4;
pub const COMPUTE: usize = 5;
/// `CTexture::rstPixel` and so on: where the numbers of each kind begin, and where the last end
const FIRST_STAGE: [u32; KINDS + 1] = [0, 257, 513, 769, 1025, 1281, 1537];
/// `CBackend::mtMaxPixelShaderTextures` and so on
const STAGES: [usize; KINDS] = [128, 16, 16, 16, 16, 128];
/// Where the places of each kind begin in the lists of all, and their end
const PLACE: [usize; KINDS + 1] = [0, 128, 144, 160, 176, 192, ALL];
const ALL: usize = 320;
/// `CBackend::MaxCBuffers`
const BUFFERS: usize = 14;

type Texture = *mut textures::Texture;
/// A `dx10ConstantBuffer`
type Buffer = *mut u8;

/// The kind of shader of a stage, and the place in the lists of all. None: there is no such place.
#[inline]
fn place(stage: u32) -> Option<(usize, usize)> {
    let kind = if stage < FIRST_STAGE[1] { PIXEL } else { (stage as usize - 1) >> 8 };
    let slot = (stage - *FIRST_STAGE.get(kind)?) as usize;
    (kind < KINDS && slot < STAGES[kind]).then(|| (kind, PLACE[kind] + slot))
}

/// The part of a `dx10ConstantBuffer` for sending it
#[repr(C)]
pub struct Numbers {
    pub d3d: Object,
    pub size: u32,
    /// Twice the size: what was sent last comes after what is there now
    pub data: *mut u8,
    pub changed: bool,
    /// Whether what was sent last is there
    pub kept: bool,
}

/// Where that is in a `dx10ConstantBuffer`, in bytes. At its begin is how many refer to it.
pub const NUMBERS: usize = 40;

/// `XrRsBinding`. All zeros: nothing is bound, as after `ClearState`.
#[repr(C)]
pub struct Binding {
    pub targets: [Object; 4],
    pub depth: Object,
    pub shaders: [Object; KINDS],
    pub vertices: Object,
    pub indices: Object,
    layout: Object,
    pub stride: u32,
    topology: u32,
    /// Direct3D has no targets now, and gets those above before the next thing is drawn
    targets_changed: u32,
    /// A bit for each kind whose pictures have changed
    views_changed: u32,
    /// Which of them: from the first on, up to the last
    range: [[u32; 2]; KINDS],
    /// So many textures of each kind are looked at when others are bound
    used: [u32; KINDS],
    views: [Object; ALL],
    textures: [Texture; ALL],
    /// The buffers of numbers that are bound now, in no particular order. One that several kinds of shaders use can be here
    /// more than once.
    number_count: u32,
    numbers: [*mut Numbers; KINDS * BUFFERS],
    /// Of the vertices that are set, which Direct3D may not know yet
    pub layouts: *mut Layouts,
    /// Of the vertex shader: `ID3DBlob`
    pub signature: Object,
}

/// `XrRsCard`: what drawing needs beside
#[repr(C)]
pub struct Card {
    pub device: Device1,
    pub context: Object,
    pub states: *mut Now,
    pub samplers: *mut bound::Bound,
}

impl Card {
    #[inline(always)]
    pub unsafe fn functions<'a>(&self) -> &'a Functions {
        &**self.context.cast::<*const Functions>()
    }
    /// Left, top, right, bottom, or none
    pub unsafe fn rectangle(&self, to: Option<&[i32; 4]>) {
        (self.functions().RSSetScissorRects)(self.context, to.is_some() as u32, to.map_or(null(), |r| (r as *const [i32; 4]).cast()));
    }
}

/// For this signature of a vertex shader
struct Layout {
    signature: Object,
    layout: Object,
}
/// `XrRsLayouts`: the layouts of one declaration of vertices, one for each signature of a vertex shader
pub struct Layouts {
    /// Most draws need the same again. One of `all`, or null
    last: AtomicPtr<Layout>,
    /// Several threads can draw with the same vertices.
    all: Mutex<Vec<Box<Layout>>>,
    /// `D3D11_INPUT_ELEMENT_DESC`, of the declaration
    elements: *const c_void,
    element_count: u32,
}

/// `XrRsDraw`
#[repr(C)]
pub struct Draw {
    /// [`INDEXED`], [`PLAIN`] or [`INSTANCED`]
    pub how: u32,
    /// `D3DPRIMITIVETYPE`
    pub primitive: u32,
    pub primitives: u32,
    /// First index or vertex
    pub start: u32,
    /// Is added to each index
    pub base: i32,
    pub instances: u32,
    pub first_instance: u32,
}
pub const INDEXED: u32 = 0;
pub const PLAIN: u32 = 1;
pub const INSTANCED: u32 = 2;

/// `D3D11_PRIMITIVE_TOPOLOGY` and the number of indices
fn topology(primitive: u32, n: u32) -> (u32, u32) {
    match primitive {
        1 => (1, n),                    // points
        2 => (2, n.wrapping_mul(2)),    // lines
        3 => (3, n.wrapping_add(1)),    // a strip of lines
        4 => (4, n.wrapping_mul(3)),    // triangles
        5 => (5, n.wrapping_add(2)),    // a strip of triangles
        _ => (0, 0),
    }
}
/// `D3D11_PRIMITIVE_TOPOLOGY_3_CONTROL_POINT_PATCHLIST`
const PATCHES: u32 = 35;
/// `DXGI_FORMAT_R16_UINT`
const SHORT: u32 = 57;

/// What is in an `ID3DBlob`
pub unsafe fn blob<'a>(blob: Object) -> &'a [u8] {
    let pointer: unsafe extern "system" fn(Object) -> *const u8 = core::mem::transmute(function(blob, 3));
    let size: unsafe extern "system" fn(Object) -> usize = core::mem::transmute(function(blob, 4));
    core::slice::from_raw_parts(pointer(blob), size(blob))
}

impl Layouts {
    /// Null if Direct3D refuses
    #[inline(always)]
    unsafe fn get(&self, device: Device1, signature: Object) -> Object {
        match self.last.load(Ordering::Acquire).as_ref() {
            Some(last) if last.signature == signature => last.layout,
            _ => self.find(device, signature),
        }
    }
    unsafe fn find(&self, device: Device1, signature: Object) -> Object {
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = all.iter().find(|l| l.signature == signature) {
            self.last.store((&raw const **known).cast_mut(), Ordering::Release);
            return known.layout;
        }
        let read = blob(signature);
        let mut layout = null_mut();
        if device.CreateInputLayout(self.elements, self.element_count, read.as_ptr().cast(), read.len(), &mut layout) < 0 {
            return null_mut();
        }
        let new = Box::new(Layout { signature, layout });
        self.last.store((&raw const *new).cast_mut(), Ordering::Release);
        all.push(new);
        layout
    }
}

/// A picture for a stage of `CTexture::ResourceShaderType`, without a word about the texture it is of
pub unsafe fn view(b: *mut Binding, stage: u32, to: Object) {
    let Some((kind, at)) = place(stage) else { return };
    let now = addr_of_mut!((*b).views[at]);
    if *now == to {
        return;
    }
    *now = to;
    let slot = (at - PLACE[kind]) as u32;
    let range = &mut (*b).range[kind];
    if (*b).views_changed & 1 << kind == 0 {
        (*b).views_changed |= 1 << kind;
        *range = [slot, slot];
    } else {
        *range = [range[0].min(slot), range[1].max(slot)];
    }
}

unsafe fn apply_views(b: *mut Binding, card: &Card) {
    let changed = core::mem::take(&mut (*b).views_changed);
    if changed == 0 {
        return;
    }
    let d3d = card.functions();
    // Geometry before vertices, as ever
    for (kind, set) in [
        (PIXEL, d3d.PSSetShaderResources),
        (2, d3d.GSSetShaderResources),
        (1, d3d.VSSetShaderResources),
        (HULL, d3d.HSSetShaderResources),
        (DOMAIN, d3d.DSSetShaderResources),
        (COMPUTE, d3d.CSSetShaderResources),
    ] {
        if changed & 1 << kind != 0 {
            let [first, last] = (*b).range[kind];
            let list = addr_of!((*b).views[PLACE[kind] + first as usize]);
            set(card.context, first, last + 1 - first, list);
        }
    }
}

/// Sends the numbers that have changed. Gives the last thing that Direct3D refused.
unsafe fn send_numbers(b: *mut Binding, card: &Card) -> Answer {
    let mut result = 0;
    let list = core::slice::from_raw_parts(addr_of!((*b).numbers).cast::<*mut Numbers>(), (*b).number_count as usize);
    for &n in list {
        let n = &mut *n;
        // A recorder whose buffer Direct3D refused has null, and what it draws is not used.
        if n.changed && !n.d3d.is_null() {
            let answer = xr_rs_buffers_send(card.context, n.d3d, n.data, n.size, &mut n.kept);
            n.changed = false;
            if answer < 0 {
                result = answer;
            }
        }
    }
    result
}

unsafe fn apply_states(card: &Card) {
    if (*card.states).has_changed() {
        states::apply(&mut *card.states, &mut *card.samplers, card.device, card.context);
    }
}

/// Gives what Direct3D says if it refuses something
pub unsafe fn draw(b: *mut Binding, card: &Card, draw: &Draw) -> Answer {
    let d3d = card.functions();
    let context = card.context;
    let (mut topology, count) = topology(draw.primitive, draw.primitives);
    if draw.how != PLAIN && !((*b).shaders[HULL].is_null() && (*b).shaders[DOMAIN].is_null()) {
        topology = PATCHES;
    }
    if (*b).topology != topology {
        (*b).topology = topology;
        (d3d.IASetPrimitiveTopology)(context, topology);
    }
    apply_views(b, card);
    if (*b).targets_changed != 0 {
        (*b).targets_changed = 0;
        (d3d.OMSetRenderTargets)(context, 4, addr_of!((*b).targets).cast(), (*b).depth);
    }
    let mut result = 0;
    let signature = (*b).signature;
    if !(*b).layouts.is_null() && !signature.is_null() {
        let layout = (*(*b).layouts).get(card.device, signature);
        if layout.is_null() {
            result = REFUSED;
        }
        if (*b).layout != layout {
            (*b).layout = layout;
            (d3d.IASetInputLayout)(context, layout);
        }
    }
    apply_states(card);
    result = result.min(send_numbers(b, card));
    match draw.how {
        INDEXED => (d3d.DrawIndexed)(context, count, draw.start, draw.base),
        PLAIN => (d3d.Draw)(context, count, draw.start),
        INSTANCED => (d3d.DrawIndexedInstanced)(context, count, draw.instances, draw.start, draw.base, draw.first_instance),
        _ => {}
    };
    result
}
/// `E_FAIL`
const REFUSED: Answer = 0x8000_4005_u32 as i32;

// ---- Textures ------------------------------------------------------------------------------------

/// One of a `STextureList`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TextureRecord {
    stage: u32,
    texture: Texture,
}
/// Whether nothing but their pictures has to be bound, which any thread that draws can do. See [`textures::Texture::plain`].
pub unsafe fn all_plain(records: &[TextureRecord], frame: u32) -> bool {
    records.iter().all(|r| r.texture.is_null() || (*r.texture).plain(frame).is_some())
}
/// Puts the textures of a list in their places, binds those that are others than before, and clears what comes after them.
pub unsafe fn textures(b: *mut Binding, records: &[TextureRecord], host: &textures::Host, frame: u32) {
    /// So many are fetched at once before they are looked at
    const TOGETHER: usize = 32;
    // One more than the last place in use
    let mut used = [0usize; KINDS];
    for records in records.chunks(TOGETHER) {
        let mut new = [TextureRecord { stage: 0, texture: null_mut() }; TOGETHER];
        let mut count = 0;
        for r in records {
            let Some((kind, at)) = place(r.stage) else { continue };
            used[kind] = used[kind].max(at - PLACE[kind] + 1);
            let now = addr_of_mut!((*b).textures[at]);
            if *now == r.texture {
                continue;
            }
            *now = r.texture;
            if !r.texture.is_null() {
                // Its state and its view are close together.
                _mm_prefetch::<_MM_HINT_T0>(r.texture.cast());
                new[count] = *r;
                count += 1;
            }
        }
        for r in &new[..count] {
            match (*r.texture).plain(frame) {
                Some(seen) => view(b, r.stage, seen),
                None => (*r.texture).bind(host, r.stage),
            }
        }
    }
    for kind in 0..KINDS {
        let before = core::mem::replace(&mut (*b).used[kind], used[kind] as u32) as usize;
        for slot in used[kind]..before {
            let now = addr_of_mut!((*b).textures[PLACE[kind] + slot]);
            if !(*now).is_null() {
                *now = null_mut();
                view(b, FIRST_STAGE[kind] + slot as u32, null_mut());
            }
        }
    }
}

// ---- Buffers of numbers --------------------------------------------------------------------------

/// One of `R_constant_table::m_CBTable`
#[repr(C)]
pub struct BufferRecord {
    /// The kind of shader, from 1, in bits 4 to 6, and the place in the lowest four
    index: u32,
    buffer: Buffer,
}
impl BufferRecord {
    pub fn buffer(&self) -> *mut u8 {
        self.buffer
    }
    /// Another one in the same place
    pub fn with(&self, buffer: *mut u8) -> BufferRecord {
        BufferRecord { index: self.index, buffer }
    }
}
unsafe fn same(a: &[Buffer; BUFFERS], b: &[Buffer; BUFFERS]) -> bool {
    let (a, b) = (a.as_ptr().cast::<__m128i>(), b.as_ptr().cast::<__m128i>());
    let mut different = _mm_setzero_si128();
    for i in 0..BUFFERS / 2 {
        different = _mm_or_si128(different, _mm_xor_si128(_mm_loadu_si128(a.add(i)), _mm_loadu_si128(b.add(i))));
    }
    _mm_movemask_epi8(_mm_cmpeq_epi8(different, _mm_setzero_si128())) == 0xFFFF
}

unsafe fn count_of<'a>(b: Buffer) -> &'a AtomicU32 {
    &*b.cast()
}
unsafe fn numbers_of(b: Buffer) -> *mut Numbers {
    b.add(NUMBERS).cast()
}
/// Binds the buffers of a table of constants. Only the places that change touch the counts of their buffers. `unused` gets those
/// that nothing refers to any more, after the rest is done.
pub unsafe fn buffers(b: *mut Binding, bound: *mut [[Buffer; BUFFERS]; KINDS], context: Object, records: &[BufferRecord], unused: unsafe extern "C-unwind" fn(Buffer)) {
    let mut now = [[null_mut(); BUFFERS]; KINDS];
    let places = || {
        records.iter().filter_map(|r| {
            let (kind, place) = ((r.index as usize >> 4 & 7).wrapping_sub(1), r.index as usize & 15);
            (kind < KINDS && place < BUFFERS).then_some((kind, place, r.buffer))
        })
    };
    for (kind, place, buffer) in places() {
        now[kind][place] = buffer;
    }
    // Every draw asks these whether they changed. One whose place another took is not bound.
    let mut count = 0;
    for (kind, place, buffer) in places() {
        if now[kind][place] == buffer && !buffer.is_null() && count < KINDS * BUFFERS {
            (*b).numbers[count] = numbers_of(buffer);
            count += 1;
        }
    }
    (*b).number_count = count as u32;

    let d3d = &**context.cast::<*const Functions>();
    let set = [d3d.PSSetConstantBuffers, d3d.VSSetConstantBuffers, d3d.GSSetConstantBuffers, d3d.HSSetConstantBuffers, d3d.DSSetConstantBuffers, d3d.CSSetConstantBuffers];
    let mut gone = [null_mut(); KINDS * BUFFERS];
    let mut gone_count = 0;
    for (kind, now) in now.iter().enumerate() {
        let before = &mut (*bound)[kind];
        if same(before, now) {
            continue;
        }
        let first = (0..BUFFERS).find(|&i| before[i] != now[i]).unwrap_or(0);
        let last = (0..BUFFERS).rfind(|&i| before[i] != now[i]).unwrap_or(0);
        let mut list: [Object; BUFFERS] = [null_mut(); BUFFERS];
        for i in first..=last {
            let (old, new) = (before[i], now[i]);
            if !new.is_null() {
                list[i] = (*numbers_of(new)).d3d;
            }
            if old == new {
                continue;
            }
            // The table refers to the new ones too, so none of them gets to 0 here.
            if !new.is_null() {
                count_of(new).fetch_add(1, Ordering::Relaxed);
            }
            before[i] = new;
            if !old.is_null() && count_of(old).fetch_sub(1, Ordering::AcqRel) == 1 {
                gone[gone_count] = old;
                gone_count += 1;
            }
        }
        set[kind](context, first as u32, (last + 1 - first) as u32, list[first..].as_ptr());
    }
    for &buffer in &gone[..gone_count] {
        unused(buffer);
    }
}
/// None of them is bound any more, as after `ClearState`.
pub unsafe fn forget_buffers(bound: *mut [[Buffer; BUFFERS]; KINDS], unused: unsafe extern "C-unwind" fn(Buffer)) {
    for i in 0..KINDS * BUFFERS {
        let old = core::mem::replace(&mut (*bound)[i / BUFFERS][i % BUFFERS], null_mut());
        if !old.is_null() && count_of(old).fetch_sub(1, Ordering::AcqRel) == 1 {
            unused(old);
        }
    }
}

/// Many of C++, or none
pub unsafe fn list<'a, T>(first: *const T, count: u32) -> &'a [T] {
    if count == 0 { &[] } else { core::slice::from_raw_parts(first, count as usize) }
}

// ---- What the rest of the renderer asks for -------------------------------------------------------
//
// SAFETY of all: only for the thread that draws. The binding must be that of the game or all zeros, `context` and what is in
// `card` must be those of the game, objects must be living ones of Direct3D or null.

/// `which`: 0 to 3, or 4 for the depth. For the time until the next draw Direct3D gets none, so that they can be read.
pub unsafe fn target(b: *mut Binding, context: Object, which: u32, to: Object) {
    let b = &mut *b;
    match which {
        0..=3 => b.targets[which as usize] = to,
        _ => b.depth = to,
    }
    if b.targets_changed == 0 {
        b.targets_changed = 1;
        ((**context.cast::<*const Functions>()).OMSetRenderTargets)(context, 0, null(), null_mut());
    }
}
/// Whether it is another one than now: most of the time it is not.
#[inline(always)]
pub unsafe fn shader(b: *mut Binding, card: &Card, kind: usize, to: Object) -> bool {
    if (*b).shaders[kind] == to {
        return false;
    }
    let d3d = card.functions();
    let set = [d3d.PSSetShader, d3d.VSSetShader, d3d.GSSetShader, d3d.HSSetShader, d3d.DSSetShader, d3d.CSSetShader];
    (*b).shaders[kind] = to;
    set[kind](card.context, to, null(), 0);
    true
}
#[inline(always)]
pub unsafe fn vertices(b: *mut Binding, card: &Card, buffer: Object, stride: u32) {
    if (*b).vertices == buffer && (*b).stride == stride {
        return;
    }
    ((*b).vertices, (*b).stride) = (buffer, stride);
    (card.functions().IASetVertexBuffers)(card.context, 0, 1, &buffer, &stride, &0);
}
#[inline(always)]
pub unsafe fn indices(b: *mut Binding, card: &Card, buffer: Object) {
    if (*b).indices == buffer {
        return;
    }
    (*b).indices = buffer;
    (card.functions().IASetIndexBuffer)(card.context, buffer, SHORT, 0);
}
/// The texture that is bound to a stage. Null also if there is no such stage.
pub fn texture(b: &Binding, stage: u32) -> Texture {
    place(stage).map_or(null_mut(), |(_, at)| b.textures[at])
}
/// Takes a texture away from wherever it is bound, or everything from compute shaders if it is null. At once, as something
/// will write to it.
pub unsafe fn unbind(b: *mut Binding, card: &Card, texture: Texture) {
    for kind in 0..KINDS {
        for slot in 0..STAGES[kind] {
            let now = addr_of_mut!((*b).textures[PLACE[kind] + slot]);
            if if texture.is_null() { kind == COMPUTE } else { *now == texture } {
                *now = null_mut();
                view(b, FIRST_STAGE[kind] + slot as u32, null_mut());
            }
        }
    }
    apply_views(b, card);
}
/// Runs the compute shader in so many groups, or in as many as the buffer `groups_from` says at the offset `x`
pub unsafe fn compute(b: *mut Binding, card: &Card, x: u32, y: u32, z: u32, groups_from: Object) -> Answer {
    apply_views(b, card);
    apply_states(card);
    let result = send_numbers(b, card);
    let d3d = card.functions();
    if groups_from.is_null() {
        (d3d.Dispatch)(card.context, x, y, z);
    } else {
        (d3d.DispatchIndirect)(card.context, groups_from, x);
    }
    result
}

// ---- C interface, only for rigs: xr_rs_binding.h of oracle/common/last_layers.sh ----

/// `elements` must stay where they are as long as the layouts are there.
#[no_mangle]
pub extern "C" fn xr_rs_layouts_new(elements: *const c_void, element_count: u32) -> *mut Layouts {
    Box::into_raw(Box::new(Layouts { last: AtomicPtr::new(null_mut()), all: Mutex::new(Vec::new()), elements, element_count }))
}
/// The signature goes: also its layout
/// # Safety
/// `layouts` must be from [`xr_rs_layouts_new`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_layouts_forget(layouts: &mut Layouts, signature: Object) {
    let all = layouts.all.get_mut().unwrap_or_else(PoisonError::into_inner);
    if let Some(at) = all.iter().position(|l| l.signature == signature) {
        *layouts.last.get_mut() = null_mut();
        super::objects::Any(all.swap_remove(at).layout).Release();
    }
}
/// # Safety
/// `layouts` must be from [`xr_rs_layouts_new`] or null.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_layouts_delete(layouts: *mut Layouts) {
    if !layouts.is_null() {
        for of in Box::from_raw(layouts).all.into_inner().unwrap_or_else(PoisonError::into_inner) {
            super::objects::Any(of.layout).Release();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_and_sizes() {
        assert_eq!((size_of::<Binding>(), size_of::<Card>(), size_of::<Draw>()), (6016, 32, 28));
        assert_eq!(size_of::<Numbers>(), 32);
        assert_eq!([0, 127, 128, 256, 257, 272, 273].map(place), [Some((0, 0)), Some((0, 127)), None, None, Some((1, 128)), Some((1, 143)), None]);
        assert_eq!([513, 769, 1025, 1281, 1408, 1409, 1537, u32::MAX].map(place), [Some((2, 144)), Some((3, 160)), Some((4, 176)), Some((5, 192)), Some((5, 319)), None, None, None]);
        for kind in 0..KINDS {
            assert_eq!(PLACE[kind + 1] - PLACE[kind], STAGES[kind]);
        }
        assert_eq!(topology(4, 10), (4, 30));
    }
}

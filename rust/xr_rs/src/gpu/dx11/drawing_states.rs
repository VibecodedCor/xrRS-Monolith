//! How things are drawn, as objects of Direct3D: makes them once for each description, keeps them, knows which ones a
//! shader needs, and which are set now.
//!
//! X-Ray had this in the folder `StateManager` (`dx10StateCache`, `dx10SamplerStateCache`, `dx10State`,
//! `dx10StateManager`). The descriptions are in `graphics/states.rs`.
//!
//! Shaders are also made by another thread during the game, so what has been made is behind a lock. What is set now
//! ([`Now`]) is only for the thread that draws.

use super::bound::Bound;
use super::context::{Functions, Object};
use super::objects::{Any, BlendState, DepthStencilState, Device1, RasterizerState, SamplerState};
use super::state::STAGES;
use crate::graphics::states::{cull, fill, func, references, Blend, DepthStencil, Description, Rasterizer, Sampler, Setting, Table, SAMPLERS};
use core::cell::Cell;
use core::ptr::{null, null_mut};
use core::slice;
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};

/// Where the numbers of the samplers begin in the settings, by stage: vertex, pixel, geometry, hull, domain, compute.
/// `CTexture::ResourceShaderType`
const FIRST_SAMPLER: [i32; STAGES] = [257, 0, 513, 769, 1025, 1281];
/// Direct3D makes no more different ones
const MOST_SAMPLERS: usize = 4096;

/// An object, and what Direct3D says it is. It may have changed what has no effect.
pub struct State<D> {
    object: Object,
    desc: D,
}

/// What there are objects for
trait Made<const N: usize>: Description<N> {
    /// Null if Direct3D refuses
    unsafe fn make(&self, device: Device1) -> Object;
    unsafe fn read(&mut self, object: Object);
}
macro_rules! made {
    ($($desc:ident $numbers:literal $make:ident $object:ident;)*) => {$(
        impl Made<$numbers> for $desc {
            unsafe fn make(&self, device: Device1) -> Object {
                let mut object = null_mut();
                if device.$make(self, &mut object) < 0 { null_mut() } else { object }
            }
            unsafe fn read(&mut self, object: Object) {
                if !object.is_null() {
                    $object(object).GetDesc(self);
                }
            }
        }
    )*};
}
made! {
    Rasterizer 10 CreateRasterizerState RasterizerState;
    DepthStencil 13 CreateDepthStencilState DepthStencilState;
    Blend 66 CreateBlendState BlendState;
    Sampler 13 CreateSamplerState SamplerState;
}

unsafe fn release(object: Object) {
    if !object.is_null() {
        Any(object).Release();
    }
}

/// All states of one kind
struct Kept<const N: usize, D> {
    found: Table<N, *const State<D>>,
    states: Vec<*mut State<D>>,
}
impl<const N: usize, D: Made<N>> Kept<N, D> {
    fn new() -> Self {
        Self { found: Table::new(), states: Vec::new() }
    }
    /// Tidies the description.
    unsafe fn get(&mut self, device: Device1, d: &mut D) -> *const State<D> {
        d.tidy();
        if let Some(state) = self.found.get(d) {
            return state;
        }
        let object = d.make(device);
        // Direct3D gives the same object for descriptions that only differ in what has no effect
        let state = match self.states.iter().find(|&&s| !object.is_null() && (*s).object == object) {
            Some(&same) => {
                release(object);
                same
            }
            None => {
                let mut desc = *d;
                desc.read(object);
                let new = Box::into_raw(Box::new(State { object, desc }));
                self.states.push(new);
                new
            }
        };
        self.found.add(d, state);
        state
    }
    unsafe fn clear(&mut self) {
        for &state in &self.states {
            release(Box::from_raw(state).object);
        }
        *self = Self::new();
    }
}

/// A sampler, which can have another anisotropy at any time
struct KnownSampler {
    desc: Sampler,
    /// The objects made for it, with their anisotropy
    versions: Vec<(u32, Object)>,
}
struct Samplers {
    /// Their numbers, by description
    found: Table<13, u32>,
    all: Vec<KnownSampler>,
    /// Those with a filter for which the anisotropy makes a difference
    anisotropic: Vec<u32>,
    anisotropy: u32,
    mip_bias: f32,
}
/// The objects of the samplers for now, by number. Only changed with the lock, but read without it.
static SAMPLERS_NOW: [AtomicPtr<core::ffi::c_void>; MOST_SAMPLERS] = [const { AtomicPtr::new(null_mut()) }; MOST_SAMPLERS];

/// The same with an anisotropy of 1, or null if nobody has asked for that yet
static SAMPLERS_PLAIN: [AtomicPtr<core::ffi::c_void>; MOST_SAMPLERS] = [const { AtomicPtr::new(null_mut()) }; MOST_SAMPLERS];
thread_local! {
    static PLAIN: Cell<bool> = const { Cell::new(false) };
}
/// Whether this thread draws with an anisotropy of 1, whatever the thread that draws the picture has set
pub fn plain_samplers(on: bool) {
    PLAIN.set(on);
}

/// `u32::MAX`, and every number that is none: the shader does not say
fn sampler_now(number: u32) -> Object {
    SAMPLERS_NOW.get(number as usize).map_or(null_mut(), |o| o.load(Relaxed))
}
fn plain_sampler(number: u32) -> Object {
    match SAMPLERS_PLAIN.get(number as usize).map_or(null_mut(), |o| o.load(Relaxed)) {
        o if o.is_null() => sampler_now(number),
        o => o,
    }
}
/// A sampler has this object now, for that anisotropy.
fn set_now(number: usize, anisotropy: u32, object: Object) {
    SAMPLERS_NOW[number].store(object, Relaxed);
    if anisotropy == 1 {
        SAMPLERS_PLAIN[number].store(object, Relaxed);
    }
}

impl Samplers {
    unsafe fn get(&mut self, device: Device1, mut d: Sampler) -> u32 {
        d.max_anisotropy = self.anisotropy;
        d.mip_bias = self.mip_bias;
        d.tidy();
        if let Some(number) = self.found.get(&d) {
            return number;
        }
        let number = self.all.len();
        if number == MOST_SAMPLERS {
            return u32::MAX;
        }
        let object = d.make(device);
        self.found.add(&d, number as u32);
        let mut desc = d;
        desc.read(object);
        self.all.push(KnownSampler { desc, versions: vec![(d.max_anisotropy, object)] });
        if Sampler::anisotropic(d.filter) {
            self.anisotropic.push(number as u32);
        }
        set_now(number, d.max_anisotropy, object);
        number as u32
    }
    /// Another object for a sampler, with the anisotropy and bias of now
    unsafe fn add_version(&mut self, device: Device1, number: u32) {
        let sampler = &mut self.all[number as usize];
        let mut d = sampler.desc;
        d.max_anisotropy = self.anisotropy;
        d.mip_bias = self.mip_bias;
        d.tidy();
        let object = d.make(device);
        sampler.versions.push((d.max_anisotropy, object));
        set_now(number as usize, d.max_anisotropy, object);
    }
    /// Called twice per frame. The objects of before are kept instead of made anew.
    unsafe fn set_anisotropy(&mut self, device: Device1, to: u32) {
        let to = to.clamp(1, 16);
        if self.anisotropy == to {
            return;
        }
        self.anisotropy = to;
        for i in 0..self.anisotropic.len() {
            let number = self.anisotropic[i];
            match self.all[number as usize].versions.iter().find(|v| v.0 == to) {
                Some(v) => set_now(number as usize, to, v.1),
                None => self.add_version(device, number),
            }
        }
    }
    unsafe fn set_mip_bias(&mut self, device: Device1, to: f32) {
        if self.mip_bias == to {
            return;
        }
        self.mip_bias = to;
        for number in 0..self.all.len() {
            let before = core::mem::take(&mut self.all[number].versions);
            SAMPLERS_PLAIN[number].store(null_mut(), Relaxed);
            self.add_version(device, number as u32);
            before.iter().for_each(|v| release(v.1));
        }
    }
    unsafe fn clear(&mut self) {
        for ((sampler, now), plain) in self.all.iter().zip(&SAMPLERS_NOW).zip(&SAMPLERS_PLAIN) {
            now.store(null_mut(), Relaxed);
            plain.store(null_mut(), Relaxed);
            sampler.versions.iter().for_each(|v| release(v.1));
        }
        self.all.clear();
        self.anisotropic.clear();
        self.found = Table::new();
    }
}

struct All {
    rasterizers: Kept<10, Rasterizer>,
    depth_stencils: Kept<13, DepthStencil>,
    blends: Kept<66, Blend>,
    samplers: Samplers,
}
// SAFETY: objects of Direct3D's device may be used by any thread, and the states do not change once they are made.
unsafe impl Send for All {}

static ALL: Mutex<Option<All>> = Mutex::new(None);

struct Locked(MutexGuard<'static, Option<All>>);
impl Locked {
    fn all(&mut self) -> &mut All {
        self.0.get_or_insert_with(|| All {
            rasterizers: Kept::new(),
            depth_stencils: Kept::new(),
            blends: Kept::new(),
            samplers: Samplers { found: Table::new(), all: Vec::new(), anisotropic: Vec::new(), anisotropy: 1, mip_bias: 0.0 },
        })
    }
}
fn lock() -> Locked {
    Locked(ALL.lock().unwrap_or_else(|e| e.into_inner()))
}

/// `XrRsBlendState`
pub type Blending = State<Blend>;

/// What a shader needs. `dx10State` of the C++ is this.
pub struct ShaderStates {
    sides: *const State<Rasterizer>,
    depth: *const State<DepthStencil>,
    blend: *const State<Blend>,
    stencil_ref: Option<u32>,
    alpha_ref: u32,
    /// Numbers of samplers by stage, `u32::MAX` where the shader does not say
    samplers: [Box<[u32]>; STAGES],
}
impl ShaderStates {
    unsafe fn new(device: Device1, settings: &[Setting], msaa: bool) -> Self {
        let mut locked = lock();
        let all = locked.all();
        let (stencil_ref, alpha_ref) = references(settings);
        Self {
            sides: all.rasterizers.get(device, &mut Rasterizer::of(settings, msaa)),
            depth: all.depth_stencils.get(device, &mut DepthStencil::of(settings, msaa)),
            blend: all.blends.get(device, &mut Blend::of(settings)),
            stencil_ref,
            alpha_ref,
            samplers: FIRST_SAMPLER.map(|first| {
                let mut wanted = [const { Sampler::USUAL }; SAMPLERS];
                let used = Sampler::all(settings, first, &mut wanted);
                let count = SAMPLERS - (used as u16).leading_zeros() as usize;
                (0..count).map(|i| if used >> i & 1 != 0 { all.samplers.get(device, wanted[i]) } else { u32::MAX }).collect()
            }),
        }
    }
}

const SIDES: u32 = 1;
const DEPTH: u32 = 2;
const BLEND: u32 = 4;
/// Shifted by this in `todo`: the description has changed, the state for it has to be found
const CHANGED: u32 = 3;

/// `XrRsStatesNow`: what is set, and what has to be set before the next thing is drawn
#[repr(C)]
pub struct Now {
    /// What Direct3D has to be told, a bit each. Drawing calls [`apply`] if there is one.
    todo: u32,
    /// The C++ hands it to the shaders
    alpha_ref: u32,
    /// The descriptions that are not those of the states now, a bit each
    stale: u32,
    stencil_ref: u32,
    sides: *const State<Rasterizer>,
    depth: *const State<DepthStencil>,
    blend: *const State<Blend>,
    sides_desc: Rasterizer,
    depth_desc: DepthStencil,
    blend_desc: Blend,
    /// While something is drawn within a rectangle, shaders do not change whether that is so
    keep_scissor: u32,
    kept_scissor: u32,
    sample_mask: u32,
    blend_factor: [f32; 4],
}

/// Changes a description, and notes whether that made a difference
macro_rules! change {
    ($now:ident, $what:ident, $($field:ident).+, $to:expr) => {{
        let to = $to;
        if $now.$($field).+ != to {
            $now.$($field).+ = to;
            $now.todo |= $what << CHANGED;
        }
    }};
}

impl Now {
    pub fn alpha_ref(&self) -> u32 {
        self.alpha_ref
    }
    pub fn has_changed(&self) -> bool {
        self.todo != 0
    }
    /// Direct3D knows none of it: a new list of commands
    pub fn nothing_is_set(&mut self) {
        self.todo |= SIDES | DEPTH | BLEND;
    }
    fn new(msaa: bool) -> Self {
        Self {
            todo: SIDES | DEPTH | BLEND,
            alpha_ref: 0,
            stale: 0,
            stencil_ref: 0,
            sides: null(),
            depth: null(),
            blend: null(),
            sides_desc: Rasterizer::usual(msaa),
            depth_desc: DepthStencil::usual(msaa),
            blend_desc: Blend::usual(),
            keep_scissor: 0,
            kept_scissor: 0,
            sample_mask: u32::MAX,
            blend_factor: [0.0; 4],
        }
    }
    /// Another state, whose description is only copied when it is needed
    fn replace(&mut self, what: u32, is_another: bool) {
        self.todo &= !(what << CHANGED);
        self.stale |= what;
        if is_another {
            self.todo |= what;
        }
    }
    fn set_sides(&mut self, to: *const State<Rasterizer>) {
        self.replace(SIDES, self.sides != to);
        self.sides = to;
        if self.keep_scissor != 0 {
            unsafe { self.scissor(self.kept_scissor) };
        }
    }
    fn set_depth(&mut self, to: *const State<DepthStencil>) {
        self.replace(DEPTH, self.depth != to);
        self.depth = to;
    }
    fn set_blend(&mut self, to: *const State<Blend>) {
        self.replace(BLEND, self.blend != to);
        self.blend = to;
    }
    fn set_stencil_ref(&mut self, to: u32) {
        if self.stencil_ref != to {
            self.stencil_ref = to;
            self.todo |= DEPTH;
        }
    }
    /// Makes sure that the descriptions are those of the states, before they are changed. The states must be living ones.
    unsafe fn refresh(&mut self, what: u32) {
        if self.stale & what == 0 {
            return;
        }
        self.stale &= !what;
        match what {
            SIDES if !self.sides.is_null() => self.sides_desc = (*self.sides).desc,
            DEPTH if !self.depth.is_null() => self.depth_desc = (*self.depth).desc,
            BLEND if !self.blend.is_null() => self.blend_desc = (*self.blend).desc,
            _ => {}
        }
    }
    unsafe fn scissor(&mut self, on: u32) {
        self.refresh(SIDES);
        change!(self, SIDES, sides_desc.scissor, on);
    }
    unsafe fn shader(&mut self, s: &ShaderStates) {
        self.set_sides(s.sides);
        self.set_depth(s.depth);
        if let Some(stencil_ref) = s.stencil_ref {
            self.set_stencil_ref(stencil_ref);
        }
        self.set_blend(s.blend);
        self.alpha_ref = s.alpha_ref;
    }
    unsafe fn apply(&mut self, bound: &mut Bound, device: Device1, context: Object) {
        let d3d = &**context.cast::<*const Functions>();
        let todo = core::mem::take(&mut self.todo);
        if todo >> CHANGED != 0 {
            let mut locked = lock();
            let all = locked.all();
            if todo & SIDES << CHANGED != 0 {
                self.sides = all.rasterizers.get(device, &mut self.sides_desc);
            }
            if todo & DEPTH << CHANGED != 0 {
                self.depth = all.depth_stencils.get(device, &mut self.depth_desc);
            }
            if todo & BLEND << CHANGED != 0 {
                self.blend = all.blends.get(device, &mut self.blend_desc);
            }
        }
        let todo = todo | todo >> CHANGED;
        // Often something is changed and changed back
        if todo & SIDES != 0 && bound.set_sides(object(self.sides)) {
            (d3d.RSSetState)(context, object(self.sides));
        }
        if todo & DEPTH != 0 {
            (d3d.OMSetDepthStencilState)(context, object(self.depth), self.stencil_ref);
        }
        if todo & BLEND != 0 {
            (d3d.OMSetBlendState)(context, object(self.blend), self.blend_factor.as_ptr().cast(), self.sample_mask);
        }
    }
}
unsafe fn object<D>(state: *const State<D>) -> Object {
    if state.is_null() { null_mut() } else { (*state).object }
}

/// The samplers of a shader, where they are not bound already
unsafe fn set_samplers(s: &ShaderStates, bound: &mut Bound, context: Object) {
    let d3d = &**context.cast::<*const Functions>();
    let todo = bound.all_stages(s.samplers.each_ref().map(|list| &**list), if PLAIN.get() { plain_sampler } else { sampler_now });
    let set = [d3d.VSSetSamplers, d3d.PSSetSamplers, d3d.GSSetSamplers, d3d.HSSetSamplers, d3d.DSSetSamplers, d3d.CSSetSamplers];
    for (i, set) in set.into_iter().enumerate() {
        if todo & 1 << i != 0 {
            set(context, 0, SAMPLERS as u32, bound.samplers[i].as_ptr());
        }
    }
}

unsafe fn list<'a>(settings: *const Setting, count: u32) -> &'a [Setting] {
    if count == 0 { &[] } else { slice::from_raw_parts(settings, count as usize) }
}

// SAFETY of all below: `device` and `context` must be those of the game, `settings` must be `count` valid ones, states must
// be from here and not from before `xr_rs_states_clear`. `now` and `bound` are only for the thread that draws.

/// # Safety
/// See above
#[no_mangle]
pub unsafe extern "C" fn xr_rs_states_shader_new(device: Device1, settings: *const Setting, count: u32, msaa: bool) -> *mut ShaderStates {
    Box::into_raw(Box::new(ShaderStates::new(device, list(settings, count), msaa)))
}
/// # Safety
/// See above
#[no_mangle]
pub unsafe extern "C" fn xr_rs_states_shader_free(s: *mut ShaderStates) {
    drop(Box::from_raw(s));
}
/// The state for blending alone, without a shader
/// # Safety
/// See above
#[no_mangle]
pub unsafe extern "C" fn xr_rs_states_blend_new(device: Device1, settings: *const Setting, count: u32) -> *const State<Blend> {
    lock().all().blends.get(device, &mut Blend::of(list(settings, count)))
}
/// # Safety
/// See above
#[no_mangle]
pub unsafe extern "C" fn xr_rs_states_anisotropy(device: Device1, to: u32) {
    lock().all().samplers.set_anisotropy(device, to);
}
/// # Safety
/// See above
#[no_mangle]
pub unsafe extern "C" fn xr_rs_states_mip_bias(device: Device1, to: f32) {
    lock().all().samplers.set_mip_bias(device, to);
}
/// The device goes: releases all objects.
/// # Safety
/// See above
#[no_mangle]
pub unsafe extern "C" fn xr_rs_states_clear() {
    let mut locked = lock();
    let all = locked.all();
    all.rasterizers.clear();
    all.depth_stencils.clear();
    all.blends.clear();
    all.samplers.clear();
}

/// # Safety
/// `now` must be writable.
pub unsafe fn reset(now: *mut Now, msaa: bool) {
    now.write(Now::new(msaa));
}
/// What a shader needs. Samplers are set at once, the rest by [`apply`].
/// # Safety
/// See above
pub unsafe fn shader(now: &mut Now, s: &ShaderStates, bound: &mut Bound, context: Object) {
    now.shader(s);
    set_samplers(s, bound, context);
}
/// # Safety
/// See above
pub unsafe fn apply(now: &mut Now, bound: &mut Bound, device: Device1, context: Object) {
    now.apply(bound, device, context);
}
pub fn blend(now: &mut Now, to: *const State<Blend>) {
    now.set_blend(to);
}
/// Numbers of DirectX 9, as in the settings
/// # Safety
/// See above
pub unsafe fn stencil(
    now: &mut Now,
    enable: u32,
    compare: u32,
    reference: u32,
    read_mask: u32,
    write_mask: u32,
    fail: u32,
    pass: u32,
    depth_fail: u32,
) {
    now.refresh(DEPTH);
    if now.depth_desc.set_stencil(enable, compare, read_mask, write_mask, fail, pass, depth_fail) {
        now.todo |= DEPTH << CHANGED;
    }
    if enable != 0 {
        now.set_stencil_ref(reference);
    }
}
pub fn stencil_ref(now: &mut Now, to: u32) {
    now.set_stencil_ref(to);
}
/// # Safety
/// See above
pub unsafe fn depth_func(now: &mut Now, to: u32) {
    now.refresh(DEPTH);
    change!(now, DEPTH, depth_desc.depth_func, func(to));
}
/// # Safety
/// See above
pub unsafe fn depth(now: &mut Now, on: u32) {
    now.refresh(DEPTH);
    change!(now, DEPTH, depth_desc.depth, on);
}
/// # Safety
/// See above
pub unsafe fn depth_write(now: &mut Now, on: u32) {
    now.refresh(DEPTH);
    change!(now, DEPTH, depth_desc.depth_write, (on != 0) as u32);
}
/// Which colours are written, a bit each
/// # Safety
/// See above
pub unsafe fn colors(now: &mut Now, to: u32) {
    now.refresh(BLEND);
    for i in 0..4 {
        let target = &mut now.blend_desc.targets[i];
        if target.write_mask != to as u8 {
            target.write_mask = to as u8;
            now.todo |= BLEND << CHANGED;
        }
    }
}
/// The other way round than in the settings of a shader: `ConvertFillMode` of X-Ray has the two mixed up. Only debug
/// drawing asks for it.
/// # Safety
/// See above
pub unsafe fn fill_mode(now: &mut Now, to: u32) {
    now.refresh(SIDES);
    change!(now, SIDES, sides_desc.fill, fill(if to == 3 { 2 } else { 3 }));
}
/// # Safety
/// See above
pub unsafe fn cull_mode(now: &mut Now, to: u32) {
    now.refresh(SIDES);
    change!(now, SIDES, sides_desc.cull, cull(to));
}
/// # Safety
/// See above
pub unsafe fn scissor(now: &mut Now, on: u32) {
    now.scissor(on);
}
/// Whether shaders leave it at `on` from now on
/// # Safety
/// See above
pub unsafe fn keep_scissor(now: &mut Now, keep: bool, on: u32) {
    now.keep_scissor = keep as u32;
    now.kept_scissor = on;
    if keep {
        now.scissor(on);
    } else if now.todo & SIDES << CHANGED != 0 {
        now.sides_desc.scissor = if now.sides.is_null() { 0 } else { (*now.sides).desc.scissor };
    }
}
pub fn sample_mask(now: &mut Now, to: u32) {
    if now.sample_mask != to {
        now.sample_mask = to;
        now.todo |= BLEND;
    }
}
pub fn blend_factor(now: &mut Now, to: f32) {
    if now.blend_factor[0] != to {
        now.blend_factor = [to; 4];
        now.todo |= BLEND;
    }
}

const _: () = assert!(size_of::<Now>() == 424 && core::mem::offset_of!(Now, alpha_ref) == 4);

//! States, shaders, their elements, passes and lists of textures: made here from what a blender or a script says, given out again
//! when somebody asks for the same thing, counted, and freed when nobody has them any more. Ported from `Shader.cpp`,
//! `ResourceManager.cpp` and `dx10ResourceManager_Resources.cpp`.
//!
//! C++ reads these objects as `SState`, `Shader`, `ShaderElement`, `SPass` and `STextureList` (`Shader.h`) and counts them up itself.

use super::choice;
use super::constant_table::Table;
use super::engine::engine;
use super::resources::Contents;
use super::shader_code::{Code, Stage as Kind};
use super::shared::{same_or_new, ByContent, Held, Shared, Tables};
use super::states::{Blending, Setting};
use super::textures::Texture;
use crate::gpu::dx11::binding::KINDS;
use crate::gpu::dx11::drawing_states::{xr_rs_states_shader_free, xr_rs_states_shader_new, ShaderStates};
use std::mem::ManuallyDrop;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// `SState`: how something is drawn
#[repr(C)]
pub struct State {
    references: AtomicU32,
    /// What the passes that mods add want to know of it
    blending: Blending,
    /// What the graphics card has for that. Null while the screen is made anew
    pub(super) states: *mut ShaderStates,
    // The rest is only for Rust.
    settings: Vec<Setting>,
}
impl State {
    pub(super) fn of(settings: &[Setting]) -> Held<State> {
        let content: Vec<u64> = settings.iter().flat_map(Setting::numbers).collect();
        let new = State { references: 1.into(), blending: Blending::of(settings), states: null_mut(), settings: settings.to_vec() };
        same_or_new(&content, new).0
    }
    fn make(&mut self) {
        let engine = engine();
        // SAFETY: the device is that of the game.
        self.states = unsafe { xr_rs_states_shader_new(engine.device(), self.settings.as_ptr(), self.settings.len() as u32, engine.options().dx10_msaa) };
    }
    fn free(&mut self) {
        if !self.states.is_null() {
            // SAFETY: they are this one's.
            unsafe { xr_rs_states_shader_free(std::mem::replace(&mut self.states, null_mut())) };
        }
    }
}
impl Shared for State {
    fn count(&self) -> &AtomicU32 {
        &self.references
    }
    fn leave(&self, tables: &mut Tables) {
        tables.states.remove(self as *const _ as usize);
    }
    fn end(&mut self) {
        self.free();
    }
}
impl ByContent for State {
    fn table(tables: &mut Tables) -> &mut Contents {
        &mut tables.states
    }
    fn begin(&mut self, _: &mut Tables) {
        self.make();
    }
}

/// `std::pair<u32, ref_texture>`: a texture and the place where the shader reads it
#[repr(C)]
#[derive(Clone)]
pub struct Stage {
    pub(super) place: u32,
    pub(super) texture: Held<Texture>,
}
/// `STextureList`, in the order of the places
#[repr(C)]
pub struct TextureList {
    references: AtomicU32,
    count: u32,
    /// Those of `all`, for C++
    first: *const Stage,
    all: Vec<Stage>,
}
/// `SPass`
#[repr(C)]
pub struct Pass {
    references: AtomicU32,
    /// The pixel shader leaves out what is transparent
    clips: u32,
    parts: Parts,
    /// For the lists of what is drawn
    drawn: choice::Pass,
}
/// What a pass is made of. Each can be missing.
#[repr(C)]
#[derive(Clone, Default)]
pub(super) struct Parts {
    pub state: Held<State>,
    /// By [`Kind`]
    pub codes: [Held<Code>; KINDS],
    pub constants: Held<Table>,
    pub textures: Held<TextureList>,
}
/// `ShaderElement`. The lists of what is drawn know it by its first member.
#[repr(C)]
pub struct Element {
    drawn: choice::Element,
    references: AtomicU32,
    passes: [Held<Pass>; 2],
    count: u32,
}
/// `Shader`
#[repr(C)]
pub struct Shader {
    references: AtomicU32,
    /// As [`choice::Shader`]
    elements: [Held<Element>; 6],
}
impl Shader {
    /// What drawing needs to know of it
    #[inline(always)]
    pub(super) fn drawn(&self) -> &choice::Shader {
        // SAFETY: the first thing in an element is what is drawn, and here are as many addresses of them.
        unsafe { &*(&raw const self.elements).cast() }
    }
    /// One more has it.
    pub(super) fn count_up(&self) {
        self.references.fetch_add(1, Relaxed);
    }
}

impl Stage {
    /// One more has `texture`.
    pub fn new(place: u32, texture: *mut Texture) -> Self {
        // SAFETY: a living one, or null
        Stage { place, texture: unsafe { Held::of(texture) } }
    }
    /// For a list that somebody else keeps the textures of: it does not count them.
    pub fn lent(place: u32, texture: *mut Texture) -> ManuallyDrop<Self> {
        // SAFETY: the count is never given back.
        ManuallyDrop::new(Stage { place, texture: unsafe { Held::over(texture) } })
    }
    pub fn place(&self) -> u32 {
        self.place
    }
    pub fn texture(&self) -> *mut Texture {
        self.texture.at()
    }
}
impl TextureList {
    pub fn all(&self) -> &[Stage] {
        &self.all
    }
    /// The first of them, and how many there are
    pub fn stages(&self) -> (*const Stage, u32) {
        (self.first, self.count)
    }
    pub(super) fn of(mut all: Vec<Stage>) -> Held<TextureList> {
        all.sort_by_key(|s| s.place);
        let new = TextureList { references: 1.into(), count: all.len() as u32, first: all.as_ptr(), all };
        same_or_new(&new.content(), new).0
    }
    fn content(&self) -> Vec<u64> {
        self.all.iter().flat_map(|s| [s.place.into(), s.texture.at() as u64]).collect()
    }
}
impl Pass {
    /// Null if there is none
    pub fn states(&self) -> *const ShaderStates {
        self.parts.state.get().map_or(null_mut(), |s| s.states)
    }
    pub(super) fn blending(&self) -> Option<&Blending> {
        self.parts.state.get().map(|s| &s.blending)
    }
    /// The pixel shader leaves out what is transparent.
    pub(super) fn clips(&self) -> bool {
        self.clips != 0
    }
    /// `kind`: one of [`binding`](crate::gpu::dx11::binding)
    /// It has a compute shader that Direct3D has taken.
    pub fn computes(&self) -> bool {
        // SAFETY: it holds its shaders.
        unsafe { self.shader(crate::gpu::dx11::binding::COMPUTE).as_ref() }.is_some_and(|code| !code.object.is_null())
    }
    pub fn shader(&self, kind: usize) -> *const Code {
        self.parts.codes[kind].at()
    }
    pub fn constants(&self) -> *const Table {
        self.parts.constants.at()
    }
    pub fn textures(&self) -> *const TextureList {
        self.parts.textures.at()
    }
    pub(super) fn of(parts: Parts) -> Held<Pass> {
        let mut content = vec![parts.state.at() as u64];
        content.extend(parts.codes.iter().map(|c| c.at() as u64));
        content.extend([parts.constants.at() as u64, parts.textures.at() as u64]);

        let code = |kind: Kind| parts.codes[kind as usize].get();
        // Not all have all of them, such as those of compute shaders, which are never in a list.
        let object = |kind| code(kind).map_or(0, |c| c.object as usize);
        let drawn = choice::Pass {
            state: parts.state.get().map_or(0, |s| s.states as usize),
            geometry: object(Kind::Geometry),
            hull: object(Kind::Hull),
            domain: object(Kind::Domain),
            vertex: parts.codes[Kind::Vertex as usize].at() as usize,
            pixel: object(Kind::Pixel),
            constants: parts.constants.at() as usize,
            textures: parts.textures.at() as usize,
            key: [0; 2],
        };
        // `_aref` in the name of a pixel shader marks one that clips at `def_aref`.
        let clips = code(Kind::Pixel).is_some_and(|p| p.name().to_bytes().windows(5).any(|w| w == b"_aref"));
        let (pass, is_new) = same_or_new(&content, Pass { references: 1.into(), clips: clips.into(), parts, drawn: drawn.sorted() });
        if is_new {
            pass.get().unwrap().count_pictures(true);
        }
        pass
    }
    /// The shader bus keeps the targets that passes read.
    fn count_pictures(&self, there: bool) {
        for name in self.parts.constants.get().into_iter().flat_map(Table::engine_pictures) {
            // SAFETY: a name of a constant
            unsafe { (engine().count_picture)(name, there) };
        }
    }
}
impl Element {
    pub(super) fn is_strict(&self) -> bool {
        self.drawn.is(choice::STRICT)
    }
    /// Null if there is none
    pub fn pass(&self, number: u32) -> *const Pass {
        self.passes.get(number as usize).map_or(null_mut(), |p| p.at())
    }
    /// None without passes. Of elements that differ only in what `choice::Element::shared_flags` leaves out, the first one stays.
    pub(super) fn of(flags: u32, passes: Vec<Held<Pass>>) -> Held<Element> {
        let count = passes.len() as u32;
        if count == 0 {
            return Held::NONE;
        }
        let mut content = vec![choice::Element::shared_flags(flags).into()];
        content.extend(passes.iter().map(|p| p.at() as u64));
        let mut passes = passes.into_iter();
        let passes = [(); 2].map(|()| passes.next().unwrap_or_default());
        let drawn = choice::Element::new(flags, [0, 1].map(|i: usize| passes[i].get().map(|p| p.drawn)), 0);
        same_or_new(&content, Element { drawn, references: 1.into(), passes, count }).0
    }
    /// It is water after all, for all shaders that have it. Nobody draws with it now.
    pub(super) fn becomes_water(element: &Held<Element>) {
        if !element.at().is_null() {
            // SAFETY: it is a living one, and only looked at by those who draw.
            Tables::with(|_| unsafe { (*element.at()).drawn.set_water() });
        }
    }
}
impl Shader {
    pub fn hold(&self) {
        self.references.fetch_add(1, Relaxed);
    }
    /// The one with this number, or null
    pub fn element(&self, number: u32) -> *mut Element {
        self.elements[number as usize].at()
    }
    /// They are the same if their first five elements are.
    pub(super) fn of(elements: [Held<Element>; 6]) -> Held<Shader> {
        let content: [u64; 5] = std::array::from_fn(|i| elements[i].at() as u64);
        same_or_new(&content, Shader { references: 1.into(), elements }).0
    }
}

impl Shared for TextureList {
    fn count(&self) -> &AtomicU32 {
        &self.references
    }
    fn leave(&self, tables: &mut Tables) {
        tables.lists.remove(self as *const _ as usize);
    }
}
impl ByContent for TextureList {
    fn table(tables: &mut Tables) -> &mut Contents {
        &mut tables.lists
    }
}
impl Shared for Pass {
    fn count(&self) -> &AtomicU32 {
        &self.references
    }
    fn leave(&self, tables: &mut Tables) {
        tables.passes.remove(self as *const _ as usize);
    }
    fn end(&mut self) {
        self.count_pictures(false);
    }
}
impl ByContent for Pass {
    fn table(tables: &mut Tables) -> &mut Contents {
        &mut tables.passes
    }
}
impl Shared for Element {
    fn count(&self) -> &AtomicU32 {
        &self.references
    }
    fn leave(&self, tables: &mut Tables) {
        tables.ids.free(self.drawn.id());
        tables.elements.remove(self as *const _ as usize);
    }
}
impl ByContent for Element {
    fn table(tables: &mut Tables) -> &mut Contents {
        &mut tables.elements
    }
    fn begin(&mut self, tables: &mut Tables) {
        self.drawn.set_id(tables.ids.take());
    }
}
impl Shared for Shader {
    fn count(&self) -> &AtomicU32 {
        &self.references
    }
    fn leave(&self, tables: &mut Tables) {
        tables.shaders.remove(self as *const _ as usize);
    }
}
impl ByContent for Shader {
    fn table(tables: &mut Tables) -> &mut Contents {
        &mut tables.shaders
    }
}

/// The states go before the screen is made anew.
/// # Safety
/// Nobody draws until [`states_again`].
pub(super) unsafe fn states_go() {
    Tables::with(|tables| tables.states.things().for_each(|s| (*(s as *mut State)).free()));
}
/// And they are made again.
/// # Safety
/// Nobody draws.
pub(super) unsafe fn states_again() {
    Tables::with(|tables| {
        tables.states.in_order().into_iter().for_each(|s| (*(s as *mut State)).make());
        for pass in tables.passes.things().map(|p| &mut *(p as *mut Pass)) {
            pass.drawn = choice::Pass { state: pass.states() as usize, ..pass.drawn }.sorted();
        }
        for element in tables.elements.things().map(|e| &mut *(e as *mut Element)) {
            for i in 0..2 {
                if let Some(pass) = element.passes[i].get() {
                    element.drawn.set_pass(i, pass.drawn);
                }
            }
        }
    })
}

// ---- C interface, only for rigs: xr_rs_shaders.h of oracle/common/last_layers.sh ----
// These take a count back, for `rust_drop`. Any thread may call them.

macro_rules! drops {
    ($($name:ident: $t:ty),* $(,)?) => {$(
        /// # Safety
        /// It is a living one, and the count was the caller's.
        #[no_mangle]
        pub unsafe extern "C-unwind" fn $name(thing: *mut $t) {
            drop(Held::over(thing));
        }
    )*};
}
drops! {
    xr_rs_shader_drop: Shader, xr_rs_element_drop: Element, xr_rs_pass_drop: Pass, xr_rs_texture_list_drop: TextureList, xr_rs_code_drop: Code,
    xr_rs_state_drop: State, xr_rs_constant_table_drop: Table,
}

/// Another texture for one of a list, in all passes that have it, while nobody draws with them
/// # Safety
/// The list is a living one and has a stage `index`; `texture` is counted for this, or null.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_texture_list_put(list: *mut TextureList, index: u32, texture: *mut Texture) {
    let mut texture = Held::over(texture);
    Tables::with(|tables| {
        let list = &mut *list;
        std::mem::swap(&mut list.all[index as usize].texture, &mut texture);
        tables.lists.add(list as *mut _ as usize, &list.content());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Many threads make and drop the same few things at the same time.
    #[test]
    fn nothing_is_lost_between_threads() {
        // One element of one pass with a place without a texture
        let shader = |which: usize| {
            let textures = TextureList::of(vec![Stage { place: which as u32 % 3, texture: Held::NONE }]);
            let pass = Pass::of(Parts { textures, ..Default::default() });
            let mut elements: [Held<Element>; 6] = Default::default();
            elements[which % 5] = Element::of(1, vec![pass]);
            Shader::of(elements)
        };
        std::thread::scope(|scope| {
            for thread in 0..8 {
                scope.spawn(move || {
                    let mut kept = std::collections::VecDeque::new();
                    for i in 0..20_000 {
                        kept.push_back(shader(i * (thread + 3) % 7));
                        if kept.len() > thread % 3 {
                            kept.pop_front();
                        }
                    }
                });
            }
        });
        let left = Tables::with(|t| [&t.lists, &t.passes, &t.elements, &t.shaders].map(|c| c.count()));
        assert_eq!(left, [0; 4]);
    }
}

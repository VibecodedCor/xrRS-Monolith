//! Which element of its shader a visual is drawn with, and which lists it goes into. Ported from
//! `r__dsgraph_build.cpp` and `CRender::rimp_select_sh_*` in `r4.cpp`, for the renderer for DirectX 11.
//!
//! What this needs of a shader stands at the start of its elements, see `shaders.rs`.

use super::draw_list::Order;

pub(super) type Address = usize;

/// `XrRsPass`: what a packet takes from a pass, and the key it is sorted by.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pass {
    pub(super) state: Address,
    pub(super) geometry: Address,
    pub(super) hull: Address,
    pub(super) domain: Address,
    pub(super) vertex: Address,
    pub(super) pixel: Address,
    pub(super) constants: Address,
    pub(super) textures: Address,
    /// Set by [`Pass::sorted`]
    pub(super) key: [u64; 2],
}
impl Pass {
    /// `RenderPacketSortKey`: what is the same comes together, what is dearest to change first.
    pub(super) fn sorted(mut self) -> Pass {
        let key = |parts: [Address; 4]| parts.iter().fold(0, |key, &p| key << 16 | (p as u64 >> 4 & 0xFFFF));
        self.key = [
            key([self.state, self.geometry, self.hull, self.domain]),
            key([self.vertex, self.pixel, self.constants, self.textures]),
        ];
        self
    }
}

/// `XrRsElement`: the start of a `ShaderElement`. It stays where it is as long as the element is there.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Element {
    /// [`PRIORITY`] and the ones below it
    flags: u32,
    /// A bit for each pass there is
    present: u32,
    passes: [Pass; 2],
    /// A small number that no other element has
    id: u32,
}
pub(super) const PRIORITY: u32 = 3;
pub(super) const STRICT: u32 = 1 << 2;
pub(super) const EMISSIVE: u32 = 1 << 3;
pub(super) const DISTORT: u32 = 1 << 4;
pub(super) const WALLMARK: u32 = 1 << 5;
pub(super) const LANDSCAPE: u32 = 1 << 6;
const WATER: u32 = 1 << 7;
pub(super) const AFTER_UPSCALING: u32 = 1 << 8;
pub(super) const LENS_SHIFT: u32 = 9;
/// Its first pass only writes depth.
pub(super) const GROUND_FIRST: u32 = 1 << 11;
impl Element {
    /// The flags without those that do not tell elements apart
    pub(super) fn shared_flags(flags: u32) -> u32 {
        flags & !(LANDSCAPE | WATER | AFTER_UPSCALING)
    }
    pub(super) fn new(flags: u32, passes: [Option<Pass>; 2], id: u32) -> Element {
        let present = passes.iter().enumerate().fold(0, |all, (i, p)| all | (p.is_some() as u32) << i);
        Element { flags, present, passes: passes.map(Option::unwrap_or_default), id }
    }
    pub(super) fn set_pass(&mut self, index: usize, pass: Pass) {
        self.passes[index] = pass;
    }
    pub(super) fn set_id(&mut self, id: u32) {
        self.id = id;
    }
    pub(super) fn set_water(&mut self) {
        self.flags |= WATER;
    }
    pub(super) fn id(&self) -> u32 {
        self.id
    }
    /// Of the `ShaderElement`
    #[inline(always)]
    pub(super) fn address(&self) -> Address {
        self as *const Element as Address
    }
    pub(super) fn is(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }
    pub(super) fn shines(&self) -> bool {
        self.is(EMISSIVE)
    }
    /// The glass of a scope that the hands draw first
    pub(super) fn is_lens(&self) -> bool {
        self.flags >> LENS_SHIFT & 3 == 1
    }
    /// The passes there are, each with its place and a number that no other pass in that place has.
    #[inline(always)]
    pub(super) fn each_pass(&self, mut work: impl FnMut(usize, u32, &Pass)) {
        for (i, pass) in self.passes.iter().enumerate() {
            if self.present >> i & 1 != 0 {
                work(i, self.id, pass);
            }
        }
    }
    /// `iPriority / 2`: drawn with the first things or after the lights
    pub(super) fn queue(&self) -> u32 {
        (self.flags & PRIORITY) / 2
    }
}

/// `Shader::E`. Null where there is none.
#[repr(C)]
pub struct Shader {
    elements: [*const Element; 6],
}
impl Shader {
    #[inline(always)]
    pub(super) fn element(&self, index: usize) -> Option<&Element> {
        // SAFETY: a shader keeps its elements.
        unsafe { self.elements[index].as_ref() }
    }
}
/// The element for what bends light, and for what glows
pub(super) const DISTORTED: usize = 4;

/// The lists of a picture, those of the level first
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum List {
    StaticSorted,
    StaticWallmark,
    StaticEmissive,
    StaticDistort,
    Water,
    Sorted,
    Wallmark,
    Emissive,
    Distort,
    Icon,
    IconEmissive,
    IconSorted,
    Fov,
    FovSorted,
    FovEmissive,
    FovDistort,
    Hud,
    HudSorted,
    HudEmissive,
    HudDistort,
    HudMask,
    Camera,
    CameraSorted,
    CameraEmissive,
    ScopeHud,
    ScopeHudSorted,
    ScopeHudFix,
    ScopeCamera,
    ScopeCameraSorted,
    AfterUpscaling,
    BusHidden,
}
impl List {
    /// In order, those of the level first
    pub(super) const ALL: [List; 31] = {
        use List::*;
        [
            StaticSorted, StaticWallmark, StaticEmissive, StaticDistort, Water, Sorted, Wallmark, Emissive, Distort, Icon, IconEmissive, IconSorted, Fov, FovSorted, FovEmissive,
            FovDistort, Hud, HudSorted, HudEmissive, HudDistort, HudMask, Camera, CameraSorted, CameraEmissive, ScopeHud, ScopeHudSorted, ScopeHudFix, ScopeCamera, ScopeCameraSorted,
            AfterUpscaling, BusHidden,
        ]
    };
    pub(super) const LEVEL: usize = 5;
    pub(super) fn is_level(self) -> bool {
        (self as usize) < Self::LEVEL
    }
    /// What is seen through is drawn from far to near.
    pub(super) fn order(self) -> Order {
        use List::*;
        match self {
            StaticSorted | StaticDistort | Sorted | Distort | FovSorted | FovDistort | HudSorted | CameraSorted | ScopeHudSorted => Order::Far,
            _ => Order::Near,
        }
    }
}

/// An entry in a list
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub(super) element: Address,
    pub(super) key: f32,
    pub(super) fov: f32,
    pub(super) tag: u32,
    pub(super) list: List,
}
/// Where a choice goes.
pub(super) trait Lists {
    fn put(&mut self, place: Place);
    /// All its passes
    fn queue(&mut self, element: &Element);
}

/// What is to be drawn, and for what.
#[derive(Clone, Copy, Default)]
pub struct Wanted {
    pub(super) dist_sqr: f32,
    pub(super) radius: f32,
    /// `r_dtex_range`
    pub(super) near: f32,
    /// Up to where the ground is drawn with all detail
    pub(super) near_ground: f32,
    /// Its own field of view, or 0
    pub(super) fov: f32,
    pub(super) tag: u32,
    /// The first ones are those of `IDSGraphManager::i_mask`
    pub(super) options: u32,
}
const WALLMARKS: u32 = 1 << 2;
const INVISIBLE: u32 = 1 << 5;
const IN_HAND: u32 = 1 << 6;
const ON_CAMERA: u32 = 1 << 7;
pub(super) const PARTICLES: u32 = 1 << 11;

/// `EPS`
const FIRST: f32 = 0.00001;
/// `ShaderBus::hud_lens`
const LENS_TAG: u32 = 1 << 9;

impl Wanted {
    /// `PHASE_NORMAL`, not a shadow map
    pub(super) const NORMAL_PHASE: u32 = 1 << 8;
    pub(super) const WATER_LIST: u32 = 1 << 9;
    /// `ssfx_core`
    pub(super) const SSFX_24: u32 = 1 << 10;
    /// Only for the mask of the shader bus
    pub(super) const MASK_ONLY: u32 = 1 << 12;

    fn is(&self, option: u32) -> bool {
        self.options & option != 0
    }
    /// Whether things of this element are drawn now
    fn drawn(&self, element: &Element) -> bool {
        self.is(1 << element.queue())
    }
    /// `rimp_select_sh_static` with `ground`, else `rimp_select_sh_dynamic`
    fn select<'a>(&self, shader: &'a Shader, ground: bool) -> Option<&'a Element> {
        let index = if !self.is(Wanted::NORMAL_PHASE) {
            2
        } else {
            let distance = self.dist_sqr.sqrt() - self.radius;
            if ground && shader.element(0).is_some_and(|e| e.is(LANDSCAPE)) {
                match distance {
                    d if d > 240.0 => 3,
                    d if d < self.near_ground => 0,
                    _ => 1,
                }
            } else if distance < self.near {
                0
            } else {
                1
            }
        };
        shader.element(index)
    }
    fn place(&self, list: List, element: Option<&Element>) -> Place {
        Place { element: element.map_or(0, Element::address), key: self.dist_sqr, fov: 0.0, tag: 0, list }
    }
    /// The element that bends light, if it is drawn now
    fn distorted<'a>(&self, shader: &'a Shader) -> Option<&'a Element> {
        shader.element(DISTORTED).filter(|e| e.is(DISTORT) && self.drawn(e))
    }
}

/// `insert_static_seen`: a part of the level.
#[inline(always)]
pub(super) fn level(w: &Wanted, shader: &Shader, out: &mut impl Lists) {
    if let Some(e) = w.distorted(shader) {
        out.put(w.place(List::StaticDistort, Some(e)));
    }
    let Some(e) = w.select(shader, true).filter(|e| w.drawn(e)) else { return };
    if e.is(WATER) && w.is(Wanted::WATER_LIST) {
        return out.put(w.place(List::Water, Some(e)));
    }
    if e.is(STRICT) {
        return out.put(w.place(List::StaticSorted, Some(e)));
    }
    if e.is(EMISSIVE) {
        out.put(w.place(List::StaticEmissive, shader.element(DISTORTED)));
    }
    if e.is(WALLMARK) && w.is(WALLMARKS) {
        return out.put(w.place(List::StaticWallmark, Some(e)));
    }
    out.queue(e);
}

/// `r_dsgraph_insert_dynamic`: something that moves, or that is held in the hand.
#[inline(always)]
pub(super) fn moving(w: &Wanted, shader: &Shader, out: &mut impl Lists) {
    let (hand, camera, own_fov) = (w.is(IN_HAND), w.is(ON_CAMERA), w.fov != 0.0);
    if w.is(Wanted::MASK_ONLY) {
        if let Some(e) = w.select(shader, false) {
            out.put(Place { fov: w.fov, tag: w.tag, ..w.place(List::BusHidden, Some(e)) });
        }
        return;
    }
    let glowing = shader.element(DISTORTED);
    if let Some(e) = w.distorted(shader) {
        out.put(match (own_fov, hand) {
            (true, _) => Place { fov: w.fov, ..w.place(List::FovDistort, Some(e)) },
            (_, true) => w.place(List::HudDistort, Some(e)),
            _ => w.place(List::Distort, Some(e)),
        });
    }
    let Some(e) = w.select(shader, false).filter(|e| w.drawn(e)) else { return };

    // Parts of a scope
    let part = Place { fov: w.fov, ..w.place(List::Hud, Some(e)) };
    let lens = Place { tag: w.tag | if hand { LENS_TAG } else { 0 }, ..part };
    let either = |on_camera, else_| if camera { on_camera } else { else_ };
    match e.flags >> LENS_SHIFT & 3 {
        1 => return out.put(Place { key: FIRST, list: either(List::Camera, List::Hud), ..lens }),
        2 => return out.put(Place { list: either(List::ScopeCamera, List::ScopeHud), ..lens }),
        3 => {
            out.put(Place { list: either(List::ScopeCameraSorted, List::ScopeHudSorted), ..part });
            if w.is(Wanted::SSFX_24) {
                out.put(Place { list: List::ScopeHudFix, fov: 0.0, ..part });
            }
            return;
        }
        _ => {}
    }
    if e.is(AFTER_UPSCALING) {
        return out.put(Place { key: FIRST, list: List::AfterUpscaling, fov: 0.0, ..part });
    }

    if hand && own_fov {
        out.put(match e.is(STRICT) {
            true => Place { list: List::FovSorted, ..part },
            false => Place { list: List::Fov, tag: w.tag, ..part },
        });
        if e.is(EMISSIVE) {
            out.put(Place { fov: w.fov, ..w.place(List::FovEmissive, glowing) });
        }
        return;
    }
    if hand {
        if e.is(EMISSIVE) {
            out.put(w.place(either(List::CameraEmissive, List::HudEmissive), glowing));
        }
        if e.is(STRICT) {
            return out.put(Place { list: either(List::CameraSorted, List::HudSorted), ..part });
        }
        let part = Place { tag: w.tag, ..part };
        out.put(Place { list: either(List::Camera, List::Hud), ..part });
        if !camera {
            out.put(Place { list: List::HudMask, ..part });
        }
        return;
    }

    if w.is(INVISIBLE) {
        return;
    }
    let either = |own, else_| if own_fov { own } else { else_ };
    if e.is(STRICT) && !w.is(PARTICLES) {
        return out.put(Place { list: either(List::FovSorted, List::Sorted), tag: w.tag, ..part });
    }
    if e.is(EMISSIVE) {
        out.put(Place { fov: w.fov, ..w.place(either(List::FovEmissive, List::Emissive), glowing) });
    }
    if e.is(WALLMARK) && w.is(WALLMARKS) {
        return out.put(Place { list: List::Wallmark, ..part });
    }
    out.queue(e);
}

/// `r_dsgraph_insert_dynamic`: something shown in the inventory.
pub(super) fn icon(w: &Wanted, shader: &Shader, out: &mut impl Lists) {
    let Some(e) = w.select(shader, false) else { return };
    if e.is(STRICT) {
        return out.put(w.place(List::IconSorted, Some(e)));
    }
    out.put(w.place(List::Icon, Some(e)));
    if e.is(EMISSIVE) {
        out.put(w.place(List::IconEmissive, shader.element(DISTORTED)));
    }
}

/// Numbers for elements. Those of deleted ones are used again, so that they stay small.
#[derive(Default)]
pub(super) struct Ids {
    next: u32,
    free: Vec<u32>,
}
impl Ids {
    pub(super) fn take(&mut self) -> u32 {
        self.free.pop().unwrap_or_else(|| {
            self.next += 1;
            self.next - 1
        })
    }
    pub(super) fn free(&mut self, id: u32) {
        self.free.push(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Chosen {
        places: Vec<(List, f32, u32)>,
        queued: bool,
    }
    impl Lists for Chosen {
        fn put(&mut self, place: Place) {
            self.places.push((place.list, place.key, place.tag));
        }
        fn queue(&mut self, _: &Element) {
            self.queued = true;
        }
    }
    fn chosen(choose: impl Fn(&Wanted, &Shader, &mut Chosen), wanted: &Wanted, flags: u32, glowing: u32) -> (Vec<(List, f32, u32)>, bool) {
        let (e, g) = (&Element { flags, ..Default::default() }, &Element { flags: glowing, ..Default::default() });
        let mut out = Chosen::default();
        choose(wanted, &Shader { elements: [e, e, e, e, g, e].map(|e| e as *const _) }, &mut out);
        (out.places, out.queued)
    }
    fn wanted(options: u32) -> Wanted {
        Wanted { dist_sqr: 100.0, radius: 1.0, near: 50.0, near_ground: 80.0, fov: 0.0, tag: 5, options: options | 3 }
    }

    #[test]
    fn most_go_into_the_queue() {
        assert_eq!(chosen(level, &wanted(Wanted::NORMAL_PHASE), 0, 0), (vec![], true));
        assert_eq!(chosen(moving, &wanted(0), PRIORITY, DISTORT), (vec![(List::Distort, 100.0, 0)], true));
    }
    #[test]
    fn hands() {
        let lists = chosen(moving, &wanted(IN_HAND), EMISSIVE, DISTORT);
        let all = vec![(List::HudDistort, 100.0, 0), (List::HudEmissive, 100.0, 0), (List::Hud, 100.0, 5), (List::HudMask, 100.0, 5)];
        assert_eq!(lists, (all, false));
        assert_eq!(chosen(moving, &wanted(IN_HAND | ON_CAMERA), 1 << LENS_SHIFT, 0), (vec![(List::Camera, FIRST, 517)], false));
    }
    #[test]
    fn keys() {
        let p = Pass { state: 0x1_0010, textures: 0xF_FFF0, vertex: 0x20, ..Default::default() }.sorted();
        assert_eq!(p.key, [0x1001 << 48, 2 << 48 | 0xFFFF]);
    }
}

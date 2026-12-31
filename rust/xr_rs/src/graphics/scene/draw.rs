//! How the lists of a picture are drawn: which comes when, how each thing in it is drawn, and through which camera. Was
//! `r__dsgraph_render.cpp` and `r__dsgraph_render_lods.cpp`. What binds things to the graphics card is in
//! [`drawing`](crate::graphics::drawing) and, so far as it is still C++, behind [`Drawer`]; the masks of mods are in
//! [`bus_mask`](crate::graphics::bus_mask).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::super::bus_mask::{self, Corner, Facts, Masks, Paint, Things};
use super::super::choice::{Element, List};
use super::super::draw_list::{lod_quad, sort_items, LodOut, Order, VisualPtr};
use super::super::drawing::{queue, Drawing, Item, Packet};
use super::super::settings::*;
use super::{Own, Scene, BITS};
use crate::math::scalar::{clamp, max};
use crate::math::{Matrix, EPS_S};
use core::ffi::c_void;
use core::mem::take;
use core::ptr::null;
use core::sync::atomic::Ordering::Relaxed;

/// `XrRsSceneView`: through which camera, for the shaders too
#[repr(u32)]
#[derive(Clone, Copy)]
pub(in crate::graphics) enum View {
    Scene,
    Hands,
    /// Things that are fixed to the camera
    Camera,
}
/// `XrRsSceneShader`: one for all things of a list, not their own
#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub(in crate::graphics) enum Shader {
    LensMask,
    LensEdge,
    WaterMirrors,
    Water,
    Ice,
    /// By the kind of skin of the model, with its own pictures
    Icon,
}
/// `XrRsSceneNumbers`: what the shader is told for each thing
#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub(in crate::graphics) enum Numbers {
    None,
    /// The edge is larger than the lens, around its middle.
    LensMask,
    LensEdge,
    /// Where the camera was
    Mirrors,
    Wind,
    /// The picture is not moved by parts of a pixel.
    Still,
}
/// `XrRsSceneAct`
#[repr(u32)]
#[derive(Clone, Copy)]
pub(in crate::graphics) enum Act {
    /// The finished scene, for glass in the hands
    KeepScene,
    /// The fourth target is for scopes, or for movement again
    ScopeTarget,
    ScopeTargetEnd,
    /// The mask of mods is drawn instead of the picture, or no longer
    MaskBegin,
    MaskEnd,
    /// The hidden depth of the mask is empty.
    EmptyDepth,
    /// The first picture of a thing is its own again.
    OwnPicture,
}

/// `XrRsSceneDrawer`: what C++ does while a scene is drawn
#[repr(C)]
pub struct Drawer {
    // Of a packet
    pub(in crate::graphics) states: unsafe extern "C-unwind" fn(state: *mut c_void),
    pub(in crate::graphics) constants: unsafe extern "C-unwind" fn(table: *mut c_void),
    pub(in crate::graphics) textures: unsafe extern "C-unwind" fn(list: *mut c_void),
    pub(in crate::graphics) element: unsafe extern "C-unwind" fn(element: *const c_void),
    pub(in crate::graphics) shader: unsafe extern "C-unwind" fn(Shader, VisualPtr),
    /// Where it is, null for the world itself, and what the shaders are told about it
    pub(in crate::graphics) place: unsafe extern "C-unwind" fn(*const c_void),
    pub(in crate::graphics) object: unsafe extern "C-unwind" fn(*mut c_void),
    /// Both
    pub(in crate::graphics) thing: unsafe extern "C-unwind" fn(&Item),
    pub(in crate::graphics) numbers: unsafe extern "C-unwind" fn(Numbers, VisualPtr),
    /// `dxRender_Visual::Render`
    pub(in crate::graphics) render: unsafe extern "C-unwind" fn(visual: VisualPtr, detail: f32),
    /// Another field of view for one thing. `near`: it is drawn nearer than the rest
    pub(in crate::graphics) fov_begin: unsafe extern "C-unwind" fn(fov: f32, near: bool),
    pub(in crate::graphics) fov_end: unsafe extern "C-unwind" fn(),
    pub(in crate::graphics) view: unsafe extern "C-unwind" fn(View),
    /// Everything that is drawn is nearer than the rest, or no longer.
    pub(in crate::graphics) near: unsafe extern "C-unwind" fn(on: bool),
    pub(in crate::graphics) act: unsafe extern "C-unwind" fn(Act),
    /// `renderable_RenderUI`
    pub(in crate::graphics) screen: unsafe extern "C-unwind" fn(*mut c_void),

    // Pictures of distant trees: how many fit into the buffer at once, the memory for so many, and one shader of them
    pub(in crate::graphics) tree_room: unsafe extern "C-unwind" fn(first: VisualPtr) -> u32,
    pub(in crate::graphics) tree_lock: unsafe extern "C-unwind" fn(first: VisualPtr, trees: u32, offset: &mut u32) -> *mut LodOut,
    pub(in crate::graphics) tree_unlock: unsafe extern "C-unwind" fn(first: VisualPtr, trees: u32),
    pub(in crate::graphics) tree_draw: unsafe extern "C-unwind" fn(first: VisualPtr, visual: VisualPtr, pass: u32, offset: u32, trees: u32),

    // The masks of mods
    /// A set of [`Target`](bus_mask::Target): those that there are
    pub(in crate::graphics) mask_targets: unsafe extern "C-unwind" fn() -> u32,
    /// Into what is drawn; -1: nothing but depth
    pub(in crate::graphics) target: unsafe extern "C-unwind" fn(i32),
    pub(in crate::graphics) depth: unsafe extern "C-unwind" fn(bus_mask::Depth),
    pub(in crate::graphics) look: unsafe extern "C-unwind" fn(&Item, &mut Facts),
    pub(in crate::graphics) paint: unsafe extern "C-unwind" fn(Paint, value: u32, element: *const c_void),
    /// The number of the object + 1, or 0
    pub(in crate::graphics) object_id: unsafe extern "C-unwind" fn(object: *mut c_void) -> u32,
    /// The hidden depth is that of the scene in these rectangles.
    pub(in crate::graphics) scene_depth: unsafe extern "C-unwind" fn(corners: *const Corner, rectangles: u32),
}
const _: () = assert!(size_of::<Drawer>() == 216);

/// `XrRsSceneStep`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
#[rustfmt::skip]
pub enum Step {
    Hud, Sorted, HudSorted, Glow, GlowKept, Bend, Marks, Scopes, LensMask, LensEdge, WaterMirrors, Water, Ice, HudAgain, AfterUpscaling, Icons, Trees, Mask, ForgetHud,
}

/// How much of a model with less detail far away is drawn
#[derive(Clone, Copy, PartialEq)]
enum Detail {
    /// By its size in the picture
    Size,
    /// By what the list is sorted by
    Key,
    Least,
}
/// How the things of a list are drawn
#[derive(Clone, Copy)]
struct How {
    /// Instead of their own
    shader: Option<Shader>,
    numbers: Numbers,
    /// The shader is told about the object.
    object: bool,
    detail: Detail,
    /// Into the mask of mods
    mask: bool,
    /// The list is as it was afterwards.
    keep: bool,
}
const OWN: How = How { shader: None, numbers: Numbers::None, object: true, detail: Detail::Size, mask: false, keep: false };

/// `SE_R1_LMODELS`: the element of a distant tree
const TREE: usize = 4;

/// What draws, for as long as a list
pub(in crate::graphics) struct Pen<'a> {
    pub(in crate::graphics) with: &'a Drawer,
    pub(in crate::graphics) drawing: &'a Drawing,
    /// Sizes from which on all detail is drawn, and below which the least is
    size_all: f32,
    size_least: f32,
    /// Of the picture, in pixels
    pub(in crate::graphics) size: (f32, f32),
}
impl Pen<'_> {
    /// `calcLOD`
    #[inline(always)]
    pub(in crate::graphics) fn detail(&self, size: f32) -> f32 {
        clamp((size - self.size_least) / (self.size_all - self.size_least), 0.0, 1.0).sqrt()
    }
}

struct Painter<'a> {
    s: *mut Scene,
    pen: Pen<'a>,
}
/// All of these need the thread that draws. The game can be called and may come back to the scene, but not to a list that is drawn.
impl Painter<'_> {
    fn own(&self) -> *mut Own {
        // SAFETY: a living scene
        unsafe { (*self.s).own }
    }
    unsafe fn act(&self, act: Act) {
        (self.pen.with.act)(act);
    }
    unsafe fn is_empty(&self, list: List) -> bool {
        (*self.own()).list(list).is_empty()
    }
    unsafe fn clear(&self, list: List) {
        (*self.own()).list(list).clear();
    }

    // ---- lists that are sorted by what the graphics card has to change ----

    /// Those of a priority, first or second
    unsafe fn queues(&self, level: bool, priority: usize, keep: bool) {
        (self.pen.with.place)(null());
        let drawn = if level && priority == 0 { (*self.own()).level.drawn.take() } else { None };
        if let Some(drawn) = drawn {
            drawn.replay();
            for (i, rest) in drawn.rest.iter().enumerate() {
                queue(&self.pen, rest, true, None);
                if !keep {
                    (*self.own()).level.frame.queues[i].clear();
                }
            }
            return;
        }
        for i in [priority * 2, priority * 2 + 1] {
            let (packets, is_sorted) = {
                let own = &mut *self.own();
                if level {
                    (take(&mut own.level.frame.queues[i]), core::mem::replace(&mut own.level.sorted[i], true))
                } else {
                    let packets = take(&mut own.things.frame.queues[i]);
                    let is_sorted = own.things.sorted[i] == packets.len();
                    (packets, is_sorted)
                }
            };
            let mut packets = packets;
            if !packets.is_empty() {
                if !is_sorted {
                    sort_items::<128>(packets.as_mut_ptr().cast(), packets.len(), Order::State);
                }
                queue(&self.pen, &packets, level, None);
                if !keep {
                    packets.clear();
                }
            }
            let own = &mut *self.own();
            if level {
                own.level.frame.queues[i] = packets;
            } else {
                own.things.sorted[i] = packets.len();
                own.things.frame.queues[i] = packets;
            }
        }
    }
    unsafe fn things(&self, priority: usize) {
        let masked = (*self.s).mask_on;
        match priority {
            _ if !masked => {}
            0 => (*self.own()).keep_solid(),
            _ => {
                let things = &mut (*self.own()).things;
                let packets = &mut things.frame.queues[2];
                if things.sorted[2] != packets.len() {
                    sort_items::<128>(packets.as_mut_ptr().cast(), packets.len(), Order::State);
                    things.sorted[2] = packets.len();
                }
                (*self.own()).keep_forward();
            }
        }
        // The solid ones are drawn once more, into the mask.
        self.queues(false, priority, masked && priority == 0);
    }

    // ---- lists with a given order ----

    unsafe fn draw(&self, list: List, how: How) {
        let mut items = {
            let own = &mut *self.own();
            if own.list(list).is_empty() {
                return;
            }
            take(own.sorted(list))
        };
        for item in &items {
            self.item(list, item, how);
        }
        if !how.keep {
            items.clear();
        }
        *(*self.own()).list(list) = items;
        // After water and what is drawn once more, the last place stays; whatever comes then sets its own.
        if matches!(how.numbers, Numbers::None | Numbers::LensMask | Numbers::LensEdge) {
            (self.pen.with.place)(null());
        }
    }
    unsafe fn item(&self, list: List, item: &Item, how: How) {
        let d = self.pen.with;
        if how.numbers == Numbers::Still && list == List::HudMask && (*item.visual).shader().element(0).is_some_and(Element::is_lens) {
            return;
        }
        match how.shader {
            None => (d.element)(item.element),
            Some(shader) => (d.shader)(shader, item.visual),
        }
        if how.mask {
            (d.paint)(Paint::Seen, item.tag, null());
        }
        if item.fov != 0.0 {
            (d.fov_begin)(item.fov, false);
        }
        (d.place)(item.matrix);
        if how.object {
            (d.object)(item.object);
        }
        if how.numbers != Numbers::None {
            (d.numbers)(how.numbers, item.visual);
        }
        let detail = match how.detail {
            Detail::Least => 0.0,
            Detail::Key => self.pen.detail(item.key),
            Detail::Size => self.pen.detail(item.size),
        };
        if !self.pen.drawing.any_model(item.visual, detail) {
            (d.render)(item.visual, detail);
        }
        if item.fov != 0.0 {
            (d.fov_end)();
        }
    }
    unsafe fn own_way(&self, lists: &[List]) {
        for &list in lists {
            self.draw(list, OWN);
        }
    }
    unsafe fn view(&self, view: View) {
        (self.pen.with.view)(view);
    }
    unsafe fn near(&self, on: bool) {
        (self.pen.with.near)(on);
    }
    /// Seen as the hands are, and nearer than everything else
    unsafe fn in_hands(&self, part: impl FnOnce()) {
        self.view(View::Hands);
        self.near(true);
        part();
        self.near(false);
        self.view(View::Scene);
    }

    /// Something in the hands, and with `mask` once more into the mask of mods
    unsafe fn masked(&self, list: List, mask: bool) {
        if !mask {
            return self.draw(list, OWN);
        }
        // Both times where it is now
        let own = &mut *self.own();
        let mut places = take(&mut own.twice);
        let items = own.list(list);
        places.clear();
        places.reserve(items.len());
        keep_places(items.iter_mut(), &mut places);
        own.twice = places;
        self.draw(list, How { keep: true, ..OWN });
        self.act(Act::MaskBegin);
        self.draw(list, How { mask: true, ..OWN });
        self.act(Act::MaskEnd);
    }
    /// The hands and what they hold, what has its own field of view, and what is fixed to the camera
    unsafe fn hud(&self, mask: bool) {
        self.view(View::Hands);
        self.near(true);
        self.masked(List::Hud, mask);
        self.masked(List::Fov, mask);
        if !self.is_empty(List::Camera) {
            self.view(View::Camera);
            self.masked(List::Camera, mask);
        }
        self.near(false);
        if scope_3D_fake_enabled.get() != 0 {
            self.act(Act::ScopeTarget);
            self.view(View::Hands);
            self.masked(List::ScopeHud, mask);
            self.view(View::Camera);
            self.draw(List::ScopeCamera, OWN);
            self.view(View::Hands);
            self.act(Act::ScopeTargetEnd);
        }
        self.clear(List::ScopeHud);
        self.clear(List::ScopeCamera);
        self.view(View::Scene);
    }
    /// What is seen through, from far to near, after the screens of things
    unsafe fn sorted(&self) {
        let mut screens = take(&mut (*self.own()).screens);
        for &object in &screens {
            (self.pen.with.screen)(object);
        }
        screens.clear();
        (*self.own()).screens = screens;
        self.own_way(&[List::StaticSorted, List::Sorted, List::FovSorted]);
    }
    unsafe fn step(&self, step: Step, mask: bool) {
        let water = |shader, numbers, keep| self.draw(List::Water, How { shader, numbers, keep, ..OWN });
        let still = |list| {
            // With nothing to draw the C++ left everything after it nearer than it is.
            if !self.is_empty(list) {
                self.in_hands(|| self.draw(list, How { numbers: Numbers::Still, object: false, ..OWN }));
            }
        };
        let lenses = |shader, numbers| self.in_hands(|| self.draw(List::ScopeHudFix, How { shader: Some(shader), numbers, keep: true, ..OWN }));
        let hands_and_camera = |hands, camera| {
            self.in_hands(|| {
                self.draw(hands, OWN);
                self.view(View::Camera);
                self.draw(camera, OWN);
            })
        };
        match step {
            Step::Hud => self.hud(mask),
            Step::Sorted => {
                self.sorted();
                if (*self.s).mask_on {
                    self.mask_forward();
                }
            }
            Step::HudSorted => {
                self.act(Act::KeepScene);
                hands_and_camera(List::HudSorted, List::CameraSorted);
            }
            Step::Glow | Step::GlowKept => {
                let glow = |list| self.draw(list, How { keep: step == Step::GlowKept, ..OWN });
                glow(List::StaticEmissive);
                glow(List::Emissive);
                glow(List::FovEmissive);
                self.in_hands(|| glow(List::HudEmissive));
                // Nobody draws these.
                self.clear(List::CameraEmissive);
            }
            Step::Bend => {
                self.own_way(&[List::StaticDistort, List::Distort, List::FovDistort]);
                self.in_hands(|| self.own_way(&[List::HudDistort]));
            }
            Step::Marks => self.own_way(&[List::StaticWallmark, List::Wallmark]),
            Step::Scopes => hands_and_camera(List::ScopeHudSorted, List::ScopeCameraSorted),
            Step::LensMask => lenses(Shader::LensMask, Numbers::LensMask),
            Step::LensEdge => lenses(Shader::LensEdge, Numbers::LensEdge),
            Step::WaterMirrors => water(Some(Shader::WaterMirrors), Numbers::Mirrors, true),
            Step::Water => water(Some(Shader::Water), Numbers::Wind, false),
            Step::Ice => water(Some(Shader::Ice), Numbers::Wind, false),
            Step::HudAgain => still(List::HudMask),
            Step::AfterUpscaling => still(List::AfterUpscaling),
            Step::Icons => {
                let icon = How { shader: Some(Shader::Icon), detail: Detail::Least, ..OWN };
                self.draw(List::Icon, icon);
                self.draw(List::IconEmissive, icon);
                self.draw(List::IconSorted, How { detail: Detail::Key, ..OWN });
                (*self.own()).things.places.clear();
            }
            Step::Trees => self.trees(),
            Step::Mask => self.mask(),
            Step::ForgetHud => {
                self.clear(List::HudMask);
                self.clear(List::ScopeHudFix);
            }
        }
    }

    // ---- pictures of distant trees ----

    unsafe fn trees(&self) {
        let mut trees = take(&mut (*self.own()).level.frame.trees);
        sort_items::<48>(trees.as_mut_ptr().cast(), trees.len(), Order::Near);
        let Some(first) = trees.first().map(|t| t.visual) else { return };
        let d = self.pen.with;
        let camera = Scene::camera(self.s);
        let element = |tree: &Item| (*tree.visual).shader().element(TREE).map_or(null(), |e| &raw const *e);
        let (least, range) = (r_ssaLOD_B.get(), max(r_ssaLOD_A.get() - r_ssaLOD_B.get(), EPS_S));
        for part in trees.chunks((d.tree_room)(first).max(1) as usize) {
            let mut offset = 0;
            let mut out = (d.tree_lock)(first, part.len() as u32, &mut offset);
            for tree in part {
                let Some(faces) = (*tree.visual).pictures() else { continue };
                lod_quad(camera, &(*tree.visual).vis.sphere, tree.size, least, range, faces, |corner| {
                    // Memory of the graphics card: written once, in order, never read.
                    out.write(corner);
                    out = out.add(1);
                });
            }
            (d.tree_unlock)(first, part.len() as u32);
            (d.place)(null());
            for pass in 0..2 {
                let mut at = offset;
                for same in part.chunk_by(|a, b| element(a) == element(b)) {
                    (d.tree_draw)(first, same[0].visual, pass, at, same.len() as u32);
                    at += 4 * same.len() as u32;
                }
            }
        }
        trees.clear();
        (*self.own()).level.frame.trees = trees;
    }

    // ---- the masks of mods ----

    /// The solid things that have a tag, once more
    unsafe fn mask(&self) {
        if !(*self.s).mask_on {
            return;
        }
        let mut queues = {
            let things = &mut (*self.own()).things;
            (things.sorted[0], things.sorted[1]) = (0, 0);
            [take(&mut things.frame.queues[0]), take(&mut things.frame.queues[1])]
        };
        // Without targets if the masks were let go since the picture began
        let masks = Masks { pen: &self.pen, has: (self.pen.with.mask_targets)() };
        if masks.has != 0 {
            masks.solid(BITS.layer.load(Relaxed), &queues);
        }
        queues.iter_mut().for_each(Vec::clear);
        let things = &mut (*self.own()).things;
        [things.frame.queues[0], things.frame.queues[1]] = queues;
    }
    /// What is not solid, what is hidden, and particles, after the picture is drawn
    unsafe fn mask_forward(&self) {
        let (mut mask, mut hidden) = {
            let own = &mut *self.own();
            (take(&mut own.mask), take(own.things.frame.list(List::BusHidden)))
        };
        let things = Things { forward: &mask.forward, hidden: &hidden, areas: &mask.areas, not_solid: BITS.not_solid.load(Relaxed), layer: BITS.layer.load(Relaxed) };
        Masks { pen: &self.pen, has: (self.pen.with.mask_targets)() }.forward(&things);
        mask.clear();
        hidden.clear();
        let own = &mut *self.own();
        own.mask = mask;
        *own.things.frame.list(List::BusHidden) = hidden;
    }
}

/// Copies the places of all these, which are read from there afterwards. The game may move them meanwhile. `places` has room for them.
unsafe fn keep_places<'a>(items: impl Iterator<Item = &'a mut Item>, places: &mut Vec<Matrix>) {
    for item in items {
        debug_assert!(places.len() < places.capacity());
        places.push(item.matrix.cast::<Matrix>().read());
        item.matrix = (&raw const places[places.len() - 1]).cast();
    }
}
impl Own {
    /// Solid things that have a tag are drawn twice, both times where they are now.
    unsafe fn keep_solid(&mut self) {
        let (all, places) = (&mut self.things.frame.queues[..2], &mut self.mask.solid);
        let tagged = |p: &&mut Packet| p.item.tag != 0;
        places.clear();
        places.reserve(all.iter().flatten().filter(|p| p.item.tag != 0).count());
        keep_places(all.iter_mut().flatten().filter(tagged).map(|p| &mut p.item), places);
    }
    /// So are the others, but those lists are empty by then.
    unsafe fn keep_forward(&mut self) {
        let (mask, frame) = (&mut self.mask, &mut self.things.frame);
        let mut packets = take(&mut frame.queues[2]);
        let mut lists = [List::Sorted, List::FovSorted].map(|list| take(frame.list(list)));
        mask.places.clear();
        mask.places.reserve(packets.iter().filter(|p| p.item.tag != 0).count() + lists.iter().flatten().filter(|i| i.tag != 0).count());
        keep_places(packets.iter_mut().map(|p| &mut p.item).filter(|i| i.tag != 0), &mut mask.places);
        keep_places(lists.iter_mut().flatten().filter(|i| i.tag != 0), &mut mask.places);
        mask.forward.clear();
        mask.forward.extend(packets.iter().map(|p| &p.item).chain(lists.iter().flatten()).filter(|i| i.tag != 0));
        frame.queues[2] = packets;
        for (list, items) in [List::Sorted, List::FovSorted].into_iter().zip(lists) {
            *frame.list(list) = items;
        }
    }
}

// ---- C interface, only for rigs: xr_rs_scene.h of oracle/common/last_layers.sh ----
//
// Safety, for all of these: only for the thread that draws. The scene is a living one of C++, and everything in `drawing` and in
// the lists is that of the game.

unsafe fn painter<'a>(s: *mut Scene, drawing: &'a Drawing) -> Painter<'a> {
    let f = Scene::finder(s);
    let pen = Pen { with: &*(*(*s).own).drawer, drawing, size_all: r_ssaGLOD_start.get(), size_least: r_ssaGLOD_end.get(), size: (*f.width as f32, *f.height as f32) };
    Painter { s, pen }
}
/// Some of the solid packets of the level, sorted, on any thread that has a [`Drawing`] of its own
pub(super) unsafe fn packets<'a>(s: *mut Scene, drawing: &Drawing, all: impl Iterator<Item = &'a [Packet]>) {
    let pen = painter(s, drawing).pen;
    (pen.with.place)(null());
    for some in all {
        queue(&pen, some, true, None);
    }
}
/// `mask`: the hands also into the mask of mods
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scene_draw(s: *mut Scene, drawing: &Drawing, step: Step, mask: bool) {
    painter(s, drawing).step(step, mask);
}
/// What is solid of the level, first or second. `keep`: the lists stay.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scene_draw_level(s: *mut Scene, drawing: &Drawing, second: bool, keep: bool) {
    painter(s, drawing).queues(true, second as usize, keep);
}
/// The same of the things
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scene_draw_things(s: *mut Scene, drawing: &Drawing, second: bool) {
    painter(s, drawing).things(second as usize);
}

/// Bits of what [`Scene::has`] gives: something solid, and something that is seen through
pub const HAS_WATER: u32 = 1 << 0;
pub const HAS_BENT: u32 = 1 << 1;
pub const HAS_LENSES: u32 = 1 << 2;
pub const HAS_AFTER_UPSCALING: u32 = 1 << 3;
pub const HAS_SOLID: u32 = 1 << 4;
pub const HAS_SEEN_THROUGH: u32 = 1 << 5;
impl Scene {
    pub(in crate::graphics) unsafe fn has(s: *mut Scene) -> u32 {
    let own = &mut *(*s).own;
    let mut has = |lists: &[List]| lists.iter().any(|&list| !own.list(list).is_empty());
    let lists = [has(&[List::Water]), has(&[List::StaticDistort, List::Distort, List::HudDistort]), has(&[List::ScopeHudFix]), has(&[List::AfterUpscaling])];
    let seen_through = has(&[List::StaticSorted, List::Sorted]);
    let queue = |i: usize| !own.level.frame.queues[i].is_empty() || !own.things.frame.queues[i].is_empty();
    let [water, bent, lenses, after_upscaling] = lists;
    [water, bent, lenses, after_upscaling, queue(0), queue(2) || seen_through].iter().enumerate().fold(0, |all, (i, &is)| all | (is as u32) << i)
    }
}

// ---- for rigs only: C++ of theirs draws and asks ----

/// `XrRsSceneHas`: what there is to draw
///
/// # Safety
/// What is given is there.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scene_has(s: *mut Scene) -> u32 {
    Scene::has(s)
}

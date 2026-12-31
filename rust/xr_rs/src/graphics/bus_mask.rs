//! The masks that mods ask for: which things with a tag cover which pixels, written as numbers into pictures of their own. Which of
//! these pictures there are, what each thing writes, and in which order they are drawn. Ported from `r__dsgraph_bus_mask.h` and from
//! the functions of `r__dsgraph_render.cpp` that used it. What mods ask for is in `bus`.

use super::drawing::{queue, Item, Packet};
use super::scene::draw::{Act, Pen};
use crate::math::scalar::{max, min};
use crate::math::{Box3, Matrix, Vec4, EPS_S};

/// `XR_RS_MASK_TARGETS`, in the same order. A set of them has the bit `1 << target`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::graphics) enum Target {
    /// Tags of what is seen
    Tags,
    /// Which object it is
    Ids,
    /// The bits that are drawn through walls
    Layer,
    Particles,
    /// The same three for what is not solid, and for what the picture leaves out because something is in front of it
    Cover,
    CoverIds,
    CoverLayer,
    /// The depth of the scene with the things that are hidden
    HiddenDepth,
}
/// `XrRsMaskWants`: what the mods that are there ask for
#[repr(C)]
pub struct Wants {
    /// The hands are to be in the mask
    pub(in crate::graphics) hands: u32,
    /// Bits of tags that are in use, and those of them that go through walls, are hidden or are not solid
    pub(in crate::graphics) live: u32,
    pub(in crate::graphics) layer: u32,
    pub(in crate::graphics) hidden: u32,
    pub(in crate::graphics) forward: u32,
    pub(in crate::graphics) ids: u32,
    pub(in crate::graphics) particles: u32,
    /// `ShaderBus::samples_cover`: 0 for no cover, or with [`COVER_IDS`] and [`COVER_LAYER`]
    pub(in crate::graphics) cover: u32,
    /// The pictures have several samples for each pixel: then there are no masks.
    pub(in crate::graphics) msaa: u32,
}
/// `ShaderBus::cover_ids`, `cover_layer`
const COVER_IDS: u32 = 2;
const COVER_LAYER: u32 = 4;

pub(super) fn wanted(w: &Wants) -> u32 {
    let not_solid = w.hidden | w.forward;
    let tags = (w.hands != 0 || w.live != 0) && w.msaa == 0;
    let cover = tags && w.cover != 0 && not_solid != 0;
    [
        (Target::Tags, tags),
        (Target::Ids, tags && w.ids != 0 && w.live != 0),
        (Target::Layer, tags && w.layer != 0),
        (Target::Particles, tags && w.particles != 0 && w.live != 0),
        (Target::Cover, cover),
        (Target::CoverIds, cover && w.cover & COVER_IDS != 0),
        (Target::CoverLayer, cover && w.cover & COVER_LAYER != 0 && w.layer & not_solid != 0),
        (Target::HiddenDepth, cover && w.hidden != 0),
    ]
    .iter()
    .fold(0, |all, &(target, is)| all | (is as u32) << target as u32)
}

/// What is written each time the things are drawn
#[derive(Clone, Copy)]
pub(super) struct Walk {
    kind: Kind,
    /// For [`Kind::Layer`]
    layer: u32,
}
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Tags,
    Ids,
    Layer,
    Particles,
}
impl Walk {
    /// What a thing with this tag writes; 0: it is left out.
    pub(super) fn value(self, tag: u32, id: impl FnOnce() -> u32) -> u32 {
        match self.kind {
            Kind::Ids if tag != 0 => id(),
            Kind::Layer => tag & self.layer,
            _ => tag,
        }
    }
}

/// `XrRsMaskPaint`: with which pixel shader and tests a thing is drawn instead of its own
#[repr(u32)]
#[derive(Clone, Copy)]
pub(in crate::graphics) enum Paint {
    /// Where it is what one sees
    Seen,
    Particle,
    /// These cover where they add light.
    ParticleAdd,
    ParticleAlphaAdd,
    Mesh,
    /// With holes where its own shader has them
    Cutout,
    /// With holes where nothing at all is seen
    Blend,
    /// Only the depth, with its own shader
    Depth,
}
/// `XrRsMaskDepth`: which depth is tested
#[repr(u32)]
#[derive(Clone, Copy)]
pub(in crate::graphics) enum Depth {
    Scene,
    None,
    Hidden,
}
/// `XrRsMaskFacts` of a thing
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(in crate::graphics) struct Facts {
    /// The bits below
    pub(in crate::graphics) is: u32,
    /// The number of its object + 1, or 0
    pub(in crate::graphics) id: u32,
}
pub(super) const PARTICLE: u32 = 1;
/// A particle in the hands
pub(super) const IN_HANDS: u32 = 2;
/// Its shader adds light and nothing else, writes depth, or lets things behind shine through.
pub(super) const ADDITIVE: u32 = 4;
pub(super) const DEPTH: u32 = 8;
pub(super) const BLENDED: u32 = 16;
/// A particle adds its colour, or its colour times its alpha.
pub(super) const ADD_ONE: u32 = 32;
pub(super) const ADD_ALPHA: u32 = 64;
/// It has a picture of its own that says where it is; with holes; and this is not in the first place already.
pub(super) const PICTURE: u32 = 128;
pub(super) const HOLES: u32 = 256;
pub(super) const MOVED: u32 = 512;
/// Its shader wants the depth of the scene, from far to near.
pub(super) const STRICT: u32 = 1024;

/// What has a tag and is not solid, or is hidden
pub(super) struct Things<'a> {
    pub(super) forward: &'a [Item],
    pub(super) hidden: &'a [Item],
    /// Rectangles of the picture in which hidden things are
    pub(super) areas: &'a [Vec4],
    /// Bits of tags for things that are not solid
    pub(super) not_solid: u32,
    pub(super) layer: u32,
}
const _: () = assert!(size_of::<Wants>() == 36 && size_of::<Corner>() == 28);

struct Thing<'a> {
    item: &'a Item,
    is_hidden: bool,
    facts: Facts,
}
impl Thing<'_> {
    fn is(&self, what: u32) -> bool {
        self.facts.is & what != 0
    }
    fn value(&self, walk: Walk, bits: u32) -> u32 {
        walk.value(self.item.tag & bits, || self.facts.id)
    }
    /// Its own shader can say what of it is nearest.
    fn writes_depth(&self) -> bool {
        self.is(DEPTH) && !self.is(BLENDED | ADDITIVE)
    }
    fn paint(&self) -> Paint {
        match self {
            t if t.is(PARTICLE) && t.is(ADD_ONE) => Paint::ParticleAdd,
            t if t.is(PARTICLE) && t.is(ADD_ALPHA) => Paint::ParticleAlphaAdd,
            t if t.is(PARTICLE) => Paint::Particle,
            t if !t.is(PICTURE) => Paint::Mesh,
            t if t.is(HOLES) => Paint::Cutout,
            t if t.is(BLENDED) => Paint::Blend,
            _ => Paint::Mesh,
        }
    }
}

pub(super) struct Masks<'a> {
    pub(super) pen: &'a Pen<'a>,
    /// The targets that there are
    pub(super) has: u32,
}
impl Masks<'_> {
    fn has(&self, target: Target) -> bool {
        self.has >> target as u32 & 1 != 0
    }
    unsafe fn act(&self, act: Act) {
        (self.pen.with.act)(act);
    }
    unsafe fn target(&self, target: Target) {
        (self.pen.with.target)(target as i32);
    }
    unsafe fn depth(&self, depth: Depth) {
        (self.pen.with.depth)(depth);
    }

    /// The solid things of the scene, after it is drawn
    pub(super) unsafe fn solid(&self, layer: u32, queues: &[Vec<Packet>; 2]) {
        let ids = self.has(Target::Ids);
        let draw = |kind| {
            (self.pen.with.place)(core::ptr::null());
            for packets in queues {
                queue(self.pen, packets, false, Some(Walk { kind, layer }));
            }
        };
        self.act(Act::MaskBegin);
        self.target(Target::Tags);
        draw(Kind::Tags);
        if ids {
            self.target(Target::Ids);
            draw(Kind::Ids);
        }
        // Without depth, so walls hide nothing.
        if layer != 0 {
            self.target(Target::Layer);
            self.depth(Depth::None);
            draw(Kind::Layer);
            self.depth(Depth::Scene);
        }
        self.act(Act::MaskEnd);
    }

    unsafe fn draw(&self, thing: &Thing, paint: Paint, value: u32) {
        let (d, item) = (self.pen.with, thing.item);
        (d.element)(item.element);
        (d.paint)(paint, value, item.element);
        // What is in the queues is drawn nearer than the rest, what is sorted is not.
        if item.fov != 0.0 {
            (d.fov_begin)(item.fov, !thing.is(STRICT));
        }
        (d.thing)(item);
        let detail = self.pen.detail(item.size);
        self.pen.drawing.tell_detail(detail);
        (d.render)(item.visual, detail);
        if item.fov != 0.0 {
            (d.fov_end)();
        }
        if matches!(paint, Paint::Cutout | Paint::Blend) && thing.is(MOVED) {
            self.act(Act::OwnPicture);
        }
    }
    /// What is not solid, with the depth test that each has
    unsafe fn walk(&self, things: &[Thing], walk: Walk, forward: u32) {
        for thing in things {
            let value = if thing.is(PARTICLE) {
                if walk.kind != Kind::Particles || thing.is(IN_HANDS) { 0 } else { thing.item.tag }
            } else if thing.is_hidden || walk.kind == Kind::Particles || thing.is(ADDITIVE) {
                0
            } else {
                thing.value(walk, forward)
            };
            if value != 0 {
                self.draw(thing, thing.paint(), value);
            }
        }
    }
    /// The depth of the hidden things that write one, so that each covers only where it is the nearest of them
    unsafe fn hidden_depth(&self, things: &[Thing], walk: Walk, target: Target) {
        (self.pen.with.target)(-1);
        self.depth(Depth::Hidden);
        for thing in things.iter().filter(|t| t.is_hidden && !t.is(PARTICLE)) {
            if thing.writes_depth() && thing.value(walk, !0) != 0 {
                self.draw(thing, Paint::Depth, 0);
            }
        }
        self.target(target);
    }
    unsafe fn hidden(&self, things: &[Thing], walk: Walk) {
        for thing in things.iter().filter(|t| t.is_hidden && !t.is(PARTICLE | ADDITIVE)) {
            let value = thing.value(walk, !0);
            if value != 0 {
                self.draw(thing, if thing.writes_depth() { Paint::Seen } else { thing.paint() }, value);
            }
        }
    }
    /// The hidden depth is that of the scene where hidden things are.
    unsafe fn scene_depth(&self, areas: &[Vec4]) {
        let (w, h) = self.pen.size;
        let all = joined(areas);
        let corners: Vec<Corner> = all.as_ref().map_or(areas, core::slice::from_ref).iter().flat_map(|r| corners(r, w, h)).collect();
        (self.pen.with.scene_depth)(corners.as_ptr(), corners.len() as u32 / 4);
    }
    /// What is not solid, what is hidden, and particles, after all of the picture that they are in
    pub(super) unsafe fn forward(&self, t: &Things) {
        let look = |item, is_hidden| {
            let mut facts = Facts::default();
            (self.pen.with.look)(item, &mut facts);
            Thing { item, is_hidden, facts }
        };
        let things: Vec<Thing> = t.forward.iter().map(|i| look(i, false)).chain(t.hidden.iter().map(|i| look(i, true))).filter(|t| t.item.tag != 0).collect();

        let meshes = self.has(Target::Cover) && things.iter().any(|x| !x.is(PARTICLE) && !x.is_hidden && x.item.tag & t.not_solid != 0);
        let particles = self.has(Target::Particles) && things.iter().any(|t| t.is(PARTICLE) && !t.is(IN_HANDS));
        let hidden = !t.hidden.is_empty() && !t.areas.is_empty() && self.has(Target::HiddenDepth);
        if !(meshes || particles || hidden) {
            return;
        }
        self.act(Act::MaskBegin);
        if meshes || hidden {
            let walk = Walk { kind: Kind::Tags, layer: 0 };
            self.target(Target::Cover);
            self.walk(&things, walk, t.not_solid);
            if hidden {
                self.scene_depth(t.areas);
                self.hidden_depth(&things, walk, Target::Cover);
                self.hidden(&things, walk);
                self.depth(Depth::Scene);
            }
            if self.has(Target::CoverIds) {
                let walk = Walk { kind: Kind::Ids, layer: 0 };
                self.target(Target::CoverIds);
                self.walk(&things, walk, t.not_solid);
                if hidden {
                    self.depth(Depth::Hidden);
                    self.hidden(&things, walk);
                    self.depth(Depth::Scene);
                }
            }
            if t.layer != 0 && self.has(Target::CoverLayer) {
                let walk = Walk { kind: Kind::Layer, layer: t.layer };
                self.target(Target::CoverLayer);
                self.depth(Depth::None);
                self.walk(&things, walk, t.not_solid);
                // These cover through walls, so their depth starts empty.
                if hidden {
                    self.act(Act::EmptyDepth);
                    self.hidden_depth(&things, walk, Target::CoverLayer);
                    self.hidden(&things, walk);
                }
                self.depth(Depth::Scene);
            }
        }
        // Into a target of their own, so the others keep what is behind them.
        if particles {
            self.target(Target::Particles);
            self.walk(&things, Walk { kind: Kind::Particles, layer: 0 }, t.not_solid);
        }
        self.act(Act::MaskEnd);
    }
}

/// The rectangle of the picture, in pixels, that a box covers: left, top, right, bottom. All of it if the box reaches behind the camera.
pub(super) fn area(b: &Box3, full: &Matrix, w: f32, h: f32) -> Vec4 {
    let mut r = Vec4::new(w, h, 0.0, 0.0);
    for p in b.corners() {
        let c = full.transform_4(Vec4::new(p.x, p.y, p.z, 1.0));
        if c.z < 0.0 {
            return Vec4::new(0.0, 0.0, w, h);
        }
        let (x, y) = ((c.x / c.w + 1.0) * 0.5 * w, (1.0 - c.y / c.w) * 0.5 * h);
        r = Vec4::new(min(r.x, x), min(r.y, y), max(r.z, x), max(r.w, y));
    }
    Vec4::new(max(r.x.floor(), 0.0), max(r.y.floor(), 0.0), min(r.z.ceil(), w), min(r.w.ceil(), h))
}
/// One rectangle around all of these if that is less to draw
fn joined(areas: &[Vec4]) -> Option<Vec4> {
    let (mut all, mut sum) = (areas[0], 0.0);
    for r in areas {
        all = Vec4::new(min(all.x, r.x), min(all.y, r.y), max(all.z, r.z), max(all.w, r.w));
        sum += (r.z - r.x) * (r.w - r.y);
    }
    ((all.z - all.x) * (all.w - all.y) <= sum).then_some(all)
}
/// `FVF::TL`
#[repr(C)]
pub struct Corner {
    place: Vec4,
    color: u32,
    uv: [f32; 2],
}
fn corners(r: &Vec4, w: f32, h: f32) -> [Corner; 4] {
    [(r.x, r.w), (r.x, r.y), (r.z, r.w), (r.z, r.y)].map(|(x, y)| Corner { place: Vec4::new(x, y, EPS_S, 1.0), color: 0, uv: [x / w, y / h] })
}

// ---- C interface, only for rigs: xr_rs_bus_mask.h of oracle/common/last_layers.sh ----

// ---- for rigs only: C++ of theirs draws and asks ----

/// The targets that must be there now, a set of [`Target`]
#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_bus_mask_targets(wants: &Wants) -> u32 {
    wanted(wants)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_follow_each_other() {
        let none = Wants { hands: 0, live: 0, layer: 0, hidden: 0, forward: 0, ids: 1, particles: 1, cover: 7, msaa: 0 };
        assert_eq!(wanted(&none), 0);
        assert_eq!(wanted(&Wants { hands: 1, ..none }), 1);
        assert_eq!(wanted(&Wants { live: 7, layer: 1, hidden: 1, forward: 2, ..none }), 0xff);
        assert_eq!(wanted(&Wants { live: 7, layer: 4, hidden: 0, forward: 2, ..none }), 0b11_1111);
        assert_eq!(wanted(&Wants { live: 7, layer: 1, hidden: 1, forward: 2, msaa: 1, ..none }), 0);
    }
    /// The list of names in C++ must be as long as the one here, and in the same order.
    #[test]
    fn targets_are_those_of_cpp() {
        let header = include_str!("../../oracle/common/xr_rs_scene_host.h").replace('\r', "");
        let list = header.split("#define XR_RS_MASK_TARGETS(X)").nth(1).unwrap().split("\n\n").next().unwrap();
        let cpp: Vec<&str> = list.split("X(").skip(1).map(|x| x.split(',').next().unwrap()).collect();
        use Target::*;
        assert_eq!(cpp, [Tags, Ids, Layer, Particles, Cover, CoverIds, CoverLayer, HiddenDepth].map(|t| format!("{t:?}")));
    }
}

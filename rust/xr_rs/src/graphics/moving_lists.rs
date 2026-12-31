//! The lists of things that move, are held in the hand or shown in the inventory: goes through the
//! parts of one thing, leaves out what is small or hidden, and puts the rest into the lists that
//! [`super::choice`] names. What the graphics card gets first is kept here until all things are through,
//! and sorted. Parts that have parts of their own are left to [`super::scene`]. Ported from `r_dsgraph_insert_dynamic`
//! in `r__dsgraph_build.cpp`.

use super::choice::{icon, moving, Element, Lists, Pass, Place, Wanted, DISTORTED, PARTICLES};
use super::draw_list::VisualPtr;
use super::hom::Hom;
use super::level_lists::{Drawn, Sorter, QUEUES};
use super::model::{kind, Visual, IGNORE_OPTIMIZATION, NO_SHADOW};
use super::thing_lists::{Thing, ThingFrame};
use crate::math::matrix::WideRows;
use crate::math::{Box3, Matrix, Vec3, EPS};
use core::arch::x86_64::*;
use core::cell::RefCell;

/// How things are looked at in one picture
#[derive(Clone)]
pub struct MovingView {
    /// `r_ssaDISCARD`
    pub(super) discard: f32,
    /// Not a shadow map: also what has no shadow
    pub(super) normal: bool,
    pub(super) test_hidden: bool,
    /// In the inventory
    pub(super) icon: bool,
    /// The numbers of the part are set here.
    pub(super) wanted: Wanted,
}

#[derive(Clone, Copy)]
struct Packet {
    visual: VisualPtr,
    element: *const Element,
    pass: *const Pass,
    ssa: f32,
    id: u32,
    /// Its place among the things
    thing: u32,
}
impl Drawn for Packet {
    #[inline(always)]
    fn pass(&self) -> (*const Pass, u32) {
        (self.pass, self.id)
    }
}
/// What the things of one picture put into the queues
#[derive(Default)]
pub struct MovingLists {
    queues: [Vec<Packet>; QUEUES],
    things: Vec<Thing>,
}
impl MovingLists {
    pub(super) fn clear(&mut self) {
        self.queues.iter_mut().for_each(Vec::clear);
        self.things.clear();
    }
}
thread_local! {
    static SORTER: RefCell<Sorter<Packet>> = RefCell::default();
}

/// Where the parts of one thing go
pub(super) struct To<'a> {
    pub(super) thing: Thing,
    pub(super) frame: &'a mut ThingFrame,
    /// These get what goes into the queues. Without them the picture does.
    pub(super) waiting: Option<&'a mut MovingLists>,
    pub(super) packets: u32,
    /// Whether some went into `waiting`
    pub(super) kept: bool,
}
struct Part<'a, 'b> {
    to: &'a mut To<'b>,
    visual: VisualPtr,
    ssa: f32,
}
impl Lists for Part<'_, '_> {
    #[inline(always)]
    fn put(&mut self, place: Place) {
        let item = self.to.thing.item(self.visual, self.ssa, &place);
        self.to.frame.list(place.list).push(item);
    }
    #[inline(always)]
    fn queue(&mut self, element: &Element) {
        let first = element.queue() as usize * 2;
        let Some(lists) = &mut self.to.waiting else {
            return element.each_pass(|i, _, pass| {
                self.to.packets += 1;
                self.to.frame.queues[first + i].push(self.to.thing.packet(self.visual, self.ssa, element.address(), pass));
            });
        };
        // The thing is added after its parts, if it has any here.
        let thing = lists.things.len() as u32;
        element.each_pass(|i, id, pass| lists.queues[first + i].push(Packet { visual: self.visual, element, pass, ssa: self.ssa, id, thing }));
        self.to.kept = true;
    }
}

/// How the parts of one thing are seen
pub(super) struct From {
    eye: Vec3,
    camera: __m128,
    xform: WideRows,
    /// Null: nothing hides anything.
    hom: *const Hom<'static>,
}
impl From {
    pub(super) fn new(eye: Vec3, xform: &Matrix, hom: *const Hom<'static>) -> Self {
        // SAFETY: every x86_64 processor has SSE2.
        From { eye, camera: unsafe { _mm_setr_ps(eye.x, eye.y, eye.z, 0.0) }, xform: WideRows::of(xform), hom }
    }
    unsafe fn shows(&self, bounds: &Box3) -> bool {
        self.hom.is_null() || (*self.hom).box_visible(&bounds.xform_by(&self.xform), self.eye)
    }
}
impl MovingView {
    #[inline(always)]
    unsafe fn part(&mut self, visual: VisualPtr, from: &From, on_layer: &impl Fn(VisualPtr) -> bool, to: &mut To) {
        let vis = &(*visual).vis;
        let shader = (*visual).shader();
        let radius = vis.sphere.r;
        let to_camera = _mm_sub_ps(from.camera, from.xform.point(vis.sphere.p));
        let squares = _mm_mul_ps(to_camera, to_camera);
        let dist_sqr = _mm_cvtss_f32(squares) + _mm_cvtss_f32(_mm_shuffle_ps(squares, squares, 1)) + _mm_cvtss_f32(_mm_movehl_ps(squares, squares)) + EPS;
        if self.icon {
            let ssa = radius / dist_sqr;
            if ssa <= self.discard {
                return;
            }
            (self.wanted.dist_sqr, self.wanted.radius) = (dist_sqr, radius);
            return icon(&self.wanted, shader, &mut Part { to, visual, ssa });
        }
        let always = (*visual).flags & IGNORE_OPTIMIZATION != 0 || shader.element(DISTORTED).is_some_and(Element::shines);
        let least = if always { -f32::MAX } else { self.discard };
        let ssa = radius * radius / dist_sqr;
        if ssa < least {
            return;
        }
        if self.test_hidden && !from.shows(&vis.bounds) && !on_layer(visual) {
            return;
        }
        (self.wanted.dist_sqr, self.wanted.radius) = (dist_sqr, radius);
        self.wanted.options &= !PARTICLES;
        if (*visual).kind == kind::EFFECT {
            self.wanted.options |= PARTICLES;
        }
        moving(&self.wanted, shader, &mut Part { to, visual, ssa });
    }
}

impl MovingLists {
    /// Puts what is here since it was cleared into the queues of the picture. Returns how many.
    /// `sorted`: a queue with this many packets is.
    ///
    /// # Safety
    /// The shaders are still there.
    pub(super) unsafe fn finish(&self, frame: &mut ThingFrame, sorted: &mut [usize; QUEUES]) -> u32 {
        SORTER.with_borrow_mut(|s| {
            for (i, found) in self.queues.iter().enumerate() {
                let queue = &mut frame.queues[i];
                let was_empty = queue.is_empty();
                s.sort(i, found);
                queue.extend(s.sorted[i].iter().map(|p| self.things[p.thing as usize].packet(p.visual, p.ssa, (*p.element).address(), &*p.pass)));
                sorted[i] = if was_empty { queue.len() } else { 0 };
            }
        });
        self.queues.iter().map(|q| q.len() as u32).sum()
    }
}

/// A bit for each kind that has parts
const WITH_PARTS: u32 = 1 << kind::EFFECTS | 1 << kind::GROUP | 1 << kind::MOVING_BONES | 1 << kind::BONES;

/// Goes through the parts of the thing that are left, until one has parts itself, which is returned. `on_layer`: whether a part is
/// drawn although something hides it
///
/// # Safety
/// The parts are null or living ones.
pub(super) unsafe fn parts(rest: &mut &[*mut Visual], view: &mut MovingView, from: &From, on_layer: &impl Fn(VisualPtr) -> bool, to: &mut To) -> Option<VisualPtr> {
    let mut found = None;
    while let [visual, after @ ..] = *rest {
        let visual = *visual;
        *rest = after;
        if visual.is_null() {
            continue;
        }
        if view.normal || (*visual).flags & NO_SHADOW == 0 {
            if WITH_PARTS >> ((*visual).kind & 31) & 1 != 0 {
                found = Some(visual.cast_const());
                break;
            }
            view.part(visual, from, on_layer, to);
        }
    }
    if let (true, Some(waiting)) = (to.kept, &mut to.waiting) {
        waiting.things.push(to.thing);
    }
    found
}

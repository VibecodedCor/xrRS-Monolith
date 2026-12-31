//! What an object touches and sees, ported from `src/xrEngine/Feel_Touch.cpp` and
//! `Feel_Vision.cpp`.
//!
//! What counts as a touch and what is worth a look only the object itself knows: [`Touch`] and [`Relevant`] ask for it.

use crate::area::{self, target, Object, RayCache, RayDefs};
use crate::cdb::{ray_tri, OPT_CULL, OPT_ONLYFIRST};
use crate::math::scalar::{clamp, is_zero};
use crate::math::{Matrix, Vec3, EPS_S};
use crate::object::Object as Thing;
use crate::rules::ffi::exports;
use crate::{collide_form, engine_device, frustum::Frustum, npc_memory, object_lists, spatial};
use core::cell::RefCell;
use core::ffi::c_void;
use std::sync::{Mutex, MutexGuard};

// ---- touch -------------------------------------------------------------------------------

/// `Touch::DenyTouch`: an object that may not be touched for a while.
#[derive(Clone, Copy, Debug)]
struct Denied {
    object: Object,
    /// Game time in milliseconds.
    expire: u32,
}

/// The lists of a `Feel::Touch`. The game's answers may change them, so none is borrowed while the
/// game is asked.
#[derive(Default)]
pub struct Touching {
    denied: RefCell<Vec<Denied>>,
    touched: RefCell<Vec<Object>>,
    near: RefCell<Vec<Object>>,
}

/// The game's side of a `Feel::Touch`.
pub trait Touch {
    /// Finds the objects nearby, for [`Touching::set_near`].
    fn gather(&mut self);
    fn destroyed(&mut self, o: Object) -> bool;
    /// `feel_touch_contact`
    fn contact(&mut self, o: Object) -> bool;
    /// `feel_touch_new`
    fn begin(&mut self, o: Object);
    /// `feel_touch_delete`
    fn end(&mut self, o: Object);
}

impl Touching {
    fn at(list: &RefCell<Vec<Object>>, i: usize) -> Option<Object> {
        list.borrow().get(i).copied()
    }

    pub fn set_near(&self, list: &[Object]) {
        let mut near = self.near.borrow_mut();
        near.clear();
        near.extend_from_slice(list);
    }

    /// What it touches now
    pub fn all(&self) -> Vec<Object> {
        self.touched.borrow().clone()
    }

    pub(crate) fn count(&self) -> usize {
        self.touched.borrow().len()
    }
    pub(crate) fn at_place(&self, i: usize) -> Option<crate::object::Object> {
        Self::at(&self.touched, i).and_then(crate::object::Object::new)
    }

    pub fn clear(&self) {
        self.touched.borrow_mut().clear();
    }

    /// `feel_touch_deny`
    pub(crate) fn deny(&self, object: Object, expire: u32) {
        self.denied.borrow_mut().push(Denied { object, expire });
    }

    pub(crate) fn is_denied(&self, o: Object) -> bool {
        self.denied.borrow().iter().any(|d| d.object == o)
    }

    /// `GlobalFeelTouch::feel_touch_update`: only forgets the denials that are over, one of them a
    /// millisecond earlier than [`Touching::update`].
    pub(crate) fn allow_expired(&self, now: u32) {
        self.denied.borrow_mut().retain(|d| d.expire > now);
    }

    /// Removes entry `i` of the touched ones, which is `o`, and tells the game. The last one takes
    /// its place.
    fn let_go(&self, game: &mut impl Touch, i: usize, o: Object) {
        self.touched.borrow_mut().swap_remove(i);
        game.end(o);
    }

    /// `feel_touch_update`
    pub fn update(&self, game: &mut impl Touch, now: u32) {
        {
            let mut denied = self.denied.borrow_mut();
            let mut i = 0;
            while i < denied.len() {
                if denied[i].expire < now {
                    denied.swap_remove(i);
                } else {
                    i += 1;
                }
            }
        }

        game.gather();
        let mut i = 0;
        while let Some(o) = Self::at(&self.near, i) {
            i += 1;
            if game.destroyed(o) || !game.contact(o) || self.touched.borrow().contains(&o) {
                continue;
            }
            if !self.is_denied(o) {
                self.touched.borrow_mut().push(o);
                game.begin(o);
            }
        }

        let mut i = 0;
        while let Some(o) = Self::at(&self.touched, i) {
            if game.destroyed(o) || !game.contact(o) || !self.near.borrow().contains(&o) {
                self.let_go(game, i, o);
            } else {
                i += 1;
            }
        }
    }

    /// `feel_touch_relcase`: the object is about to be deleted.
    pub fn forget(&self, game: &mut impl Touch, o: Object) {
        let touched = self.touched.borrow().iter().position(|&x| x == o);
        if let Some(i) = touched {
            self.let_go(game, i, o);
        }
        self.allow(o);
    }

    /// It is not denied any more.
    pub(crate) fn allow(&self, o: Object) {
        let mut denied = self.denied.borrow_mut();
        if let Some(i) = denied.iter().position(|d| d.object == o) {
            denied.swap_remove(i);
        }
    }
}

/// Somebody who feels what is around them: `Feel::Touch` as the game's classes have it
pub(crate) trait Feels {
    fn touching(&self) -> &Touching;
    /// `feel_touch_contact`
    unsafe fn would_touch(&self, thing: Thing) -> bool;
    /// `feel_touch_new`, `feel_touch_delete`
    unsafe fn begins_to_touch(&self, _thing: Thing) {}
    unsafe fn touches_no_more(&self, _thing: Thing) {}
}

/// The ball around somebody in which they feel
struct Ball<'a, T> {
    who: &'a T,
    center: Vec3,
    reach: f32,
}
impl<T: Feels> Touch for Ball<'_, T> {
    fn gather(&mut self) {
        let near = area::touching(self.center, self.reach);
        self.who.touching().set_near(&near.into_iter().map(Thing::address).collect::<Vec<_>>());
    }
    fn destroyed(&mut self, o: Object) -> bool {
        Thing::new(o).is_none_or(Thing::goes)
    }
    // SAFETY, here and below: an object is in the lists as long as it is there, see `listens`.
    fn contact(&mut self, o: Object) -> bool {
        Thing::new(o).is_some_and(|o| unsafe { self.who.would_touch(o) })
    }
    fn begin(&mut self, o: Object) {
        if let Some(o) = Thing::new(o) {
            unsafe { self.who.begins_to_touch(o) }
        }
    }
    fn end(&mut self, o: Object) {
        if let Some(o) = Thing::new(o) {
            unsafe { self.who.touches_no_more(o) }
        }
    }
}

/// They feel what is within `reach`.
pub(crate) fn feel<T: Feels>(who: &T, center: Vec3, reach: f32) {
    who.touching().update(&mut Ball { who, center, reach }, now());
}
unsafe extern "C-unwind" fn lose<T: Feels>(who: *mut c_void, gone: object_lists::Object) {
    let who = &*who.cast::<T>();
    who.touching().forget(&mut Ball { who, center: Vec3::ZERO, reach: 0.0 }, gone as Object);
}
/// Is told of objects of the level that go, until [`listens_no_more`].
///
/// # Safety
/// It stays where it is until then.
pub(crate) unsafe fn listens<T: Feels>(who: *const T) {
    object_lists::listen(false, who.cast_mut().cast(), lose::<T>);
}
pub(crate) fn listens_no_more<T: Feels>(who: *const T) {
    object_lists::listen_no_more(false, who.cast_mut().cast());
}

// ---- sight -------------------------------------------------------------------------------

/// `fuzzy_update_vis`, `fuzzy_update_novis`: how fast it makes up its mind.
const FUZZY_SPEED: f32 = 1000.0;
/// `fuzzy_guaranteed`: anything closer is seen.
const SEEN_FOR_SURE: f32 = 0.001;

/// `Vision::feel_visible_Item`: an object in the field of view.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Item {
    cache: RayCache,
    /// `cp_LP`: the point to look at, relative to the bone or the object.
    local_point: Vec3,
    /// `cp_LR_src`, `cp_LR_dst`: where the eye and the object were.
    eye: Vec3,
    position: Vec3,
    /// `cp_LAST`: that point in the world.
    last_point: Vec3,
    object: Thing,
    /// From -1, not seen, to 1, seen.
    fuzzy: f32,
    /// `Cache_vis`: what the cached ray saw.
    cache_vis: f32,
    bone: u16,
}

impl Item {
    /// An object that has just come into view. It is not seen before the first look.
    fn new(object: Thing) -> Item {
        let (bone, local_point) = object.new_point();
        Item {
            cache: RayCache { start: Vec3::ZERO, dir: Vec3::ZERO, range: 0.0, result: 0, verts: [Vec3::ZERO; 3] },
            local_point,
            eye: Vec3::ZERO,
            position: Vec3::ZERO,
            last_point: object.point_now(bone, local_point),
            object,
            fuzzy: -EPS_S,
            cache_vis: 1.0,
            bone,
        }
    }

    fn change_mind(&mut self, by: f32) {
        self.fuzzy = clamp(self.fuzzy + by, -0.5, 1.0);
    }

    /// How much of the way to the object is clear, not counting other objects of the game that the
    /// ray query does not find.
    fn clear_view(&mut self, ray: &RayDefs, owner: Object, threshold: f32) -> f32 {
        let (start, dir, range) = (ray.start, ray.dir, ray.range);
        if self.cache.result != 0 && self.cache.similar(start, dir, range) {
            return self.cache_vis;
        }
        // The triangle that was in the way last time often still is.
        let [a, b, c] = &self.cache.verts;
        if ray_tri(start, dir, [a, b, c], false).is_some_and(|hit| hit.range > 0.0 && hit.range < range) {
            return 0.0;
        }
        let mut vis = 1.0;
        let verts = &mut self.cache.verts;
        let mut wanted = |_: &RayDefs, o: Object| Thing::new(o).is_none_or(|o| !sees_through(o));
        let any = area::query(ray, owner, &mut wanted, &mut |hit| {
            // SAFETY: as above
            let through = unsafe { npc_memory::game::transparency(Thing::new(hit.object), hit.element as u32) };
            vis *= through;
            if hit.object.is_null() && is_zero(through, EPS_S) {
                *verts = area::triangle(hit.element).expect("a hit of the level").0;
            }
            vis > threshold
        }) != 0;
        if any {
            self.cache_vis = vis;
        }
        self.cache.set(start, dir, range, any);
        vis
    }

    /// Looks at one point of it. Each look moves `fuzzy` towards seen or not seen; a point that is hidden is given up for another one.
    fn look(&mut self, around: &mut Around, owner: Object, eye: Vec3, dt: f32, threshold: f32) {
        if self.object.shape().is_null() {
            self.fuzzy = -1.0;
            return;
        }
        self.position = self.object.position();
        self.eye = eye;
        self.last_point = self.object.point_now(self.bone, self.local_point);

        let to = self.last_point.sub(eye);
        let range = to.magnitude();
        if is_zero(range, EPS_S) {
            self.fuzzy = 1.0;
            return;
        }
        // Not `<=`: NaN is seen, as in C++.
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        if !(range > SEEN_FOR_SURE) {
            self.change_mind(FUZZY_SPEED * dt);
            return;
        }
        let tgt = target::STATIC | target::OBJECT | target::OBSTACLE;
        let ray = RayDefs { start: eye, dir: to.div(range), range, flags: OPT_CULL, target: tgt };
        let mut vis = self.clear_view(&ray, owner, threshold);
        if around.blocks(&ray, owner, self.object.address()) {
            vis = 0.0;
        }
        if vis < threshold {
            self.change_mind(-(FUZZY_SPEED * dt));
            (self.bone, self.local_point) = self.object.new_point();
        } else {
            self.change_mind(FUZZY_SPEED * dt);
        }
    }
}

/// `STYPE_FEELVISIONIGNORE`
const SEE_THROUGH: u32 = 1 << 11;
/// `STYPE_VISIBLEFORAI`
const FOR_AI: u32 = 1 << 3;

fn sees_through(object: Thing) -> bool {
    // SAFETY: the object has it as long as it lives.
    unsafe { object.in_tree().as_mut() }.is_some_and(|thing| *thing.kind_mut() & SEE_THROUGH != 0)
}

/// What is near a ray, and what of it is hit
#[derive(Default)]
struct Around {
    things: Vec<spatial::Shared>,
    hits: Vec<area::Found>,
}

impl Around {
    /// Is another object in the way? One without a form is.
    fn blocks(&mut self, ray: &RayDefs, owner: Object, wanted: Object) -> bool {
        self.things.clear();
        if let Some(things) = area::things() {
            things.ray(FOR_AI, ray.start, ray.dir, ray.range, &mut self.things);
        }
        let ray = RayDefs { flags: OPT_ONLYFIRST, ..*ray };
        let hits = &mut self.hits;
        let is_hit = self.things.iter().any(|thing| {
            let object = thing.object();
            if object == owner || object == wanted || !object.is_null() && thing.body().kind & SEE_THROUGH != 0 {
                return false;
            }
            let form = if object.is_null() { core::ptr::null() } else { thing.form() };
            hits.clear();
            // SAFETY: the owner stays while something looks at it.
            unsafe { collide_form::Form::of(form).is_none_or(|form| form.ray(&ray, hits)) }
        });
        self.things.clear();
        is_hit
    }
}

/// What is in the field of view
#[derive(Default)]
struct View {
    /// In the order of the addresses
    now: Vec<Object>,
    /// The same at the last look
    known: Vec<Object>,
}

impl View {
    fn set(&mut self, mut now: Vec<Object>) {
        now.sort_unstable();
        now.dedup();
        self.now = now;
    }

    /// What has come since the last time, and what has gone
    fn changes(&mut self, owner: Object) -> [Vec<Object>; 2] {
        self.now.retain(|&x| x != owner);
        let changes = [difference(&self.now, &self.known), difference(&self.known, &self.now)];
        self.known.clone_from(&self.now);
        changes
    }

    fn forget(&mut self, o: Object) {
        self.now.retain(|&x| x != o);
        self.known.retain(|&x| x != o);
    }
}

/// `feel_vision_isRelevant` of a `Feel::Vision`
type Relevant = unsafe extern "C-unwind" fn(who: *mut c_void, object: Object) -> bool;

/// All of a `Feel::Vision`, which only knows what is worth a look
pub struct Seeing {
    who: *mut c_void,
    relevant: Relevant,
    /// Whose eyes they are
    owner: Object,
    view: Mutex<View>,
    items: Mutex<Vec<Item>>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

impl Seeing {
    /// Is it among what is seen now?
    pub(crate) fn sees(&self, object: Thing) -> bool {
        !object.goes() && lock(&self.items).iter().any(|item| item.fuzzy >= 0.0 && item.object == object)
    }

    /// `feel_vision_get_vispoint`: the last point looked at of an object that is seen, or zero
    pub(crate) fn point_of(&self, object: Option<Thing>) -> Vec3 {
        let always = crate::game_settings::g_ai_enhanced_vision.get() != 0;
        let items = lock(&self.items);
        let item = object.filter(|o| !o.goes()).and_then(|o| items.iter().find(|item| item.object == o && (always || item.fuzzy >= 0.0)));
        item.map_or(Vec3::ZERO, |item| item.last_point)
    }

    /// `feel_vision_query`: what is in the field of view now
    pub(crate) fn query(&self, full: &Matrix) {
        let mut view = lock(&self.view);
        let mut frustum = Frustum::default();
        frustum.create_from_matrix(full, SIDES_AND_FAR);
        let mut things = Vec::new();
        if let Some(all) = area::things() {
            all.in_frustum(FOR_AI, &frustum, &mut things);
        }
        // SAFETY: `who` stays longer than this.
        let relevant = |&o: &Object| !o.is_null() && unsafe { (self.relevant)(self.who, o) };
        view.set(things.iter().map(|thing| thing.object()).filter(relevant).collect());
    }

    /// `feel_vision_update`
    pub(crate) fn update(&self, eye: Vec3, dt: f32, threshold: f32) {
        let mut view = lock(&self.view);
        let [come, gone] = view.changes(self.owner);
        let mut items = lock(&self.items);
        items.extend(come.into_iter().filter_map(Thing::new).map(Item::new));
        items.retain(|item| !gone.contains(&item.object.address()));
        drop(view);
        let mut around = Around::default();
        for item in &mut *items {
            item.look(&mut around, self.owner, eye, dt, threshold);
        }
    }

    fn forget(&self, o: Object) {
        lock(&self.view).forget(o);
        lock(&self.items).retain(|item| item.object.address() != o);
    }
}

/// `FRUSTUM_P_LRTB | FRUSTUM_P_FAR`
const SIDES_AND_FAR: u32 = 0b10_1111;

/// What is in `a` but not in `b`; both are sorted.
fn difference(a: &[Object], b: &[Object]) -> Vec<Object> {
    a.iter().filter(|&x| b.binary_search(x).is_err()).copied().collect()
}

// ---- C interface: src/xrEngine/Feel_Vision.h ----

fn now() -> u32 {
    // SAFETY: the engine's data stay where they are.
    unsafe { (*engine_device::data()).time.global_ms }
}

exports! {
    fn xr_rs_eyes_new(who: *mut c_void, relevant: Relevant, owner: Object) -> *mut Seeing {
        let it = Box::into_raw(Box::new(Seeing { who, relevant, owner, view: Mutex::default(), items: Mutex::default() }));
        object_lists::listen(false, it.cast(), forget);
        object_lists::listen(true, it.cast(), forget);
        it
    }
    fn xr_rs_eyes_free(it: *mut Seeing) {
        object_lists::listen_no_more(false, it.cast());
        object_lists::listen_no_more(true, it.cast());
        drop(Box::from_raw(it));
    }
    fn xr_rs_eyes_clear(it: &Seeing) {
        *lock(&it.view) = View::default();
        lock(&it.items).clear();
    }
    /// `feel_vision_get`: everything that is seen
    fn xr_rs_eyes_seen(it: &Seeing, to: *mut c_void, take: unsafe extern "C-unwind" fn(*mut c_void, Thing)) {
        let seen: Vec<Thing> = lock(&it.items).iter().filter(|item| item.fuzzy >= 0.0).map(|item| item.object).collect();
        seen.into_iter().filter(|o| !o.goes()).for_each(|o| take(to, o));
    }
}

unsafe extern "C-unwind" fn forget(it: *mut c_void, object: object_lists::Object) {
    (*it.cast::<Seeing>()).forget(object as Object);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn o(n: usize) -> Object {
        core::ptr::without_provenance_mut(n * 16)
    }

    #[test]
    fn come_and_gone() {
        let mut view = View::default();
        let mut look = |objects: &[Object]| {
            view.set(objects.to_vec());
            view.changes(o(7))
        };
        assert_eq!(look(&[o(3), o(1), o(3), o(7), o(2), o(1)]), [vec![o(1), o(2), o(3)], vec![]]);
        assert_eq!(look(&[o(2), o(4)]), [vec![o(4)], vec![o(1), o(3)]]);
        view.forget(o(4));
        view.set(vec![]);
        assert_eq!(view.changes(o(7)), [vec![], vec![o(2)]]);
    }

    #[derive(Default)]
    struct Hand {
        lists: Touching,
        around: Vec<Object>,
        log: Vec<(char, Object)>,
    }

    /// The game's side, apart from the lists that belong to it.
    struct Game<'a>(&'a Touching, &'a [Object], &'a mut Vec<(char, Object)>);

    impl Touch for Game<'_> {
        fn gather(&mut self) {
            self.0.set_near(self.1);
        }
        fn destroyed(&mut self, _: Object) -> bool {
            false
        }
        fn contact(&mut self, x: Object) -> bool {
            x != o(9)
        }
        fn begin(&mut self, x: Object) {
            self.2.push(('+', x));
        }
        fn end(&mut self, x: Object) {
            self.2.push(('-', x));
        }
    }

    impl Hand {
        fn update(&mut self, now: u32) -> Vec<Object> {
            self.lists.update(&mut Game(&self.lists, &self.around, &mut self.log), now);
            self.lists.touched.borrow().clone()
        }
    }

    #[test]
    fn touching() {
        let mut hand = Hand { around: vec![o(1), o(2), o(9)], ..Hand::default() };
        hand.lists.deny(o(1), 5);
        hand.lists.deny(o(2), 10);
        assert_eq!(hand.update(10), [o(1)]); // 1 is allowed again, 2 is not yet, 9 is no contact
        assert_eq!(hand.update(11), [o(1), o(2)]);
        hand.around.remove(0);
        hand.update(12);
        hand.lists.forget(&mut Game(&hand.lists, &[], &mut hand.log), o(2));
        assert_eq!(hand.log, [('+', o(1)), ('+', o(2)), ('-', o(1)), ('-', o(2))]);
    }

    #[test]
    fn denied_for_all() {
        let lists = Touching::default();
        lists.deny(o(1), 5);
        lists.deny(o(2), 6);
        lists.allow_expired(5);
        assert!(!lists.is_denied(o(1)) && lists.is_denied(o(2)));
    }
}

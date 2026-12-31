//! How a stalker or a monster finds the best cover around a place: `CCoverManager::best_cover` with
//! `CCoverEvaluatorBase`, what it keeps from one search to the next. How each kind of search rates a cover is in
//! [`covers`](crate::navigation::covers).
//!
//! The zones he may be in, what is free for him in the squad and the level itself are all in Rust. The game is only
//! asked whether he can fire, and by monsters about the covers that their pack has locked.

use super::plans::Object;
use super::level_covers;
use super::smart_covers::{Cover as SmartCover, CoverPoint, SMART};
use super::squads::Squad;
use crate::math::{Sphere, Vec3, EPS_L};
use crate::navigation::covers::{self, Kind, Point, Search, Tree};
use crate::navigation::here;
use crate::navigation::level_graph::LevelGraph;
use crate::navigation::zones::Shared;
use core::cell::Cell;
use core::ptr::null_mut;

/// Where he is and what he belongs to, for one search
pub(crate) struct Searcher<'a> {
    /// Is he at a loophole that looks at this place, and can he fire right now? Only stalkers do.
    pub fires: Option<&'a dyn Fn(Vec3) -> bool>,
    /// Has somebody of the pack locked this cell? Only in packs of mutants
    pub is_locked: Option<&'a dyn Fn(u32) -> bool>,
    pub zones: *const Shared,
    /// Null for a monster.
    pub squad: *const Squad,
    /// The stalker, for his squad, and where he is.
    pub member: Object,
    pub place: *const Vec3,
    /// The smart cover where he is now, or null
    pub visited: *const SmartCover,
    pub now: u32,
    /// `ID()`
    pub id: u32,
    /// Does he only take what is free in the squad, and does he mind how dangerous that is?
    pub is_restricted: bool,
    /// Is a cover that is near an enemy not free?
    pub minds_enemies: bool,
}

/// A cover stays as long as the level. It is known by its address.
#[derive(Clone, Copy)]
struct Cover {
    object: Object,
    point: CoverPoint,
}

/// What the owner of a search tells it. Not every kind uses everything.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Told {
    /// The enemy, or what a monster hides from.
    pub enemy: Vec3,
    pub my_position: Vec3,
    pub min_distance: f32,
    pub max_distance: f32,
    pub deviation: f32,
    /// The cell that shall be in the direction with the most cover.
    pub cell: u32,
}

impl Told {
    /// Against an enemy: the least and the greatest distance, and how much they may differ
    pub fn about(enemy: Vec3, [min_distance, max_distance, deviation]: [f32; 3]) -> Told {
        Told { enemy, my_position: Vec3::ZERO, min_distance, max_distance, deviation, cell: u32::MAX }
    }
}

impl Searcher<'_> {
    fn cover(&self, object: Object) -> Cover {
        // SAFETY: covers come from the tree of the level or were found in it before.
        Cover { object, point: unsafe { object.cast::<CoverPoint>().read() } }
    }

    fn squad(&self) -> Option<&Squad> {
        // SAFETY: it is null or there as long as its member
        unsafe { self.squad.as_ref() }
    }

    /// `accessible`: may he be there?
    fn may_enter(&self, at: Vec3, level: &LevelGraph) -> bool {
        // SAFETY: as for `squad`
        let Some(zones) = (unsafe { self.zones.as_ref() }) else { return true };
        zones.lock().allows(self.id as u16, &Sphere { p: at, r: EPS_L }, level, self.now)
    }

    /// `CStalkerMovementRestrictor::operator()`
    fn is_free(&self, cover: &Cover) -> bool {
        let Some(squad) = self.squad().filter(|_| self.is_restricted) else { return true };
        // SAFETY: the place is a field of the member
        let place = unsafe { self.place.read_unaligned() };
        squad.is_cover_free(place, self.member, cover.point.position, self.minds_enemies)
    }

    /// `CStalkerMovementRestrictor::weight`
    fn safety(&self, cover: &Cover) -> f32 {
        self.squad().filter(|_| self.is_restricted).map_or(1.0, |squad| squad.safety(cover.point.position, self.member, self.now))
    }
}

/// `CCoverEvaluatorBase` and those made of it.
pub struct CoverSearch {
    kind: Kind,
    told: Cell<Told>,
    /// `m_inertia_time`: for so long what was found is good enough.
    lasts: u32,
    last_time: Cell<u32>,
    last_radius: Cell<f32>,
    best: Cell<f32>,
    /// `m_selected`, null if there is none.
    found: Cell<Object>,
    pub takes_smart: Cell<bool>,
    pub only_smart: Cell<bool>,
}

impl CoverSearch {
    /// What was found is good for that long, in milliseconds.
    pub(crate) fn new(kind: Kind, lasts: u32) -> Self {
        let nowhere = Vec3::new(f32::MAX, f32::MAX, f32::MAX);
        let told = Told { enemy: nowhere, my_position: nowhere, min_distance: f32::MAX, max_distance: f32::MAX, deviation: f32::MAX, cell: u32::MAX };
        CoverSearch {
            kind,
            told: Cell::new(told),
            lasts,
            last_time: Cell::new(0),
            last_radius: Cell::new(f32::MAX),
            best: Cell::new(f32::MAX),
            found: Cell::new(null_mut()),
            takes_smart: Cell::new(false),
            only_smart: Cell::new(false),
        }
    }

    /// As it was at first
    fn begins_again(&self) {
        let Self { told, last_time, last_radius, best, found, takes_smart, only_smart, .. } = Self::new(self.kind, self.lasts);
        self.told.swap(&told);
        self.last_time.swap(&last_time);
        self.last_radius.swap(&last_radius);
        self.best.swap(&best);
        self.found.swap(&found);
        self.takes_smart.swap(&takes_smart);
        self.only_smart.swap(&only_smart);
    }

    /// `inertia`: does what was found last do for this search? It does for a while, and as long as he can fire from the
    /// smart cover where he is.
    fn stays(&self, position: Vec3, radius: f32, level: &LevelGraph, his: &Searcher) -> bool {
        let is_wide_enough = self.last_radius.replace(radius) + EPS_L >= radius;
        let is_recent = his.now < self.last_time.get().wrapping_add(self.lasts);
        let fires = || his.fires.is_some_and(|fires| fires(position));
        if !(is_recent && is_wide_enough || !his.squad.is_null() && fires()) {
            return false;
        }
        let found = self.found.get();
        found.is_null() || {
            let found = his.cover(found);
            his.may_enter(found.point.position, level) && his.is_free(&found)
        }
    }

    /// `initialize`: forgets what was found.
    fn begin(&self, start: Vec3, level: &LevelGraph) -> Search {
        let told = self.told.get();
        self.found.set(null_mut());
        self.best.set(if self.kind == Kind::Angle { -1.0 } else { 1000.0 });
        let best_direction = match self.kind {
            Kind::Angle => Vec3::from_hp(covers::most_cover(level, told.cell), 0.0),
            _ => Vec3::ZERO,
        };
        Search {
            kind: self.kind,
            start,
            enemy: told.enemy,
            my_position: told.my_position,
            min_distance: told.min_distance,
            max_distance: told.max_distance,
            current_distance: start.distance_to(told.enemy),
            deviation: told.deviation,
            best_direction,
            smart_covers_only: self.only_smart.get(),
        }
    }

    /// `evaluate`: takes the cover if it is better than the best one so far.
    fn judge(&self, search: &Search, cover: &Cover, level: &LevelGraph, his: &Searcher) {
        let Cover { object, point } = *cover;
        let weight = his.safety(cover);
        if point.cell & SMART != 0 {
            if self.kind == Kind::Best && self.takes_smart.get() {
                self.judge_smart(search, object, weight, his);
            }
            return;
        }
        if self.kind == Kind::Monster && his.is_locked.is_some_and(|is_locked| is_locked(point.cell)) {
            return;
        }
        let rated = Point { position: point.position, vertex_id: point.cell, weight, after_best: object > self.found.get() };
        let teammates = || his.squad().map_or(0, |squad| squad.teammates_near(his.member, point.position));
        if let Some(value) = covers::rate(level, search, &rated, self.best.get(), teammates) {
            self.best.set(value);
            self.found.set(object);
        }
    }

    /// `evaluate_smart_cover`
    fn judge_smart(&self, search: &Search, cover: Object, weight: f32, his: &Searcher) {
        // SAFETY: that is what its highest bit says.
        let it = unsafe { &*cover.cast::<SmartCover>() };
        if !it.traits.is_combat {
            return;
        }
        let (loophole, rating) = it.best_against(search.enemy, core::ptr::eq(it, his.visited));
        if loophole.is_none() || rating >= self.best.get() {
            return;
        }
        self.best.set(rating / weight);
        self.found.set(cover);
    }

    /// `best_cover`: what is found, and whether that was not the last time's.
    fn find(&self, position: Vec3, radius: f32, tree: &Tree, level: &LevelGraph, his: &Searcher) -> (Object, bool) {
        if self.stays(position, radius, level, his) {
            return (self.found.get(), false);
        }
        let last = self.found.get();
        self.last_time.set(his.now);
        let search = self.begin(position, level);
        let look_at = |cover: &Cover| {
            if his.may_enter(cover.point.position, level) && his.is_free(cover) {
                self.judge(&search, cover, level, his);
            }
        };
        if !last.is_null() {
            let last = his.cover(last);
            let near = 3.0 * radius;
            if position.distance_to_sqr(last.point.position) < near * near {
                look_at(&last);
            }
        }
        let mut around = Vec::new();
        tree.candidates(position, radius, &mut around);
        around.into_iter().for_each(|cover| look_at(&his.cover(cover as Object)));
        (self.found.get(), true)
    }

    /// Of a mutant, which looks anew each time: near to somebody, or where they do not see it
    pub(crate) fn of_beast(is_close: bool) -> Self {
        Self::new(if is_close { Kind::CloseToEnemy } else { Kind::Monster }, 0)
    }

    /// Around `from`: against `place` or near to it, as [least, most, deviation, radius] say, but none that its pack keeps
    pub(crate) fn find_for_beast(
        &self,
        from: Vec3,
        place: Vec3,
        [least, most, deviation, radius]: [f32; 4],
        zones: *const Shared,
        id: u16,
        now: u32,
        keeps: &dyn Fn(u32) -> bool,
    ) -> Option<(u32, Vec3)> {
        self.told.set(Told::about(place, [least, most, deviation]));
        let his = Searcher {
            fires: None,
            is_locked: Some(keeps),
            zones,
            squad: core::ptr::null(),
            member: null_mut(),
            place: core::ptr::null(),
            visited: core::ptr::null(),
            now,
            id: id.into(),
            is_restricted: false,
            minds_enemies: false,
        };
        let (found, _) = self.find_here(from, radius, &his);
        (!found.is_null()).then(|| {
            let point = his.cover(found).point;
            (point.cell, point.position)
        })
    }

    pub(crate) fn tell(&self, told: Told) {
        self.told.set(told);
    }

    /// `invalidate`: the next search is a new one.
    pub(crate) fn doubt(&self) {
        self.last_time.set(0);
    }

    pub(crate) fn has_found(&self) -> bool {
        !self.found.get().is_null()
    }

    /// `best_cover` on the level that is played: a cover or null, and whether he has really looked. If not, it is what was found the time before.
    pub(crate) fn find_here(&self, position: Vec3, radius: f32, his: &Searcher) -> (Object, bool) {
        let found = level_covers::here(|covers| here::level(|level, _| self.find(position, radius, &covers.tree, level, his)));
        found.flatten().unwrap_or((null_mut(), false))
    }

    /// `best_cover_value` there
    pub(crate) fn rate_here(&self, cover: Object, position: Vec3, his: &Searcher) -> f32 {
        here::level(|level, _| self.value_of(cover, position, level, his)).unwrap_or(f32::MAX)
    }

    /// `best_cover_value`: how good this cover is, the lower the better. Forgets what was found, but not when.
    fn value_of(&self, cover: Object, position: Vec3, level: &LevelGraph, his: &Searcher) -> f32 {
        let search = self.begin(position, level);
        self.judge(&search, &his.cover(cover), level, his);
        self.best.get()
    }
}

/// The searches of a stalker
pub(crate) struct Searches {
    pub close: CoverSearch,
    pub far: CoverSearch,
    pub best: CoverSearch,
    pub angle: CoverSearch,
    pub safe: CoverSearch,
    pub ambush: CoverSearch,
}

impl Searches {
    pub fn new() -> Searches {
        Searches {
            close: CoverSearch::new(Kind::CloseToEnemy, 3000),
            far: CoverSearch::new(Kind::FarFromEnemy, 3000),
            best: CoverSearch::new(Kind::Best, 1000),
            angle: CoverSearch::new(Kind::Angle, 5000),
            safe: CoverSearch::new(Kind::Safe, 1000),
            ambush: CoverSearch::new(Kind::Ambush, 3000),
        }
    }
}

impl Searches {
    pub fn begin_again(&self) {
        [&self.close, &self.far, &self.best, &self.angle, &self.safe, &self.ambush].into_iter().for_each(CoverSearch::begins_again);
    }
}

#[cfg(not(windows))]
mod rig {
    //! For the rigs, which compare the searches with those of C++
    use super::*;
    use core::ffi::c_void;

    #[repr(u32)]
    #[derive(Clone, Copy)]
    pub enum Ask {
        /// (the place) Is he at a loophole that looks there, and can he fire right now?
        FiresFromCover,
        /// (the number of the cell) Has somebody of the pack locked it?
        IsLocked,
    }

    /// `XrRsCoverSearcher`
    #[repr(C)]
    pub struct CSearcher {
        ctx: *mut c_void,
        ask: unsafe extern "C" fn(ctx: *mut c_void, what: Ask, about: Object, a: *mut c_void) -> Object,
        zones: *const Shared,
        squad: *const Squad,
        member: Object,
        place: *const Vec3,
        visited: *const SmartCover,
        now: u32,
        id: u32,
        is_restricted: i32,
        minds_enemies: i32,
    }

    impl CSearcher {
        fn with<T>(&self, search: impl FnOnce(&Searcher) -> T) -> T {
            // SAFETY: C++ made it for this call.
            let ask = |what, about, a| unsafe { !(self.ask)(self.ctx, what, about, a).is_null() };
            search(&Searcher {
                fires: Some(&|place| ask(Ask::FiresFromCover, null_mut(), (&raw const place).cast_mut().cast())),
                is_locked: Some(&|cell| ask(Ask::IsLocked, cell as usize as Object, null_mut())),
                zones: self.zones,
                squad: self.squad,
                member: self.member,
                place: self.place,
                visited: self.visited,
                now: self.now,
                id: self.id,
                is_restricted: self.is_restricted != 0,
                minds_enemies: self.minds_enemies != 0,
            })
        }
    }

    macro_rules! entries {
        ($($(#[$doc:meta])* fn $name:ident($search:ident $(, $arg:ident: $type:ty)*) $(-> $result:ty)? $body:block)*) => {$(
            $(#[$doc])*
            /// # Safety
            /// The search is from `xr_rs_cover_search_new`, and every pointer is good for the call.
            #[no_mangle]
            pub unsafe extern "C" fn $name($search: &CoverSearch $(, $arg: $type)*) $(-> $result)? $body
        )*};
    }

    entries! {
        /// Only the rigs ask that: how good what was found is.
        fn xr_rs_cover_search_best(search) -> f32 {
            search.best.get()
        }
    }
}

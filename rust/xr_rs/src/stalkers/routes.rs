//! How a stalker gets to the loophole that is wanted of him: by which one he goes into a smart cover, from one to the
//! next and out again. From `stalker_movement_manager_smart_cover_loopholes.cpp`.
//!
//! A route has all stops from where he is to where he should be. The world outside of the cover is a stop too.
//!
//! Whether a passage can be used is asked of a script, which may do anything and may fail. So nothing is borrowed then,
//! and the route is as far as it got.

use super::himself::Himself;
use super::smart_covers::{Cover, Description, Loophole, Name, Passage, Step, Stop};
use crate::math::random::Random;
use crate::math::{Matrix, Vec3};
use crate::navigation::ffi::{with, CLevel};
use crate::navigation::steering::{self, Entrance};
use crate::stop::{if_thrown, until_thrown};
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::ptr::{null, NonNull};

/// What the game is asked.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    /// (function, what it is told) What does this script say?
    Allows,
    /// ([`Vec3`]) Does nothing stand between him and this place?
    Sees,
    /// ([`Vec3`]) Fills in to which place on the level he goes outside, if no other was wanted.
    Destination,
    /// ([`Description`]) There is no way between the loopholes. The game ends.
    NoWay,
}

/// The game, for one call.
#[repr(C)]
pub struct CHost {
    ctx: *mut c_void,
    ask: unsafe extern "C" fn(ctx: *mut c_void, what: Ask, a: *const c_void, b: *const c_void) -> *const c_void,
    himself: *const Himself,
    level: *const CLevel,
    /// The generator that all share, drawn from directly.
    random: *mut Random,
    thrown: Cell<i32>,
}

impl CHost {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(ctx: *mut c_void, ask: unsafe extern "C" fn(ctx: *mut c_void, what: Ask, a: *const c_void, b: *const c_void) -> *const c_void, himself: *const Himself, level: *const CLevel, random: *mut Random) -> Self {
        CHost { ctx, ask, himself, level, random, thrown: Cell::new(0) }
    }
}

/// How he should stand at the end of a way that leads into another cover: `eBodyStateStand`
const STANDS: u32 = 1;

#[derive(Clone, Copy)]
pub(super) struct Game<'a> {
    host: &'a CHost,
    /// The covers where he is and where he should be when this call began. A script may change that.
    here: Option<&'a Cover>,
    there: Option<&'a Cover>,
}

/// Where he is, or where he should be
#[derive(Clone, Copy)]
enum End {
    Here,
    There,
}

impl<'a> Game<'a> {
    /// # Safety
    /// The host is what `src/xrGame/stalker_movement_manager_smart_cover_loopholes.cpp` makes.
    pub(super) unsafe fn new(host: *const CHost) -> Self {
        let host = &*host;
        let moves = (*host.himself).moves();
        Game { host, here: moves.now().cover(), there: moves.wanted().cover() }
    }

    fn himself(self) -> &'a Himself {
        // SAFETY: as promised to new()
        unsafe { &*self.host.himself }
    }

    fn ask(self, what: Ask, a: *const c_void, b: *const c_void) -> *const c_void {
        // SAFETY: as promised to new()
        let answer = unsafe { (self.host.ask)(self.host.ctx, what, a, b) };
        if_thrown(self.host.thrown.get() != 0);
        answer
    }

    fn is_same_cover(self) -> bool {
        self.here.map(core::ptr::from_ref) == self.there.map(core::ptr::from_ref)
    }

    /// Only asked while there is such a cover
    fn loophole(self, which: End) -> Option<&'a Loophole> {
        let moves = self.himself().moves();
        let orders = if let End::Here = which { moves.now() } else { moves.wanted() };
        // SAFETY: the description of the cover keeps it
        unsafe { self.himself().loophole(orders).as_ref() }
    }

    /// `applicable`
    fn is_open(self, passage: &Passage) -> bool {
        !self.ask(Ask::Allows, passage.condition.entry(), passage.about.entry()).is_null()
    }

    fn sees(self, place: Vec3) -> bool {
        !self.ask(Ask::Sees, (&raw const place).cast(), null()).is_null()
    }

    fn destination(self) -> Vec3 {
        self.himself().moves().wanted().place().unwrap_or_else(|| {
            let mut place = Vec3::ZERO;
            self.ask(Ask::Destination, (&raw mut place).cast(), null());
            place
        })
    }

    /// `loophole_path`
    fn route(self, cover: &Cover, from: Stop, to: Stop) -> (Vec<Stop>, f32) {
        cover.description.route(from, to).unwrap_or_else(|| {
            self.ask(Ask::NoWay, (&raw const *cover.description).cast(), null());
            (Vec::new(), 0.0)
        })
    }

    /// `animation()`: any of a passage.
    fn step(self, passage: &Passage) -> Option<NonNull<Step>> {
        // SAFETY: the engine's generator, which no other call here uses now
        passage.step(None, unsafe { &mut *self.host.random }).map(NonNull::from)
    }
}

fn name_of(loophole: Option<&Loophole>) -> Option<Name> {
    loophole.map(|loophole| loophole.name)
}

/// Where somebody can leave a cover.
struct Exit<'d> {
    passage: &'d Passage,
    place: Vec3,
}

/// `nearest_action`: the passage that begins the nearest to where he wants to go, of those that can be used and that he
/// sees. `body`: how he should stand at its end, if possible.
fn nearest_exit<'d>(game: Game, cover: &Cover, from: &'d Description, loophole: Name, to: Vec3, body: u32) -> Option<Exit<'d>> {
    let (mut entrances, mut owners) = (Vec::new(), Vec::new());
    for passage in from.passages(Stop::At(loophole), Stop::Exit) {
        if game.is_open(passage) {
            for step in &passage.steps {
                entrances.push(Entrance { place: step.place, body: step.body, has_animation: step.is_animated });
                owners.push(&**passage);
            }
        }
    }
    let form: Matrix = cover.form();
    // SAFETY: the level is there as long as its covers are
    let found = unsafe {
        with(game.host.level, |level| steering::nearest_entrance(level, &form, &entrances, to, Some(body), |place| game.sees(place)))
    };
    found.map(|(i, spot)| Exit { passage: owners[i], place: spot.place })
}

/// What comes next on the route: `go_next_loophole`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Next {
    /// He is where he should be.
    Stay,
    Enter,
    Leave,
    Change,
}

/// The way of one stalker.
#[derive(Default)]
pub struct Route {
    /// `m_path`
    stops: RefCell<Vec<Stop>>,
    /// How he gets to the next stop: `m_current_transition`, and one of its animations. Their addresses are good as long
    /// as the cover is.
    passage: Cell<Option<NonNull<Passage>>>,
    step: Cell<Option<NonNull<Step>>>,
}

impl Route {
    fn stop(&self, i: usize) -> Option<Stop> {
        self.stops.borrow().get(i).copied()
    }

    pub fn length(&self) -> u32 {
        self.stops.borrow().len() as u32
    }

    /// `current_transition().animation()`: a step to the next stop, which has to be found first if he is to go elsewhere
    /// now. `body`: how he should stand at its end, if possible. Else it is any.
    pub(super) fn next_step(&self, game: Game, body: Option<u32>) -> Option<&Step> {
        self.refresh(game);
        // SAFETY: the passage is there as long as the cover, and nobody else uses the engine's generator now
        unsafe { self.passage.get()?.as_ref().step(body, &mut *game.host.random) }
    }

    /// The same for `exit_transition`: does he leave the cover then?
    pub(super) fn is_leaving(&self, game: Game) -> bool {
        self.refresh(game);
        self.leaves()
    }

    /// Does he leave the cover next?
    pub fn leaves(&self) -> bool {
        self.stop(1) == Some(Stop::Exit)
    }

    fn set(&self, stops: Vec<Stop>) {
        *self.stops.borrow_mut() = stops;
    }

    fn take(&self, passage: Option<&Passage>, game: Game) {
        self.passage.set(passage.map(NonNull::from));
        self.step.set(passage.and_then(|passage| game.step(passage)));
    }

    /// Does the route lead from where he is to where he should be?
    fn is_right(&self, game: Game) -> bool {
        let Some(first) = self.stop(0) else { return false };
        let here = game.here.and_then(|_| name_of(game.loophole(End::Here)));
        if first != here.map_or(Stop::Enter, Stop::At) {
            return false;
        }
        let there = if game.is_same_cover() { name_of(game.loophole(End::There)) } else { None };
        self.stops.borrow().last() == Some(&there.map_or(Stop::Exit, Stop::At))
    }

    /// `try_actualize_path`: finds the route again if it is not the right one any more.
    fn refresh(&self, game: Game) {
        if self.is_right(game) {
            return;
        }
        match (game.here, game.there) {
            (None, None) => {}
            (None, Some(there)) => self.enter(there, game),
            (Some(here), None) => self.leave(here, None, game),
            (Some(here), Some(there)) if !game.is_same_cover() => self.leave(here, Some(there), game),
            (Some(here), Some(_)) => self.move_inside(here, game),
        }
    }

    /// `take_first_step`: the first passage to the next stop that can be used. If scripts allow none he takes the first
    /// one anyway, for which C++ had none.
    fn take_first(&self, cover: &Cover, game: Game) {
        let (Some(from), Some(to)) = (self.stop(0), self.stop(1)) else { return self.take(None, game) };
        let passages = cover.description.passages(from, to);
        let open = passages.iter().find(|passage| game.is_open(passage)).or(passages.first());
        self.take(open.map(|passage| &**passage), game);
    }

    /// `build_enter_path`
    fn enter(&self, there: &Cover, game: Game) {
        self.set(Vec::new());
        let wanted = name_of(game.loophole(End::There)).map_or(Stop::Exit, Stop::At);
        let (mut stops, _) = way_in(there, game.himself().own_place(), wanted, game);
        stops.insert(0, Stop::Enter);
        self.set(stops);
        self.take_first(there, game);
    }

    /// `build_exit_path` and `build_exit_path_to_cover`. `next`: the cover to which he goes then.
    fn leave(&self, here: &Cover, next: Option<&Cover>, game: Game) {
        self.set(Vec::new());
        let from = name_of(game.loophole(End::Here)).map_or(Stop::Enter, Stop::At);
        let inside = next.map(|cover| (cover, game.loophole(End::There)));
        let to = match inside {
            None => game.destination(),
            Some((cover, loophole)) => loophole.map_or(cover.form().c, |loophole| cover.form().transform_tiny(loophole.place)),
        };
        let body = if next.is_some() { STANDS } else { game.himself().moves().wanted().body.get() };
        let description = &*here.description;
        let (mut best, mut chosen, mut out) = (f32::MAX, None, to);
        for door in description.loopholes.iter().filter(|loophole| loophole.can_leave) {
            let (stops, cost) = game.route(here, from, Stop::At(door.name));
            let cost = cost + description.cost(Stop::At(door.name), Stop::Exit);
            let exit = nearest_exit(game, here, description, door.name, to, body);
            // Without one, C++ went on with the place of the loophole before
            out = exit.as_ref().map_or(out, |exit| exit.place);
            let further = match inside {
                None => out.distance_to(to),
                Some((cover, loophole)) => way_in(cover, out, name_of(loophole).map_or(Stop::Exit, Stop::At), game).1,
            };
            let cost = cost + further;
            // A cost that is not a number counts as low
            if !(cost >= best) {
                (best, chosen) = (cost, exit);
                self.set(stops);
            }
        }
        self.stops.borrow_mut().push(Stop::Exit);
        if next.is_none() {
            self.take_first(here, game);
        } else {
            self.take(chosen.map(|exit| exit.passage), game);
        }
    }

    /// `build_path_inside`
    fn move_inside(&self, here: &Cover, game: Game) {
        let from = name_of(game.loophole(End::Here)).map_or(Stop::Enter, Stop::At);
        let to = name_of(game.loophole(End::There)).map_or(Stop::Exit, Stop::At);
        self.set(game.route(here, from, to).0);
        self.take_first(here, game);
    }

    fn next(&self, game: Game) -> Next {
        self.refresh(game);
        match (self.stop(0), self.stop(1)) {
            (_, None) => Next::Stay,
            (Some(Stop::Enter), _) => Next::Enter,
            (_, Some(Stop::Exit)) => Next::Leave,
            _ => Next::Change,
        }
    }

    /// The loophole that comes next, in the cover where he is or goes in.
    fn next_loophole<'a>(&self, game: Game<'a>) -> Option<&'a Loophole> {
        game.here.or(game.there)?.description.at(self.stop(1)?)
    }
}

/// `enter_path`: the loophole by which it is the shortest to the one that is wanted, and what that costs.
fn way_in(cover: &Cover, from: Vec3, wanted: Stop, game: Game) -> (Vec<Stop>, f32) {
    let form = cover.form();
    let (mut best, mut route) = (f32::MAX, Vec::new());
    for door in cover.description.loopholes.iter().filter(|loophole| loophole.can_enter) {
        let (stops, inside) = game.route(cover, Stop::At(door.name), wanted);
        let cost = form.transform_tiny(door.place).distance_to(from) + inside;
        // A cost that is not a number counts as low
        if !(cost >= best) {
            (best, route) = (cost, stops);
        }
    }
    (route, best)
}

pub(super) mod ffi {
    //! For `src/xrGame/stalker_movement_manager_smart_cover_loopholes.cpp`, declared in `src/xrGame/xr_rs_stalker_covers.h`.
    use super::*;

    fn address<T>(it: Option<NonNull<T>>) -> *const T {
        it.map_or(null(), |it| it.as_ptr())
    }

    macro_rules! entries {
        ($($(#[$doc:meta])* fn $name:ident($route:ident $(, $arg:ident: $type:ty)*) $(-> $result:ty)? $body:block)*) => {$(
            $(#[$doc])*
            /// # Safety
            /// The route is from `xr_rs_stalker_moves_route`, and every pointer is good for the call.
            #[no_mangle]
            pub unsafe extern "C" fn $name($route: &Route $(, $arg: $type)*) $(-> $result)? $body
        )*};
    }

    entries! {
        fn xr_rs_smart_route_refresh(route, host: *const CHost) {
            until_thrown(|| route.refresh(Game::new(host)));
        }
        /// Finds the route again if it has to be another one. Returns what he has to do next, and where.
        fn xr_rs_smart_route_next(route, host: *const CHost, loophole: *mut *const Loophole) -> Next {
            let mut next = Next::Stay;
            until_thrown(|| {
                let game = Game::new(host);
                next = route.next(game);
                *loophole = route.next_loophole(game).map_or(null(), |loophole| loophole);
            });
            next
        }
        fn xr_rs_smart_route_length(route) -> u32 {
            route.length()
        }
        /// The name of a stop. Null outside of the cover.
        fn xr_rs_smart_route_stop(route, i: u32) -> Name {
            if let Some(Stop::At(name)) = route.stop(i as usize) { name } else { Name::NONE }
        }
        /// The loophole that comes next. Null if it is not one of this cover.
        fn xr_rs_smart_route_loophole(route, cover: *const Cover) -> *const Loophole {
            route.stop(1).and_then(|stop| (*cover).description.at(stop)).map_or(null(), |loophole| loophole)
        }
        /// How he gets to the next stop. Null if there is none.
        fn xr_rs_smart_route_passage(route) -> *const Passage {
            address(route.passage.get())
        }
        fn xr_rs_smart_route_step(route) -> *const Step {
            address(route.step.get())
        }
        /// He is out of the cover.
        fn xr_rs_smart_route_end(route) {
            route.passage.set(None);
            route.step.set(None);
        }
    }
}

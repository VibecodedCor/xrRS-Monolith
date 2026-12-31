//! What a stalker sees, fires at and looks at from smart covers, and at which loophole he shall be. From
//! `stalker_movement_manager_smart_cover*.cpp`, `stalker_movement_params.cpp` and `smart_cover_animation_planner.cpp`.
//!
//! Rust has all that is needed for this: the covers, what is wanted of him, whom he remembers and where he looks. So the
//! rules of smart covers ([`rules::smart_covers`](crate::rules::smart_covers)), the plans ([`super::cover_plans`]) and the
//! ways ([`super::routes`]) ask here first, and the game only for the rest.

use super::himself::Himself;
use super::looks::sort;
use super::moves::{Orders, RUNS};
use super::routes::Route;
use super::smart_covers::{Cover, Loophole};
use crate::math::Vec3;
use crate::npc_memory::mind::Ask as MindAsk;
use crate::npc_memory::Object;
use crate::rules::smart_covers::{edge_of_view, Ask, Look, Target};
use crate::rules::Game;
use core::cell::Cell;
use core::ptr::null;

/// How it goes with smart covers. C++ reads and writes the first part in place, `XrRsCoverVisit`.
#[repr(C)]
pub struct Visit {
    /// This close to a loophole he looks where it looks.
    pub near: Cell<f32>,
    /// He plays the animation with which he goes in.
    pub(super) is_entering: Cell<bool>,
    /// He walks between loopholes, without an animation.
    pub(super) is_between: Cell<bool>,
    /// What a script said last about whether he decides himself what to do
    pub(crate) wants_default: Cell<bool>,
    pub(super) checks_for_kill: Cell<bool>,
    /// He decides himself, because of the fight that he is in.
    pub(super) fights_here: Cell<bool>,
    spare: [u8; 3],

    pub route: Route,
}

impl Default for Visit {
    fn default() -> Self {
        let no = || Cell::new(false);
        Visit {
            near: Cell::new(4.0),
            is_entering: no(),
            is_between: no(),
            wants_default: no(),
            checks_for_kill: no(),
            fights_here: no(),
            spare: [0; 3],
            route: Route::default(),
        }
    }
}

impl Himself {
    /// Has the rules of smart covers play with a game that asks him first.
    ///
    /// # Safety
    /// As for [`Himself::play`].
    pub unsafe fn visit<T>(&self, game: Game<Ask>, rules: impl FnOnce(Game<Ask>) -> T) -> T {
        rules(Game(&|what, a, b| self.answer_in_cover(what, a, b).unwrap_or_else(|| game.ask(what, a, b))))
    }

    /// `cover_loophole`: the one that he was told to take, or else the one that he chooses. Only for what is wanted of him
    /// one is chosen; what he does has the one that was chosen when he began with it. Null: there is none.
    pub fn loophole(&self, orders: &Orders) -> *const Loophole {
        if let Some(told) = orders.told_loophole() {
            return told;
        }
        if let Some(cover) = orders.cover() {
            if orders.begin_choice(self.now) {
                orders.choose(cover.best(self.hides_from(), None).0.map_or(null(), |best| best));
            }
        }
        orders.chosen_loophole()
    }

    /// Where he is, or shall be
    fn post<'c>(&self, orders: &'c Orders) -> Option<(&'c Cover, &'c Loophole)> {
        // SAFETY: the description of the cover keeps it
        Some((orders.cover()?, unsafe { self.loophole(orders).as_ref() }?))
    }

    pub fn own_place(&self) -> Vec3 {
        self.game().fill(MindAsk::Position, self.mind().own)
    }

    pub(super) fn place_of(&self, thing: Object) -> Vec3 {
        self.game().fill(MindAsk::Position, thing)
    }

    /// `memory_position`: the middle of the world for somebody unknown
    fn remembered_place(&self, who: Object) -> Vec3 {
        self.remember(who);
        self.remembered_at()
    }

    /// `position_to_cover_from`: what he shall fire at, or else the enemy
    fn hides_from(&self) -> Vec3 {
        let wanted = self.moves().wanted();
        if let Some(place) = wanted.fire_place() {
            return place;
        }
        let thing = wanted.fire_object();
        if thing != 0 {
            return if self.remember(thing) { self.remembered_at() } else { self.place_of(thing) };
        }
        match self.enemy() {
            0 => self.own_place(),
            enemy => self.remembered_place(enemy),
        }
    }

    /// `enemy_in_fov`: could he fire from this cover at the enemy, or at the place that he was told?
    fn could_fire(&self) -> bool {
        let now = self.moves().now();
        let Some(cover) = now.cover() else { return false };
        let place = now.fire_place().or_else(|| match self.enemy() {
            0 => None,
            enemy => Some(self.remembered_place(enemy)),
        });
        let Some(place) = place else { return false };
        cover.best(place, Some(cover.traits.enter_distance)).0.is_some()
            || self.post(now).is_some_and(|(cover, loophole)| cover.sees(loophole, false, place) && cover.reaches(loophole, place))
    }

    /// Where that is which he fires at.
    fn place_of_target(&self, target: Target) -> Option<Vec3> {
        let now = self.moves().now();
        match target {
            Target::Place => now.fire_place(),
            Target::Thing => Some(self.place_of(now.fire_object())),
            _ => Some(self.remembered_place(self.enemy())),
        }
    }

    /// Can it be seen from the loophole? None: he is at none, and the game knows better.
    fn is_in_view(&self, target: Target) -> Option<bool> {
        let (cover, loophole) = self.post(self.moves().now())?;
        Some(cover.sees(loophole, false, self.place_of_target(target)?))
    }

    /// `nearest_loophole_direction`
    fn look_aside(&self, target: Target) -> Option<()> {
        let (cover, loophole) = self.post(self.moves().now())?;
        let place = self.place_of_target(target)?;
        let direction = edge_of_view(&cover.form(), loophole.place, loophole.direction, loophole.view, place);
        self.look(sort::DIRECTION, direction, 0, true, false);
        Some(())
    }

    fn look_at(&self, target: Target, how: Look) -> Option<()> {
        match (target, how) {
            (Target::Nothing | Target::RememberedThing, _) => self.look_along_animation(),
            (_, Look::Aside) => return self.look_aside(target),
            (Target::Place, _) | (_, Look::Remembered) => self.look(sort::POSITION, self.place_of_target(target)?, 0, true, false),
            (Target::Thing, _) => self.look(sort::FIRE_OBJECT, Vec3::ZERO, self.moves().now().fire_object(), true, false),
            (Target::Enemy, _) => self.look(sort::FIRE_OBJECT, Vec3::ZERO, self.enemy(), true, false),
        }
        Some(())
    }

    fn look_along_animation(&self) {
        self.look(sort::ANIMATION_DIRECTION, Vec3::ZERO, 0, true, false);
    }

    /// None: only the game knows, or can do it.
    pub fn answer_in_cover(&self, what: Ask, a: u32, b: u32) -> Option<u32> {
        let (now, wanted, visit) = (self.moves().now(), self.moves().wanted(), self.moves().visit());
        let yes = |answer: bool| Some(answer.into());
        let done = |(): ()| Some(0);
        match what {
            // ---- where he is ----
            Ask::IsInCover => yes(now.cover().is_some()),
            Ask::IsCoverWanted => yes(wanted.cover().is_some()),
            Ask::IsCoverThere => yes(now.is_same_cover(wanted)),
            Ask::IsAtLoophole => yes(self.loophole(now) == self.loophole(wanted)),
            Ask::HasLoopholeThere => yes(!self.loophole(wanted).is_null()),
            Ask::RouteLength => Some(visit.route.length()),
            Ask::IsExitNext => yes(visit.route.leaves()),
            Ask::IsBetween => yes(visit.is_between.get()),
            Ask::StopWalk => done(visit.is_between.set(false)),
            Ask::Run => done(wanted.movement.set(RUNS)),
            Ask::RunBetween => done(now.movement.set(RUNS)),
            Ask::CanFireHere => yes(now.cover()?.traits.can_fire),
            Ask::CanFire => yes(wanted.cover()?.traits.can_fire),

            // ---- on the way ----
            Ask::IsRouteWalkable => yes(self.journey().is_actual()),
            Ask::IsPathReady => yes(self.journey().smooth().is_actual()),
            Ask::DistanceLeft => Some(self.journey().smooth().rest().to_bits()),
            Ask::HasArrived => yes(self.journey().is_completed()),

            // ---- what is wanted ----
            Ask::ScriptWantsDefault => yes(visit.wants_default.get()),
            Ask::FightsHere => yes(visit.fights_here.get()),
            Ask::ChecksForKill => yes(visit.checks_for_kill.get()),
            Ask::TakeTarget => done(now.fire_as(wanted)),
            Ask::HasPlace => yes(now.fire_place().is_some()),
            Ask::HasThing => yes(now.fire_object() != 0),

            // ---- whom he sees ----
            Ask::HasEnemy => yes(self.enemy() != 0),
            Ask::SeesEnemy => yes(self.sees(self.enemy())),
            Ask::SeesEnemyFromHere => yes(self.could_fire()),
            Ask::EnemyCount => Some(self.squad()?.enemy_count()),
            Ask::IsTargetInView => yes(self.is_in_view(Target::from(a))?),

            // ---- where he looks ----
            Ask::LookAt => done(self.look_at(Target::from(a), Look::from(b))?),
            Ask::LookAlongAnimation => done(self.look_along_animation()),
            Ask::LookAlongPath => done(self.look(sort::PATH_DIRECTION, Vec3::ZERO, 0, false, false)),
            Ask::LooksThere => yes(self.looks_there()),
            Ask::HeadSpeed => Some(self.head().speed.to_bits()),
            Ask::SetHeadSpeed => done(self.set_head_speed(f32::from_bits(a))),
            _ => None,
        }
    }
}

mod ffi {
    
    
    
    

    macro_rules! entries {
        ($($(#[$doc:meta])* fn $name:ident($himself:ident $(, $arg:ident: $type:ty)*) $(-> $result:ty)? $body:block)*) => {$(
            $(#[$doc])*
            /// # Safety
            /// `himself` is as for [`Himself::play`], and every other pointer is good for the call.
            #[no_mangle]
            pub unsafe extern "C" fn $name($himself: &Himself $(, $arg: $type)*) $(-> $result)? $body
        )*};
    }

    entries! {
    }
}

//! What scripts ask one mutant and have it do: `src/scripts/creatures.rs` has the functions

use super::super::common::Mutant as Common;
use super::super::controls::ffi::{xr_rs_mutant_motions_order, xr_rs_mutant_motions_order_named};
use super::super::controls::motions::Order as Played;
use super::super::kind::Event;
use super::super::powers::aura::Aura;
use super::super::states::kinds::Whole as Kin;
use super::super::states::tree::Deed as Thought;
use super::super::tables::Anim;
use super::*;
use crate::scripts::bind::offer::Text;

/// A mutant as scripts know it. It is there as long as its object.
#[derive(Clone, Copy)]
pub(crate) struct Told(pub(super) &'static Beast);

/// Where everything is that one has
pub(crate) struct Mutant {
    pub it: Told,
    pub common: &'static Common,
    pub knows: &'static super::super::knows::Shown,
    pub controls: &'static Controls,
    pub home: &'static Home,
    pub melee: &'static Melee,
    /// What harms the mind, what shines, what burns, and the one without a name
    pub auras: [&'static Aura; 4],
    pub attack_on_move: *mut Rush,
    /// How bad a fight has to look for it to panic, and how bad for others of its kind
    pub panic: *mut [f32; 2],
}

/// What scripts have for somebody. Null if that one is not there or going to be destroyed
pub(crate) unsafe fn face(who: Who) -> *mut GameObject {
    game().face(who)
}

fn says(line: &str) {
    game().log(line);
}

impl Told {
    /// None for all others
    pub(crate) unsafe fn of(who: Who) -> Option<Told> {
        game().beast(who).as_ref().map(Told)
    }

    pub(crate) fn shows(self) -> Mutant {
        let beast = self.0;
        Mutant {
            it: self,
            common: &beast.common,
            knows: &beast.knows.shown,
            controls: &beast.controls,
            home: &beast.home,
            melee: &beast.melee,
            auras: core::array::from_fn(|which| &beast.harms[which].aura),
            attack_on_move: beast.on_move.as_ptr(),
            panic: beast.panic.get(),
        }
    }

    pub(crate) unsafe fn kind(self) -> Option<&'static Kind> {
        self.0.kind()
    }

    pub(crate) fn is_zombie(self) -> bool {
        self.0.common.is_a(Kin::Zombie)
    }

    pub(crate) fn rank(self) -> i32 {
        self.0.nature.get().rank
    }

    pub(crate) unsafe fn is_scripted(self) -> bool {
        self.0.is_scripted()
    }

    pub(crate) fn looks(self) -> Vec3 {
        self.0.object.direction()
    }

    pub(crate) unsafe fn to_actor(self) -> f32 {
        self.0.place().distance_to(object(game().actor()).position())
    }

    /// Is it at the end of its way, is that still the one that it wants, and how fast is its body?
    pub(crate) unsafe fn goes(self) -> (bool, bool, f32) {
        (self.0.is_way_done(), self.0.is_way_actual(), self.0.real_speed())
    }

    /// False if it has no states
    pub(crate) unsafe fn state(self, state: &mut i32) -> bool {
        let thinks = !self.0.mind.get().is_null();
        if thinks {
            *state = self.0.thinks(Thought::State, 0) as i32;
        }
        thinks
    }

    /// The cell stays as it is if there is no cover.
    pub(crate) unsafe fn cover(self, enemy: &Vec3, least: f32, most: f32, cell: &mut u32) -> bool {
        const RADIUS: f32 = 30.0;
        let wish = CoverWish { from: self.0.place(), place: *enemy, least, most, deviation: 0.0, radius: RADIUS, is_close: false };
        if let Some(found) = self.0.cover(&wish) {
            *cell = found.cell;
        }
        true
    }

    pub(crate) unsafe fn live_on_path(self, path: Text, radii: &[f32; 3], is_aggressive: bool) {
        self.0.has_home_on(path.0, radii, is_aggressive)
    }

    pub(crate) unsafe fn live_at(self, cell: u32, radii: &[f32; 3], is_aggressive: bool) {
        self.0.has_home_at(cell, radii, is_aggressive)
    }

    pub(crate) fn no_home(self) {
        self.0.home.remove()
    }

    pub(crate) fn order_animation(self, animation: u32, variant: u32) {
        match xr_rs_mutant_motions_order(&self.0.controls, animation, variant, true) {
            Played::NoSuchAnimation => says("![CControlAnimationBase] wrong animation id."),
            Played::NoSuchVariant => says("![CControlAnimationBase] wrong animation index."),
            _ => (),
        }
    }

    pub(crate) unsafe fn order_animation_named(self, name: Text) {
        if matches!(xr_rs_mutant_motions_order_named(&self.0.controls, name.0), Played::NotFound) {
            says(&format!("![CControlAnimationBase] override animation {} not found.", String::from_utf8_lossy(name.bytes())));
        }
    }

    /// False if it has no model
    pub(crate) unsafe fn set_strikes(self, left: Text, right: Text) -> bool {
        let is_there = !self.0.object.visual().is_null();
        if is_there {
            self.0.controls.set_strikes([left, right].map(|name| models::motion(self.0.moves(), name.0)));
        }
        is_there
    }

    pub(crate) unsafe fn capture(self, which: u32) {
        self.0.steers(|controls| {
            if controls.may_start(which) {
                controls.capture(part::ABILITIES, which);
            }
        })
    }

    pub(crate) unsafe fn release(self, which: u32) {
        self.0.steers(|controls| {
            if self.0.controls.has_captor(which, part::ABILITIES) {
                controls.release(part::ABILITIES, which);
            }
        })
    }

    pub(crate) unsafe fn try_jump(self, place: &Vec3, force: f32, skips_prepare: bool) -> bool {
        self.0.steers(|controls| controls.tries_jump(*place, force, skips_prepare))
    }

    pub(crate) unsafe fn try_control(self, which: u32) -> bool {
        self.0.steers(|controls| controls.does(Order::Try, which, 0)) != 0
    }

    // ---- bloodsuckers

    pub(crate) unsafe fn show_sucker(self, state: i32) {
        self.0.happens(Event::IsShown, state as u32, 0);
    }

    pub(crate) unsafe fn hides(self, on: bool) {
        self.0.hides(on)
    }

    /// The player sees with its eyes.
    pub(crate) unsafe fn lends_eyes(self, on: bool) {
        self.0.lend_eyes(on)
    }

    pub(crate) unsafe fn is_predator(self, on: bool) {
        self.0.happens(Event::IsChanged, on.into(), 0);
    }

    pub(crate) fn sleep_sucker(self, variant: u32) {
        xr_rs_mutant_motions_order(&self.0.controls, Anim::SleepStanding as u32, variant, false);
    }

    /// Null for who is not alive and never was
    unsafe fn somebody(who: Who) -> Who {
        if game().life_of(who).is_some() { who } else { null() }
    }

    pub(crate) unsafe fn drag(self, whom: Who, bone: Text, place: &Vec3, force: f32) {
        if let Some(sucker) = self.0.kind().and_then(Kind::sucker) {
            super::super::powers::bloodsucker::xr_rs_mutant_sucker_has_to_drag(sucker, Self::somebody(whom), bone.0, place, force);
        }
    }

    pub(crate) unsafe fn fight(self, whom: Who) {
        self.0.knows.shown.script_enemy.set(Self::somebody(whom));
    }

    // ---- poltergeists, controllers and zombies

    pub(crate) fn is_hidden(self) -> bool {
        self.0.common.is_invisible.get()
    }

    /// 1 with flames, 2 with things that it lifts
    pub(crate) unsafe fn ghost_attacks(self) -> i32 {
        if self.0.kind().and_then(Kind::ghost).is_some_and(|ghost| ghost.settings.get().burns) { 1 } else { 2 }
    }

    /// False if it cannot pull the player now
    pub(crate) unsafe fn pull(self) -> bool {
        self.0.happens(Event::Pulls, 0, 0) != 0
    }

    pub(crate) unsafe fn fall(self) -> bool {
        self.0.happens(Event::Falls, 0, 0) != 0
    }

    pub(crate) unsafe fn rise(self) {
        self.0.happens(Event::Rises, 0, 0);
    }
}

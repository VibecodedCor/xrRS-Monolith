//! Bloodsuckers: how well one is seen, which body it has, how much it wants blood, how it drinks and what it drags away:
//! `CAI_Bloodsucker` and `CStateManagerBloodsucker`

use crate::math::scalar::{clamp, similar};
use crate::math::{Vec3, EPS};
use crate::mutants::controls::host::{Place, Somebody};
use crate::mutants::controls::{part, Motions};
use crate::mutants::kind::{Call, Deed};
use crate::mutants::settings::{self, change, FromScript, Name};
use crate::mutants::states::Ask as Wish;
use core::cell::Cell;

/// `CAI_Bloodsucker::EBloodsuckerSounds`
mod sound {
    use crate::mutants::kind::sound::CUSTOM;
    pub const GRASP: u32 = CUSTOM;
    pub const SUCKING: u32 = CUSTOM | 1;
    pub const BITE: u32 = CUSTOM | 2;
    pub const VISIBILITY: u32 = CUSTOM | 6;
}

/// `CAI_Bloodsucker::visibility_t`, which scripts have the numbers of
mod seen {
    pub const UNSET: i32 = -1;
    pub const NOT: i32 = 0;
    pub const PARTLY: i32 = 1;
    pub const FULLY: i32 = 2;
}

/// `CAI_Bloodsucker::EForcedBody`: what a script wants
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // C++ makes them
pub enum Body {
    Any,
    Usual,
    Predator,
}

/// `SBloodsucker`
#[repr(C)]
pub struct Bloodsucker {
    pub(in crate::mutants) settings: Cell<settings::Bloodsucker>,
    /// How much it wants blood, from 0 to 1
    thirst: Cell<f32>,
    seen: Cell<i32>,
    /// By a script
    forced_seen: Cell<i32>,
    /// When that changed
    seen_since: Cell<u32>,
    ran_away: Cell<u32>,
    /// It hits the enemy so often before it drinks, and so much more or less often than usual.
    hits: Cell<u32>,
    more_hits: Cell<i32>,
    forced_body: Cell<Body>,
    is_predator: Cell<bool>,
    /// By a script: at the next chance, or never
    pub(crate) is_forced_to_drink: Cell<bool>,
    pub(crate) may_not_drink: Cell<bool>,
    /// By a script: nothing stops it.
    pub(crate) has_no_body: Cell<bool>,
    /// A script had it drag somebody away and jump. It stays so.
    has_to_drag: Cell<bool>,
    /// It has not yet begun to play how it does that.
    drags: Cell<bool>,
    /// Where it jumps then, and with which force
    jumps_to: Cell<Vec3>,
    jump_force: Cell<f32>,
    /// Whom it drags, and by which bone. C++ has both.
    victim: Cell<Somebody>,
    victim_bone: Cell<Name>,
    /// `anim_triple_vampire`
    drinking: Cell<Motions>,
}

/// For scripts
impl Bloodsucker {
    /// `get_visibility_state`
    pub(crate) fn shows(&self) -> i32 {
        match self.forced_seen.get() {
            seen::UNSET => self.seen.get(),
            forced => forced,
        }
    }

    /// The game does not draw it.
    pub(in crate::mutants) fn is_unseen(&self) -> bool {
        self.seen.get() == seen::NOT
    }

    /// How long it stays as it is at least
    pub(crate) fn set_visibility_delay(&self, delay: f32) {
        change(&self.settings, |all| all.visibility_delay.take(delay));
    }
}

impl Bloodsucker {
    /// As the constructor leaves it
    pub(in crate::mutants) fn new(blank: Bloodsucker) -> Bloodsucker {
        blank.forced_seen.set(seen::UNSET);
        blank
    }

    pub(in crate::mutants) fn load(&self, settings: settings::Bloodsucker, call: &Call) {
        self.settings.set(settings);
        self.count_hits_again(call);
        self.seen.set(seen::UNSET);
        self.seen_since.set(0);
    }

    /// `reinit`
    pub(in crate::mutants) fn begins(&self, drinking: Motions, call: &Call) {
        self.drinking.set(drinking);
        self.forced_seen.set(seen::UNSET);
        self.thirst.set(0.0);
        self.is_forced_to_drink.set(false);
        self.may_not_drink.set(false);
        self.is_predator.set(false);
        self.forced_body.set(Body::Any);
        self.hide(true, call);
    }

    /// `update_invisibility`: how well one could see it from where its enemy is
    fn choose_visibility(&self, now: u32, is_alive: bool, distance: Option<f32>) -> i32 {
        const HIDES_FOR: f32 = 3000.0;
        let settings = self.settings.get();
        let (now, ran_away) = (now as f32, self.ran_away.get() as f32);
        if !is_alive {
            return seen::FULLY;
        } else if now < ran_away + HIDES_FOR / 6.0 {
            return seen::PARTLY;
        } else if now < ran_away + HIDES_FOR {
            return seen::NOT;
        }
        match distance {
            Some(distance) if distance <= settings.full_visibility => seen::FULLY,
            Some(distance) if distance <= settings.partial_visibility => seen::PARTLY,
            Some(_) => seen::NOT,
            None => seen::FULLY,
        }
    }

    pub(in crate::mutants) fn look(&self, call: &Call) {
        let distance = call.host.enemy().map(|enemy| call.host.place_of(Place::Feet, enemy).distance_to(call.host.place()));
        self.show(self.choose_visibility(call.host.now, call.is(Deed::IsAlive), distance), call);
    }

    /// `set_visibility_state`. A script can force one.
    fn show(&self, wanted: i32, call: &Call) {
        let now = call.host.now;
        let forced = self.forced_seen.get();
        let wanted = if forced != seen::UNSET { forced } else { wanted };
        if wanted == seen::UNSET || self.seen.get() == wanted {
            return;
        }
        if now < self.seen_since.get().wrapping_add(self.settings.get().visibility_delay) {
            return;
        }
        self.seen_since.set(now);
        self.seen.set(wanted);
        match wanted {
            seen::FULLY => self.hide(false, call),
            seen::PARTLY => self.hide(true, call),
            _ => call.say(sound::VISIBILITY),
        }
    }

    /// `force_visibility_state`
    pub(in crate::mutants) fn forces_visibility(&self, state: i32, call: &Call) {
        self.forced_seen.set(state);
        self.show(state, call);
    }

    /// `start_invisible_predator`, `stop_invisible_predator`
    pub(in crate::mutants) fn hide(&self, hides: bool, call: &Call) {
        call.host.mutant().is_invisible.set(hides);
        self.become_predator(hides, call);
    }

    /// `set_invis`, `set_vis`: a script wants that body.
    pub(in crate::mutants) fn forces_body(&self, of_predator: bool, call: &Call) {
        self.forced_body.set(if of_predator { Body::Predator } else { Body::Usual });
        self.become_predator(of_predator, call);
    }

    /// `set_predator`: it looks different while it is one. If a script forces a body, that one is put on again even if it has
    /// it already.
    fn become_predator(&self, becomes: bool, call: &Call) {
        let forced = self.forced_body.get();
        if forced != Body::Any {
            if forced == if becomes { Body::Usual } else { Body::Predator } {
                return;
            }
            self.is_predator.set(!becomes);
        }
        if self.is_predator.get() != becomes {
            call.ask(Deed::PutOnBody, becomes.into(), 0);
            call.say(sound::VISIBILITY);
            self.is_predator.set(becomes);
        }
    }

    /// `shedule_Update`
    pub(in crate::mutants) fn goes(&self, call: &Call) {
        if !call.is(Deed::IsAlive) {
            call.ask(Deed::Appear, 0, 0);
            if call.host.mutant().is_invisible.get() {
                self.hide(false, call);
            }
        }
    }

    /// `UpdateCL`
    pub(in crate::mutants) fn frame(&self, call: &Call) {
        if call.is(Deed::IsAlive) {
            self.thirst.set(clamp(self.thirst.get() + self.settings.get().vampire_want * call.host.passed, 0.0, 1.0));
        }
    }

    /// `check_start_conditions`: they do not attack while they run if nobody sees them.
    pub(in crate::mutants) fn may_start(&self, what: u32, call: &Call) -> bool {
        what != part::RUN_ATTACK || !call.host.mutant().is_invisible.get()
    }

    /// `CStateManagerBloodsucker`
    pub(in crate::mutants) fn answers(&self, call: &Call, what: Wish, a: u32) -> u32 {
        let game = call.game();
        match what {
            Wish::DoOnRunHit => self.hits.set(self.hits.get().wrapping_add(1)),
            Wish::JumpsAway => return self.has_to_drag.get().into(),
            Wish::IsMoved => return self.drags.get().into(),
            Wish::DoDragVictim => self.drag(call),
            Wish::MayGrab => return call.ask(Deed::MayGrab, 0, 0),
            Wish::ActorTurns => return call.ask(Deed::PlayerTurns, 0, 0),
            Wish::DoDarkenScreen => {
                call.ask(Deed::DarkenScreen, 0, 0);
            }
            Wish::DoGrasp => {
                game.plays_triple(&self.drinking.get());
                call.say(sound::GRASP);
            }
            Wish::DoSuck => call.say(sound::SUCKING),
            Wish::DoBite => {
                game.end_triple();
                call.say(sound::BITE);
                self.thirst.set(0.0);
                call.ask(Deed::Drink, self.settings.get().vampire_gain.to_bits(), 0);
            }
            Wish::DoLetGo => game.release(part::ABILITIES, part::TRIPLE),
            Wish::DoHoldActor => {
                call.ask(Deed::HoldPlayer, a, 0);
            }
            Wish::DoBeginDrink => {
                self.is_forced_to_drink.set(false);
                self.show(seen::FULLY, call);
                self.count_hits_again(call);
                call.ask(Deed::ShowHands, 0, 0);
                call.ask(Deed::LetInventory, 0, 0);
            }
            Wish::DoEndDrink => {
                call.ask(Deed::LetInventory, 1, 0);
                if game.is_active(part::TRIPLE) {
                    game.release(part::ABILITIES, part::TRIPLE);
                }
                call.ask(Deed::LetGoOfPlayer, 0, 0);
                call.ask(Deed::ShowHands, 1, 0);
            }
            _ => {}
        }
        0
    }

    /// `drag_object`
    fn drag(&self, call: &Call) {
        let victim = self.victim.get();
        if !victim.is_null() && call.named(Deed::DragVictim, 0, victim, self.victim_bone.get()) && self.drags.get() {
            call.play(c"boloto_attack_link_bone");
            self.drags.set(false);
        }
    }

    /// `animation_end_jump`: where it jumps then, and with which force
    pub(in crate::mutants) fn has_dragged(&self, call: &Call) -> (Vec3, f32) {
        self.forces_body(true, call);
        (self.jumps_to.get(), self.jump_force.get())
    }

    /// `WantVampire`
    pub(in crate::mutants) fn is_thirsty(&self) -> bool {
        similar(self.thirst.get(), 1.0, EPS)
    }

    /// How near its enemy has to be
    pub(in crate::mutants) fn distance_to_drink(&self) -> f32 {
        self.settings.get().vampire_distance
    }

    /// `done_enough_hits_before_vampire`
    pub(in crate::mutants) fn has_hit_enough(&self) -> bool {
        self.hits.get() as i32 >= (self.settings.get().vampire_hits as i32).wrapping_add(self.more_hits.get())
    }

    /// Once it has begun to drink
    fn count_hits_again(&self, call: &Call) {
        self.hits.set(0);
        self.more_hits.set(-1 + call.ask(Deed::Rand, 0, 0) as i32 % 3);
    }
}

// ---- C interface: src/xrGame/ai/monsters/bloodsucker/bloodsucker.cpp ---------------------

/// `set_drag_jump`: a script has it drag somebody (or null) away by a bone and jump to a place.
///
/// # Safety
/// Both must stay until it has done so.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_mutant_sucker_has_to_drag(sucker: &Bloodsucker, whom: Somebody, bone: Name, place: &Vec3, force: f32) {
    sucker.victim.set(whom);
    sucker.victim_bone.set(bone);
    sucker.jumps_to.set(*place);
    sucker.jump_force.set(force);
    sucker.has_to_drag.set(true);
    sucker.drags.set(true);
}

/// `HitEntity`: does it push harder?
#[no_mangle]
pub extern "C" fn xr_rs_mutant_sucker_is_critical(sucker: &Bloodsucker, roll: i32, most: i32) -> bool {
    roll as f32 / most as f32 <= sucker.settings.get().critical_hit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_hides_from_afar() {
        // SAFETY: all of it may be zero.
        let sucker: Bloodsucker = unsafe { core::mem::zeroed() };
        let mut settings = sucker.settings.get();
        (settings.full_visibility, settings.partial_visibility) = (2.0, 5.0);
        sucker.settings.set(settings);
        assert_eq!(sucker.choose_visibility(9000, true, Some(9.0)), seen::NOT);
        assert_eq!(sucker.choose_visibility(9000, true, Some(4.0)), seen::PARTLY);
        sucker.ran_away.set(8000);
        assert_eq!(sucker.choose_visibility(9000, true, Some(4.0)), seen::NOT);
        assert_eq!(sucker.choose_visibility(9000, false, Some(4.0)), seen::FULLY);
    }
}

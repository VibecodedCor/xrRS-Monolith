//! What only one kind of mutant has, for its states: the settings of its kind, what scripts want of it,
//! and what a burer lifts and throws. The rest is as in [`mutant`](super::mutant).

use super::mutant::Host;
use super::{Ask, Own, Setting};
use crate::mutants::knows::Who;
use crate::mutants::powers::bloodsucker::Bloodsucker;
use crate::mutants::powers::burer::Burer;
use crate::mutants::powers::ghost::Ghost;
use crate::mutants::powers::lifted::Lifting;
use crate::mutants::powers::snork::Snork;
use crate::mutants::settings::{self, change, take_count, FromScript};
use crate::mutants::states::kinds::Whole;
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::ptr::null;

/// `SChimera`
#[repr(C)]
pub struct Chimera {
    pub(in crate::mutants) settings: Cell<settings::Chimera>,
    /// For scripts: 0 it does not jump at its enemy, 1 it turns, 2 it prepares a jump
    pub(crate) phase: Cell<u32>,
}

impl Chimera {
    /// `set_attack_params`, by a script
    pub(crate) fn set_attack(&self, [radius, prepare_timeout, attack_timeout]: [f32; 3], prepare_jumps: i32, attack_jumps: i32) {
        change(&self.settings, |all| {
            all.attack_radius.take(radius);
            all.prepare_jump_timeout.take(prepare_timeout);
            all.attack_jump_timeout.take(attack_timeout);
            take_count(&mut all.prepare_jumps, prepare_jumps);
            take_count(&mut all.attack_jumps, attack_jumps);
        });
    }
}

/// What the C++ class of a kind has besides that of all mutants. It stays there as long as the mutant.
#[derive(Clone, Copy)]
enum Has {
    Nothing,
    Burer(*const Burer, *const Lifting),
    Bloodsucker(*const Bloodsucker),
    Chimera(*const Chimera),
    Dog(*const settings::Dog),
    Ghost(*const Ghost),
    Snork(*const Snork),
}

pub struct Special {
    has: Has,
    /// What the game found near a place
    near: RefCell<Vec<Who>>,
    /// What a burer is going to lift
    to_lift: RefCell<Vec<Who>>,
    /// What it is going to throw
    selected: Cell<Who>,
}

impl Special {
    /// # Safety
    /// `has` is the struct of that kind, and `lifting` what a burer holds. Both stay as long as this.
    pub unsafe fn new(mutant: Whole, has: *const c_void, lifting: *const Lifting) -> Special {
        let has = match mutant {
            Whole::Burer => Has::Burer(has.cast(), lifting),
            Whole::Bloodsucker => Has::Bloodsucker(has.cast()),
            Whole::Chimera => Has::Chimera(has.cast()),
            Whole::Dog => Has::Dog(has.cast()),
            Whole::Poltergeist => Has::Ghost(has.cast()),
            Whole::Snork => Has::Snork(has.cast()),
            _ => Has::Nothing,
        };
        Special { has, near: RefCell::default(), to_lift: RefCell::default(), selected: Cell::new(null()) }
    }

    // SAFETY of these: see `new`.
    fn burer(&self) -> Option<(&Burer, &Lifting)> {
        if let Has::Burer(burer, lifting) = self.has { Some(unsafe { (&*burer, &*lifting) }) } else { None }
    }

    fn bloodsucker(&self) -> Option<&Bloodsucker> {
        if let Has::Bloodsucker(sucker) = self.has { Some(unsafe { &*sucker }) } else { None }
    }

    fn chimera(&self) -> Option<&Chimera> {
        if let Has::Chimera(chimera) = self.has { Some(unsafe { &*chimera }) } else { None }
    }

    fn ghost(&self) -> Option<&Ghost> {
        if let Has::Ghost(ghost) = self.has { Some(unsafe { &*ghost }) } else { None }
    }

    /// Of `EStateSetting`, those of dogs
    pub fn setting(&self, which: u32) -> u32 {
        let Has::Dog(dog) = self.has else { return 0 };
        // SAFETY: see `new`
        let dog = unsafe { *dog };
        match which {
            x if x == Setting::MinLife as u32 => dog.min_life_time,
            x if x == Setting::MinSleep as u32 => dog.min_sleep_time,
            _ => dog.drive_out_time,
        }
    }

    fn own_setting(&self, which: u32) -> u32 {
        let find = |all: &[(Own, u32)]| all.iter().find(|one| one.0 as u32 == which).map_or(0, |one| one.1);
        if let Some((burer, _)) = self.burer() {
            let is = burer.settings();
            return find(&[
                (Own::RunawayDistance, is.runaway_distance.to_bits()),
                (Own::NormalDistance, is.normal_distance.to_bits()),
                (Own::RunTime, is.longest_runaway),
                (Own::WaveNearest, is.gravi.min_dist.to_bits()),
                (Own::WaveFarthest, is.gravi.max_dist.to_bits()),
                (Own::WaveHold, is.gravi.time_to_hold),
                (Own::WaveCooldown, is.gravi.cooldown),
                (Own::ShieldTime, is.shield_time),
                (Own::ShieldCooldown, is.shield_cooldown),
                (Own::ShieldSparks, (!is.shield_kept_particles.is_null()).into()),
                (Own::ShieldSparkPeriod, is.shield_kept_period),
                (Own::ThingRadius, is.find_radius.to_bits()),
                (Own::ThingLeastMass, is.min_mass.to_bits()),
                (Own::ThingMostMass, is.max_mass.to_bits()),
                (Own::ThingNearest, is.min_distance.to_bits()),
                (Own::ThingFarthest, is.max_distance.to_bits()),
                (Own::ThingHeight, is.thing_height.to_bits()),
                (Own::ThingSpeed, is.fly_speed.to_bits()),
                (Own::ThingHold, is.hold_time),
                (Own::ThingTime, is.longest),
                (Own::MostThings, is.most_things),
            ]);
        }
        if let Some(chimera) = self.chimera() {
            let is = chimera.settings.get();
            return find(&[
                (Own::StrikePause, is.attack_jump_timeout),
                (Own::PreparePause, is.prepare_jump_timeout),
                (Own::LurkTime, is.stealth_timeout),
                (Own::MostStrikes, is.attack_jumps),
                (Own::MostPrepared, is.prepare_jumps),
                (Own::AttackRadius, is.attack_radius.to_bits()),
            ]);
        }
        if let Some(ghost) = self.ghost() {
            let is = ghost.settings.get();
            return find(&[
                (Own::FlyDistance, is.fly_around_distance.to_bits()),
                (Own::FlyTurnTime, is.fly_around_time.to_bits()),
            ]);
        }
        self.bloodsucker().map_or(0, |sucker| sucker.distance_to_drink().to_bits())
    }

    /// The game has found these.
    pub fn finds(&self, things: &[Who]) {
        *self.near.borrow_mut() = things.to_vec();
    }

    /// Something is gone. Was it going to be thrown?
    pub fn forget(&self, who: Who) -> bool {
        self.near.borrow_mut().retain(|&one| one != who);
        self.to_lift.borrow_mut().retain(|&one| one != who);
        let is_selected = !who.is_null() && self.selected.get() == who;
        if is_selected {
            self.selected.set(null());
        }
        is_selected
    }
}

fn number(of: &RefCell<Vec<Who>>) -> u32 {
    of.borrow().len() as u32
}

fn one_of(of: &RefCell<Vec<Who>>, i: u32) -> Who {
    of.borrow().get(i as usize).copied().unwrap_or(null())
}

impl Host<'_> {
    /// None: it has nothing to do with this.
    pub(super) fn answer_specially(&self, what: Ask, a: u32, b: u32) -> Option<u32> {
        let own = &self.own.special;
        if what == Ask::Own {
            return Some(own.own_setting(a));
        }
        if let Some((burer, lifting)) = own.burer() {
            return self.answer_for_burer(burer, lifting, what, a, b);
        }
        if let Some(sucker) = own.bloodsucker() {
            return match what {
                Ask::IsVetoed => Some(sucker.may_not_drink.get().into()),
                Ask::IsForced => Some(sucker.is_forced_to_drink.get().into()),
                Ask::IsWarmedUp => Some(sucker.has_hit_enough().into()),
                Ask::WantsBlood => Some(sucker.is_thirsty().into()),
                _ => None,
            };
        }
        if let Some(chimera) = own.chimera() {
            match what {
                Ask::DoAttackPhase => chimera.phase.set(a),
                Ask::DoLeaveJump => {
                    chimera.phase.set(0);
                    // Otherwise it runs.
                    if a != 0 {
                        return None;
                    }
                }
                _ => return None,
            }
            return Some(0);
        }
        match (what, own.has) {
            (Ask::DetectsEnemy, _) => own.ghost().map(|ghost| ghost.detects().into()),
            (Ask::DoThreaten, Has::Snork(snork)) => {
                // SAFETY: see `Special::new`
                unsafe { &*snork }.attacks.set(true);
                Some(0)
            }
            _ => None,
        }
    }

    fn answer_for_burer(&self, burer: &Burer, lifting: &Lifting, what: Ask, a: u32, b: u32) -> Option<u32> {
        let own = &self.own.special;
        let answer = match what {
            Ask::ScannedAt => burer.scanned.get(),
            Ask::IsWaveAsked => burer.wave_is_asked.get().into(),
            Ask::IsWaveForced => burer.wave_is_forced.get().into(),
            Ask::DoForgetWave => {
                burer.wave_is_asked.set(false);
                0
            }
            Ask::DoForgetForcedWave => {
                burer.wave_is_forced.set(false);
                0
            }
            Ask::DoShield | Ask::DoDropShield => {
                burer.is_shielded.set(what == Ask::DoShield);
                0
            }

            // what it may lift
            Ask::DoForgetThings => {
                own.to_lift.borrow_mut().clear();
                0
            }
            Ask::DoLookForThings => {
                own.near.borrow_mut().clear();
                self.ask_told(what, a);
                number(&own.near)
            }
            Ask::MayRaise | Ask::ThingMass | Ask::IsFreeGrenade | Ask::DoRaiseGrenade => {
                self.ask_of(what, 0, one_of(&own.near, a))
            }
            Ask::DoTakeThing => {
                let thing = one_of(&own.near, a);
                own.to_lift.borrow_mut().push(thing);
                0
            }
            Ask::DoDropTwins => {
                own.to_lift.borrow_mut().dedup();
                number(&own.to_lift)
            }
            Ask::DoSortThings => {
                let to = self.place(Ask::EnemyPlace, 0);
                let mut things: Vec<_> = own.to_lift.take().into_iter().map(|one| (to.distance_to(self.place_of(Ask::PlaceOf, one)), one)).collect();
                // `std::sort` puts up to 32 in order by insertion, which keeps the order of equal ones, and
                // so does this for any length.
                things.sort_by(|x, y| x.0.total_cmp(&y.0));
                own.to_lift.replace(things.into_iter().map(|one| one.1).collect());
                number(&own.to_lift)
            }
            Ask::DoRaise => {
                let thing = one_of(&own.to_lift, a);
                if thing.is_null() {
                    return Some(0);
                }
                own.to_lift.borrow_mut().swap_remove(a as usize);
                self.ask_of(what, b, thing)
            }

            // what it holds
            Ask::IsHolding => lifting.is_on().into(),
            Ask::HeldThings => lifting.in_the_air(),
            Ask::IsThing => (!lifting.who(a).is_null()).into(),
            Ask::IsKept => lifting.hovers_since(a).is_some().into(),
            Ask::KeptSince => lifting.hovers_since(a).unwrap_or(0),
            Ask::DoSelectThing => {
                own.selected.set(lifting.who(a));
                0
            }
            Ask::IsSelected => {
                let selected = own.selected.get();
                if selected.is_null() || self.ask_of(Ask::IsBeingDestroyed, 0, selected) != 0 {
                    own.selected.set(null());
                    return Some(0);
                }
                1
            }
            Ask::DoThrow => {
                let is_selected = a == SELECTED;
                let thing = if is_selected { own.selected.get() } else { lifting.who(a) };
                self.throw(is_selected, b, thing);
                0
            }
            Ask::DoReadyThrowAll => {
                own.to_lift.borrow_mut().clear();
                return None;
            }
            _ => return None,
        };
        Some(answer)
    }

    /// The selected thing, or which one is held
    pub(super) fn thing_place(&self, which: u32) -> crate::math::Vec3 {
        let own = &self.own.special;
        let who = match own.burer() {
            Some(_) if which == SELECTED => own.selected.get(),
            Some((_, lifting)) => lifting.who(which),
            None => null(),
        };
        self.place_of(Ask::PlaceOf, who)
    }
}

/// `SelectedThing`, instead of a number. Not any, for `DoSelectThing`.
pub const SELECTED: u32 = u32::MAX;

//! Psy dogs: when their phantoms come, what these do, and whether the player feels the dog
//!
//! Port of `CPsyDog`, `CPsyDogPhantom` and `CPsyDogAura`. Their dog itself is an ordinary pseudodog.
//!
//! A phantom finds its dog, and from then on each knows the other. Whoever goes first tells the other one.

use crate::math::{Vec3, PI_DIV_6};
use crate::mutants::controls::host::{Place, Somebody};
use crate::mutants::kind::{Call, Deed, Shown};
use crate::mutants::settings::{self, Settings};
use crate::weather_config::Section;
use core::cell::{Cell, RefCell};
use core::ptr::null;

/// Instead of the time at which a phantom was gone
const IS_THERE: u32 = 1;
/// The number of a parent that lets its phantom go
const NOBODY: u32 = 0xffff;

pub struct PsyDog {
    settings: Cell<settings::PsyDog>,
    /// When the player saw one of the phantoms last
    seen: Cell<u32>,
    /// When each of the phantoms was gone, 0 if there was none, or [`IS_THERE`]
    gone: [Cell<u32>; 256],
    phantoms: RefCell<Vec<Somebody>>,
    /// The player feels it now.
    is_felt: Cell<bool>,
}

pub struct Phantom {
    settings: Cell<settings::Phantom>,
    spawned: Cell<u32>,
    /// Until it can attack. Nobody sees it.
    waits: Cell<bool>,
    parent: Cell<Option<Parent>>,
    /// What the game knows it by, or [`NOBODY`]
    parent_id: Cell<u32>,
}

/// `SKindParent`
#[repr(C)]
#[derive(Clone, Copy)]
pub(in crate::mutants) struct Parent {
    pub(in crate::mutants) who: Somebody,
    pub(in crate::mutants) dog: *const PsyDog,
}

impl PsyDog {
    pub(in crate::mutants) fn new(settings: settings::PsyDog) -> PsyDog {
        PsyDog {
            settings: settings.into(),
            seen: 0.into(),
            gone: [const { Cell::new(0) }; 256],
            phantoms: Default::default(),
            is_felt: false.into(),
        }
    }

    pub(in crate::mutants) fn load(&self, from: &Section, call: &Call) {
        let settings = settings::PsyDog::read(from);
        self.settings.set(settings);
        call.named(Deed::LoadAura, 0, null(), settings.aura_section);
        self.gone.iter().for_each(|gone| gone.set(0));
    }

    /// `reinit`
    pub(in crate::mutants) fn begins(&self) {
        self.seen.set(0);
    }

    fn gone(&self) -> &[Cell<u32>] {
        &self.gone[..usize::from(self.settings.get().most)]
    }

    fn phantom(&self, i: usize) -> Option<Somebody> {
        self.phantoms.borrow().get(i).copied()
    }

    /// `register_phantom`
    fn gets(&self, phantom: Somebody) {
        self.phantoms.borrow_mut().push(phantom);
    }

    /// `unregister_phantom`: another may come some time after `now`.
    fn loses(&self, phantom: Somebody, now: u32) {
        if let Some(gone) = self.gone().iter().find(|gone| gone.get() == IS_THERE) {
            gone.set(now);
        }
        let mut phantoms = self.phantoms.borrow_mut();
        if let Some(i) = phantoms.iter().position(|&one| one == phantom) {
            phantoms.swap_remove(i);
        }
    }

    /// `delete_all_phantoms`
    fn drops_all(&self, call: &Call) {
        for phantom in self.phantoms.take() {
            call.about(Deed::DropPhantom, 0, 0, phantom);
        }
    }

    /// `Think`, after its states: all phantoms are gone with the enemy.
    pub(in crate::mutants) fn thinks(&self, call: &Call) {
        if !call.is(Deed::IsAlive) {
            return;
        }
        self.show(self.is_near(call), call);

        let (s, now) = (self.settings.get(), call.host.now);
        let (count, has_enemy) = (self.phantoms.borrow().len(), call.host.enemy().is_some());
        if has_enemy && (count & 0xff) < usize::from(s.most) {
            for gone in self.gone() {
                let since = gone.get();
                if since != IS_THERE && now > since.wrapping_add(s.respawn_time) && call.named(Deed::MakePhantom, 0, null(), s.phantom_section) {
                    gone.set(IS_THERE);
                }
            }
        } else if !has_enemy && count != 0 {
            self.drops_all(call);
        }
    }

    /// `CPsyDogAura::update_schedule`: somebody has seen a phantom lately, or the other way round, and it is close.
    fn is_near(&self, call: &Call) -> bool {
        let now = call.host.now;
        let sees = call.is(Deed::IsPhantomSeen);
        let mut seen_by_phantom = 0;
        let mut i = 0;
        while let Some(phantom) = self.phantom(i) {
            seen_by_phantom = seen_by_phantom.max(call.about(Deed::SawPlayer, 0, 0, phantom));
            if seen_by_phantom == now {
                break;
            }
            i += 1;
        }
        if sees {
            self.seen.set(now);
        }
        (self.seen.get().wrapping_add(2000) > now || seen_by_phantom.wrapping_add(10000) > now)
            && call.host.place().distance_to(call.actor().1) < 30.0
    }

    fn show(&self, is_felt: bool, call: &Call) {
        if self.is_felt.replace(is_felt) != is_felt {
            call.ask(Deed::ShowAura, is_felt.into(), 0);
        }
    }

    /// `Die`, `net_Destroy`
    pub(in crate::mutants) fn ends(&self, call: &Call) {
        self.show(false, call);
        self.drops_all(call);
    }
}

impl Phantom {
    pub(in crate::mutants) fn new(settings: settings::Phantom) -> Phantom {
        Phantom { settings: settings.into(), spawned: 0.into(), waits: false.into(), parent: None.into(), parent_id: 0.into() }
    }

    pub(in crate::mutants) fn load(&self, from: &Section) {
        self.settings.set(settings::Phantom::read(from));
    }

    /// `net_Spawn`
    pub(in crate::mutants) fn appears(&self, parent_id: u32, call: &Call) {
        self.parent_id.set(parent_id);
        self.parent.set(None);
        self.finds_parent(call);
        call.ask(Deed::BeThere, 0, 0);
        self.spawned.set(call.host.now);
    }

    /// `is_wait_to_destroy_object`
    pub(in crate::mutants) fn is_over(&self) -> bool {
        self.parent_id.get() == NOBODY
    }

    /// `try_to_register_to_parent`: that may not be ready yet.
    fn finds_parent(&self, call: &Call) {
        if self.parent.get().is_some() {
            return;
        }
        let mut parent = Parent { who: null(), dog: null() };
        if call.tells_of(Deed::FindParent, self.parent_id.get(), &mut parent) {
            self.parent.set(Some(parent));
            // SAFETY: C++ has just found it, and it tells its phantoms when it goes.
            unsafe { (*parent.dog).gets(call.me) };
            self.waits.set(true);
        }
    }

    fn leaves_parent(&self, call: &Call) {
        if let Some(parent) = self.parent.take() {
            // SAFETY: the dog tells its phantoms when it goes.
            unsafe { (*parent.dog).loses(call.me, call.host.now) };
            self.parent_id.set(NOBODY);
        }
    }

    /// `destroy_me`
    pub(in crate::mutants) fn goes(&self, call: &Call) {
        self.leaves_parent(call);
        call.ask(Deed::GoAway, 0, 0);
    }

    /// `destroy_from_parent`
    pub(in crate::mutants) fn is_dropped(&self, call: &Call) {
        self.parent.set(None);
        self.parent_id.set(NOBODY);
        call.ask(Deed::GoAway, 0, 0);
    }

    /// `net_Destroy`
    pub(in crate::mutants) fn is_leaving(&self, call: &Call) {
        let center = call.host.place_of(Place::Middle, call.me);
        call.shows(self.settings.get().disappear_particles, center, Vec3::new(0.0, 1.0, 0.0), Shown::Once).leave();
        self.leaves_parent(call);
    }

    /// `Hit`: nothing hurts it, but its enemy ends it.
    pub(in crate::mutants) fn is_struck(&self, by_enemy: bool, call: &Call) {
        if by_enemy && !self.is_over() {
            self.goes(call);
        }
    }

    /// `Think`, after its states
    pub(in crate::mutants) fn thinks(&self, call: &Call) {
        self.finds_parent(call);

        // Without a parent it goes at once, though the game wanted to give it some time.
        let goes = match self.parent.get() {
            Some(parent) => call.host.place_of(Place::Feet, parent.who).distance_to(call.host.place()) > 30.0,
            None => self.spawned.get().wrapping_add(10_000) > call.host.now,
        };
        if goes {
            self.goes(call);
        } else if let (true, Some(parent)) = (self.waits.get(), self.parent.get()) {
            call.about(Deed::LearnEnemy, 0, 0, parent.who);
            self.attacks(call);
        }
    }

    /// It waits until it faces the enemy of its parent, and appears with a jump.
    fn attacks(&self, call: &Call) {
        let enemy = call.host.enemy();
        if enemy.is_some_and(|enemy| !call.game().faces(call.host.place_of(Place::Feet, enemy), PI_DIV_6)) {
            return;
        }
        self.waits.set(false);

        let mut target = call.host.place().mad(call.host.dir(), 10.0);
        if call.at(Deed::MayJumpTo, 0, 0, target) != 0 {
            target.y += 1.0;
            call.game().jump_there(target, None);
        }
        call.ask(Deed::BeThere, 1, 0);

        let mut settings = self.settings.get();
        call.named(Deed::StartParticles, 0, null(), settings.appear_particles);
        call.tells(Deed::ScarePlayer, &mut settings.effect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whom_it_loses() {
        // SAFETY: these are numbers and texts that are not there.
        let dog = PsyDog::new(settings::PsyDog { most: 3, ..unsafe { core::mem::zeroed() } });
        let who = [1, 2, 3].map(|i: usize| i as Somebody);
        who.into_iter().for_each(|one| dog.gets(one));
        dog.gone[1].set(IS_THERE);
        dog.gone[2].set(IS_THERE);
        dog.loses(who[0], 700);
        assert_eq!(*dog.phantoms.borrow(), [who[2], who[1]]);
        assert_eq!(dog.gone().iter().map(Cell::get).collect::<Vec<_>>(), [0, 700, IS_THERE]);
    }
}

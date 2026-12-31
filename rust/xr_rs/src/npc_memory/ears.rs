//! What an NPC hears, and who hits it: `CSoundMemoryManager` and `CHitMemoryManager`.

use super::mind::{Ask, Kind, Mind, World};
use super::sight::Glimpse;
use super::sounds::{is_alarming, Heard, HEARD, SHOT};
use super::{drop_gone, find, put, Hit, Memory, Object};
use crate::math::Vec3;

/// `ALife::ERelationType`
const FRIEND: u64 = 0;
const NEUTRAL: u64 = 1;

/// A sound that reaches the NPC.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Sound {
    /// Who or what makes it, 0 for the world.
    pub object: Object,
    pub position: Vec3,
    /// `ESoundTypes`
    pub kind: u32,
    pub power: f32,
}

impl Mind {
    /// `feel_sound_new`, after the scripts were told.
    pub fn hear(&self, sound: &Sound, w: World) {
        let now = w.now();
        let mut hearing = self.shown.hearing.get();
        hearing.decay(now);
        self.shown.hearing.set(hearing);
        if w.number(Ask::IsSelfAlive) == 0 {
            return;
        }

        let Sound { object, kind, .. } = *sound;
        let (power, what) = hearing.perceive(kind, sound.power);
        if what & HEARD != 0 {
            if what & SHOT != 0 && object != 0 && w.is(Ask::IsEntity, object) && w.is(Ask::IsOtherTeam, object) {
                w.is(Ask::FeelShot, object);
            }
            // In a fight, a stalker does not care for sounds of the world
            if object != 0 || !self.is_stalker || self.enemy(w) == 0 {
                self.remember_sound(&Sound { power, ..*sound }, w);
            }
        }
        // Scripts may have changed something about it
        let mut hearing = self.shown.hearing.get();
        hearing.adapt(now, power);
        self.shown.hearing.set(hearing);
    }

    /// `add(object, ...)`
    fn remember_sound(&self, sound: &Sound, w: World) {
        let Sound { object, position, kind, power } = *sound;
        if object != 0 && !self.minds_sounds_of(object, w) {
            return;
        }
        // It is alive, or it would not be a useful enemy
        let is_alarm = is_alarming(kind, power)
            && self.is_stalker
            && object != 0
            && w.is(Ask::IsEntity, object)
            && !self.sees(object, false, w);
        if is_alarm {
            let time_delta = f32::from_bits(w.number(Ask::BeAlarmed) as u32);
            self.expect(object, w);
            self.see(object, Some(time_delta), w);
        }

        let Some(shared) = self.shared() else { return };
        let mut now: Memory = w.fill(Ask::Fill, object);
        if object == 0 {
            now.object_place.position = position;
        }
        let mask = self.squad_bit(0);
        shared.change(|lists| match find(&lists.heard, self.fields.id(object), &self.fields) {
            None => {
                let squad = if self.is_stalker { mask } else { u64::MAX };
                let heard = Heard { memory: Memory { squad, ..now }, sound_type: kind, power };
                put(&mut lists.heard, Heard::max_count(self), heard);
            }
            Some(i) => {
                let old = &mut lists.heard[i];
                let memory = Memory { previous_time: old.memory.time, squad: old.memory.squad | mask, ..now };
                *old = Heard { memory, sound_type: kind, power };
            }
        });
    }

    /// Somebody whom it does not see yet, but will at once.
    pub fn expect(&self, object: Object, w: World) {
        self.glimpse(Glimpse { object, value: 1.0, update_time: w.now(), previous_time: w.now().wrapping_sub(1) });
    }

    /// The first half of `add(object, ...)`: is a sound of this one worth remembering?
    fn minds_sounds_of(&self, object: Object, w: World) -> bool {
        let is_peaceful = |what| matches!(w.ask(what, object as u64, 0), FRIEND | NEUTRAL);
        if self.fields.id(object) == self.fields.id(self.own) || w.is(Ask::IsOwnItem, object) {
            return false;
        }
        let is_entity = w.is(Ask::IsEntity, object);
        if !is_entity && self.enemy(w) == 0 {
            return false;
        }
        if w.is(Ask::IsCarriedByEntity, object) && is_peaceful(Ask::CarrierRelation) {
            return false;
        }
        !is_entity || (!is_peaceful(Ask::Relation) && w.is(Ask::IsUsefulEnemy, object))
    }

    /// `add` for a sound of a saved game, unless it has heard that one since.
    pub fn restore_heard(&self, heard: Heard, _: World) {
        let Some(shared) = self.shared() else { return };
        shared.change(|lists| {
            if find(&lists.heard, self.fields.id(heard.memory.object), &self.fields).is_none() {
                put(&mut lists.heard, Heard::max_count(self), heard);
            }
        });
    }

    /// `CSoundMemoryManager::update`
    pub fn tidy_sounds(&self, w: World) {
        self.stop_waiting::<Heard>(w);
        if let Some(shared) = self.shared() {
            shared.change(|lists| lists.heard.retain(|h| h.memory.object == 0 || !self.fields.is_carried(h.memory.object)));
        }
    }

    // ---- hits ----

    /// `CHitMemoryManager::add`, after the scripts were told.
    pub fn feel_hit(&self, object: Object, amount: f32, w: World) {
        if !w.is(Ask::IsEntity, object) || w.ask(Ask::Relation, object as u64, 0) == FRIEND {
            return;
        }
        let Some(shared) = self.shared() else { return };
        let now: Memory = w.fill(Ask::Fill, object);
        let mask = self.squad_bit(0);
        shared.change(|lists| match find(&lists.hits, self.fields.id(object), &self.fields) {
            Some(i) => lists.hits[i].again(&now, mask, amount),
            None => {
                let squad = if self.is_stalker { mask } else { u64::MAX };
                // Nobody sets the direction and the bone, but they are saved
                let hit = Hit { memory: Memory { squad, ..now }, direction: Vec3::default(), bone: 0, amount };
                put(&mut lists.hits, Hit::max_count(self), hit);
            }
        });
    }

    /// The same for one of a saved game. All of the squad know of it.
    pub fn restore_hit(&self, hit: Hit, _: World) {
        let Some(shared) = self.shared() else { return };
        shared.change(|lists| match find(&lists.hits, self.fields.id(hit.memory.object), &self.fields) {
            Some(i) => lists.hits[i] = hit,
            None => put(&mut lists.hits, Hit::max_count(self), hit),
        });
    }

    /// `CHitMemoryManager::update`
    pub fn tidy_hits(&self, w: World) {
        self.stop_waiting::<Hit>(w);
        if let Some(shared) = self.shared() {
            shared.change(|lists| drop_gone(&mut lists.hits, &self.fields));
        }
    }
}

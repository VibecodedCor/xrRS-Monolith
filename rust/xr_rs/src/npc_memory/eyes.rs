//! What an NPC, or the player, notices with its eyes: `CVisualMemoryManager`.

use super::mind::{Ask, Kind, Mind, World};
use super::sight::{self, Glimpse, Impression, Look, Vision};
use super::{drop_gone, fade, find, find_linked, put, Memory, Object, Seen};
use crate::math::{Vec3, EPS_L};
use core::cell::Cell;

/// Where the eye is and what it looks at, as the game has it.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Eye {
    pub at: Vec3,
    pub direction: Vec3,
    /// The middle of the object.
    pub object: Vec3,
    pub range: f32,
    pub field_of_view: f32,
}

/// The last two places where an object was.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Steps {
    pub previous: Vec3,
    pub last: Vec3,
    pub previous_time: u32,
    pub last_time: u32,
    /// How many are known: none for things, whose movements do not catch the eye. If it is only one, that is the
    /// previous one.
    pub count: u32,
}

/// The one bit more in the answer to [`Ask::ScriptedImpression`].
const IS_SCRIPTED: u64 = 1 << 32;

impl Mind {
    /// `current_state`
    pub fn vision(&self, w: World) -> Vision {
        self.vision_now(w).get()
    }

    pub(crate) fn vision_now(&self, w: World) -> &Cell<Vision> {
        if self.own != 0 && w.number(Ask::IsAlert) != 0 {
            &self.shown.danger_vision
        } else {
            &self.shown.calm_vision
        }
    }

    /// `object_visible_distance`: how far it sees there, and how far away the object is.
    pub fn distances(&self, object: Object, w: World) -> (f32, f32) {
        let eye: Eye = w.fill(Ask::Look, object);
        let vision = self.vision(w);
        Look {
            eye: eye.at,
            direction: eye.direction,
            object: eye.object,
            range: eye.range,
            field_of_view: eye.field_of_view,
            range_at_edge: vision.min_view_distance,
            range_in_middle: vision.max_view_distance,
            factor: self.shown.view_distance_factor.get(),
        }
        .distances()
    }

    /// `object_luminocity`
    pub fn brightness(&self, object: Object, w: World) -> f32 {
        if w.is(Ask::IsEntity, object) {
            sight::brightness(w.float(Ask::Light, object), self.vision(w).luminosity_factor)
        } else {
            1.0
        }
    }

    /// `visible`: does it notice something that is in view?
    pub fn notices(&self, object: Object, time_delta: f32, w: World) -> bool {
        if w.is(Ask::IsIgnored, object) || self.fields.is_destroyed(object) {
            return false;
        }
        let now = w.now();
        let vision = self.vision(w);
        let (distance, object_distance) = self.distances(object, w);

        if distance < object_distance {
            return self.change(|inner| {
                let Some(i) = find_linked(&inner.glimpses, object, &self.fields) else { return false };
                inner.glimpses[i].lose(&vision, now);
                vision.is_noticed(inner.glimpses[i].value)
            });
        }

        let known = self.look(|inner| find_linked(&inner.glimpses, object, &self.fields).map(|i| inner.glimpses[i]));
        // Adding to -0 changes no number, not even another zero.
        let mut glimpse = known.unwrap_or(Glimpse { object, value: -0.0, update_time: 0, previous_time: 0 });
        let steps: Steps = w.fill(Ask::Steps, object);
        let impression = self.impression(object, &vision, distance, object_distance, time_delta, &steps, glimpse.previous_time, w);
        glimpse.gain(impression, &vision, now, steps.previous_time);
        self.change(|inner| {
            // A script may have changed the list
            match (find_linked(&inner.glimpses, object, &self.fields), known) {
                (Some(i), Some(_)) => inner.glimpses[i] = glimpse,
                (None, None) => inner.glimpses.push(glimpse),
                _ => {}
            }
        });
        vision.is_noticed(glimpse.value)
    }

    /// `get_visible_value`
    #[allow(clippy::too_many_arguments)]
    fn impression(
        &self, object: Object, vision: &Vision, distance: f32, object_distance: f32, time: f32, steps: &Steps, looked_at: u32, w: World,
    ) -> f32 {
        let is_known_place = steps.count < 2 || looked_at == steps.previous_time;
        let speed = if is_known_place { 0.0 } else { sight::speed(steps.previous, steps.previous_time, steps.last, steps.last_time) };
        let brightness = self.brightness(object, w);
        if distance <= vision.always_visible_distance + EPS_L {
            return vision.visibility_threshold;
        }
        let mut told: [f32; 8] = [
            time,
            vision.time_quant,
            brightness,
            vision.velocity_factor,
            speed,
            distance,
            object_distance,
            vision.always_visible_distance,
        ];
        let answer = w.ask(Ask::ScriptedImpression, object as u64, told.as_mut_ptr() as u64);
        let value = if answer & IS_SCRIPTED != 0 {
            f32::from_bits(answer as u32)
        } else {
            vision.impression(&Impression { distance, object_distance, time, speed, brightness })
        };
        value * f32::from_bits(w.number(Ask::VisionSpeed) as u32) * self.shown.vision_speed.get()
    }

    /// `add_visible_object`: sees something if it notices it. Without `time_delta` somebody has told it, and it
    /// does not have to.
    pub fn see(&self, object: Object, time_delta: Option<f32>, w: World) {
        if let Some(time_delta) = time_delta {
            if !self.notices(object, time_delta, w) {
                return;
            }
        }
        let Some(shared) = self.shared() else { return };
        let mask = self.squad_bit(u64::MAX);
        let is_known = shared.look(|lists| find(&lists.seen, self.fields.id(object), &self.fields)).is_some();
        let now = (!is_known || time_delta.is_some()).then(|| Memory { squad: mask, ..w.fill(Ask::Fill, object) });
        shared.change(|lists| match (find(&lists.seen, self.fields.id(object), &self.fields), now) {
            (Some(i), _) => lists.seen[i].again(now.as_ref(), mask),
            (None, Some(memory)) => put(&mut lists.seen, Seen::max_count(self), Seen { memory, visible: mask }),
            (None, None) => {}
        });
    }

    /// The same for what was in a saved game.
    pub fn restore_seen(&self, seen: Seen, w: World) {
        if w.is(Ask::IsIgnored, seen.memory.object) {
            return;
        }
        let Some(shared) = self.shared() else { return };
        shared.change(|lists| match find(&lists.seen, self.fields.id(seen.memory.object), &self.fields) {
            Some(i) => lists.seen[i] = seen,
            None => put(&mut lists.seen, Seen::max_count(self), seen),
        });
    }

    /// `add_not_yet_visible_object`
    pub fn glimpse(&self, glimpse: Glimpse) {
        self.change(|inner| {
            if find_linked(&inner.glimpses, glimpse.object, &self.fields).is_none() {
                inner.glimpses.push(glimpse);
            }
        });
    }

    /// `update`
    pub fn look_around(&self, time_delta: f32, w: World) {
        if self.own != 0 {
            self.stop_waiting::<Seen>(w);
        }
        if !self.shown.is_looking.get() {
            return;
        }
        let now = w.now();
        self.shown.last_look.set(now);
        let Some(shared) = self.shared() else { return };
        let mask = self.squad_bit(u64::MAX);
        let count = w.number(Ask::LookAround);
        let still_visible = self.vision(w).still_visible_time;
        shared.change(|lists| fade(&mut lists.seen, mask, still_visible, now));

        for i in 0..count {
            let object = w.ask(Ask::InView, i, 0) as Object;
            if object != 0 {
                self.see(object, Some(time_delta), w);
            }
        }
        shared.change(|lists| drop_gone(&mut lists.seen, &self.fields));
        self.change(|inner| {
            sight::forget(&mut inner.glimpses, now);
            drop_gone(&mut inner.glimpses, &self.fields);
        });

        if self.own != 0 {
            let actor = w.number(Ask::ActorToWarn) as Object;
            if actor != 0 {
                let value = self.look(|inner| find_linked(&inner.glimpses, actor, &self.fields).map(|i| inner.glimpses[i].value));
                let exposure = value.map_or(0.0, |value| sight::exposure(value, self.vision(w).visibility_threshold));
                w.ask(Ask::WarnActor, exposure.to_bits() as u64, 0);
            }
        }
    }

    /// Did it see this one when it last looked? A mutant may hide nevertheless. `mask`: its bit in the squad
    pub(crate) fn remembers_in_view(&self, object: Object, mask: u64) -> bool {
        let place = |lists: &super::mind::Lists| find(&lists.seen, self.fields.id(object), &self.fields).map(|i| lists.seen[i].visible);
        object != 0 && self.shared().and_then(|shared| shared.look(place)).is_some_and(|visible| visible & mask != 0)
    }

    /// `visible_now`, and `visible_right_now` if only the last look counts.
    pub fn sees(&self, object: Object, only_last_look: bool, w: World) -> bool {
        // Without lists the NPC is dead
        let Some(shared) = self.shared() else { return false };
        if object == 0 || w.is(Ask::IsIgnored, object) {
            return false;
        }
        let Some(seen) = shared.look(|lists| find(&lists.seen, self.fields.id(object), &self.fields).map(|i| lists.seen[i])) else {
            return false;
        };
        seen.visible & self.squad_bit(u64::MAX) != 0 && (!only_last_look || seen.memory.time >= self.shown.last_look.get())
    }
}

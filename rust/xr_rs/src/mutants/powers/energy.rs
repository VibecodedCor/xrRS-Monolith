//! What a poltergeist needs to hide: `CEnergyHolder`

use super::seconds;
use crate::math::scalar::clamp;
use crate::mutants::settings;
use core::cell::Cell;

/// It turns on and off by itself.
pub struct Energy {
    settings: Cell<settings::Energy>,
    /// From 0 to 1
    value: Cell<f32>,
    updated: Cell<u32>,
    is_active: Cell<bool>,
    changes: Cell<bool>,
}

impl Energy {
    /// `reload`
    pub fn load(&self, settings: settings::Energy) {
        self.settings.set(settings);
    }

    /// `reinit`
    pub fn begins(&self, now: u32) {
        self.is_active.set(true);
        self.value.set(1.0);
        self.updated.set(now);
        self.changes.set(true);
    }

    /// `disable`
    pub fn stays(&self) {
        self.changes.set(false);
    }

    /// `schedule_update`: `turn` is told when it is on or off from now on.
    pub fn update(&self, now: u32, turn: impl Fn(bool)) {
        if !self.changes.get() {
            return;
        }
        let settings = self.settings.get();
        let dt = seconds(self.updated.replace(now), now);
        let value = if self.is_active.get() {
            self.value.get() - settings.decline_speed * dt
        } else {
            self.value.get() + settings.restore_speed * dt
        };
        self.value.set(clamp(value, 0.0, 1.0));

        if self.is_active.get() && self.value.get() < settings.critical {
            turn(false);
            self.is_active.set(false);
        }
        if !self.is_active.get() && self.value.get() > settings.activate {
            turn(true);
            self.is_active.set(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_turns_on_and_off() {
        let speeds = settings::Energy { restore_speed: 0.1, decline_speed: 0.5, critical: 0.2, activate: 0.55, aggressive_restore_speed: 0.2 };
        let energy = Energy {
            settings: speeds.into(),
            value: 0.5.into(),
            updated: 0.into(),
            is_active: false.into(),
            changes: true.into(),
        };
        let turns = Cell::new(0);
        for (now, on, count) in [(1000, true, 1), (1500, true, 1), (2000, false, 2)] {
            energy.update(now, |_| turns.set(turns.get() + 1));
            assert_eq!((energy.is_active.get(), turns.get()), (on, count));
        }
    }
}

//! Zombies, which fall down as if they were dead and get up again: `CZombie`

use crate::mutants::settings;
use core::cell::Cell;
use core::ffi::CStr;

/// `SZombie`
#[repr(C)]
pub struct Zombie {
    settings: Cell<settings::Zombie>,
    /// How often in its life it can fall, and how often it still can
    count: Cell<u8>,
    left: Cell<u8>,
    /// When it fell, 0 if it stands
    fell: Cell<u32>,
    rose: Cell<u32>,
    /// The frame of the last hit
    hit: Cell<u32>,
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub now: u32,
    pub frame: u32,
    /// After the hit
    pub health: f32,
    pub is_shot: bool,
    pub is_down: bool,
}

/// In ms: how long it lies, and how long it does not fall after that
const LIES: u32 = 5000;
const STANDS: u32 = 2000;
/// `FAKE_DEATH_TYPES_COUNT`
pub const WAYS: usize = 4;
/// How it falls, lies and gets up
pub const MOTIONS: [[&CStr; 3]; WAYS] = [
    [c"fake_death_0_0", c"fake_death_0_1", c"fake_death_0_2"],
    [c"fake_death_1_0", c"fake_death_1_1", c"fake_death_1_2"],
    [c"fake_death_2_0", c"fake_death_2_1", c"fake_death_2_2"],
    [c"fake_death_3_0", c"fake_death_3_1", c"fake_death_3_2"],
];

impl Zombie {
    /// `Load`: how often it can fall is another number for each.
    pub fn load(&self, settings: settings::Zombie, roll: impl FnOnce(i32) -> u32) {
        self.settings.set(settings);
        self.count.set((roll(settings.fake_deaths.into()) as u8).wrapping_add(1));
    }

    /// `reinit`
    pub fn starts(&self) {
        self.left.set(self.count.get());
        for time in [&self.fell, &self.rose, &self.hit] {
            time.set(0);
        }
    }

    /// Which of the [`WAYS`] does it fall, if it does? Each time that another part of its health is gone.
    pub fn is_hit(&self, hit: &Hit, roll: impl FnOnce(i32) -> u32) -> Option<u32> {
        let is_first = self.hit.replace(hit.frame) != hit.frame;
        let threshold = self.settings.get().rise_below;
        let count = i32::from(self.count.get());
        let fallen = (count - i32::from(self.left.get())) as f32;
        let falls = hit.is_shot
            && is_first
            && !hit.is_down
            && self.rose.get().wrapping_add(STANDS) < hit.now
            && hit.health < threshold
            && hit.health < threshold - fallen * threshold / count as f32;
        if !falls {
            return None;
        }
        self.left.set(self.left.get().saturating_sub(1));
        self.fell.set(hit.now);
        Some(roll(WAYS as i32))
    }

    pub fn rises(&self, now: u32) -> bool {
        let fell = self.fell.get();
        let rises = fell != 0 && fell.wrapping_add(LIES) < now;
        if rises {
            self.fell.set(0);
            self.rose.set(now);
        }
        rises
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_falls_once_per_part_of_its_health() {
        let zombie = Zombie {
            settings: Cell::new(settings::Zombie { rise_below: 0.6, fake_deaths: 2 }),
            count: Cell::new(2),
            left: Cell::new(2),
            fell: Cell::new(0),
            rose: Cell::new(0),
            hit: Cell::new(0),
        };
        let mut frame = 0;
        let mut falls = |health| {
            frame += 1;
            zombie.is_hit(&Hit { now: 5000, frame, health, is_shot: true, is_down: false }, |_| 0).is_some()
        };
        assert_eq!([0.7, 0.5, 0.5, 0.2].map(&mut falls), [false, true, false, true]);
        assert_eq!(zombie.left.get(), 0);
        assert!(!zombie.rises(10_000));
        assert!(zombie.rises(10_001));
        assert!(!zombie.rises(20_000));
    }

}

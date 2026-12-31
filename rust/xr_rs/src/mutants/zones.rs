//! The anomalies that a mutant keeps away from, because it has touched them: `CAnomalyDetector` in
//! `src/xrGame/ai/monsters/anomaly_detector.cpp`.

use super::fight::is_over;
use super::knows::Who;
use core::cell::{Cell, RefCell};

#[derive(Clone, Copy)]
struct Zone {
    who: Who,
    /// `CObject::ID`
    id: u16,
    /// Since when it keeps away, or 0 as long as it does not
    since: u32,
}

#[derive(Default)]
pub struct Zones {
    is_active: Cell<bool>,
    known: RefCell<Vec<Zone>>,
    /// So far it feels them
    radius: Cell<f32>,
    /// For how long it remembers one
    time: Cell<u32>,
}

impl Zones {
    pub fn set(&self, radius: f32, time: u32) {
        self.radius.set(radius);
        self.time.set(time);
    }

    pub fn radius(&self) -> f32 {
        self.radius.get()
    }

    pub fn is_active(&self) -> bool {
        self.is_active.get()
    }

    pub fn set_active(&self, on: bool) {
        self.is_active.set(on);
    }

    /// As at birth: it knows none, and does not feel them.
    pub fn begins_again(&self) {
        self.known.borrow_mut().clear();
        self.is_active.set(false);
    }

    /// `on_contact`
    pub fn touch(&self, who: Who, id: u16) {
        let mut known = self.known.borrow_mut();
        if !known.iter().any(|zone| zone.who == who) {
            known.push(Zone { who, id, since: 0 });
        }
    }

    /// `update_schedule`: those to avoid from now on, and those to avoid no more. None if it knows none
    pub fn update(&self, now: u32) -> Option<[Vec<u16>; 2]> {
        let mut known = self.known.borrow_mut();
        if known.is_empty() {
            return None;
        }
        let mut new = Vec::new();
        for zone in known.iter_mut().filter(|zone| zone.since == 0) {
            zone.since = now;
            new.push(zone.id);
        }
        let mut old = Vec::new();
        known.retain(|zone| {
            let is_old = is_over(zone.since, self.time.get(), now);
            if is_old {
                old.push(zone.id);
            }
            !is_old
        });
        Some([new, old])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_away_for_a_while() {
        let zones = Zones::default();
        zones.set(15.0, 100);
        assert_eq!(zones.update(1), None);
        let who = 8 as Who;
        zones.touch(who, 7);
        zones.touch(who, 7);
        assert_eq!(zones.update(10), Some([vec![7], vec![]]));
        assert_eq!(zones.update(50), Some([vec![], vec![]]));
        assert_eq!(zones.update(1000), Some([vec![], vec![7]]));
        assert_eq!(zones.update(1001), None);
    }
}

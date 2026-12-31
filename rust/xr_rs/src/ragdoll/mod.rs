//! People and mutants as bodies ([`body`]), with the rules for how they take a hit ([`hits`]) and how they die ([`death`]).
//!
//! The rules get the numbers they need and say what is to happen. Only a body asks the game something.

// The comparisons are written the way C++ has them: that decides what a NaN does.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

pub mod body;
mod follower;
pub(crate) mod doors;
pub mod death;
pub mod hits;
pub mod support;

/// The kinds of `ALife::EHitType` that count here
pub mod kind {
    pub const EXPLOSION: u32 = 8;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Vec3;

    #[test]
    fn a_body_gets_stiff_and_stays_so() {
        let (mut left, resistance) = death::stiffen(1.0, 0.5, 1.0, 4.0);
        assert_eq!((left, resistance), (0.5, 2.0));
        for _ in 0..5 {
            left = death::stiffen(left, 0.5, 1.0, 4.0).0;
        }
        assert_eq!(death::stiffen(left, 0.5, 1.0, 4.0), (0.0, 4.0));
    }

    #[test]
    fn no_hit_counts_right_after_death() {
        let hit = |now| {
            let mut b = death::Blow { now, died: 1000, blocked: 1, ..Default::default() };
            b.decide();
            (b.counts, b.blocked)
        };
        assert_eq!((hit(2999), hit(3000)), ((0, 1), (1, 0)));
    }

    #[test]
    fn who_is_hit_from_ahead_falls_on_the_back() {
        let fall = |dir| {
            let mut f = hits::Fall { dir, right: Vec3::new(1.0, 0.0, 0.0), ahead: Vec3::new(0.0, 0.0, 1.0), ..Default::default() };
            f.decide(&crate::math::random::Shared::new(1));
            f.from
        };
        assert_eq!(fall(Vec3::new(0.1, 0.5, -1.0)), hits::from::FRONT);
        assert_eq!(fall(Vec3::new(-0.1, 0.0, 1.0)), hits::from::BACK);
        assert_eq!(fall(Vec3::new(1.0, 0.0, 0.0)), hits::from::LEFT);
        assert_eq!(fall(Vec3::new(-1.0, 0.0, 0.0)), hits::from::RIGHT);
    }
}

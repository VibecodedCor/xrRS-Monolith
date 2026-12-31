//! Looking around for an enemy who is not where it was.

use super::state::*;
use super::{action, sound, Ask, Haste, Mutant, Plan, Setting, NOWHERE};
use crate::math::scalar::deg2rad;
use crate::math::Vec3;

/// `SLookAround`
#[derive(Clone, Copy, Debug, Default)]
pub struct LookAround {
    /// First to the right, and then even more to the right
    right_side: u32,
    stage: u32,
    target: Vec3,
    dir: Vec3,
    start: Vec3,
}

impl LookAround {
    pub(super) fn begin(game: Mutant) -> LookAround {
        let right_side = game.number_of(Ask::Roll, 2);
        let dir = game.place(Ask::Looks);
        LookAround { right_side, stage: 0, target: Vec3::ZERO, dir, start: game.place(Ask::Place) }
    }

    pub(super) fn is_over(&self) -> bool {
        self.stage >= 5
    }

    /// Every other time it looks around, and before the second and the third time it turns.
    pub(super) fn next(&mut self, game: Mutant) -> u32 {
        let stage = self.stage;
        self.stage = stage.wrapping_add(1);
        if stage != 1 && stage != 3 {
            return LOOK_AROUND;
        }
        let (heading, pitch) = self.dir.hp();
        let turn = if self.right_side != 0 { -deg2rad(120.0) } else { deg2rad(120.0) };
        self.dir = Vec3::from_hp(heading + turn, pitch).normalize();
        self.target = self.start.mad(self.dir, game.between(4.0, 5.0));
        if game.of(Ask::Roll, 2) { LOOK_GO } else { LOOK_TURN }
    }

    pub(super) fn plan(&self, chosen: u32, game: Mutant) -> Plan {
        let delay = || game.setting(Setting::AttackDelay);
        match chosen {
            LOOK_GO => Plan::go(action::RUN, self.target, NOWHERE, 0.0)
                .hurry(Haste::Aggressive, false)
                .say(sound::AGGRESSIVE, delay()),
            LOOK_AROUND => Plan::stand(action::LOOK_AROUND, 2000, sound::AGGRESSIVE, delay()),
            LOOK_TURN => Plan::look_to(self.target, sound::AGGRESSIVE, delay()),
            _ => Plan::NONE,
        }
    }
}

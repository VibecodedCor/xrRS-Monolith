//! What happens to a stalker who is hit: how much of it gets through, what he learns from it, and whom he tells.
//! From `CAI_Stalker::Hit` in `ai_stalker_fire.cpp`.

use super::himself::Himself;
use super::moves::Moves;
use crate::math::scalar::is_zero;
use crate::math::EPS_S;
use crate::npc_memory::Object;
use crate::rules::aim::{through_armor, Armor};
use crate::rules::{questions, Game};

/// Whoever lies there wounded does not survive a bullet.
const DEADLY: f32 = 1000.0;
/// What he remembers of it is counted in hundredths.
const REMEMBERED: f32 = 100.0;
const DANGER: u32 = 0; // eMentalStateDanger

questions! {
    /// What the rules ask of the game. Keep in step with `XrRsStalkerHitAsk` in `src/xrGame/xr_rs_stalker_hits.h`.
    pub enum Ask {
        // ---- how strong it is ----
        /// Does the console want to read about bullets?
        IsTold,
        /// (bits of a float) How strong the hit is for somebody of his rank
        TellPower,
        /// (bits of a float) How much of that gets through his armor
        TellThrough,
        IsWounded,
        /// (bits of a float) This is how strong it is.
        SetPower,

        // ---- whoever did it ----
        IsAlive,
        /// Is it somebody who is alive and an enemy?
        IsByEnemy,
        BeAlert,
        SeesHitter,
        /// He looks for him, and sees him.
        NoticeHitter,

        // ---- the cover ----
        IsCriticallyWounded,
        IsInvulnerable,
        HasCover,
        HasHitter,
        IsHitBySelf,
        IsCoverAffected,
        /// Nobody of his squad takes this cover for a while.
        AvoidCover,

        // ---- what he does ----
        Shout,
        ChooseWeapon,
        /// Is this the hit that is one too many? Then he shows it.
        WoundCritically,
        /// Whoever did it, if it was a stalker, and the scripts hear of the critical wound.
        TellOfWound,
        /// A script that watches him may say that it does not. Then he neither remembers it, nor may others change it.
        DoesItCount,
        /// Do the scripts let the hit pass? They may change it.
        DoScriptsAllow,
        /// (bits of a float) He remembers who hit him, and how badly: the damage times this.
        Remember,
        /// The same as for everybody who can be hit
        BeHit,
    }
}

/// `XrRsStalkerBlow`
#[repr(C)]
pub struct Blow {
    pub power: f32,
    /// How much of a hit somebody of his rank feels
    pub rank: f32,
    /// Whoever did it, or 0
    pub hitter: Object,
    pub time_delta: f32,
    /// Is it a bullet, and does he have armor that stops some of it?
    pub is_stopped: u32,
    pub armor: Armor,
}

/// `CAI_Stalker::Hit`
pub fn feel(blow: &Blow, game: Game<Ask>) {
    let power = power(blow, game);
    game.ask(Ask::SetPower, power.to_bits(), 0);
    if game.is(Ask::IsAlive) {
        react(power, game);
    }
    if game.is(Ask::IsAlive) && game.is(Ask::DoesItCount) {
        if !game.is(Ask::DoScriptsAllow) {
            return;
        }
        let factor = if game.is(Ask::IsInvulnerable) { 0.0 } else { REMEMBERED };
        game.ask(Ask::Remember, factor.to_bits(), 0);
    }
    game.ask(Ask::BeHit, 0, 0);
}

fn power(blow: &Blow, game: Game<Ask>) -> f32 {
    let is_told = game.is(Ask::IsTold);
    let mut power = blow.power * blow.rank;
    if is_told {
        game.ask(Ask::TellPower, power.to_bits(), 0);
    }
    if blow.is_stopped == 0 {
        return power;
    }
    power = through_armor(power, &blow.armor);
    if is_told {
        game.ask(Ask::TellThrough, power.to_bits(), 0);
    }
    if game.is(Ask::IsWounded) {
        DEADLY
    } else {
        power
    }
}

fn react(power: f32, game: Game<Ask>) {
    if game.is(Ask::IsByEnemy) {
        game.ask(Ask::BeAlert, 0, 0);
        if !game.is(Ask::SeesHitter) {
            game.ask(Ask::NoticeHitter, 0, 0);
        }
    }

    let was_critical = game.is(Ask::IsCriticallyWounded);
    if !was_critical && is_cover_unsafe(power, game) {
        game.ask(Ask::AvoidCover, 0, 0);
    }

    game.ask(Ask::Shout, 0, 0);
    game.ask(Ask::ChooseWeapon, 0, 0);
    if !game.is(Ask::IsWounded) && !was_critical && game.is(Ask::WoundCritically) {
        game.ask(Ask::TellOfWound, 0, 0);
    }
}

/// Is the cover not safe where he was hit?
fn is_cover_unsafe(power: f32, game: Game<Ask>) -> bool {
    !game.is(Ask::IsInvulnerable)
        && game.is(Ask::HasCover)
        && game.is(Ask::HasHitter)
        && !game.is(Ask::IsHitBySelf)
        && !is_zero(power, EPS_S)
        && game.is(Ask::IsCoverAffected)
}

/// What [`Himself::answer_hit`] answers
pub(super) fn knows(what: Ask) -> bool {
    matches!(what, Ask::BeAlert | Ask::SeesHitter | Ask::NoticeHitter | Ask::HasHitter | Ask::HasCover | Ask::IsHitBySelf)
}

impl Himself {
    /// What he knows himself, without the game
    pub(super) fn answer_hit(&self, blow: &Blow, what: Ask) -> Option<u32> {
        let mind = self.mind();
        match what {
            Ask::BeAlert => be_alert(self.moves()),
            Ask::SeesHitter => return Some(self.sees(blow.hitter).into()),
            Ask::NoticeHitter => {
                mind.expect(blow.hitter, self.game());
                mind.see(blow.hitter, Some(blow.time_delta), self.game());
            }
            Ask::HasHitter => return Some((blow.hitter != 0).into()),
            Ask::HasCover => return Some(self.cover().is_some().into()),
            Ask::IsHitBySelf => return Some((mind.fields().id(blow.hitter) == mind.fields().id(mind.own)).into()),
            _ => return None,
        }
        Some(0)
    }
}

fn be_alert(moves: &Moves) {
    moves.wanted().mental.set(DANGER);
}

/// Only for the rigs
#[cfg(not(windows))]
mod ffi {
    use super::*;
    use crate::rules::ffi::{play, CHost};
    use crate::stop::until_thrown;

    /// The rules alone.
    ///
    /// # Safety
    /// Every pointer is good for the call.
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_feel_hit_alone(blow: &Blow, host: *const CHost) {
        until_thrown(|| play(host, |game: Game<Ask>| feel(blow, game)))
    }
}

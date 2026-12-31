//! What stalkers say, and what they learn from each other: when they call out, which line fits and how
//! soon and how long. From `stalker_combat_action_base.cpp`, `stalker_combat_actions.cpp`,
//! `stalker_combat_planner.cpp`, `stalker_low_cover_actions.cpp`,
//! `agent_member_manager.cpp`, `stalker_sound_data_visitor.cpp` and `ai/stalker/ai_stalker*.cpp`.
//!
//! Whether he may cheer because an enemy is down is in [`super::aim`], which voices push others aside and which sample
//! plays in `game_sound/voices.rs`.

use super::{questions, Game};
use core::ffi::{c_char, CStr};

questions! {
    /// What the rules ask of the game.
    pub enum Ask {
        // ---- the enemy that is chosen ----
        HasEnemy,
        IsEnemyHuman,
        IsEnemyVisible,
        /// (number) Squared.
        EnemyDistance,

        // ---- the squad ----
        /// Is nobody of the squad who fights talking? ([`may_talk`])
        MayTalk,
        IsInGroup,
        MemberCount,
        FighterCount,
        /// How many enemies the squad has.
        EnemyCount,
        /// (member) Does it fight?
        IsFighting,
        /// (member) Is it talking, or about to?
        IsTalking,

        // ---- the stalker ----
        IsAlive,
        IsWounded,
        /// Did the enemy not see him yet?
        IsUnnoticed,
        IsAttackingFromSide,
        MakesFireSense,

        // ---- a grenade that falls next to him ----
        IsGrenade,
        IsThrowerThere,
        IsThrowerEnemy,
        /// (number)
        GrenadeDistance,
        /// When it explodes.
        GrenadeTime,

        // ---- others ----
        /// Does the one who fell still live?
        IsMemberAlive,
        /// Is it a creature that hit him?
        IsHitByCreature,
        IsHitByEnemy,
        /// Did an anomaly or the like kill him?
        IsKilledByAnomaly,

        // ---- somebody whom he sees or hears (which) ----
        IsFriend,
        IsVisible,
        IsFriendAlive,
        HasFriendEnemy,
        IsFriendsEnemyGone,
        IsFriendsEnemyHis,
        HasDanger,
        HasFriendDanger,
        IsFriendVisible,
        TakeDanger,
        TakeEnemy,
    }
}

/// `StalkerSpace::EStalkerSounds`
pub mod sound {
    pub const DIE: u32 = 0;
    pub const DIE_IN_ANOMALY: u32 = 1;
    pub const INJURING: u32 = 2;
    pub const HUMMING: u32 = 3;
    pub const ALARM: u32 = 4;
    pub const ATTACK_ALONE: u32 = 5;
    pub const ATTACK_ONE: u32 = 6;
    pub const ATTACK_SEVERAL: u32 = 7;
    pub const BACKUP: u32 = 8;
    pub const DETOUR: u32 = 9;
    pub const SEARCH_TOGETHER: u32 = 10;
    pub const SEARCH_ALONE: u32 = 11;
    pub const LOST_ALONE: u32 = 12;
    pub const LOST_TOGETHER: u32 = 13;
    pub const INJURING_BY_FRIEND: u32 = 14;
    pub const PANIC_HUMAN: u32 = 15;
    pub const PANIC_MONSTER: u32 = 16;
    pub const TOLLS: u32 = 17;
    pub const WOUNDED: u32 = 18;
    pub const GRENADE: u32 = 19;
    pub const FRIENDLY_GRENADE: u32 = 20;
    pub const NEED_BACKUP: u32 = 21;
    pub const RUNNING_IN_DANGER: u32 = 22;
    pub const KILL_WOUNDED: u32 = 23;
    pub const ENEMY_CRITICALLY_WOUNDED: u32 = 24;
    pub const ENEMY_DOWN: u32 = 25;
    pub const THROW_GRENADE: u32 = 26;
    /// The first that scripts add
    pub const SCRIPT: u32 = 27;
    /// He says nothing.
    pub const NONE: u32 = u32::MAX;
}

/// `EStalkerSoundMasks`: which of what he says is one group.
pub mod group {
    /// What nothing sets off: said by plans, not by what happens to him.
    const NOT_SET_OFF: u32 = 1 << 31 | 1 << 30;
    pub const CALM: u32 = 1 << 29 | NOT_SET_OFF;
    pub const DANGER: u32 = 1 << 28 | NOT_SET_OFF;
    /// An enemy is wounded or dead.
    pub const DOWN: u32 = 1 << 14 | DANGER;
}

/// `ESoundTypes` of a creature
mod kind {
    const CREATURE: u32 = 0x2000_0000;
    pub const DYING: u32 = CREATURE | 0x0002_0000;
    pub const INJURING: u32 = CREATURE | 0x0001_0000;
    pub const TALKING: u32 = CREATURE | 0x0000_4000;
}

/// Something that a stalker can say, as for `CSoundPlayer::add`.
#[repr(C)]
pub struct Voice {
    /// The line of his section that names the samples
    pub key: *const c_char,
    pub kind: u32,
    /// 0 is the most urgent.
    pub priority: u32,
    pub mask: u32,
    pub sound: u32,
    /// Do friends who hear it learn whom he fights ([`hear`])?
    pub tells: u32,
}

// SAFETY: the text is a constant.
unsafe impl Sync for Voice {}

const fn voice(key: &'static CStr, kind: u32, priority: u32, mask: u32, sound: u32, tells: bool) -> Voice {
    Voice { key: key.as_ptr(), kind, priority, mask, sound, tells: tells as u32 }
}

/// `LoadSounds`: all that a stalker can say.
pub static VOICES: [Voice; 27] = [
    voice(c"sound_death", kind::DYING, 0, u32::MAX, sound::DIE, true),
    voice(c"sound_anomaly_death", kind::DYING, 0, u32::MAX, sound::DIE_IN_ANOMALY, false),
    voice(c"sound_hit", kind::INJURING, 1, u32::MAX, sound::INJURING, true),
    voice(c"sound_friendly_fire", kind::INJURING, 1, u32::MAX, sound::INJURING_BY_FRIEND, true),
    voice(c"sound_panic_human", kind::TALKING, 2, group::DANGER, sound::PANIC_HUMAN, true),
    voice(c"sound_panic_monster", kind::TALKING, 2, group::DANGER, sound::PANIC_MONSTER, true),
    voice(c"sound_grenade_alarm", kind::TALKING, 3, group::DANGER, sound::GRENADE, true),
    voice(c"sound_friendly_grenade_alarm", kind::TALKING, 3, group::DANGER, sound::FRIENDLY_GRENADE, true),
    voice(c"sound_tolls", kind::TALKING, 4, group::DANGER, sound::TOLLS, true),
    voice(c"sound_wounded", kind::TALKING, 4, group::DANGER, sound::WOUNDED, true),
    voice(c"sound_alarm", kind::TALKING, 5, 1 << 0 | group::DANGER, sound::ALARM, true),
    voice(c"sound_attack_no_allies", kind::TALKING, 5, 1 << 1 | group::DANGER, sound::ATTACK_ALONE, true),
    voice(c"sound_attack_allies_single_enemy", kind::TALKING, 5, 1 << 2 | group::DANGER, sound::ATTACK_ONE, true),
    voice(c"sound_attack_allies_several_enemies", kind::TALKING, 5, 1 << 3 | group::DANGER, sound::ATTACK_SEVERAL, true),
    voice(c"sound_backup", kind::TALKING, 5, 1 << 4 | group::DANGER, sound::BACKUP, true),
    voice(c"sound_detour", kind::TALKING, 5, 1 << 5 | group::DANGER, sound::DETOUR, true),
    voice(c"sound_search1_no_allies", kind::TALKING, 5, 1 << 6 | group::DANGER, sound::SEARCH_ALONE, true),
    voice(c"sound_search1_with_allies", kind::TALKING, 5, 1 << 7 | group::DANGER, sound::SEARCH_TOGETHER, true),
    voice(c"sound_enemy_lost_no_allies", kind::TALKING, 5, 1 << 8 | group::DANGER, sound::LOST_ALONE, true),
    voice(c"sound_enemy_lost_with_allies", kind::TALKING, 5, 1 << 9 | group::DANGER, sound::LOST_TOGETHER, true),
    voice(c"sound_humming", kind::TALKING, 6, 1 | group::CALM, sound::HUMMING, false),
    voice(c"sound_need_backup", kind::TALKING, 4, 1 << 10 | group::DANGER, sound::NEED_BACKUP, true),
    voice(c"sound_running_in_danger", kind::TALKING, 6, 1 << 11 | group::DANGER, sound::RUNNING_IN_DANGER, true),
    voice(c"sound_kill_wounded", kind::TALKING, 5, 1 << 12 | group::DANGER, sound::KILL_WOUNDED, true),
    voice(c"sound_enemy_critically_wounded", kind::TALKING, 4, 1 << 13 | group::DANGER, sound::ENEMY_CRITICALLY_WOUNDED, true),
    voice(c"sound_enemy_killed_or_wounded", kind::TALKING, 4, group::DOWN, sound::ENEMY_DOWN, true),
    voice(c"sound_throw_grenade", kind::TALKING, 5, 1 << 12 | group::DANGER, sound::THROW_GRENADE, true),
];

/// When a stalker may have something to say.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Occasion {
    Panic,
    Attack,
    Search,
    EnemyLost,
    TakeCover,
    Detour,
    /// While he attacks from the side.
    NeedBackup,
    /// The fight begins.
    Alarm,
    Grenade,
    MemberDown,
    Hit,
    Death,
}

/// A line, and in which times it begins and ends, as for `CSoundPlayer::play`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub sound: u32,
    pub max_start: u32,
    pub min_start: u32,
    pub max_stop: u32,
    pub min_stop: u32,
}

impl Line {
    fn at(&mut self, max_start: u32, min_start: u32, max_stop: u32, min_stop: u32) {
        (self.max_start, self.min_start, self.max_stop, self.min_stop) = (max_start, min_start, max_stop, min_stop);
    }
}

/// What he says. `line` comes with the times that the game wants and changes if the occasion has its own.
pub fn say(occasion: Occasion, now: u32, line: &mut Line, game: Game<Ask>) {
    line.sound = choose(occasion, now, line, game).unwrap_or(sound::NONE);
}

fn choose(occasion: Occasion, now: u32, line: &mut Line, game: Game<Ask>) -> Option<u32> {
    let when = |is_so: bool, sound: u32| is_so.then_some(sound);
    match occasion {
        Occasion::Panic => Some(if game.is(Ask::IsEnemyHuman) { sound::PANIC_HUMAN } else { sound::PANIC_MONSTER }),
        Occasion::Attack => (game.is(Ask::IsEnemyHuman) && game.is(Ask::MayTalk)).then(|| {
            if game.number(Ask::FighterCount) <= 1 {
                sound::ATTACK_ALONE
            } else if game.number(Ask::EnemyCount) > 1 {
                sound::ATTACK_SEVERAL
            } else {
                sound::ATTACK_ONE
            }
        }),
        Occasion::Search => together(sound::SEARCH_TOGETHER, sound::SEARCH_ALONE, game),
        Occasion::EnemyLost => together(sound::LOST_TOGETHER, sound::LOST_ALONE, game),
        Occasion::TakeCover => {
            line.at(0, 0, 6000, 4000);
            let is_needed = game.is(Ask::HasEnemy)
                && game.is(Ask::IsEnemyHuman)
                && game.is(Ask::MayTalk)
                && game.float(Ask::EnemyDistance) < 10.0 * 10.0
                && game.is(Ask::IsEnemyVisible)
                && game.is(Ask::IsInGroup);
            when(is_needed, sound::BACKUP)
        }
        Occasion::Detour => {
            when(game.is(Ask::HasEnemy) && game.is(Ask::IsEnemyHuman) && game.is(Ask::IsInGroup), sound::DETOUR)
        }
        Occasion::NeedBackup => {
            line.at(3000, 3000, 10000, 10000);
            when(game.is(Ask::IsAttackingFromSide) && game.is(Ask::MakesFireSense), sound::NEED_BACKUP)
        }
        Occasion::Alarm => {
            let is_new = game.is(Ask::IsEnemyVisible)
                && game.is(Ask::IsEnemyHuman)
                && game.is(Ask::MayTalk)
                && game.number(Ask::MemberCount) > 1
                && !game.is(Ask::IsUnnoticed);
            when(is_new, sound::ALARM)
        }
        Occasion::Grenade => {
            if !game.is(Ask::IsGrenade) || !game.is(Ask::IsInGroup) || !game.is(Ask::IsThrowerThere) {
                None
            } else if game.is(Ask::IsThrowerEnemy) {
                Some(sound::GRENADE)
            } else if game.float(Ask::GrenadeDistance) < 5.0 {
                // He complains when it is over
                let left = game.number(Ask::GrenadeTime).saturating_sub(now);
                line.at(left.wrapping_add(1500), left.wrapping_add(1000), 0, 0);
                Some(sound::FRIENDLY_GRENADE)
            } else {
                None
            }
        }
        Occasion::MemberDown => {
            line.at(3000, 2000, 0, 0);
            game.is(Ask::IsInGroup).then(|| if game.is(Ask::IsMemberAlive) { sound::WOUNDED } else { sound::TOLLS })
        }
        Occasion::Hit => when(
            game.is(Ask::IsHitByCreature) && !game.is(Ask::IsWounded) && game.is(Ask::IsHitByEnemy),
            sound::INJURING,
        ),
        Occasion::Death => Some(if game.is(Ask::IsKilledByAnomaly) { sound::DIE_IN_ANOMALY } else { sound::DIE }),
    }
}

/// One line for a squad, one for somebody who fights alone.
fn together(with_others: u32, alone: u32, game: Game<Ask>) -> Option<u32> {
    game.is(Ask::MayTalk).then(|| if game.number(Ask::FighterCount) > 1 { with_others } else { alone })
}

/// `can_cry_noninfo_phrase`: talk that helps nobody has to wait until those who fight are silent.
pub fn may_talk(members: u32, game: Game<Ask>) -> bool {
    !(0..members).any(|i| game.of(Ask::IsFighting, i) && game.of(Ask::IsTalking, i))
}

/// `react_on_grenades`, `react_on_member_death`: is it time to react to something that happened `since`?
pub fn is_reaction_due(since: u32, delay: u32, now: u32) -> bool {
    now >= since.wrapping_add(delay)
}

/// `UpdateCL`: does he pant? `movement`: 0 walks, 1 runs, 2 stands. `mental`: 0 is in danger. `body`: 0
/// crouches, 1 stands.
pub fn is_running_in_danger(speed: f32, movement: u32, mental: u32, body: u32) -> bool {
    speed > 0.001 && movement == 1 && mental == 0 && body == 1
}

/// `CStalkerSoundDataVisitor::visit`: he hears a voice and learns whom the other one fights, or what
/// they are afraid of.
pub fn hear(game: Game<Ask>) {
    if game.is(Ask::HasEnemy) || !game.is(Ask::IsFriend) {
        return;
    }
    if !game.is(Ask::HasFriendEnemy) {
        share_danger(0, game);
        return;
    }
    if !game.is(Ask::IsFriendsEnemyGone)
        && game.is(Ask::IsFriendsEnemyHis)
        && game.is(Ask::IsFriendAlive)
        && game.is(Ask::IsAlive)
    {
        game.act(Ask::TakeEnemy, 0);
    }
}

/// `process_enemies`: the same with whom he sees. The first one who fights is enough.
pub fn look_at_friends(count: u32, game: Game<Ask>) {
    for i in 0..count {
        if !game.of(Ask::IsVisible, i) || !game.of(Ask::IsFriend, i) || !game.of(Ask::IsFriendAlive, i) {
            continue;
        }
        if !game.of(Ask::HasFriendEnemy, i) {
            share_danger(i, game);
        } else if game.of(Ask::IsFriendVisible, i) {
            game.act(Ask::TakeEnemy, i);
            return;
        }
    }
}

fn share_danger(friend: u32, game: Game<Ask>) {
    if !game.of(Ask::HasDanger, friend) && game.of(Ask::HasFriendDanger, friend) {
        game.act(Ask::TakeDanger, friend);
    }
}

//! What mutants of all kinds do besides their states: whom they can get to, what they hear, see and feel, how they strike,
//! their voices and where they look.
//!
//! Port of `CBaseMonster` in `src/xrGame/ai/monsters/basemonster` and of `CMonsterCoverManager::less_cover_direction`. What a
//! mutant remembers of this is in [`Mutant`], which C++ reads. What is needed in any case comes with a call, and what depends
//! on the decision is asked. Scripts take part in some answers, so nothing is held while the game is asked.

use super::body::{self, state, Pace};
use super::fight::{is_lasting, is_looking, is_off_the_grid, middle_look, next_look, pierce, run_and_look, stagger, OutOfReach};
use super::knows::{Knows, Who};
use super::memory::{self, hear, hit_side, voice_delay};
use super::settings::Changeable;
use super::squad::push;
use super::states::kinds::{Whole, FEEL_FAR, MAY_DRAG};
use crate::math::{Vec3, PI, PI_DIV_2};
use crate::rules::ffi::{play, CHost};
use crate::rules::{questions, Game};
use core::cell::Cell;
use core::ffi::CStr;
use core::ptr::null;

/// No answer of a script
const NOTHING: u32 = u32::MAX;

/// `SMutant`
#[repr(C)]
pub struct Mutant {
    // since its last thought
    is_damaged: Cell<bool>,
    is_aggressive: Cell<bool>,
    pub(super) hears_danger: Cell<bool>,
    pub(super) hears_something: Cell<bool>,
    /// At its enemy, while it runs past
    pub(super) looks_left: Cell<bool>,
    pub(super) looks_right: Cell<bool>,

    // C++ sets these.
    pub(super) is_asleep: Cell<bool>,
    /// It does not tell friends whom it fights.
    pub(crate) keeps_enemies: Cell<bool>,
    pub(super) ignores_strikes: Cell<bool>,
    pub(super) is_invisible: Cell<bool>,
    /// Out of the actor's aim, by a script
    pub(crate) is_defence_forced: Cell<bool>,
    /// As a script wants it, and not as it feels
    pub(super) moves_as_wanted: Cell<bool>,
    /// When it has hit its enemy
    pub(super) struck_at: Cell<u32>,

    reach: Cell<OutOfReach>,
    /// Since when it is not at home, 0 if it is
    away_since: Cell<u32>,

    /// Right now
    pub(super) runs_script: Cell<bool>,
    /// Its state is one that a script chose.
    pub(super) obeys_script: Cell<bool>,
    /// It lives there.
    pub(super) is_indoor: Cell<bool>,
    /// How far its enemy has to be aside for a jump at it
    pub(crate) melee_angle: Cell<f32>,
    /// So far, by a script. Negative if that is as for its kind
    pub(crate) hears_up_to: Cell<f32>,
    /// `EMutant`, [`NOTHING`] as long as it has no states
    kind: Cell<u32>,
    /// Where it walks as a script wants it, and when it chose that
    pub(super) beside_leader: Cell<Vec3>,
    pub(super) beside_leader_since: Cell<u32>,
    /// Where it goes by the map
    pub(super) map_place: Cell<Vec3>,
    pub(super) map_cell: Cell<u32>,

    /// Whom it obeys, or null
    pub(super) controller: Cell<Who>,
    /// Whom it goes to then
    pub(super) follows: Cell<Who>,
    /// Team, squad and group that it was in before. C++ uses them.
    pub(super) free: Cell<[i32; 3]>,

    // only Rust knows
    voice: Cell<u32>,
    /// The frame in which a script was asked what to do, and its answer
    asked_in: Cell<u32>,
    script_state: Cell<u32>,
    pushed_at: Cell<u32>,
}

/// 165 degrees: right behind it
const MELEE_ANGLE: f32 = 2.8798;

/// `EMutantGift`
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Gift {
    Invisibility,
    /// A corpse
    Drag,
    PsiAttack,
    Earthquake,
    /// An enemy that it does not see
    FeelsFar,
    JumpsOverPhysics,
    /// A controller
    Obeys,
}

questions! {
    /// `EMutantAsk`
    pub enum Ask {
        // where it can go
        IsEnemyAtHome,
        /// The enemy, or so much farther along x and z (floats)
        IsAccessible,
        /// That of the enemy, or where it is pushed to
        IsPlaceValid,
        IsNodeValid,
        /// The node of the place that it is pushed to
        FindNode,
        Slide,
        MoveThere,
        /// Of a thing that it could eat: another node for it, if there is one
        CorrectNode,
        IsNodeAccessible,

        // hits
        /// It may be too much for a part of its body.
        Wound,
        /// With so much power (float), and whether the skin held
        ScriptAllows,
        IsAlive,
        HearHit,
        Pain,
        /// It is moved from this EHitSide.
        Flinch,
        TellOfHit,
        IsNeutral,
        AddEnemy,

        // what it hears and sees
        ReadSound,
        IsEnemy,
        /// How loud (float)
        TellScript,
        IsSomebody,
        IsSomebodyAlive,
        IsMutant,
        TellEnemy,

        // what it does
        Hit,
        Claws,
        /// For so long, in ms
        Stagger,
        HasHitEffect,
        HitEffect,
        /// EMonsterState that a script wants, or -1
        ScriptState,
        /// In this direction (float)
        IsWallAt,
    }
}

type Host<'a> = Game<'a, Ask>;

/// `SMutantReach`
#[repr(C)]
pub struct Reach {
    pub(super) enemy: Vec3,
    /// Of its node
    pub(super) node: Vec3,
    pub(super) now: u32,
    pub(super) is_at_home: bool,
    pub(super) has_enemy: bool,
}

/// `SMutantHit`
#[repr(C)]
pub struct Hit {
    pub(super) power: f32,
    pub(super) armor_piercing: f32,
    pub(super) skin: f32,
    /// What comes through in any case
    pub(super) share: f32,
    pub(super) is_strike: bool,
    pub(super) is_bullet: bool,
    pub(super) is_invulnerable: bool,
    pub(super) is_alive: bool,
    pub(super) is_wounded: bool,
}

/// `SMutantNoise`
#[repr(C)]
pub struct Noise {
    pub(super) who: Who,
    pub(super) place: Vec3,
    /// Of the mutant
    pub(super) center: Vec3,
    /// That of who made it, if it is somebody
    pub(super) node: u32,
    pub(super) now: u32,
    /// ESoundTypes
    pub(super) kind: u32,
    pub(super) power: f32,
    /// How far the mutant hears
    pub(super) range: f32,
    pub(super) is_alive: bool,
    pub(super) is_own: bool,
    pub(super) is_of_somebody: bool,
}

/// `SMutantStrike`
#[repr(C)]
pub struct Strike {
    pub(super) power: f32,
    pub(super) stagger_factor: f32,
    pub(super) now: u32,
    pub(super) is_alive: bool,
    pub(super) is_at_enemy: bool,
    pub(super) is_at_actor: bool,
    pub(super) shows_claws: bool,
}

/// `SMutantRun`
#[repr(C)]
pub struct Run {
    pub(super) way: Vec3,
    pub(super) to_enemy: Vec3,
    /// EMonsterState
    pub(super) state: u32,
    pub(super) has_way: bool,
}

/// `ControlCom::EControlType`
mod part {
    pub const ROTATION_JUMP: u32 = 7;
    pub const MELEE_JUMP: u32 = 10;
}

/// `MonsterSound::EType`
mod voice {
    pub const IDLE: u32 = 1;
    pub const EAT: u32 = 2;
    pub const AGGRESSIVE: u32 = 3;
    pub const ATTACK_HIT: u32 = 4;
    pub const PANIC: u32 = 11;
    pub const IDLE_DISTANT: u32 = 12;
}

/// `CBaseMonster::check_start_conditions`: some jumps only go with some ways to attack. `now` is its state.
pub(super) fn may_start(kind: u32, now: u32, has_strikes: bool) -> bool {
    if !matches!(kind, part::ROTATION_JUMP | part::MELEE_JUMP) {
        return true;
    }
    let is = |what| state::is(now, what);
    // The bits of ATTACK_RUN are also in the attack on the run (ATTACK | 3).
    if is(state::ATTACK_RUN) {
        return true;
    }
    // If a script gave it strikes, any attack will do: chimeras do not say which one theirs is.
    kind == part::MELEE_JUMP && if has_strikes { is(state::ATTACK) } else { is(state::ATTACK_MELEE) }
}

/// `accessible_epsilon` and `enemy_inaccessible`
fn is_out_of_reach(at: &Reach, game: Host) -> bool {
    const ASIDE: f32 = 1.5;
    let near = [(0.0, 0.0), (-ASIDE, 0.0), (ASIDE, 0.0), (0.0, -ASIDE), (0.0, ASIDE)];
    let is_accessible = !is_off_the_grid(at.enemy, at.node)
        && game.is(Ask::IsEnemyAtHome)
        && near.iter().any(|&(x, z): &(f32, f32)| game.about(Ask::IsAccessible, x.to_bits(), z.to_bits()))
        && game.is(Ask::IsPlaceValid)
        && game.is(Ask::IsNodeValid);
    !is_accessible
}

/// `useful`: a corpse that it can get to
pub(super) fn is_food(is_corpse: bool, game: Host) -> bool {
    game.is(Ask::IsAccessible)
        && (game.is(Ask::IsNodeValid) || game.is(Ask::CorrectNode))
        && game.is(Ask::IsNodeAccessible)
        && is_corpse
}

/// `HitSignal`. `here`: where the mutant is
pub(super) fn feels_hit(dir: Vec3, is_on_bone: bool, knows: &Knows, who: Who, now: u32, here: &Cell<Vec3>, game: Host) {
    if !game.is(Ask::IsAlive) {
        return;
    }
    game.act(Ask::HearHit, 0);
    if game.is(Ask::IsAlive) {
        game.act(Ask::Pain, 0);
    }
    if is_on_bone {
        let side = hit_side(dir);
        game.act(Ask::Flinch, side);
        knows.note_hit(memory::Hit { who, time: now, side, place: here.get() });
        knows.is_hurt();
        game.act(Ask::TellOfHit, 0);
        if game.is(Ask::IsNeutral) {
            game.act(Ask::AddEnemy, 0);
        }
    }
}

/// `feel_sound_new`. `here`: where the mutant is
pub(super) fn hears(noise: &Noise, knows: &Knows, here: &Cell<Vec3>, settings: &Changeable, game: Host) {
    const UNKNOWN: u32 = u32::MAX;
    if !noise.is_alive || noise.is_own {
        return;
    }
    game.act(Ask::ReadSound, 0);
    if noise.kind == UNKNOWN {
        return;
    }
    let distance = noise.center.distance_to(noise.place);
    let Some(heard) = hear(noise.kind, noise.power, distance, noise.range, noise.is_of_somebody) else {
        return;
    };
    if noise.is_of_somebody && !game.is(Ask::IsEnemy) {
        knows.note_help(noise.kind, noise.node, noise.now);
        return;
    }
    if heard.is_hit {
        knows.note_hit(memory::Hit { who: noise.who, time: noise.now, side: memory::side::FRONT, place: here.get() });
    }
    game.act(Ask::TellScript, heard.power.to_bits());
    if heard.power >= settings.loud_from {
        knows.note_noise(memory::Noise::new(noise.who, noise.kind, noise.place, heard.power, noise.now, here.get()));
    }
}

/// `less_cover_direction`: into the middle between the walls to both sides of the most open way
pub(super) fn look_into_open(way: f32, game: Host) -> f32 {
    // Up to the first wall to one side, or as far as it looks
    let open_up_to = |side: f32| {
        let step = side * (10.0 * PI / 180.0);
        let mut angle = way;
        while is_looking(angle, way) {
            if game.of(Ask::IsWallAt, angle.to_bits()) {
                return angle;
            }
            angle = next_look(angle, step);
        }
        next_look(way, side * PI_DIV_2)
    };
    let left = open_up_to(-1.0);
    middle_look(left, open_up_to(1.0))
}

impl Mutant {
    pub(super) fn new() -> Mutant {
        Mutant {
            is_damaged: Cell::default(),
            is_aggressive: Cell::default(),
            hears_danger: Cell::default(),
            hears_something: Cell::default(),
            looks_left: Cell::default(),
            looks_right: Cell::default(),
            is_asleep: Cell::default(),
            keeps_enemies: Cell::default(),
            ignores_strikes: Cell::default(),
            struck_at: Cell::default(),
            reach: Cell::default(),
            away_since: Cell::default(),
            is_invisible: Cell::default(),
            is_defence_forced: Cell::default(),
            moves_as_wanted: Cell::default(),
            runs_script: Cell::default(),
            obeys_script: Cell::default(),
            is_indoor: Cell::default(),
            melee_angle: Cell::new(MELEE_ANGLE),
            hears_up_to: Cell::new(-1.0),
            kind: Cell::new(NOTHING),
            beside_leader: Cell::new(Vec3::ZERO),
            beside_leader_since: Cell::default(),
            map_place: Cell::new(Vec3::ZERO),
            map_cell: Cell::new(NOTHING),
            controller: Cell::new(null()),
            follows: Cell::new(null()),
            free: Cell::default(),
            voice: Cell::default(),
            asked_in: Cell::new(NOTHING),
            script_state: Cell::new(NOTHING),
            pushed_at: Cell::default(),
        }
    }

    /// `reinit`: some of it only
    pub(super) fn begins_again(&self) {
        for flag in [
            &self.is_damaged,
            &self.is_aggressive,
            &self.looks_left,
            &self.looks_right,
            &self.is_asleep,
            &self.keeps_enemies,
            &self.ignores_strikes,
            &self.is_invisible,
            &self.moves_as_wanted,
            &self.runs_script,
        ] {
            flag.set(false);
        }
        self.voice.set(voice::IDLE);
        self.reach.set(OutOfReach::default());
        self.away_since.set(0);
        self.beside_leader.set(Vec3::ZERO);
        self.beside_leader_since.set(0);
        self.map_cell.set(NOTHING);
        self.controller.set(null());
        self.follows.set(null());
    }

    // ---- what kind of mutant it is -------------------------------------------------------

    pub(super) fn becomes(&self, kind: Whole) {
        self.kind.set(kind as u32);
    }

    /// What its animations go by: hurt, or a turn to the left or the right in a run
    pub(super) fn motion_flags(&self) -> [*const Cell<bool>; 3] {
        [&self.is_damaged, &self.looks_left, &self.looks_right]
    }

    /// What it was made as
    pub(super) fn kin(&self) -> Whole {
        // SAFETY: `becomes` puts one of them there, and before that it is 0.
        unsafe { core::mem::transmute::<u32, Whole>(self.kind.get()) }
    }

    pub(super) fn is_a(&self, kind: Whole) -> bool {
        self.is_one_of(&[kind])
    }

    fn is_one_of(&self, kinds: &[Whole]) -> bool {
        kinds.iter().any(|&kind| kind as u32 == self.kind.get())
    }

    /// `ability_*`: what scripts ask, too
    pub(crate) fn can(&self, gift: Gift) -> bool {
        use Whole::*;
        match gift {
            Gift::Invisibility => self.is_one_of(&[Bloodsucker]),
            Gift::Drag => self.is_one_of(MAY_DRAG),
            Gift::PsiAttack => self.is_one_of(&[Pseudodog, PsyDog]),
            Gift::Earthquake => self.is_one_of(&[Gigant]),
            Gift::FeelsFar => self.is_one_of(FEEL_FAR),
            Gift::JumpsOverPhysics => self.is_one_of(&[Snork]),
            Gift::Obeys => self.is_one_of(&[Flesh, Gigant, Dog, Boar, Tushkano, Zombie]),
        }
    }

    /// `ability_pitch_correction`: with its way
    pub(super) fn leans(&self) -> bool {
        !self.is_one_of(&[Whole::Bloodsucker, Whole::Zombie, Whole::Controller])
    }

    /// `TranslateActionToPathParams`: how fast it may go for what it does, and how fast it wants to
    pub(super) fn pace(&self, action: u32, attacks_on_move: bool) -> Pace {
        let only_walks = self.is_one_of(&[Whole::Gigant, Whole::Controller]);
        body::pace(action, self.is_damaged.get(), attacks_on_move, self.is_invisible.get(), self.moves_as_wanted.get(), only_walks)
    }

    /// `HitEntityInJump`: with which motion, if it does at all
    pub(super) fn strike_in_jump(&self) -> Option<&'static CStr> {
        use Whole::*;
        [
            (&[Cat, Pseudodog, PsyDog] as &[Whole], c"run_jamp_1"),
            (&[Chimera, Gigant], c"jump_attack_1"),
            (&[Dog], c"jump_ataka_02"),
            (&[Snork], c"stand_attack_2_1"),
        ]
        .into_iter()
        .find_map(|(kinds, name)| self.is_one_of(kinds).then_some(name))
    }

    /// `UpdateMemory`: what its thought came to, [`super::knows::feels`]
    pub(super) fn feels(&self, feels: u32) {
        use super::knows::feels::*;
        self.hears_danger.set(feels & HEARS_DANGER != 0);
        self.hears_something.set(feels & HEARS_SOMETHING != 0);
        self.is_damaged.set(feels & IS_DAMAGED != 0);
        self.is_aggressive.set(feels & IS_AGGRESSIVE != 0);
    }

    // ---- where it is ---------------------------------------------------------------------

    /// `update_enemy_accessible_and_at_home_info`
    pub(super) fn watches(&self, at: &Reach, game: Host) {
        if at.is_at_home {
            self.away_since.set(0);
        } else if self.away_since.get() == 0 {
            self.away_since.set(at.now);
        }
        if !at.has_enemy {
            self.reach.set(OutOfReach::default());
            return;
        }
        let out_of_reach = is_out_of_reach(at, game);
        let mut reach = self.reach.get();
        reach.watch(at.now, out_of_reach);
        self.reach.set(reach);
    }

    /// `enemy_accessible`
    pub(super) fn reaches_enemy(&self, now: u32, is_beside_it: bool) -> bool {
        let since = self.reach.get().first;
        since == 0 || !is_beside_it && is_lasting(since, 3000, now)
    }

    /// `at_home`: or not away for long
    pub(super) fn is_home(&self, now: u32) -> bool {
        let since = self.away_since.get();
        since == 0 || is_lasting(since, 4000, now)
    }

    /// `update_pos_by_grouping_behaviour`: the others push it, as far as the level allows. `place` is where it gets to.
    pub(super) fn is_pushed(&self, now: u32, force: Vec3, place: &Cell<Vec3>, game: Host) {
        if self.pushed_at.get() == 0 {
            self.pushed_at.set(now);
        }
        let time = now.wrapping_sub(self.pushed_at.replace(now));
        let Some(to) = push(place.get(), Vec3 { y: 0.0, ..force }, time) else {
            return;
        };
        place.set(to);
        if !game.is(Ask::FindNode) {
            return;
        }
        game.act(Ask::Slide, 0);
        if game.is(Ask::IsPlaceValid) && game.is(Ask::FindNode) {
            game.act(Ask::MoveThere, 0);
        }
    }

    /// `post_fsm_update`, if it has an enemy: a mutant that attacks looks at it while it runs.
    pub(super) fn looks_aside(&self, run: &Run) {
        let side = if state::is(run.state, state::ATTACK) && run.has_way { run_and_look(run.way, run.to_enemy) } else { 0 };
        self.looks_left.set(side == 1);
        self.looks_right.set(side == 2);
    }

    // ---- what it feels -------------------------------------------------------------------

    /// `Hit`: is it one for the mutant, once its skin has stopped a part of it?
    pub(super) fn takes_hit(&self, hit: &Hit, game: Host) -> bool {
        if self.ignores_strikes.get() && hit.is_strike || hit.is_invulnerable {
            return false;
        }
        if hit.is_alive && !hit.is_wounded {
            game.act(Ask::Wound, 0);
        }
        let (power, is_held) = if hit.is_bullet {
            let pierced = pierce(hit.power, hit.armor_piercing, hit.skin, hit.share);
            (pierced.power, !pierced.through)
        } else {
            (hit.power, false)
        };
        game.about(Ask::ScriptAllows, power.to_bits(), is_held.into())
    }

    /// `feel_vision_isRelevant`: friends tell it about their enemies instead.
    pub(super) fn sees(&self, is_alive: bool, is_visible: bool, game: Host) -> bool {
        if !is_alive || self.is_asleep.get() || !is_visible || !game.is(Ask::IsSomebody) {
            return false;
        }
        if !game.is(Ask::IsSomebodyAlive) || game.is(Ask::IsEnemy) {
            return true;
        }
        if !self.keeps_enemies.get() && game.is(Ask::IsMutant) {
            game.act(Ask::TellEnemy, 0);
        }
        false
    }

    // ---- what it does --------------------------------------------------------------------

    /// `HitEntity`: only its enemy
    pub(super) fn strikes(&self, strike: &Strike, knows: &Knows, game: Host) {
        if !strike.is_alive || !strike.is_at_enemy {
            return;
        }
        game.act(Ask::Hit, 0);
        if strike.is_at_actor && strike.shows_claws {
            game.act(Ask::Claws, 0);
            game.act(Ask::Stagger, stagger(strike.power, strike.stagger_factor));
            if !game.is(Ask::HasHitEffect) {
                game.act(Ask::HitEffect, 0);
            }
        }
        knows.has_struck();
        self.struck_at.set(strike.now);
    }

    /// `set_state_sound`: the more of them there are (`near`, besides itself), the less often each is heard. `say` gets the
    /// sound, and how long it has to have been silent.
    pub fn speaks(
        &self,
        settings: &Changeable,
        kind: u32,
        at_once: bool,
        near: impl FnOnce() -> u8,
        to_actor: impl FnOnce() -> f32,
        say: impl FnOnce(u32, u32),
    ) {
        let mut kind = kind;
        if at_once {
            say(kind, 0);
        } else if kind == voice::AGGRESSIVE && self.voice.get() != voice::AGGRESSIVE {
            say(voice::ATTACK_HIT, 0);
        } else {
            let voices = near().wrapping_add(1);
            let usual = match kind {
                voice::IDLE if to_actor() > settings.distant_sound_range => {
                    kind = voice::IDLE_DISTANT;
                    Some(settings.distant_sound_delay)
                }
                voice::IDLE => Some(settings.idle_sound_delay),
                voice::EAT => Some(settings.eat_sound_delay),
                voice::AGGRESSIVE | voice::PANIC => Some(settings.attack_sound_delay),
                _ => None,
            };
            say(kind, usual.map_or(0, |usual| voice_delay(usual, voices.into())));
        }
        self.voice.set(kind);
    }

    /// `script_combat_substate`: a script is asked once in a frame, and all who want to know get its answer.
    pub(super) fn script_state(&self, frame: u32, game: Host) -> u32 {
        if self.asked_in.get() != frame {
            // Whoever asks while the script answers gets none.
            self.asked_in.set(frame);
            self.script_state.set(NOTHING);
            let proposed = game.number(Ask::ScriptState);
            self.script_state.set(if (proposed as i32) < 0 { NOTHING } else { proposed });
        }
        self.script_state.get()
    }
}

// ---- C interface: src/xrGame/ai/monsters/mutant_common.h -----------------------------------------

/// Functions with questions. The host must answer those of [`Ask`].
macro_rules! asking {
    ($($name:ident($($arg:ident: $type:ty),*) $(-> $out:ty)? = |$game:ident| $body:expr;)*) => {$(
        /// # Safety
        /// `host` must answer the questions of [`Ask`].
        #[no_mangle]
        pub unsafe extern "C-unwind" fn $name($($arg: $type,)* host: *const CHost) $(-> $out)? {
            play(host, |$game| $body)
        }
    )*};
}

asking! {
    xr_rs_mutant_watches(mutant: &Mutant, at: &Reach) = |game| mutant.watches(at, game);
    xr_rs_mutant_is_pushed(mutant: &Mutant, now: u32, force: &Vec3, place: &Cell<Vec3>) = |game| mutant.is_pushed(now, *force, place, game);
    xr_rs_mutant_takes_hit(mutant: &Mutant, hit: &Hit) -> bool = |game| mutant.takes_hit(hit, game);
    xr_rs_mutant_feels_hit(dir: &Vec3, is_on_bone: bool, knows: &Knows, who: Who, now: u32, here: &Cell<Vec3>)
        = |game| feels_hit(*dir, is_on_bone, knows, who, now, here, game);
    xr_rs_mutant_hears(noise: &Noise, knows: &Knows, here: &Cell<Vec3>, settings: &Changeable) = |game| hears(noise, knows, here, settings, game);
    xr_rs_mutant_sees(mutant: &Mutant, is_alive: bool, is_visible: bool) -> bool = |game| mutant.sees(is_alive, is_visible, game);
    xr_rs_mutant_is_food(is_corpse: bool) -> bool = |game| is_food(is_corpse, game);
    xr_rs_mutant_strikes(mutant: &Mutant, strike: &Strike, knows: &Knows) = |game| mutant.strikes(strike, knows, game);
    xr_rs_mutant_script_state(mutant: &Mutant, frame: u32) -> u32 = |game| mutant.script_state(frame, game);
    xr_rs_mutant_looks_into_open(way: f32) -> f32 = |game| look_into_open(way, game);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{offset_of, size_of};

    #[test]
    fn a_new_life_begins_with_the_idle_voice() {
        let mutant = Mutant::new();
        // SAFETY: numbers only
        let settings: Changeable = unsafe { core::mem::zeroed() };
        let first = |kind| {
            let said = Cell::new((0, 0));
            mutant.speaks(&settings, kind, false, || 0, || 0.0, |sound, delay| said.set((sound, delay)));
            said.get().0
        };
        assert_eq!([voice::AGGRESSIVE; 2].map(first), [voice::ATTACK_HIT, voice::AGGRESSIVE]);
        mutant.begins_again();
        assert_eq!(first(voice::AGGRESSIVE), voice::ATTACK_HIT);
    }

    #[test]
    fn layouts_match_mutant_common_h() {
        assert_eq!(Ask::IsWallAt as u32, 31);
        assert_eq!([offset_of!(Mutant, struck_at), offset_of!(Mutant, reach), offset_of!(Mutant, away_since)], [12, 16, 24]);
        assert_eq!([offset_of!(Mutant, is_invisible), offset_of!(Mutant, runs_script), offset_of!(Mutant, melee_angle)], [9, 28, 32]);
        assert_eq!([offset_of!(Mutant, kind), offset_of!(Mutant, beside_leader), offset_of!(Mutant, map_place), offset_of!(Mutant, controller)], [40, 44, 60, 80]);
        assert_eq!([size_of::<Reach>(), size_of::<Hit>(), size_of::<Noise>(), size_of::<Strike>(), size_of::<Run>()], [32, 24, 56, 16, 32]);
    }
}

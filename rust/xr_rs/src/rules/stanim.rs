//! Which animations stalkers play: legs, torso, head, the whole body and what scripts want, for how
//! they stand and move and what they hold. From the `stalker_animation_*.cpp` files.
//!
//! An animation is named by the [`List`] that it belongs to and its number there. What a stalker plays belongs to
//! [`Animations`](crate::stalkers::animations::Animations), which answers most of what is asked here.

use super::plans::HandAct;
use super::{questions, Game};
use crate::math::{angle, crt, scalar, EPS_L, EPS_S, PI, PI_DIV_2, PI_DIV_4};

questions! {
    /// What the rules ask of the game, and what they have it do.
    pub enum Ask {
        // ---- how he stands and moves ----
        GetBody,
        GetMental,
        GetMove,
        /// How fast he is.
        Speed,
        /// (direction) How fast he should be when he goes there.
        SpeedTowards,
        /// Where he looks.
        LookYaw,
        HeadYaw,
        WantedHeadYaw,
        BodyYaw,
        WantedBodyYaw,
        /// (yaw)
        TurnBody,
        IsTurningInPlace,

        // ---- what he holds ----
        /// Looks at what is in his hands, for all that comes after it. See [`Held`].
        TakeHeld,
        IsStrapped,
        /// The kind of weapon, as far as animations go.
        Slot,
        HandState,
        ReloadStage,
        /// What his hands are doing, a [`HandAct`].
        Doing,

        // ---- what there is to choose from ----
        /// (list) How many animations it has.
        Size,
        /// (list, index) Does the model have it?
        IsThere,
        /// The console's `npc_relaxed_idle_mode`.
        IdleMode,
        MyId,
        Now,
        /// (limit) From 0 to one less.
        Random,
        /// From 0 to 1.
        RandomShare,

        // ---- does he talk ----
        IsTalkMenuShown,
        /// Is it he who the player talks to?
        IsTalkMenuHis,
        IsTalkMenuSpeaking,
        HasSound,
        /// Does he say what is only said when moving in danger?
        HasDangerSound,

        // ---- the whole body ----
        /// Does somebody else choose for the whole body?
        HasSelector,
        IsCriticallyWounded,
        IsWholePlaying,
        WeaponSlot,
        WoundType,

        // ---- one of a list ----
        /// Was it chosen from this list before?
        IsSameList,
        HasWeights,
        WeightCount,
        Weight,

        // ---- playing for a part of the body ----
        /// Is it playing already?
        IsUpToDate,
        IsChosen,
        ForgetChoice,
        IsForWhole,
        /// Do steps depend on it?
        HasSteps,
        /// Does an animation move him?
        HasMover,
        StopMover,
        /// Has the animation that was begun last move him.
        StartMover,
        HasBlend,
        BlendTime,
        BlendLength,
        SetBlendTime,
        /// For the part of the body that it was made for.
        Play,
        WatchNothing,
        /// (part) Is something playing then? That is what is watched from now on.
        PlayWatched,
        PlayPart,
        /// Does the animation want to move him?
        IsMover,
        SetUpToDate,
        TellSteps,

        // ---- every frame ----
        IsAlive,
        HasScript,
        HasScriptListener,
        HasListener,
        /// (part) Does anybody wait for its end?
        HasPartListener,
        MoveTracks,
        /// (0 for scripts, 1 for the whole body) Is there an end to be told about?
        HasEnded,
        SetEnded,
        Tell,
        IsInVehicle,
        IsScriptNew,
        SetScriptNew,
        /// (part)
        Reset,
        ResetBones,
        /// Does the script want the animation to move him?
        DoesScriptMove,
        IsScriptMover,
        ScriptFromHere,
        ScriptFromPlace,
        HasScriptPlace,
        TakeScript,
        DropMover,
        PlayScript,
        PlayHead,
        PlayTorso,
        /// Has the rule for it choose. Is there anything to be played?
        ChooseWhole,
        PlayWhole,
        HasAnimation,
        /// Has the rule for them choose. Is it what they did already?
        ChooseLegs,
        /// (part)
        HasPartBlend,
        /// How far the legs have changed over to the new animation.
        LegsShare,
        PreviousSpeed,
        SetPreviousSpeed,
        TargetSpeed,
        /// (goes on where the last one was)
        PlayLegs,
        /// (speed)
        MoveAt,
        /// (part) Does it want to be in step with the others?
        IsInStep,
        KeepInStep,

        // ---- something is over ----
        EndPart,
        IsLookingBack,
        StopLookingBack,
        /// (time)
        SetTurnTime,
        IsScriptPlaying,
        DropScript,

        // ---- what only the owner asks (`stalkers/animations.rs`) ----
        /// (motion) Which part of the body it is made for.
        PartOf,
        /// (motion) Does it want to move whoever plays it?
        Moves,
        /// (what an animation that says nothing about it does) What the selector chooses: a motion, and above it
        /// whether that moves him.
        Select,
        /// (part) Everybody who waits for its end is told.
        TellPart,
        /// (matrix) Where he is.
        Here,
        /// How many files the animations of his model come from.
        FileCount,
        /// (index) One of them, the same for all models that have it.
        File,
        /// (name, 1 for one that is played on top of others) That animation of his model.
        Find,
    }
}

/// The parts that animations are chosen for, `CStalkerAnimationPair`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Whole,
    Head,
    Torso,
    Legs,
    Script,
}

/// What comes out of a choice.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum How {
    Nothing,
    /// The one with the number `index` of `list`
    This,
    /// Any of `list`; [`any`] chooses when that list is new.
    Any,
    /// The same, with what the wound says about how often each comes
    AnyByWeight,
    /// What the whole body plays now
    Same,
    /// Whatever the selector says
    Selector,
}

/// What the choices remember, and what came out of the last one. `XrRsStanimMind`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Mind {
    pub direction_start: u32,
    pub current_direction: u32,
    pub target_direction: u32,
    /// Where he goes, seen from his body
    pub speed_direction: u32,
    pub change_direction_time: u32,
    /// 0, or over which shoulder: 1 or 2
    pub looking_back: u32,
    /// -1: one of the two ways to crouch, else which
    pub crouch_config: i32,
    pub crouch: i32,
    pub stands_still: u32,
    pub previous_speed: f32,
    pub target_speed: f32,
    pub last_speed: f32,
    pub special_danger_move: u32,
    pub how: How,
    pub list: u32,
    pub index: u32,
}

/// Which animations of a model.
#[derive(Clone, Copy)]
pub enum List {
    /// (body, slot, action)
    Torso(u32, u32, u32),
    /// (body, type of movement, direction)
    Move(u32, u32, u32),
    /// (body)
    InPlace(u32),
    /// (body, what)
    Whole(u32, u32),
    Head,
}

impl List {
    /// All of it in one number
    pub fn code(self) -> u32 {
        let (place, body, group, action) = match self {
            List::Torso(body, slot, action) => (0, body, slot, action),
            List::Move(body, how, direction) => (1, body, how, direction),
            List::InPlace(body) => (2, body, 0, 0),
            List::Whole(body, what) => (3, body, 0, what),
            List::Head => (4, 0, 0, 0),
        };
        place << 24 | (body & 0xff) << 16 | (group & 0xff) << 8 | (action & 0xff)
    }
}

const CROUCH: u32 = 0;
const STAND: u32 = 1;

const DANGER: u32 = 0;
const FREE: u32 = 1;
const PANIC: u32 = 2;

const WALK: u32 = 0;
const RUN: u32 = 1;
const NO_MOVE: u32 = 2;

const FORWARD: u32 = 0;
const BACKWARD: u32 = 1;
const LEFT: u32 = 2;
const RIGHT: u32 = 3;

/// What [`Ask::TakeHeld`] says
mod held {
    pub const NOTHING: u32 = 0;
    pub const WEAPON: u32 = 1;
    pub const MISSILE: u32 = 2;
}

/// `CHUDState`, `CWeapon` and `CMissile`
mod state {
    pub const SHOWING: u32 = 1;
    pub const HIDING: u32 = 2;
    pub const HIDDEN: u32 = 3;
    pub const BORE: u32 = 4;
    pub const FIRE: u32 = 5;
    pub const FIRE2: u32 = 6;
    pub const RELOAD: u32 = 7;
    pub const THROW_START: u32 = 5;
    pub const READY: u32 = 6;
    pub const THROW: u32 = 7;
    pub const THROW_END: u32 = 8;
}

/// `weapon_action_names`
mod action {
    pub const DRAW: u32 = 0;
    pub const ATTACK: u32 = 1;
    pub const HOLSTER: u32 = 3;
    pub const RELOAD: u32 = 4;
    pub const AIM: u32 = 6;
    pub const WALK: u32 = 7;
    pub const IDLE: u32 = 9;
    pub const STRAP: u32 = 11;
    pub const UNSTRAP: u32 = 12;
    pub const LOOK_BACK: u32 = 13;
    pub const ESCAPE: u32 = 15;
}

/// The slot whose weapons are held with both hands: only with them he looks back.
const RIFLE: u32 = 2;

/// How long he has to go another way before his legs do.
const TURN_INTERVAL: u32 = 500;
const LOOK_BACK_INTERVAL: u32 = 2000;

/// Is he standing, as far as animations go?
pub fn is_standing(game: Game<Ask>) -> bool {
    game.float(Ask::Speed) < EPS_L || game.number(Ask::GetMove) == NO_MOVE
}

impl Mind {
    fn this(&mut self, list: List, index: u32) {
        (self.how, self.list, self.index) = (How::This, list.code(), index);
    }

    fn any(&mut self, how: How, list: List) {
        (self.how, self.list) = (how, list.code());
    }

    /// Chooses for a part. Scripts say themselves what they want.
    pub fn choose(&mut self, part: Part, game: Game<Ask>) {
        self.how = How::Nothing;
        match part {
            Part::Whole => self.whole(game),
            Part::Head => self.this(List::Head, talks(game) as u32),
            Part::Torso => self.torso(game),
            Part::Legs => self.legs(game),
            Part::Script => {}
        }
    }

    // ---- torso ----

    fn torso(&mut self, game: Game<Ask>) {
        let body = game.number(Ask::GetBody);
        match game.number(Ask::TakeHeld) {
            held::NOTHING => self.empty_hands(body, game),
            held::WEAPON if game.is(Ask::IsStrapped) => self.empty_hands(body, game),
            held::WEAPON => self.weapon(game.number(Ask::Slot), body, game),
            held::MISSILE => self.missile(game.number(Ask::Slot), body, game),
            _ => self.thing(0, body, game),
        }
    }

    /// Ready to shoot. 0: standing, 2: walking, 3: running
    fn aim(&mut self, slot: u32, body: u32, index: u32, game: Game<Ask>) {
        let list = List::Torso(body, slot, action::AIM);
        let special = self.special_danger_move != 0 && slot == RIFLE && game.number_of(Ask::Size, list.code()) >= 7;
        self.this(list, match index {
            0 if special => 4,
            2 if special => 5,
            3 if special => 6,
            _ => index,
        });
    }

    /// Ready to shoot, or at ease. The same for all that is not in use.
    fn at_rest(&mut self, slot: u32, body: u32, game: Game<Ask>) {
        let is_free = game.number(Ask::GetMental) == FREE;
        let stands = is_standing(game);
        if is_free && stands {
            let list = List::Torso(body, slot, action::IDLE);
            let index = match game.number(Ask::IdleMode) {
                1 => 0,
                2 => game.number(Ask::MyId).checked_rem(game.number_of(Ask::Size, list.code())).unwrap_or(0),
                _ => 1,
            };
            self.this(list, index);
        } else if is_free {
            self.this(List::Torso(body, slot, action::WALK + game.number(Ask::GetMove)), 1);
        } else if stands {
            self.aim(slot, body, 0, game);
        } else {
            let index = if game.number(Ask::GetMove) == WALK { 2 } else { 3 };
            self.aim(slot, body, index, game);
        }
    }

    fn empty_hands(&mut self, body: u32, game: Game<Ask>) {
        self.at_rest(0, body, game);
    }

    /// Looks back over his shoulder if he goes backwards. Gives the list for that.
    fn look_back(&mut self, slot: u32, body: u32, game: Game<Ask>) -> Option<List> {
        if body != STAND || slot != RIFLE {
            return None;
        }
        if self.looking_back == 0 {
            if self.speed_direction != BACKWARD || self.change_direction_time > game.number(Ask::Now) {
                return None;
            }
            self.looking_back = game.number_of(Ask::Random, 2) + 1;
        }
        Some(List::Torso(body, slot, action::LOOK_BACK + self.looking_back - 1))
    }

    /// Something is in his hands, and it does nothing itself.
    fn thing(&mut self, slot: u32, body: u32, game: Game<Ask>) {
        let doing = game.number(Ask::Doing);
        let is = |act: HandAct| doing == act as u32;
        if [
            HandAct::Fire1, HandAct::Fire2, HandAct::Aim1, HandAct::Aim2, HandAct::AimingReady1, HandAct::AimingReady2,
            HandAct::QueueWait1, HandAct::QueueWait2,
        ]
        .into_iter()
        .any(is)
        {
            if is_standing(game) {
                return self.aim(slot, body, 0, game);
            }
            let walks = game.number(Ask::GetMove) == WALK;
            return match self.look_back(slot, body, game) {
                Some(list) => self.this(list, walks as u32),
                None => self.aim(slot, body, if walks { 0 } else { 3 }, game),
            };
        }
        let strap = |what| List::Torso(STAND, slot, what);
        if is(HandAct::Strapping) {
            self.this(strap(action::STRAP), 0);
        } else if is(HandAct::Unstrapping) {
            self.this(strap(action::UNSTRAP), 0);
        } else if is(HandAct::Strapping2Idle) {
            self.this(strap(action::STRAP), 1);
        } else if is(HandAct::Unstrapping2Idle) {
            self.this(strap(action::UNSTRAP), 1);
        } else {
            self.at_rest(slot, body, game);
        }
    }

    fn weapon(&mut self, slot: u32, body: u32, game: Game<Ask>) {
        let list = |what| List::Torso(body, slot, what);
        if game.number(Ask::GetMental) == PANIC
            && game.number(Ask::GetMove) == RUN
            && body == STAND
            && !scalar::is_zero(game.float(Ask::Speed), EPS_S)
        {
            return self.this(list(action::ESCAPE), 0);
        }
        match game.number(Ask::HandState) {
            state::RELOAD => {
                let index = match game.number(Ask::ReloadStage) {
                    1 => 1,
                    2 | 4 => 2, // the end, or it was jammed
                    _ => 0,
                };
                self.this(list(action::RELOAD), index);
            }
            state::SHOWING => self.any(How::Any, list(action::DRAW)),
            state::HIDING => self.any(How::Any, list(action::HOLSTER)),
            state::HIDDEN => self.empty_hands(body, game),
            state::FIRE | state::FIRE2 => {
                if is_standing(game) {
                    return self.this(list(action::ATTACK), 0);
                }
                let walks = game.number(Ask::GetMove) == WALK;
                match self.look_back(slot, body, game) {
                    Some(back) => self.this(back, walks as u32),
                    None => self.this(list(action::ATTACK), if walks { 0 } else { 3 }),
                }
            }
            _ => self.thing(slot, body, game),
        }
    }

    /// A grenade or a bolt
    fn missile(&mut self, slot: u32, body: u32, game: Game<Ask>) {
        let list = |what| List::Torso(body, slot, what);
        match game.number(Ask::HandState) {
            state::SHOWING => self.any(How::Any, list(action::DRAW)),
            state::HIDING => self.any(How::Any, list(action::HOLSTER)),
            state::THROW_START => self.this(list(action::ATTACK), 0),
            state::READY | state::BORE => self.this(list(action::ATTACK), 1),
            state::THROW => self.this(list(action::ATTACK), 2),
            state::THROW_END | state::HIDDEN => self.this(list(action::AIM), 0),
            _ => {
                let index = match () {
                    _ if is_standing(game) => 0,
                    _ if game.number(Ask::GetMove) == WALK => 2,
                    _ => 3,
                };
                self.this(list(action::AIM), index);
            }
        }
    }

    // ---- legs ----

    fn legs(&mut self, game: Game<Ask>) {
        let choose = if is_standing(game) { Mind::stand } else { Mind::walk };
        choose(self, game);
        if !game.about(Ask::IsThere, self.list, self.index) {
            // The engine chooses once more, but the first answer counts.
            let (list, index) = (self.list, self.index);
            choose(self, game);
            (self.list, self.index) = (list, index);
        }
    }

    /// Do his legs have to turn round? Then they do so at once.
    fn has_turned_round(&self) -> bool {
        matches!(
            (self.target_direction, self.current_direction),
            (FORWARD, BACKWARD) | (BACKWARD, FORWARD) | (LEFT, RIGHT) | (RIGHT, LEFT)
        )
    }

    fn turn_legs(&mut self, direction: u32, at_once: bool, now: u32) {
        if self.current_direction == direction {
            self.direction_start = now;
        } else if self.target_direction != direction {
            self.direction_start = now;
            self.target_direction = direction;
        } else if now.wrapping_sub(self.direction_start) > if at_once { 0 } else { TURN_INTERVAL } {
            self.direction_start = now;
            self.current_direction = direction;
        }
    }

    fn walk(&mut self, game: Game<Ask>) {
        self.stands_still = 0;
        let mental = game.number(Ask::GetMental);
        if mental != DANGER {
            self.go_at(FORWARD, game);
            let how = game.number(Ask::GetMove);
            if how == RUN && mental == PANIC {
                return self.this(List::Move(STAND, 2, 4), 0);
            }
            return self.this(List::Move(game.number(Ask::GetBody), how, FORWARD), 1);
        }

        let yaw = angle::normalize_signed(-game.float(Ask::LookYaw));
        let at_once = self.has_turned_round();
        let direction = direction_of(yaw, game.float(Ask::HeadYaw));
        self.turn_legs(direction, at_once, game.number(Ask::Now));
        let turn = match self.current_direction {
            FORWARD => 0.0,
            BACKWARD => PI,
            LEFT => PI_DIV_2,
            _ => -PI_DIV_2,
        };
        game.act(Ask::TurnBody, (yaw + turn).to_bits());

        let direction = direction_of(yaw, game.float(Ask::BodyYaw));
        if self.speed_direction != direction {
            self.change_direction_time = self.change_direction_time.max(game.number(Ask::Now));
            if self.has_turned_round() {
                self.previous_speed = 0.0;
                self.target_speed = 0.0;
            }
            self.speed_direction = direction;
        }
        self.go_at(direction, game);
        self.this(List::Move(game.number(Ask::GetBody), game.number(Ask::GetMove), direction), 0);
    }

    fn go_at(&mut self, direction: u32, game: Game<Ask>) {
        self.target_speed = f32::from_bits(game.number_of(Ask::SpeedTowards, direction));
        self.last_speed = self.target_speed;
    }

    fn stand(&mut self, game: Game<Ask>) {
        self.previous_speed = 0.0;
        self.target_speed = 0.0;
        if self.stands_still == 0 {
            self.stands_still = 1;
            self.crouch = self.crouch_config;
            self.choose_crouch(game);
        }
        self.change_direction_time = game.number(Ask::Now);

        let body = game.number(Ask::GetBody);
        let is_free = game.number(Ask::GetMental) == FREE;
        let current = game.float(Ask::BodyYaw);
        let mut target = game.float(Ask::WantedBodyYaw);
        if body == CROUCH {
            // Since he got another model while he stood still. The engine read an animation from before its list then.
            self.choose_crouch(game);
        }
        if angle::difference(target, current) < EPS_L {
            if !is_free || !game.is(Ask::IsTurningInPlace) {
                let index = match body {
                    _ if is_free => 1,
                    CROUCH => self.crouch as u32,
                    _ => 0,
                };
                return self.this(List::InPlace(body), index);
            }
            target = game.float(Ask::WantedHeadYaw);
            game.act(Ask::TurnBody, target.to_bits());
        }
        let index = if is_left(current, target) { 2 } else { 3 };
        self.this(List::InPlace(body), if is_free { index + 2 } else { index });
    }

    fn choose_crouch(&mut self, game: Game<Ask>) {
        if self.crouch == -1 {
            self.crouch = game.number_of(Ask::Random, 2) as i32;
        }
    }

    // ---- the whole body ----

    fn whole(&mut self, game: Game<Ask>) {
        if game.is(Ask::HasSelector) {
            self.how = How::Selector;
        } else if game.number(Ask::GetMental) != PANIC {
            self.critical_hit(game);
        } else if !scalar::is_zero(game.float(Ask::Speed), EPS_S) {
            let body = game.number(Ask::GetBody);
            if body != STAND || game.number(Ask::GetMove) != RUN {
                self.any(How::Any, List::Whole(body, 1));
            }
        }
    }

    fn critical_hit(&mut self, game: Game<Ask>) {
        if !game.is(Ask::IsCriticallyWounded) {
            return;
        }
        if game.is(Ask::IsWholePlaying) {
            self.how = How::Same;
            return;
        }
        // 1 to 3. The weapon may be gone since: then it is as with a pistol.
        let slot = Some(game.number(Ask::WeaponSlot)).filter(|slot| (1..=3).contains(slot)).unwrap_or(1);
        let what = game.number(Ask::WoundType).wrapping_add(slot.wrapping_sub(1).wrapping_mul(6));
        self.any(How::AnyByWeight, List::Whole(STAND, what));
    }
}

/// `left_angle`
fn is_left(a: f32, b: f32) -> bool {
    crt::sinf(a) * crt::cosf(b) - crt::sinf(b) * crt::cosf(a) <= 0.0
}

/// Where `yaw` is, seen from `from`.
fn direction_of(yaw: f32, from: f32) -> u32 {
    let difference = angle::difference(yaw, from);
    if difference <= PI_DIV_4 {
        FORWARD
    } else if difference > PI - PI_DIV_4 {
        BACKWARD
    } else if is_left(yaw, from) {
        LEFT
    } else {
        RIGHT
    }
}

fn talks(game: Game<Ask>) -> bool {
    let has_menu = game.is(Ask::IsTalkMenuShown) && game.is(Ask::IsTalkMenuHis) && game.is(Ask::IsTalkMenuSpeaking);
    has_menu || game.is(Ask::HasSound) && !game.is(Ask::HasDangerSound)
}

/// One of a list. None: the one that was chosen from it before.
pub fn any(list: u32, game: Game<Ask>) -> Option<u32> {
    if game.is(Ask::IsSameList) {
        return None;
    }
    let size = game.number_of(Ask::Size, list);
    if !game.is(Ask::HasWeights) {
        return Some(game.number_of(Ask::Random, size));
    }
    let count = game.number(Ask::WeightCount).min(size);
    let weight = |i| f32::from_bits(game.number_of(Ask::Weight, i));
    let sum = (0..count).fold(0.0, |sum, i| sum + weight(i));
    let chosen = game.float(Ask::RandomShare) * sum;
    let mut sum = 0.0;
    Some((0..count).find(|&i| {
        sum += weight(i);
        sum >= chosen
    }).unwrap_or(count))
}

/// How an animation is to be played.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Playing {
    /// It moves him.
    pub moves: u32,
    /// It goes on where the last one was.
    pub goes_on: u32,
    /// Which parts of the body, one bit for each
    pub parts: u32,
}

/// `CStalkerAnimationPair::play`
pub fn play(how: Playing, game: Game<Ask>) {
    if game.is(Ask::IsUpToDate) {
        return;
    }
    if !game.is(Ask::IsChosen) {
        game.act(Ask::ForgetChoice, 0);
    }
    let has_steps = game.is(Ask::HasSteps);
    if game.is(Ask::IsForWhole) {
        play_whole(how, game);
    } else {
        if has_steps && game.is(Ask::HasMover) {
            game.act(Ask::StopMover, 0);
        }
        let goes_on = has_steps && how.goes_on != 0;
        let mut at = 0.0;
        if goes_on && game.is(Ask::HasBlend) {
            let time = game.float(Ask::BlendTime);
            let length = game.float(Ask::BlendLength);
            at = time % length / length;
        }
        game.act(Ask::Play, 0);
        if goes_on {
            if is_standing(game) {
                at = 0.5;
            }
            if game.is(Ask::HasBlend) {
                game.act(Ask::SetBlendTime, (game.float(Ask::BlendLength) * at).to_bits());
            }
        }
    }
    game.act(Ask::SetUpToDate, 0);
    if has_steps {
        game.act(Ask::TellSteps, 0);
    }
}

/// `MAX_PARTS`
const PARTS: u32 = 5;

/// The first part that plays it is watched, and moves him if the animation does that.
fn play_whole(how: Playing, game: Game<Ask>) {
    game.act(Ask::WatchNothing, 0);
    let mut is_watched = false;
    for part in (0..PARTS).filter(|part| how.parts & 1 << part != 0) {
        if is_watched {
            game.act(Ask::PlayPart, part);
            continue;
        }
        is_watched = game.of(Ask::PlayWatched, part);
        if how.moves != 0 || game.is(Ask::IsMover) {
            game.act(Ask::StartMover, 0);
        } else if game.is(Ask::HasMover) {
            game.act(Ask::StopMover, 0);
        }
    }
}

/// When something happens to the animations.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    Frame,
    /// Those who wait for an end are told.
    Tell,
    TorsoOver,
    ScriptOver,
}

const OF_SCRIPT: u32 = 0;
const OF_WHOLE: u32 = 1;

pub fn on(event: Event, game: Game<Ask>) {
    match event {
        Event::Frame => frame(game),
        Event::Tell => tell(game),
        Event::TorsoOver => {
            game.act(Ask::EndPart, Part::Torso as u32);
            if game.is(Ask::IsLookingBack) {
                game.act(Ask::SetTurnTime, game.number(Ask::Now).wrapping_add(LOOK_BACK_INTERVAL));
                game.act(Ask::StopLookingBack, 0);
            }
        }
        Event::ScriptOver => {
            if game.of(Ask::HasAnimation, Part::Script as u32) && game.is(Ask::HasScript) && game.is(Ask::IsScriptPlaying) {
                game.act(Ask::DropScript, 0);
            }
            game.act_on(Ask::SetEnded, OF_SCRIPT, 1);
            game.act(Ask::SetScriptNew, 1);
            game.act(Ask::EndPart, Part::Script as u32);
        }
    }
}

fn tell(game: Game<Ask>) {
    for whose in [OF_SCRIPT, OF_WHOLE] {
        if game.of(Ask::HasEnded, whose) {
            game.act_on(Ask::SetEnded, whose, 0);
            if whose == OF_SCRIPT || game.is(Ask::HasListener) {
                game.act(Ask::Tell, whose);
            }
            return;
        }
    }
}

/// Does anybody wait for something that the animations do?
fn is_awaited(game: Game<Ask>) -> bool {
    game.is(Ask::HasScript) && game.is(Ask::HasScriptListener)
        || game.is(Ask::HasSelector)
        || game.is(Ask::HasListener)
        || [Part::Whole, Part::Head, Part::Torso, Part::Legs].iter().any(|&part| game.of(Ask::HasPartListener, part as u32))
}

fn frame(game: Game<Ask>) {
    if !game.is(Ask::IsAlive) {
        return;
    }
    if is_awaited(game) {
        game.act(Ask::MoveTracks, 0);
    }
    tell(game);
    if game.is(Ask::IsInVehicle) || play_script(game) || play_body(game) {
        return;
    }
    game.act(Ask::PlayHead, 0);
    game.act(Ask::PlayTorso, 0);
    play_legs(game);
    if [Part::Torso, Part::Legs]
        .iter()
        .all(|&part| game.of(Ask::HasPartBlend, part as u32) && game.of(Ask::IsInStep, part as u32))
    {
        game.act(Ask::KeepInStep, 0);
    }
}

fn play_script(game: Game<Ask>) -> bool {
    if !game.is(Ask::HasScript) {
        game.act(Ask::SetScriptNew, 0);
        game.act(Ask::Reset, Part::Script as u32);
        return false;
    }
    game.act(Ask::ResetBones, 0);
    for part in [Part::Whole, Part::Torso, Part::Legs] {
        game.act(Ask::Reset, part as u32);
    }
    let moves = game.is(Ask::DoesScriptMove);
    if moves || game.is(Ask::IsScriptMover) {
        game.act(Ask::ScriptFromHere, 0);
    }
    game.act(Ask::TakeScript, 0);
    if moves {
        game.act(Ask::ScriptFromPlace, 0);
        if game.is(Ask::IsScriptNew) {
            game.act(Ask::SetScriptNew, 0);
            if game.is(Ask::HasScriptPlace) && game.is(Ask::HasMover) {
                game.act(Ask::DropMover, 0);
            }
        }
    }
    game.act(Ask::PlayScript, 0);
    game.act(Ask::PlayHead, 0);
    true
}

fn play_body(game: Game<Ask>) -> bool {
    if !game.is(Ask::ChooseWhole) {
        game.act(Ask::ResetBones, 0);
        game.act(Ask::Reset, Part::Whole as u32);
        return false;
    }
    game.act(Ask::Reset, Part::Torso as u32);
    game.act(Ask::Reset, Part::Legs as u32);
    game.act(Ask::PlayWhole, 0);
    game.act(Ask::PlayHead, 0);
    true
}

/// While the legs change over from one animation to the next, his speed does so too.
fn play_legs(game: Game<Ask>) {
    let legs = Part::Legs as u32;
    let speed_between = || {
        let share = game.float(Ask::LegsShare);
        let previous = game.float(Ask::PreviousSpeed);
        (game.float(Ask::TargetSpeed) - previous) * share + previous
    };
    let is_first = !game.of(Ask::HasAnimation, legs);
    let is_same = game.is(Ask::ChooseLegs);
    if !is_first && !is_same && game.of(Ask::HasPartBlend, legs) {
        game.act(Ask::SetPreviousSpeed, speed_between().to_bits());
    }
    let moves = !scalar::is_zero(game.float(Ask::TargetSpeed), EPS_S);
    game.act(Ask::PlayLegs, moves as u32);
    if is_same && game.of(Ask::HasPartBlend, legs) {
        let speed = speed_between();
        if !scalar::is_zero(speed, EPS_S) {
            game.act(Ask::MoveAt, speed.to_bits());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stalker who stands with his rifle ready, but for what `answer` says.
    fn chosen(part: Part, answer: impl Fn(Ask, u32) -> Option<u32>) -> Mind {
        let mut mind = Mind {
            direction_start: 0,
            current_direction: FORWARD,
            target_direction: FORWARD,
            speed_direction: FORWARD,
            change_direction_time: 0,
            looking_back: 0,
            crouch_config: -1,
            crouch: 0,
            stands_still: 0,
            previous_speed: 0.0,
            target_speed: 0.0,
            last_speed: 0.0,
            special_danger_move: 0,
            how: How::Nothing,
            list: 0,
            index: 0,
        };
        let game = |what: Ask, a: u32, _: u32| {
            answer(what, a).unwrap_or(match what {
                Ask::GetBody | Ask::TakeHeld | Ask::IsThere => 1,
                Ask::Slot => RIFLE,
                Ask::Now => 1000,
                _ => 0,
            })
        };
        mind.choose(part, Game(&game));
        mind
    }

    #[test]
    fn torso_follows_the_weapon() {
        let is = |mind: Mind, list: List, index| {
            assert_eq!((mind.how, mind.list, mind.index), (How::This, list.code(), index));
        };
        is(chosen(Part::Torso, |_, _| None), List::Torso(STAND, 2, action::AIM), 0);
        is(chosen(Part::Torso, |ask, _| (ask == Ask::IsStrapped).then_some(1)), List::Torso(STAND, 0, action::AIM), 0);
        let jammed = |ask, _| match ask {
            Ask::HandState => Some(state::RELOAD),
            Ask::ReloadStage => Some(4),
            _ => None,
        };
        is(chosen(Part::Torso, jammed), List::Torso(STAND, 2, action::RELOAD), 2);
        assert_eq!(chosen(Part::Torso, |ask, _| (ask == Ask::HandState).then_some(state::HIDING)).how, How::Any);
    }

    #[test]
    fn legs_go_where_he_looks() {
        let going = |yaw: f32| {
            chosen(Part::Legs, move |ask, _| match ask {
                Ask::Speed | Ask::SpeedTowards => Some(2f32.to_bits()),
                Ask::BodyYaw => Some(yaw.to_bits()),
                _ => None,
            })
        };
        for (yaw, direction) in [(0.0, FORWARD), (3.0, BACKWARD), (1.5, LEFT), (-1.5, RIGHT)] {
            let mind = going(yaw);
            assert_eq!((mind.list, mind.target_speed), (List::Move(STAND, WALK, direction).code(), 2.0), "{yaw}");
        }
    }

    #[test]
    fn heavier_animations_come_more_often() {
        let choose = |share: f32| {
            any(0, Game(&|what, i, _| match what {
                Ask::Size | Ask::WeightCount => 3,
                Ask::HasWeights => 1,
                Ask::Weight => [1f32, 0.0, 3.0][i as usize].to_bits(),
                Ask::RandomShare => share.to_bits(),
                _ => 0,
            }))
        };
        assert_eq!([0.0, 0.25, 0.26, 1.0].map(choose), [0, 0, 2, 2].map(Some));
    }
}

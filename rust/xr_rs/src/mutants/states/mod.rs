//! The rules by which mutants attack, rest, eat, panic, listen and steal: which state comes next
//! ([`next`]), when one may start and when it has ended ([`start`]), what a mutant does in it
//! ([`act`]) and what one state tells the one below it ([`plan`], [`told`]). Searching for an enemy
//! ([`look`]), attacks on the run ([`on_run`]) and what dogs do ([`dog`]) remember more than others.
//! What each kind of mutant does as a whole is in [`whole`], and how only it attacks in [`own`],
//! [`burer`] and [`chimera`].
//!
//! The states themselves are a [`tree`], and [`kinds`] says what is below what. What they ask is answered
//! in [`mutant`], from what the mutant knows, its home, its squad and its settings, and in [`special`], from
//! what only its kind has.
//!
//! Port of what was in `states/`, `group_states/` and the state managers in `src/xrGame/ai/monsters`, bit
//! for bit. What only the engine can answer or do is C++: `mutant_mind.cpp` there.

// The comparisons are written the way C++ has them: that decides what NaN does.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

mod act;
mod burer;
mod chimera;
mod dog;
pub mod kinds;
mod look;
pub(super) mod mutant;
mod next;
mod on_run;
mod orders;
mod own;
mod plan;
mod special;
mod start;
mod told;
pub mod tree;
mod whole;

pub use chimera::ChimeraAttack;
pub use dog::{GroupAttack, GroupRun};
pub use look::LookAround;
pub use on_run::AttackOnRun;
pub use orders::Orders;
pub use plan::Plan;
pub(crate) use special::Chimera;

use crate::math::Vec3;
use crate::mutants::fight::whole as to_whole;
use crate::rules::{questions, Game};

/// `EStateRule`: whose rules. Where two states have the same rules, there is one name for both.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    Attack,
    Melee,
    Run,
    RunAttack,
    Camp,
    StealOut,
    Steal,
    /// Home, away from an enemy
    HomeAttack,
    /// Home, away from a noise or a hit
    HomeDanger,
    HomeRest,
    FindEnemy,
    FindRun,
    FindAngry,
    FindWalk,
    Rest,
    /// Without a squad and without a break
    RestAlone,
    RestIdle,
    RestFun,
    RestSleep,
    RestWalk,
    SquadRest,
    SquadFollow,
    /// A task of a smart terrain
    Terrain,
    TerrainForced,
    TerrainWalk,
    Restrictor,
    Panic,
    PanicForced,
    PanicRun,
    HearDanger,
    HearInteresting,
    Help,
    Hitted,
    HittedHide,
    HittedMoveOut,
    Eat,
    Eating,
    Drag,
    Controlled,
    ControlledFollow,
    GroupCustom,
    GroupEat,
    GroupEating,
    GroupDrag,
    GroupHearDanger,
    GroupPanicRun,
    GroupRest,
    GroupRestIdle,
    // What a mutant does as a whole
    WholeZombie,
    WholeChimera,
    /// And the psy dog
    WholePseudodog,
    WholeBurer,
    /// And the boar
    WholeGigant,
    WholeFlesh,
    /// And the snork
    WholeCat,
    WholeTushkano,
    WholeFracture,
    WholeController,
    WholePoltergeist,
    WholeBloodsucker,
    WholeDog,
    // What only one kind of mutant does when it attacks
    ZombieRun,
    PsyDogHide,
    ControlHide,
    /// A chimera
    Threaten,
    ThreatenWalk,
    ThreatenRoar,
    ThreatenSteal,
    ControllerAttack,
    PoltergeistAttack,
    Vampire,
    BurerAttack,
    BurerWave,
    BurerShield,
    BurerRun,
    BurerTele,
    BurerThrowAll,
    // States that another one tells what to do
    /// Animation and sound
    Told,
    /// And where to look
    ToldLook,
    LookPoint,
    /// To where there is the least cover
    LookOpen,
    Hide,
    Move,
    MoveEx,
    /// To some distance from the enemy
    Radius,
    /// The members of a squad side by side
    RadiusSpread,
}

questions! {
    /// What the rules ask the mutant, the level and the state. Two numbers go with each question. Those
    /// that have something done say so. The first ones, up to the note, are `EAsk`.
    pub enum Ask {
        // Somebody
        PlaceOf,
        DirectionOf,
        HeadOf,
        /// The nearest one of a corpse
        BoneOf,
        NodeOf,
        /// Something may be gone soon.
        IsBeingDestroyed,

        // Places. The answer is one, or none if there is no node.
        /// Node
        NodePlace,
        /// Where there is the least cover
        OpenDirection,

        // Questions about a place
        MayGo,
        /// Gives the node. The place is `FoundPlace` then
        MayGoNearest,
        IsOnLevel,
        NodeAt,
        /// The node to stand on there, if it is not too far above or below
        NodeUnder,
        /// Node: as far as one can go straight. From the node's middle, or from the mutant (1)
        NodeTowards,
        /// Node
        IsNode,

        // The enemy
        SeesEnemy,
        EnemyDistance,
        IsWorstEnemy,
        /// The mutant
        EnemySees,

        // How it is and where it goes
        /// EHomeNode
        HomeNode,
        /// The direction told
        HomeNodeTowards,
        /// To where there is the least high cover from that node
        OpenAngle,
        /// Node, ENodeAround
        NodeAround,
        /// From the place told: nearest and farthest. The node, and the place is `FoundPlace`
        Cover,
        CoverNearHit,
        MayStay,
        CellSize,
        /// By another dog
        CorpseIsTaken,
        Health,
        /// The actor's
        WeaponReloads,
        /// By a script
        Proposed,

        // Its squad
        NumberInSquad,
        SquadSize,
        /// Its members, by how near they are to the enemy, which they all get
        DoNumberSquad,
        DoGiveOrders,

        // Smart terrains
        HasAlife,
        IsPhantom,
        DoSelectTask,
        HasTerrain,
        HasArrived,
        /// Is it at the task's vertex of the game graph?
        IsTaskNode,
        TaskNode,
        /// As before
        IsSameTask,
        DoTakeTask,

        // Random numbers
        /// Below n
        Roll,
        /// Two whole numbers
        RollBetween,
        /// A fraction
        RollTo,
        /// Between two fractions
        RollFraction,
        /// Of the C library
        Rand,

        // Animations
        /// EMotionAnim
        Variants,
        /// EMotionAnim, number
        HitTime,
        AnimationLength,
        DoOnRunHit,

        // What is heard of it
        /// Others of its squad within 20 m
        SquadNear,
        /// If it was silent for so long: sound, ms
        DoSay,

        // What the states have done when they begin and end, and what they look at before they ask their
        // rule: see `tree`
        /// To eat it: it is no other dog's
        DoTakeCorpse,
        MayDragEaten,
        /// The corpse
        DoRelease,
        /// Of the corpse noted
        DoEat,
        /// The corpse (0) or the eaten one (1). See `grip`
        DoGrip,
        IsGripping,
        /// The corpse. Is there something to kick?
        DoKick,
        DoMindAnomalies,
        /// The nearest node it may go to
        NodeNearest,
        /// Of the game graph
        TaskVertex,
        /// An enemy that a script chose
        DoMindScriptEnemy,
        /// It was stopped (1) or not. Whom it fought
        DoLeaveFight,

        // What only one kind of mutant knows or does. Dogs.
        /// Number
        Animation,
        DoAnimation,
        RandomAnimation,
        IsAnimated,
        DoEndAnimation,
        DoStartAnimation,
        HasAnimationEnded,
        /// The eaten one, for other dogs
        DoFreeCorpse,

        // A bloodsucker
        /// And drags somebody along
        JumpsAway,
        /// By an animation
        IsMoved,
        /// The actor
        MayGrab,
        ActorTurns,
        DoDarkenScreen,
        DoGrasp,
        DoSuck,
        DoBite,
        DoLetGo,
        DoHoldActor,
        DoBeginDrink,
        DoEndDrink,
        DoDragVictim,

        // A burer
        DoFaceEnemy,
        MayHideFromAim,
        IsHiddenFromAim,
        DoHideFromAim,
        DoPrepareWave,
        DoWave,
        DoStopWave,
        DoShieldSparks,
        /// May scripts take it over?
        DoLetScripts,
        /// Near the place told, in this radius. `xr_rs_mutant_finds` says what there is.
        DoLookForThings,
        /// Something of that, as in the next ones
        MayRaise,
        ThingMass,
        /// So high
        DoRaise,
        IsFreeGrenade,
        DoRaiseGrenade,
        /// Something: is it the selected one, and time. To the place told
        DoThrow,
        DoShout,
        DoReadyThrowAll,
        DoDropThings,

        // A controller
        /// Or not
        DoFeelDanger,
        /// To the place told
        DoRunLooking,

        // A chimera
        JumpDistance,
        /// To the place told
        MayJump,
        /// Something on the way there
        JumpHits,
        /// There, and strike (1) or not
        DoJump,
        DoStandStill,
        DoLetMove,
        DoLeaveJump,

        // The rest is answered in [`mutant`] and [`special`]: C++ does not know these. Places and directions. The second
        // number is the axis, and x comes first.
        /// The mutant's own
        Place,
        Looks,
        EnemyPlace,
        /// Where it was seen last
        EnemyKnownPlace,
        HitPlace,
        NoisePlace,
        CorpsePlace,
        CorpseKnownPlace,
        /// The nearest one
        CorpseBone,
        EatenPlace,
        EatenBone,
        HomePlace,
        /// Of the squad
        OrderPlace,
        OrderDirection,
        LeaderPlace,
        /// Of the last cover or accessible place
        FoundPlace,
        /// SelectedThing, or which one is held
        ThingPlace,
        /// Of the enemy `NextRemembered` is at
        RememberedPlace,
        VictimPlace,
        EnemyLooks,
        EnemyHead,
        HitDirection,

        // The place that the next question is about, one axis after the other
        /// Axis, value
        TellPlace,
        AtHome,
        AtMidHome,
        AtMinHome,

        // What it does
        DoTurnToEnemy,
        DoStandIdle,

        // Enemies
        HasEnemy,
        EnemyIsActor,
        EnemyNode,
        EnemyKnownNode,
        EnemySeenAt,
        /// How many
        Enemies,
        EnemyFlags,
        NodeEnemySeenFrom,
        /// The first (1) or the next one: 0 no more, 1 another one, 2 the enemy
        NextRemembered,
        /// That one is the victim
        DoAttackRemembered,
        /// EDangerType
        Danger,
        EnemyInReach,
        DoJoinFight,

        // What happened
        HitAt,
        IsHit,
        HearsDanger,
        /// Something interesting
        Hears,
        HearsHelp,
        HelpNode,
        HasCorpse,
        HasEaten,
        IsDespondent,
        /// When it hit its enemy last
        StruckAt,
        DoForgetStrike,
        /// See `Melee`
        CanStrike,
        StopsStriking,
        ReachMin,
        ReachMax,
        DoReadyMelee,

        // How it turns, and the animation that it has to play whatever it does
        Turns,
        Heading,
        /// Angle
        FacesEnemy,
        /// The place told
        IsFromRight,
        /// How fast it goes, and how fast it runs
        Speed,
        RunSpeed,
        MovesOnPath,
        /// Distance
        IsPathEnd,
        PathBuiltAt,
        /// It looks for a way as if for the first time.
        DoPreparePath,
        /// The nearest place it may go to
        DoGoToRestriction,
        /// To the task's vertex of the game graph
        DoWalkToTask,
        /// With a chain of animations
        IsBusy,
        IsJumping,
        Override,
        DoClearOverride,
        DoOverride,

        // What its kind can do
        MayRunAttack,
        MayDrag,
        FeelsFar,
        /// If an enemy is out of reach
        RunsHome,
        /// It lives there.
        IsIndoor,
        /// By a controller
        IsControlled,
        /// Of who controls it
        FollowedPlace,
        /// How long it follows a path before it looks for a new one
        RebuildTime,

        DoSleep,

        // Its home
        HasHome,
        /// Right now
        IsAtHome,
        IsAtHomeLately,
        IsHomeAggressive,
        /// 0 the smallest, 1 the middle one
        HomeRadius,

        // Itself
        /// It stands on
        Node,
        AttacksOnMove,

        // Its squad
        HasSquad,
        IsSquadActive,
        /// `ESquadCommandType`
        Order,
        LeaderNode,
        IsLeader,
        IsHomeInDanger,
        DoHomeInDanger,
        /// The squad, which rests
        DoLead,
        /// The squad is told that this one attacks its enemy
        DoGoalAttack,
        /// Node
        DoLockCover,
        DoUnlockCover,
        CorpseIsLocked,
        DoLockCorpse,
        DoUnlockCorpse,

        // Corpses
        /// Meal, as in the next one
        DoNoteCorpse,
        IsNotedCorpse,
        DoForgetCorpse,

        // Dogs
        SavedState,
        DoSaveState,
        ChecksState,
        DoCheckState,
        HasJustEaten,
        DoHasJustEaten,
        SmellsSince,
        DoSmellSince,
        SmellsFor,
        DoSmellFor,

        // Settings
        /// EStateSetting
        Setting,
        /// What only one kind has: EOwnSetting
        Own,

        // A snork and a poltergeist
        DoThreaten,
        DetectsEnemy,

        // A bloodsucker
        /// Its drink
        IsVetoed,
        IsForced,
        IsWarmedUp,
        WantsBlood,

        // A burer: its wave and its shield
        ScannedAt,
        IsWaveForced,
        IsWaveAsked,
        /// Asked for
        DoForgetWave,
        DoForgetForcedWave,
        DoShield,
        DoDropShield,

        // What it may lift: there are those near a place, those to be lifted and those held
        DoForgetThings,
        /// To those to be lifted
        DoTakeThing,
        /// From them. How many they are
        DoDropTwins,
        /// The nearest to the enemy first. How many they are
        DoSortThings,
        IsHolding,
        /// How many, without those that fly
        HeldThings,
        /// And not gone
        IsThing,
        /// In the air
        IsKept,
        KeptSince,
        DoSelectThing,
        /// Any that is still there
        IsSelected,

        // A chimera
        DoAttackPhase,

        // The states below this one, which only the tree knows
        HasState,
        Starts,
        Ends,
    }
}

/// `EHomeNode`
#[repr(u32)]
#[derive(Clone, Copy)]
enum HomeNode {
    Anywhere,
    InCover,
    Min,
    Mid,
}

/// `ENodeAround`
#[repr(u32)]
#[derive(Clone, Copy)]
enum Around {
    This,
    Leader,
}

/// `EStateSetting`
#[repr(u32)]
#[derive(Clone, Copy)]
enum Setting {
    /// Of sounds
    IdleDelay,
    EatDelay,
    AttackDelay,
    RunAttackDistance,
    CorpseDistance,
    EatPerSecond,
    /// Attacks on the run
    FarRadius,
    AttackRadius,
    PrepareTime,
    MaxCloseTime,
    SidePeriod,
    Prediction,
    /// Dogs
    MinLife,
    MinSleep,
    DriveOut,
}

/// What only one kind of mutant has
#[repr(u32)]
#[derive(Clone, Copy)]
enum Own {
    /// Of a poltergeist, around its enemy
    FlyDistance,
    FlyTurnTime,
    VampireDistance,
    /// Of a burer
    RunawayDistance,
    NormalDistance,
    RunTime,
    WaveNearest,
    WaveFarthest,
    WaveHold,
    WaveCooldown,
    ShieldTime,
    ShieldCooldown,
    /// Whether there are any
    ShieldSparks,
    ShieldSparkPeriod,
    ThingRadius,
    ThingLeastMass,
    ThingMostMass,
    ThingNearest,
    ThingFarthest,
    ThingHeight,
    ThingSpeed,
    ThingHold,
    ThingTime,
    MostThings,
    /// Of a chimera
    AttackRadius,
    /// Between two jumps
    StrikePause,
    PreparePause,
    LurkTime,
    MostStrikes,
    MostPrepared,
}

/// The states: `EMonsterState`
#[rustfmt::skip]
mod state {
    pub const REST: u32 = 1 << 16;
    pub const REST_WALK: u32 = REST | 1;
    pub const REST_IDLE: u32 = REST | 2;
    pub const REST_FUN: u32 = REST | 3;
    pub const REST_SLEEP: u32 = REST | 4;
    pub const REST_HOME: u32 = REST | 5;
    pub const REST_TO_COVER: u32 = REST | 6;
    pub const REST_LOOK: u32 = REST | 7;

    pub const EAT: u32 = 1 << 17;
    pub const EAT_RUN: u32 = EAT | 1;
    pub const EAT_WALK: u32 = EAT | 2;
    pub const EAT_CHECK: u32 = EAT | 3;
    pub const EAT_EAT: u32 = EAT | 4;
    pub const EAT_WALK_AWAY: u32 = EAT | 5;
    pub const EAT_REST: u32 = EAT | 6;
    pub const EAT_DRAG: u32 = EAT | 7;

    pub const ATTACK: u32 = 1 << 18;
    pub const RUN: u32 = ATTACK | 1;
    pub const MELEE: u32 = ATTACK | 2;
    pub const RUN_ATTACK: u32 = ATTACK | 3;
    pub const RUN_AWAY: u32 = ATTACK | 4;
    pub const FIND_ENEMY: u32 = ATTACK | 5;
    pub const STEAL: u32 = ATTACK | 6;
    pub const HIDDEN: u32 = ATTACK | 7;
    pub const HIDE_IN_COVER: u32 = ATTACK | 10;
    pub const CAMP_IN_COVER: u32 = ATTACK | 12;
    pub const CONTROL_FIRE: u32 = ATTACK | 13;
    pub const CAMP: u32 = ATTACK | 16;
    pub const CAMP_HIDE: u32 = ATTACK | 17;
    pub const CAMP_CAMP: u32 = ATTACK | 18;
    pub const CAMP_STEAL_OUT: u32 = ATTACK | 19;
    pub const PSY: u32 = ATTACK | 20;
    pub const ATTACK_HOME: u32 = ATTACK | 21;
    pub const ON_RUN: u32 = ATTACK | 25;

    pub const PANIC: u32 = 1 << 19;
    pub const PANIC_RUN: u32 = PANIC | 1;
    pub const PANIC_LOOK: u32 = PANIC | 2;
    pub const PANIC_HOME: u32 = PANIC | 3;
    pub const DANGER_HIDE: u32 = PANIC | 4;
    pub const DANGER_LOOK: u32 = PANIC | 5;
    pub const DANGER_CAMP: u32 = PANIC | 6;

    pub const HITTED: u32 = 1 << 20;
    pub const HITTED_HIDE: u32 = HITTED | 1;
    pub const HITTED_MOVE_OUT: u32 = HITTED | 2;
    pub const HITTED_HOME: u32 = HITTED | 3;

    pub const HEAR_DANGER: u32 = 1 << 21;
    pub const HEAR_HIDE: u32 = HEAR_DANGER | 1;
    pub const HEAR_LOOK: u32 = HEAR_DANGER | 2;
    pub const HEAR_SCARED: u32 = HEAR_DANGER | 3;
    pub const HEAR_HOME: u32 = HEAR_DANGER | 4;

    pub const HEAR: u32 = 1 << 22;
    pub const HEAR_GO: u32 = HEAR | 1;
    pub const HEAR_LOOK_AROUND: u32 = HEAR | 2;
    pub const HELP: u32 = HEAR | 3;
    pub const HELP_GO: u32 = HEAR | 4;
    pub const HELP_LOOK_AROUND: u32 = HEAR | 5;

    pub const CONTROLLED: u32 = 1 << 23;
    pub const CONTROLLED_FOLLOW: u32 = CONTROLLED | 1;
    pub const FOLLOW_WAIT: u32 = CONTROLLED | 3;
    pub const FOLLOW_WALK: u32 = CONTROLLED | 4;

    pub const THREATEN: u32 = 1 << 24;

    pub const FIND: u32 = 1 << 25;
    pub const FIND_RUN: u32 = FIND | 1;
    pub const FIND_LOOK: u32 = FIND | 2;
    pub const FIND_ANGRY: u32 = FIND | 3;
    pub const FIND_WALK: u32 = FIND | 4;
    pub const LOOK_GO: u32 = FIND | 5;
    pub const LOOK_AROUND: u32 = FIND | 6;
    pub const LOOK_TURN: u32 = FIND | 7;

    pub const SQUAD: u32 = 1 << 26;
    pub const SQUAD_REST: u32 = SQUAD | 1;
    pub const SQUAD_FOLLOW: u32 = SQUAD | 2;
    pub const SQUAD_REST_IDLE: u32 = SQUAD | 3;
    pub const SQUAD_REST_WALK: u32 = SQUAD | 4;
    pub const SQUAD_FOLLOW_IDLE: u32 = SQUAD | 5;
    pub const SQUAD_FOLLOW_WALK: u32 = SQUAD | 6;

    pub const CUSTOM: u32 = 1 << 30;
    pub const SCANNING: u32 = CUSTOM | 1;
    pub const TO_RESTRICTOR: u32 = CUSTOM | 2;
    pub const TERRAIN: u32 = CUSTOM | 3;
    pub const TERRAIN_GAME_PATH: u32 = CUSTOM | 4;
    pub const TERRAIN_LEVEL_PATH: u32 = CUSTOM | 5;
    pub const TERRAIN_WAIT: u32 = CUSTOM | 6;

    const OWN_ATTACK: u32 = CUSTOM | ATTACK;
    pub const VAMPIRE: u32 = OWN_ATTACK | 3;
    pub const BURER_TELE: u32 = OWN_ATTACK | 6;
    pub const BURER_WAVE: u32 = OWN_ATTACK | 7;
    pub const BURER_RUN: u32 = OWN_ATTACK | 8;
    pub const BURER_FACE: u32 = OWN_ATTACK | 9;
    pub const BURER_MELEE: u32 = OWN_ATTACK | 10;
    pub const BURER_SHIELD: u32 = OWN_ATTACK | 11;
    pub const BURER_HIDE: u32 = OWN_ATTACK | 12;

    // Below a chimera that threatens
    pub const CHIMERA_WALKS: u32 = 0;
    pub const CHIMERA_THREATENS: u32 = 2;
    pub const CHIMERA_STEALS: u32 = 3;

    // Answers that are not a state
    pub const NONE: u32 = u32::MAX;
    /// No other one than now
    pub const KEEP: u32 = NONE - 1;
    /// And not even that one works now
    pub const STOP: u32 = NONE - 2;
    /// Forget the one now and choose anew
    pub const AGAIN: u32 = NONE - 3;
}

/// `EAction`
#[rustfmt::skip]
mod action {
    pub const STAND: u32 = 0;
    pub const WALK: u32 = 3;
    pub const RUN: u32 = 5;
    pub const EAT: u32 = 7;
    pub const SLEEP: u32 = 8;
    pub const REST: u32 = 9;
    pub const DRAG: u32 = 10;
    pub const ATTACK: u32 = 11;
    pub const STEAL: u32 = 12;
    pub const LOOK_AROUND: u32 = 13;
    pub const WALK_GROWLING: u32 = 14;
    pub const WALK_SMELLING: u32 = 15;
}

/// `ASP_...`: how it does that
mod manner {
    pub const BACKWARD: u32 = 1 << 0;
    pub const SCARED: u32 = 1 << 5;
    pub const THREATENING: u32 = 1 << 6;
    pub const ATTACKING: u32 = 1 << 11;
}

/// `EMonsterSounds`
mod sound {
    pub const IDLE: u32 = 1;
    pub const EAT: u32 = 2;
    pub const AGGRESSIVE: u32 = 3;
    pub const THREATEN: u32 = 9;
    pub const STEAL: u32 = 10;
    pub const PANIC: u32 = 11;
    pub const SILENCE: u32 = u32::MAX;
}

/// `ESquadCommandType`
mod order {
    pub const ATTACK: u32 = 1;
    pub const FOLLOW: u32 = 4;
    pub const REST: u32 = 7;
}

/// `EMotionAnim`
mod animation {
    pub const TURN_LEFT: u32 = 2;
    pub const TURN_RIGHT: u32 = 3;
    pub const PREPARE_ATTACK: u32 = 36;
    pub const UPPER_ATTACK: u32 = 59;
    pub const TELE_FIRE: u32 = 62;
    pub const GRAVI_FIRE: u32 = 64;
    pub const SHIELD: u32 = 66;
    pub const TELEKINESIS: u32 = 67;
    pub const TURN_FAST_LEFT: u32 = 73;
    pub const TURN_FAST_RIGHT: u32 = 74;
    /// Any of its variants
    pub const ANY: u32 = u32::MAX;
}

/// `EAccelType`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Haste {
    Calm,
    Aggressive,
}

/// No node of the level
const NOWHERE: u32 = u32::MAX;

/// `SStateMind`: what a state knows about itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mind {
    now: u32,
    /// The state below it, or [`state::NONE`]
    chosen: u32,
    before: u32,
    /// When it started
    since: u32,
    // What these are depends on the state:
    /// Where it goes
    node: u32,
    /// When it did something last
    time: u32,
    later: u32,
    flag: u32,
    place: Vec3,
    until: u32,
    /// Between 0 and 1
    level: f32,
    dir: Vec3,
}

impl Mind {
    /// Did that start more than `limit` milliseconds ago?
    fn is_over(&self, limit: u32) -> bool {
        self.since.wrapping_add(limit) < self.now
    }
}

/// The mutant, its level and the states below, which answer.
type Mutant<'a> = Game<'a, Ask>;

impl Mutant<'_> {
    fn place(self, what: Ask) -> Vec3 {
        self.place_of(what, 0)
    }

    fn place_of(self, what: Ask, a: u32) -> Vec3 {
        let x = self.float_of(what, a, 0);
        let y = self.float_of(what, a, 1);
        let z = self.float_of(what, a, 2);
        Vec3::new(x, y, z)
    }

    fn node_place(self, node: u32) -> Vec3 {
        self.place_of(Ask::NodePlace, node)
    }

    /// The place, or direction, that the next question is about.
    fn tell(self, v: Vec3) {
        for (axis, value) in [v.x, v.y, v.z].into_iter().enumerate() {
            self.act_on(Ask::TellPlace, axis as u32, value.to_bits());
        }
    }

    fn setting(self, which: Setting) -> u32 {
        self.number_of(Ask::Setting, which as u32)
    }

    fn own(self, which: Own) -> u32 {
        self.number_of(Ask::Own, which as u32)
    }

    fn own_of(self, which: Own) -> f32 {
        f32::from_bits(self.own(which))
    }

    /// The length of an animation, in milliseconds
    fn animation_time(self, animation: u32) -> u32 {
        to_whole(self.float_of(Ask::AnimationLength, animation, 0) * 1000.0)
    }

    fn setting_of(self, which: Setting) -> f32 {
        f32::from_bits(self.setting(which))
    }

    /// The node of the best cover from a place at such a distance
    fn cover(self, from: Vec3, nearest: f32, farthest: f32) -> u32 {
        self.tell(from);
        self.ask(Ask::Cover, nearest.to_bits(), farthest.to_bits())
    }

    fn is_at_home(self, at: Vec3) -> bool {
        self.is_in(Ask::AtHome, at)
    }

    fn is_in(self, home: Ask, at: Vec3) -> bool {
        self.tell(at);
        self.is(home)
    }

    fn home_node(self, which: HomeNode) -> u32 {
        self.number_of(Ask::HomeNode, which as u32)
    }

    fn node_around(self, node: u32, whom: Around) -> u32 {
        self.ask(Ask::NodeAround, node, whom as u32)
    }

    fn faces_enemy(self, angle: f32) -> bool {
        self.of(Ask::FacesEnemy, angle.to_bits())
    }

    fn is_path_end(self, distance: f32) -> bool {
        self.of(Ask::IsPathEnd, distance.to_bits())
    }

    /// A random number between two
    fn between(self, low: f32, high: f32) -> f32 {
        self.float_of(Ask::RollFraction, low.to_bits(), high.to_bits())
    }

    /// A number of the C library below `n`
    fn rand(self, n: u32) -> u32 {
        self.number(Ask::Rand) % n
    }

    /// Is the squad given this order?
    fn has_order(self, order: u32) -> bool {
        self.is(Ask::IsSquadActive) && self.number(Ask::Order) == order
    }
}

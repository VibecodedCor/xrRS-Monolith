//! What the states of mutants are, and which ones are below which: the tree as it is made.

use super::state::*;
use super::{action, Plan, Rule, NOWHERE};
use Kind::*;
use Rule::*;

/// What a state is. Most are what their rule says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    By(Rule),
    /// Runs to its enemy as only a zombie does
    ZombieAttack,
    /// The same as any attack, but at a distance of its own
    BurerMelee,
    /// Out of the enemy's aim
    AntiAim,
    /// Runs past the enemy and strikes: [`AttackOnRun`](super::AttackOnRun)
    OnRun,
    /// [`LookAround`](super::LookAround)
    LookForEnemy,
    /// Runs as only dogs do
    GroupPanic,
    /// [`GroupRun`](super::GroupRun)
    RunInGroup,
    /// [`GroupAttack`](super::GroupAttack)
    AttackInGroup,
    /// [`ChimeraAttack`](super::ChimeraAttack)
    AttackByJumps,
    /// A bloodsucker that drags somebody along
    CaptureJump,
    /// A psy dog hides while its phantoms attack.
    PsyAttack,
    /// A snork goes to where its enemy is, or was. Only scripts choose that.
    Follow,
    /// Everything a snork does
    Snork,
}

/// `EMutant`: everything one kind of mutant does
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Whole {
    Zombie,
    Chimera,
    Pseudodog,
    PsyDog,
    Burer,
    Gigant,
    Boar,
    Flesh,
    Cat,
    Snork,
    Tushkano,
    Fracture,
    Controller,
    Poltergeist,
    Bloodsucker,
    Dog,
}

/// `ability_can_drag`: a corpse
pub const MAY_DRAG: &[Whole] = {
    use Whole::*;
    &[Dog, Pseudodog, PsyDog, Flesh, Boar, Bloodsucker]
};
/// `ability_distant_feel`: an enemy that it does not see
pub const FEEL_FAR: &[Whole] = &[Whole::Burer, Whole::Snork];

impl Whole {
    pub fn may_drag(self) -> bool {
        MAY_DRAG.contains(&self)
    }

    pub fn feels_far(self) -> bool {
        FEEL_FAR.contains(&self)
    }

    /// `run_home_point_when_enemy_inaccessible`
    pub fn runs_home(self) -> bool {
        !matches!(self, Whole::Poltergeist | Whole::Snork | Whole::Controller)
    }
}

pub(super) type Below = &'static [(u32, Kind)];

// What most mutants have
const REST_: (u32, Kind) = (REST, By(Rest));
const PANIC_: (u32, Kind) = (PANIC, By(Panic));
const ATTACK_: (u32, Kind) = (ATTACK, By(Attack));
const EAT_: (u32, Kind) = (EAT, By(Eat));
const HEAR_: (u32, Kind) = (HEAR, By(HearInteresting));
const DANGER_: (u32, Kind) = (HEAR_DANGER, By(HearDanger));
const HITTED_: (u32, Kind) = (HITTED, By(Hitted));
const HELP_: (u32, Kind) = (HELP, By(Help));
const CONTROLLED_: (u32, Kind) = (CONTROLLED, By(Controlled));

const TOLD: Kind = By(Told);

/// What a mutant is, and the states right below that
pub(super) fn whole(mutant: Whole) -> (Kind, Below) {
    const DOG: Below = &[REST_, PANIC_, ATTACK_, EAT_, HEAR_, DANGER_, HITTED_];
    const PSY_DOG: Below = &[REST_, PANIC_, ATTACK_, EAT_, HEAR_, DANGER_, HITTED_, (PSY, PsyAttack)];
    const USUAL: Below = &[REST_, PANIC_, ATTACK_, EAT_, HEAR_, DANGER_, HITTED_, CONTROLLED_, HELP_];
    match mutant {
        Whole::Zombie => (By(WholeZombie), &[REST_, (ATTACK, ZombieAttack), EAT_, HEAR_, CONTROLLED_, HELP_]),
        Whole::Chimera => (
            By(WholeChimera),
            &[REST_, PANIC_, (ATTACK, AttackByJumps), EAT_, HEAR_, DANGER_, HITTED_, (THREATEN, By(Threaten))],
        ),
        Whole::Pseudodog => (By(WholePseudodog), DOG),
        Whole::PsyDog => (By(WholePseudodog), PSY_DOG),
        Whole::Burer => (
            By(WholeBurer),
            &[REST_, PANIC_, (ATTACK, By(BurerAttack)), EAT_, HEAR_, DANGER_, HITTED_, (SCANNING, TOLD)],
        ),
        Whole::Gigant | Whole::Boar => (By(WholeGigant), USUAL),
        Whole::Flesh => (By(WholeFlesh), USUAL),
        Whole::Cat => (By(WholeCat), &[REST_, PANIC_, ATTACK_, EAT_, HEAR_, DANGER_, HITTED_, HELP_]),
        Whole::Snork => {
            (Snork, &[REST_, PANIC_, ATTACK_, EAT_, HEAR_, DANGER_, HITTED_, (FIND, Follow), HELP_])
        }
        Whole::Tushkano => {
            (By(WholeTushkano), &[REST_, ATTACK_, EAT_, DANGER_, PANIC_, HITTED_, CONTROLLED_, HELP_])
        }
        Whole::Fracture => (By(WholeFracture), &[REST_, ATTACK_, EAT_, DANGER_, PANIC_, HITTED_]),
        Whole::Controller => (
            By(WholeController),
            &[
                REST_,
                PANIC_,
                HEAR_,
                DANGER_,
                HITTED_,
                (ATTACK, By(ControllerAttack)),
                EAT_,
                (CUSTOM, By(ControlHide)),
            ],
        ),
        Whole::Poltergeist => (
            By(WholePoltergeist),
            &[(REST, By(RestAlone)), EAT_, (HIDDEN, By(PoltergeistAttack)), PANIC_, HITTED_, HEAR_, DANGER_],
        ),
        Whole::Bloodsucker => (
            By(WholeBloodsucker),
            &[
                (CUSTOM, CaptureJump),
                REST_,
                PANIC_,
                ATTACK_,
                EAT_,
                HEAR_,
                DANGER_,
                HITTED_,
                (VAMPIRE, By(Vampire)),
            ],
        ),
        Whole::Dog => (
            By(WholeDog),
            &[
                (REST, By(GroupRest)),
                (PANIC, GroupPanic),
                (ATTACK, AttackInGroup),
                (EAT, By(GroupEat)),
                HEAR_,
                (HEAR_DANGER, By(GroupHearDanger)),
                HITTED_,
                CONTROLLED_,
                HELP_,
            ],
        ),
    }
}

/// An attack, with the way of running that comes first
macro_rules! attack {
    ($run:expr) => {
        &[
            (RUN, $run),
            (MELEE, By(Melee)),
            (RUN_ATTACK, By(RunAttack)),
            (ON_RUN, OnRun),
            (RUN_AWAY, By(Hide)),
            (FIND_ENEMY, By(FindEnemy)),
            (STEAL, By(Steal)),
            (CAMP, By(Camp)),
            (ATTACK_HOME, By(HomeAttack)),
        ]
    };
}

impl Kind {
    /// The states right below one that is not a whole mutant
    pub(super) fn below(self) -> Below {
        match self {
            By(Attack) | BurerMelee => attack!(By(Run)),
            ZombieAttack => attack!(By(ZombieRun)),
            By(Camp) => &[(CAMP_HIDE, By(MoveEx)), (CAMP_CAMP, By(LookPoint)), (CAMP_STEAL_OUT, By(StealOut))],
            By(HomeDanger) => &[(DANGER_HIDE, By(MoveEx)), (DANGER_LOOK, By(LookPoint)), (DANGER_CAMP, TOLD)],
            By(FindEnemy) => &[
                (FIND_RUN, By(FindRun)),
                (FIND_LOOK, LookForEnemy),
                (FIND_ANGRY, By(FindAngry)),
                (FIND_WALK, By(FindWalk)),
            ],
            LookForEnemy => &[(LOOK_GO, By(Move)), (LOOK_AROUND, TOLD), (LOOK_TURN, By(LookPoint))],
            By(Rest | RestAlone) => &[
                (REST_SLEEP, By(RestSleep)),
                (REST_WALK, By(RestWalk)),
                (REST_IDLE, By(RestIdle)),
                (REST_FUN, By(RestFun)),
                (SQUAD_REST, By(SquadRest)),
                (SQUAD_FOLLOW, By(SquadFollow)),
                (TO_RESTRICTOR, By(Restrictor)),
                (REST_HOME, By(HomeRest)),
                (TERRAIN, By(Terrain)),
            ],
            By(RestIdle) => &[(REST_TO_COVER, By(MoveEx)), (REST_LOOK, By(LookPoint)), (REST_IDLE, TOLD)],
            By(SquadRest) => &[(SQUAD_REST_IDLE, TOLD), (SQUAD_REST_WALK, By(Move))],
            By(SquadFollow) => &[(SQUAD_FOLLOW_IDLE, TOLD), (SQUAD_FOLLOW_WALK, By(MoveEx))],
            By(Terrain) => {
                &[(TERRAIN_GAME_PATH, By(TerrainWalk)), (TERRAIN_LEVEL_PATH, By(MoveEx)), (TERRAIN_WAIT, TOLD)]
            }
            By(Panic) => &[(PANIC_RUN, By(PanicRun)), (PANIC_LOOK, By(LookOpen)), (PANIC_HOME, By(HomeAttack))],
            GroupPanic => {
                &[(PANIC_RUN, By(GroupPanicRun)), (PANIC_LOOK, By(LookOpen)), (PANIC_HOME, By(HomeAttack))]
            }
            By(HearDanger) => &[
                (HEAR_HIDE, By(Hide)),
                (HEAR_LOOK, By(LookOpen)),
                (HEAR_SCARED, TOLD),
                (HEAR_HOME, By(HomeDanger)),
            ],
            By(HearInteresting) => &[(HEAR_GO, By(Move)), (HEAR_LOOK_AROUND, By(ToldLook))],
            By(Help) => &[(HELP_GO, By(MoveEx)), (HELP_LOOK_AROUND, By(ToldLook))],
            By(Hitted) => {
                &[(HITTED_HIDE, By(HittedHide)), (HITTED_MOVE_OUT, By(HittedMoveOut)), (HITTED_HOME, By(HomeDanger))]
            }
            By(Eat) => &[
                (EAT_RUN, By(Move)),
                (EAT_WALK, By(Move)),
                (EAT_CHECK, TOLD),
                (EAT_EAT, By(Eating)),
                (EAT_WALK_AWAY, By(Hide)),
                (EAT_REST, TOLD),
                (EAT_DRAG, By(Drag)),
            ],
            By(Controlled) => &[(CONTROLLED_FOLLOW, By(ControlledFollow))],
            By(ControlledFollow) => &[(FOLLOW_WAIT, TOLD), (FOLLOW_WALK, By(MoveEx))],

            By(GroupRest) => &[
                (REST_SLEEP, By(RestSleep)),
                (TO_RESTRICTOR, By(Restrictor)),
                (REST_HOME, By(HomeRest)),
                (TERRAIN, By(Terrain)),
                (REST_IDLE, By(GroupRestIdle)),
                (CUSTOM, By(GroupCustom)),
            ],
            By(GroupRestIdle) => &[
                (REST_TO_COVER, By(MoveEx)),
                (REST_LOOK, By(LookPoint)),
                (REST_WALK, By(MoveEx)),
                (CUSTOM, TOLD),
            ],
            By(GroupCustom) | CaptureJump => &[(CUSTOM, TOLD)],
            AttackInGroup => &[
                (RUN, RunInGroup),
                (MELEE, By(Melee)),
                (RUN_ATTACK, By(RunAttack)),
                (ON_RUN, OnRun),
                (RUN_AWAY, By(Hide)),
                (FIND_ENEMY, By(FindEnemy)),
                (ATTACK_HOME, By(HomeAttack)),
                (CUSTOM, By(Radius)),
                (HIDDEN, By(Radius)),
                (CAMP, By(Radius)),
                (STEAL, By(RadiusSpread)),
                (CONTROL_FIRE, By(GroupCustom)),
            ],
            By(GroupEat) => &[
                (EAT_RUN, By(Move)),
                (EAT_WALK, By(Move)),
                (EAT_CHECK, TOLD),
                (EAT_EAT, By(GroupEating)),
                (EAT_WALK_AWAY, By(Hide)),
                (EAT_REST, TOLD),
                (EAT_DRAG, By(GroupDrag)),
                (CUSTOM, By(GroupCustom)),
            ],
            By(GroupHearDanger) => &[(HEAR_HIDE, By(MoveEx)), (SQUAD, By(Move)), (HEAR_HOME, By(HomeDanger))],

            By(Threaten) => &[
                (CHIMERA_WALKS, By(ThreatenWalk)),
                (CHIMERA_THREATENS, By(ThreatenRoar)),
                (CHIMERA_STEALS, By(ThreatenSteal)),
            ],
            By(ControllerAttack) => &[(ATTACK_HOME, By(HomeAttack)), (RUN, By(Run)), (MELEE, By(Melee))],
            By(PoltergeistAttack) => &[(ATTACK_HOME, By(HomeAttack))],
            By(BurerAttack) => &[
                (BURER_TELE, By(BurerTele)),
                (BURER_WAVE, By(BurerWave)),
                (BURER_MELEE, BurerMelee),
                (BURER_FACE, By(LookPoint)),
                (BURER_RUN, By(BurerRun)),
                (BURER_SHIELD, By(BurerShield)),
                (BURER_HIDE, AntiAim),
                (RUN, By(Run)),
                (TO_RESTRICTOR, By(Restrictor)),
            ],
            PsyAttack => &[(HIDE_IN_COVER, By(PsyDogHide))],
            Follow => &[(HIDE_IN_COVER, By(MoveEx)), (CAMP_IN_COVER, TOLD)],
            _ => &[],
        }
    }

    /// How a state behaves whose only difference is what is below it
    pub(super) fn behaves(self) -> Kind {
        match self {
            ZombieAttack => By(Attack),
            GroupPanic => By(Panic),
            _ => self,
        }
    }

    /// What a state does that nobody has told yet what to do
    pub(super) fn first_plan(self) -> Plan {
        let plan = Plan { action: action::STAND, sound: u32::MAX, sound_delay: u32::MAX, ..Plan::NONE };
        match self {
            By(MoveEx | Radius | RadiusSpread) => Plan { node: NOWHERE, rebuild: u32::MAX, ..plan },
            _ => plan,
        }
    }
}

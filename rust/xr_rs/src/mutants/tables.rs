//! The animations of each kind of mutant and which one belongs to what it does, and the sounds of mutants. From the
//! `Load` and `reload` of `CBaseMonster` and the classes of the kinds. The C++ takes them over when a mutant is loaded
//! (`CControlAnimationBase::load`, `CBaseMonster::reload`).

use super::states::kinds::Whole;
use core::ffi::{c_char, CStr};
use core::ptr::null;

/// A text for the C++ side
#[repr(transparent)]
#[derive(Clone, Copy, Debug)]
pub struct Text(*const c_char);

// SAFETY: only made of texts that are in the program.
unsafe impl Sync for Text {}

impl Text {
    const NONE: Text = Text(null());

    pub(super) fn get(self) -> Option<&'static CStr> {
        // SAFETY: made of one, or none
        (!self.0.is_null()).then(|| unsafe { CStr::from_ptr(self.0) })
    }

    const fn new(text: &'static CStr) -> Text {
        Text(text.as_ptr())
    }
}

/// `EMotionAnim`
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)] // The numbers are those of the C++, which has all of them.
pub(super) enum Anim {
    StandIdle, CapturePrepare, StandTurnLeft, StandTurnRight, SitIdle, LieIdle, SitToSleep, LieToSleep, StandSitDown,
    StandLieDown, LieStandUp, SitStandUp, StandLieDownEat, SitLieDown, LieSitUp, SleepStandUp, WalkFwd, WalkBkwd,
    WalkTurnLeft, WalkTurnRight, Run, RunTurnLeft, RunTurnRight, FastTurn, Attack, AttackFromBack, AttackRun, Eat,
    Sleep, SleepStanding, Die, DragCorpse, CheckCorpse, Scared, AttackJump, LookAround, PrepareAttack, Jump, Steal,
    JumpStart, JumpGlide, JumpFinish, JumpLeft, JumpRight, StandDamaged, WalkDamaged, RunDamaged, Sniff, Howling,
    Threaten, Misc0, Misc1, UpperStandIdle, UpperStandTurnLeft, UpperStandTurnRight, StandToUpperStand,
    UpperStandToStand, UpperWalkFwd, UpperThreaten, UpperAttack, AttackPsi, TeleRaise, TeleFire, GraviPrepare,
    GraviFire, ShieldStart, ShieldContinue, Telekinesis, HomeWalkGrowl, HomeWalkSmelling, AttackOnRunLeft,
    AttackOnRunRight, AntiAimAbility, FastStandTurnLeft, FastStandTurnRight,
}

/// `EAction`
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub(super) enum Action {
    StandIdle, SitIdle, LieIdle, WalkFwd, WalkBkwd, Run, CapturePrepare, Eat, Sleep, Rest, Drag, Attack, Steal,
    LookAround, HomeWalkGrowl, HomeWalkSmelling,
}

/// `EPState`
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub(super) enum Pose { Stand, Sit, Lie, Upper }

/// How fast an animation goes: `EMovementParameters`, or one of two that only that kind has
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
enum Speed {
    Idle = 1 << 1,
    RunNormal = 1 << 2,
    WalkNormal = 1 << 3,
    Stand = 1 << 4,
    WalkDamaged = 1 << 5,
    RunDamaged = 1 << 6,
    Steal = 1 << 7,
    Drag = 1 << 8,
    WalkSmelling = 1 << 11,
    WalkGrowl = 1 << 12,
    Own0 = u32::MAX - 1,
    Own1 = u32::MAX,
}

/// Flags of a mutant with which another animation is played
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
enum Flag { Damaged, RunTurnLeft, RunTurnRight }

/// `EActionParamsSpecial`: what an action asks for besides its own animation
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
enum Special {
    DragCorpse = 1 << 1,
    CheckCorpse = 1 << 2,
    Scared = 1 << 5,
    Threaten = 1 << 6,
    AttackFromBack = 1 << 7,
    AttackPsi = 1 << 12,
    Smelling = 1 << 14,
}

/// Which animations are laid over the others when a mutant is hit (`EHitFx`)
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HitFx {
    None,
    Stand,
    /// The one for hits in front is another one.
    RunFront,
    /// Others, which need not be there
    IfThere,
}

impl HitFx {
    /// The one for a hit from that side (`EHitSide`)
    pub(super) fn name(self, side: u32) -> Option<&'static CStr> {
        const STAND: [&CStr; 4] = [c"fx_stand_f", c"fx_stand_b", c"fx_stand_l", c"fx_stand_r"];
        let names = match self {
            HitFx::None => return None,
            HitFx::Stand => STAND,
            HitFx::RunFront => [c"fx_run_f", STAND[1], STAND[2], STAND[3]],
            HitFx::IfThere => [c"stand_fx_f", c"stand_fx_b", c"stand_fx_l", c"stand_fx_r"],
        };
        names.get(side as usize).copied()
    }
}

/// `SAnimRow::EWhat`
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
pub enum What {
    /// `a` animation, `b` speed, `c` pose, `number` of the only variant or -1
    Anim,
    /// `a` action, `b` animation
    Action,
    /// `a` from, `b` to, `c` animation in between. Bit 0 of `number`: `a` is a pose, bit 1: `b` is one, bit 2: goes on
    /// with the next transition, bit 3: not if the mutant is aggressive
    Transition,
    /// `a` flag, `b` animation, `c` the one that is played instead
    Instead,
    /// `a` becomes `b` when the mutant gets faster
    Faster,
    /// `a` [`Special`], `b` the animation that takes the place of the one of the action, or that is played to its end
    /// first if `number` is not 0. The last one counts.
    Special,
}

/// `SAnimRow`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub(super) what: What,
    pub(super) a: u32,
    pub(super) b: u32,
    pub(super) c: u32,
    pub(super) number: i32,
    pub(super) if_there: bool,
    pub(super) name: Text,
}

macro_rules! row {
    (anim $anim:ident $name:literal $speed:ident $pose:ident) => { row!(numbered -1 $anim $name $speed $pose) };
    (numbered $number:literal $anim:ident $name:literal $speed:ident $pose:ident) => {
        Row { name: Text::new($name), number: $number, ..row!(What::Anim, Anim::$anim, Speed::$speed, Pose::$pose) }
    };
    (if_there $anim:ident $name:literal $speed:ident $pose:ident) => {
        Row { if_there: true, ..row!(anim $anim $name $speed $pose) }
    };
    (action $action:ident $anim:ident) => { row!(What::Action, Action::$action, Anim::$anim, 0) };
    (instead $flag:ident $anim:ident $other:ident) => { row!(What::Instead, Flag::$flag, Anim::$anim, Anim::$other) };
    (special $special:ident $anim:ident) => { Row { number: 0, ..row!(What::Special, Special::$special, Anim::$anim, 0) } };
    (special $special:ident first $anim:ident) => { row!(What::Special, Special::$special, Anim::$anim, 0) };
    (faster $anim:ident $other:ident) => { row!(What::Faster, Anim::$anim, Anim::$other, 0) };
    (between [$from:ident $a:ident] [$to:ident $b:ident] $anim:ident $($more:ident)*) => {
        Row {
            number: row!(@$from) | row!(@$to) << 1 $(| row!(@$more))*,
            ..row!(What::Transition, $from::$a, $to::$b, Anim::$anim)
        }
    };
    (@Anim) => { 0 };
    (@Pose) => { 1 };
    (@goes_on) => { 1 << 2 };
    (@calm) => { 1 << 3 };
    ($what:expr, $a:expr, $b:expr, $c:expr) => {
        Row { what: $what, a: $a as u32, b: $b as u32, c: $c as u32, number: -1, if_there: false, name: Text::NONE }
    };
}

/// The animations of one kind
struct Table {
    fx: HitFx,
    rows: &'static [Row],
}


static ZOMBIE: Table = Table {
    fx: HitFx::Stand,
    rows: &[
        row!(faster WalkFwd Run),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim StandTurnLeft c"stand_turn_ls_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_rs_" Stand Stand),
        row!(anim WalkFwd c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim Run c"stand_run_" RunNormal Stand),
        row!(anim Attack c"stand_attack_" Stand Stand),
        row!(numbered 0 Die c"stand_die_" Idle Stand),
        row!(action StandIdle StandIdle),
        row!(action SitIdle StandIdle),
        row!(action LieIdle StandIdle),
        row!(action WalkFwd WalkFwd),
        row!(action WalkBkwd WalkFwd),
        row!(action Run Run),
        row!(action Eat StandIdle),
        row!(action Sleep StandIdle),
        row!(action Rest StandIdle),
        row!(action Drag StandIdle),
        row!(action Attack Attack),
        row!(action Steal WalkFwd),
        row!(action LookAround StandIdle),
    ],
};

static CHIMERA: Table = Table {
    fx: HitFx::None,
    rows: &[
        row!(faster WalkFwd Run),
        row!(faster WalkFwd RunTurnLeft),
        row!(faster WalkFwd RunTurnRight),
        row!(faster WalkDamaged RunDamaged),
        row!(instead Damaged Run RunDamaged),
        row!(instead Damaged WalkFwd WalkDamaged),
        row!(instead RunTurnLeft Run RunTurnLeft),
        row!(instead RunTurnRight Run RunTurnRight),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim LieIdle c"stand_idle_" Idle Lie),
        row!(anim Sleep c"stand_idle_" Idle Lie),
        row!(anim WalkFwd c"stand_walk_" WalkNormal Stand),
        row!(anim StandTurnLeft c"stand_turn_ls_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_rs_" Stand Stand),
        row!(anim FastStandTurnLeft c"stand_run_turn_90_ls_" Own0 Stand),
        row!(anim FastStandTurnRight c"stand_run_turn_90_rs_" Own0 Stand),
        row!(anim WalkDamaged c"stand_walk_dmg_" WalkDamaged Stand),
        row!(anim Run c"stand_run_fwd_" RunNormal Stand),
        row!(anim RunDamaged c"stand_run_dmg_" RunDamaged Stand),
        row!(anim CheckCorpse c"stand_check_corpse_" Idle Stand),
        row!(anim Eat c"stand_eat_" Idle Stand),
        row!(anim Attack c"stand_idle_" Stand Stand),
        row!(anim LookAround c"stand_idle_" Idle Stand),
        row!(anim PrepareAttack c"stand_agressive_idle_" Idle Stand),
        row!(anim Steal c"stand_walk_" Steal Stand),
        row!(anim Die c"stand_idle_" Idle Stand),
        row!(anim Threaten c"stand_idle_" Idle Stand),
        row!(anim RunTurnLeft c"stand_run_turn_ls_" RunNormal Stand),
        row!(anim RunTurnRight c"stand_run_turn_rs_" RunNormal Stand),
        row!(anim UpperAttack c"jump_attack_" Own1 Stand),
        row!(action StandIdle StandIdle),
        row!(action SitIdle LieIdle),
        row!(action LieIdle LieIdle),
        row!(action WalkFwd WalkFwd),
        row!(action Run Run),
        row!(action Eat Eat),
        row!(action Sleep Sleep),
        row!(action Rest LieIdle),
        row!(action Attack Attack),
        row!(action Steal Steal),
        row!(action LookAround LookAround),
    ],
};

static PSEUDODOG: Table = Table {
    fx: HitFx::None,
    rows: &[
        row!(instead Damaged Run RunDamaged),
        row!(instead Damaged WalkFwd WalkDamaged),
        row!(instead RunTurnLeft Run RunTurnLeft),
        row!(instead RunTurnRight Run RunTurnRight),
        row!(faster WalkFwd Run),
        row!(faster WalkDamaged RunDamaged),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim StandTurnLeft c"stand_turn_ls_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_rs_" Stand Stand),
        row!(anim Eat c"stand_eat_" Idle Stand),
        row!(anim Sleep c"lie_sleep_" Idle Lie),
        row!(anim LieIdle c"lie_idle_" Idle Lie),
        row!(anim SitIdle c"sit_idle_" Idle Sit),
        row!(anim Attack c"stand_attack_" Stand Stand),
        row!(anim WalkFwd c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim WalkDamaged c"stand_walk_dmg_" WalkDamaged Stand),
        row!(anim Run c"stand_run_" RunNormal Stand),
        row!(anim RunDamaged c"stand_run_dmg_" RunDamaged Stand),
        row!(anim CheckCorpse c"stand_check_corpse_" Idle Stand),
        row!(anim DragCorpse c"stand_drag_" Drag Stand),
        row!(anim Sniff c"stand_sniff_" Idle Stand),
        row!(anim Howling c"stand_howling_" Idle Stand),
        row!(anim JumpGlide c"jump_glide_" Idle Stand),
        row!(anim Steal c"stand_steal_" Steal Stand),
        row!(anim Die c"stand_die_" Idle Stand),
        row!(anim SitLieDown c"sit_lie_down_" Idle Sit),
        row!(anim StandSitDown c"stand_sit_down_" Idle Stand),
        row!(anim SitStandUp c"sit_stand_up_" Idle Sit),
        row!(anim LieToSleep c"lie_to_sleep_" Idle Lie),
        row!(anim SleepStandUp c"lie_to_stand_up_" Idle Lie),
        row!(anim AttackPsi c"stand_psi_attack_" Stand Stand),
        row!(anim Threaten c"stand_howling_" Idle Stand),
        row!(anim RunTurnLeft c"stand_run_turn_left_" RunNormal Stand),
        row!(anim RunTurnRight c"stand_run_turn_right_" RunNormal Stand),
        row!(between [Anim LieIdle] [Anim Sleep] LieToSleep),
        row!(between [Anim Sleep] [Pose Stand] SleepStandUp),
        row!(between [Pose Sit] [Pose Lie] SitLieDown),
        row!(between [Pose Stand] [Pose Sit] StandSitDown),
        row!(between [Pose Sit] [Pose Stand] SitStandUp),
        row!(action StandIdle StandIdle),
        row!(action SitIdle SitIdle),
        row!(action LieIdle LieIdle),
        row!(action WalkFwd WalkFwd),
        row!(action WalkBkwd WalkBkwd),
        row!(action Run Run),
        row!(action Eat Eat),
        row!(action Sleep Sleep),
        row!(action Rest SitIdle),
        row!(action Drag DragCorpse),
        row!(action Attack Attack),
        row!(action Steal WalkFwd),
        row!(action LookAround Sniff),
        row!(special AttackPsi first AttackPsi),
        row!(special Threaten Threaten),
    ],
};

static BURER: Table = Table {
    fx: HitFx::None,
    rows: &[
        row!(faster WalkFwd Run),
        row!(instead RunTurnLeft Run RunTurnLeft),
        row!(instead RunTurnRight Run RunTurnRight),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim StandTurnLeft c"stand_turn_ls_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_rs_" Stand Stand),
        row!(anim WalkFwd c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim Run c"stand_run_fwd_" RunNormal Stand),
        row!(anim Attack c"stand_attack_" Stand Stand),
        row!(anim Die c"stand_die_" Idle Stand),
        row!(anim ShieldStart c"stand_shield_" Stand Stand),
        row!(anim ShieldContinue c"stand_shield_idle_" Stand Stand),
        row!(anim TeleFire c"stand_power_attack_" Stand Stand),
        row!(anim Telekinesis c"telekinesis_" Stand Stand),
        row!(anim GraviFire c"stand_power_attack_" Stand Stand),
        row!(anim RunTurnLeft c"stand_run_fwd_turn_left_" RunNormal Stand),
        row!(anim RunTurnRight c"stand_run_fwd_turn_right_" RunNormal Stand),
        row!(action StandIdle StandIdle),
        row!(action WalkFwd WalkFwd),
        row!(action WalkBkwd WalkFwd),
        row!(action Run Run),
        row!(action Sleep StandIdle),
        row!(action Rest StandIdle),
        row!(action Drag WalkFwd),
        row!(action Attack Attack),
    ],
};

static GIGANT: Table = Table {
    fx: HitFx::Stand,
    rows: &[
        row!(instead Damaged Run RunDamaged),
        row!(instead Damaged WalkFwd WalkDamaged),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim StandTurnLeft c"stand_turn_ls_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_rs_" Stand Stand),
        row!(anim LieIdle c"stand_sleep_" Idle Lie),
        row!(anim SitIdle c"sit_idle_" Idle Sit),
        row!(anim Sleep c"stand_sleep_" Idle Lie),
        row!(anim WalkFwd c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim WalkDamaged c"stand_walk_fwd_dmg_" WalkDamaged Stand),
        row!(anim Run c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim RunDamaged c"stand_walk_fwd_dmg_" WalkDamaged Stand),
        row!(anim Eat c"stand_eat_" Idle Stand),
        row!(anim Attack c"stand_attack_" Idle Stand),
        row!(anim LookAround c"stand_idle_" Idle Stand),
        row!(anim Steal c"stand_steal_" Steal Stand),
        row!(anim Die c"stand_idle_" Idle Stand),
        row!(anim StandLieDown c"stand_lie_down_" Idle Stand),
        row!(anim LieToSleep c"lie_to_sleep_" Idle Lie),
        row!(action StandIdle StandIdle),
        row!(action SitIdle SitIdle),
        row!(action LieIdle LieIdle),
        row!(action WalkFwd WalkFwd),
        row!(action WalkBkwd WalkFwd),
        row!(action Run Run),
        row!(action Eat Eat),
        row!(action Sleep Sleep),
        row!(action Rest Sleep),
        row!(action Drag WalkFwd),
        row!(action Attack Attack),
        row!(action Steal Steal),
        row!(action LookAround StandIdle),
        row!(between [Anim StandLieDown] [Anim Sleep] LieToSleep),
        row!(between [Pose Stand] [Anim Sleep] StandLieDown goes_on),
        row!(between [Pose Stand] [Pose Lie] StandLieDown),
    ],
};

static BOAR: Table = Table {
    fx: HitFx::Stand,
    rows: &[
        row!(instead Damaged Run RunDamaged),
        row!(instead Damaged WalkFwd WalkDamaged),
        row!(instead RunTurnLeft Run RunTurnLeft),
        row!(instead RunTurnRight Run RunTurnRight),
        row!(faster WalkFwd Run),
        row!(faster WalkFwd RunTurnLeft),
        row!(faster WalkFwd RunTurnRight),
        row!(faster WalkDamaged RunDamaged),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim StandTurnLeft c"stand_turn_ls_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_rs_" Stand Stand),
        row!(anim LieIdle c"lie_sleep_" Idle Lie),
        row!(anim Sleep c"lie_sleep_" Idle Lie),
        row!(anim WalkFwd c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim WalkDamaged c"stand_walk_fwd_dmg_" WalkDamaged Stand),
        row!(anim Run c"stand_run_fwd_" RunNormal Stand),
        row!(anim RunDamaged c"stand_run_dmg_" RunDamaged Stand),
        row!(anim CheckCorpse c"stand_check_corpse_" Idle Stand),
        row!(anim Eat c"stand_eat_" Idle Stand),
        row!(anim Attack c"stand_attack_" Stand Stand),
        row!(anim StandLieDown c"stand_lie_down_" Idle Stand),
        row!(anim LieStandUp c"lie_stand_up_" Idle Lie),
        row!(anim LieToSleep c"lie_to_sleep_" Idle Lie),
        row!(anim DragCorpse c"stand_drag_" Drag Stand),
        row!(numbered 2 LookAround c"stand_idle_" Idle Stand),
        row!(anim Steal c"stand_steal_" Steal Stand),
        row!(anim Die c"stand_idle_" Idle Stand),
        row!(anim JumpLeft c"stand_jump_left_" Stand Stand),
        row!(anim JumpRight c"stand_jump_right_" Stand Stand),
        row!(anim RunTurnLeft c"stand_run_look_left_" RunNormal Stand),
        row!(anim RunTurnRight c"stand_run_look_right_" RunNormal Stand),
        row!(between [Anim StandLieDown] [Anim Sleep] LieToSleep),
        row!(between [Pose Stand] [Anim Sleep] StandLieDown goes_on),
        row!(between [Pose Stand] [Pose Lie] StandLieDown),
        row!(between [Pose Lie] [Pose Stand] LieStandUp calm),
        row!(action StandIdle StandIdle),
        row!(action SitIdle LieIdle),
        row!(action LieIdle LieIdle),
        row!(action WalkFwd WalkFwd),
        row!(action WalkBkwd DragCorpse),
        row!(action Run Run),
        row!(action Eat Eat),
        row!(action Sleep Sleep),
        row!(action Rest LieIdle),
        row!(action Drag DragCorpse),
        row!(action Attack Attack),
        row!(action Steal Steal),
        row!(action LookAround LookAround),
    ],
};

static FLESH: Table = Table {
    fx: HitFx::None,
    rows: &[
        row!(instead Damaged Run RunDamaged),
        row!(instead Damaged WalkFwd WalkDamaged),
        row!(faster WalkFwd Run),
        row!(faster WalkDamaged RunDamaged),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim StandTurnLeft c"stand_turn_ls_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_rs_" Stand Stand),
        row!(anim LieIdle c"lie_idle_" Idle Lie),
        row!(anim Sleep c"lie_idle_" Idle Lie),
        row!(anim WalkFwd c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim WalkDamaged c"stand_walk_fwd_dmg_" WalkDamaged Stand),
        row!(anim Run c"stand_run_" RunNormal Stand),
        row!(anim RunDamaged c"stand_run_dmg_" RunDamaged Stand),
        row!(anim Attack c"stand_attack_" Stand Stand),
        row!(anim AttackFromBack c"stand_attack_back_" Idle Stand),
        row!(numbered 1 CheckCorpse c"stand_eat_" Idle Stand),
        row!(anim Eat c"stand_eat_" Idle Stand),
        row!(anim Die c"stand_die_" Idle Stand),
        row!(anim StandLieDown c"stand_lie_down_" Idle Stand),
        row!(anim LieStandUp c"lie_stand_up_" Idle Lie),
        row!(anim Steal c"stand_crawl_" Steal Stand),
        row!(anim DragCorpse c"stand_drag_" Drag Stand),
        row!(anim Scared c"stand_scared_" Idle Stand),
        row!(anim Threaten c"stand_threaten_" Idle Stand),
        row!(between [Pose Stand] [Pose Lie] StandLieDown),
        row!(between [Pose Lie] [Pose Stand] LieStandUp calm),
        row!(action StandIdle StandIdle),
        row!(action SitIdle LieIdle),
        row!(action LieIdle LieIdle),
        row!(action WalkFwd WalkFwd),
        row!(action WalkBkwd WalkBkwd),
        row!(action Run Run),
        row!(action Eat Eat),
        row!(action Sleep Sleep),
        row!(action Rest LieIdle),
        row!(action Drag DragCorpse),
        row!(action Attack Attack),
        row!(action Steal Steal),
        row!(action LookAround Scared),
        row!(special DragCorpse DragCorpse),
        row!(special CheckCorpse first CheckCorpse),
        row!(special AttackFromBack first AttackFromBack),
        row!(special Threaten Threaten),
    ],
};

static CAT: Table = Table {
    fx: HitFx::None,
    rows: &[
        row!(faster WalkFwd Run),
        row!(faster WalkDamaged RunDamaged),
        row!(instead Damaged StandIdle StandDamaged),
        row!(instead Damaged Run RunDamaged),
        row!(instead Damaged WalkFwd WalkDamaged),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim StandDamaged c"stand_idle_dmg_" Idle Stand),
        row!(anim StandTurnLeft c"stand_turn_ls_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_rs_" Stand Stand),
        row!(anim WalkFwd c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim WalkDamaged c"stand_walk_dmg_" WalkDamaged Stand),
        row!(anim Run c"stand_run_fwd_" RunNormal Stand),
        row!(anim RunDamaged c"stand_run_dmg_" RunDamaged Stand),
        row!(anim CheckCorpse c"stand_check_corpse_" Idle Stand),
        row!(anim Eat c"stand_eat_" Idle Stand),
        row!(anim Attack c"stand_attack_" Stand Stand),
        row!(anim LookAround c"stand_look_around_" Idle Stand),
        row!(anim LieIdle c"lie_idle_" Idle Lie),
        row!(anim LieStandUp c"lie_stand_up_" Idle Lie),
        row!(anim DragCorpse c"stand_drag_" Drag Stand),
        row!(anim Steal c"stand_steal_" Steal Stand),
        row!(anim StandLieDown c"stand_lie_down_" Idle Stand),
        row!(anim JumpLeft c"stand_jump_ls_" Idle Stand),
        row!(anim JumpRight c"stand_jump_rs_" Idle Stand),
        row!(between [Pose Lie] [Pose Stand] LieStandUp),
        row!(between [Pose Stand] [Pose Lie] StandLieDown),
        row!(action StandIdle StandIdle),
        row!(action SitIdle StandIdle),
        row!(action LieIdle LieIdle),
        row!(action WalkFwd WalkFwd),
        row!(action WalkBkwd WalkFwd),
        row!(action Run Run),
        row!(action Eat Eat),
        row!(action Sleep LieIdle),
        row!(action Rest LieIdle),
        row!(action Drag DragCorpse),
        row!(action Attack Attack),
        row!(action Steal Steal),
        row!(action LookAround LookAround),
        row!(special CheckCorpse first CheckCorpse),
    ],
};

static SNORK: Table = Table {
    fx: HitFx::IfThere,
    rows: &[
        row!(instead Damaged StandIdle StandDamaged),
        row!(instead Damaged Run RunDamaged),
        row!(instead Damaged WalkFwd WalkDamaged),
        row!(instead RunTurnLeft Run RunTurnLeft),
        row!(instead RunTurnRight Run RunTurnRight),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim StandDamaged c"stand_idle_damaged_" Idle Stand),
        row!(anim WalkDamaged c"stand_walk_damaged_" WalkDamaged Stand),
        row!(anim RunDamaged c"stand_run_damaged_" RunDamaged Stand),
        row!(anim StandTurnLeft c"stand_turn_ls_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_rs_" Stand Stand),
        row!(anim WalkFwd c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim Run c"stand_run_" RunNormal Stand),
        row!(anim Attack c"stand_attack_" Stand Stand),
        row!(numbered 0 Die c"stand_die_" Idle Stand),
        row!(anim LookAround c"stand_look_around_" Idle Stand),
        row!(anim Steal c"stand_steal_" Steal Stand),
        row!(anim Eat c"stand_eat_" Idle Stand),
        row!(anim CheckCorpse c"stand_check_corpse_" Idle Stand),
        row!(if_there RunTurnLeft c"stand_run_look_left_" RunNormal Stand),
        row!(if_there RunTurnRight c"stand_run_look_right_" RunNormal Stand),
        row!(action StandIdle StandIdle),
        row!(action SitIdle StandIdle),
        row!(action LieIdle StandIdle),
        row!(action WalkFwd WalkFwd),
        row!(action WalkBkwd WalkFwd),
        row!(action Run Run),
        row!(action Eat Eat),
        row!(action Sleep StandIdle),
        row!(action Rest StandIdle),
        row!(action Drag StandIdle),
        row!(action Attack Attack),
        row!(action Steal Steal),
        row!(action LookAround LookAround),
        row!(special CheckCorpse first CheckCorpse),
        row!(special Scared LookAround),
    ],
};

static TUSHKANO: Table = Table {
    fx: HitFx::None,
    rows: &[
        row!(faster WalkFwd Run),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim StandTurnLeft c"stand_turn_left_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_right_" Stand Stand),
        row!(anim WalkFwd c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim Run c"stand_run_" RunNormal Stand),
        row!(anim Attack c"stand_attack_" Stand Stand),
        row!(action StandIdle StandIdle),
        row!(action SitIdle StandIdle),
        row!(action LieIdle StandIdle),
        row!(action WalkFwd WalkFwd),
        row!(action WalkBkwd WalkFwd),
        row!(action Run Run),
        row!(action Eat StandIdle),
        row!(action Sleep StandIdle),
        row!(action Rest StandIdle),
        row!(action Drag StandIdle),
        row!(action Attack Attack),
        row!(action Steal StandIdle),
        row!(action LookAround StandIdle),
    ],
};

static FRACTURE: Table = Table {
    fx: HitFx::None,
    rows: &[
        row!(instead Damaged Run RunDamaged),
        row!(instead Damaged WalkFwd WalkDamaged),
        row!(faster WalkFwd Run),
        row!(faster WalkDamaged RunDamaged),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim StandDamaged c"stand_idle_dmg_" Idle Stand),
        row!(anim StandTurnLeft c"stand_turn_ls_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_rs_" Stand Stand),
        row!(anim WalkFwd c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim WalkDamaged c"stand_walk_fwd_dmg_" WalkDamaged Stand),
        row!(anim Run c"stand_run_" RunNormal Stand),
        row!(anim RunDamaged c"stand_run_dmg_" RunDamaged Stand),
        row!(anim Attack c"stand_attack_" Stand Stand),
        row!(numbered 0 Die c"stand_die_" Idle Stand),
        row!(anim CheckCorpse c"stand_check_corpse_" Idle Stand),
        row!(anim Steal c"stand_crawl_" Steal Stand),
        row!(anim SitIdle c"sit_idle_" Idle Sit),
        row!(anim SitStandUp c"sit_stand_up_" Idle Sit),
        row!(anim StandSitDown c"stand_sit_down_" Idle Stand),
        row!(anim LookAround c"stand_look_around_" Idle Stand),
        row!(anim Eat c"sit_eat_" Idle Sit),
        row!(between [Pose Stand] [Pose Sit] StandSitDown),
        row!(between [Pose Sit] [Pose Stand] SitStandUp),
        row!(action StandIdle StandIdle),
        row!(action SitIdle SitIdle),
        row!(action LieIdle SitIdle),
        row!(action WalkFwd WalkFwd),
        row!(action WalkBkwd WalkFwd),
        row!(action Run Run),
        row!(action Eat Eat),
        row!(action Sleep SitIdle),
        row!(action Rest SitIdle),
        row!(action Drag StandIdle),
        row!(action Attack Attack),
        row!(action Steal Steal),
        row!(action LookAround LookAround),
        row!(special CheckCorpse first CheckCorpse),
        row!(special Scared LookAround),
    ],
};

static CONTROLLER: Table = Table {
    fx: HitFx::None,
    rows: &[
        row!(instead Damaged StandIdle StandDamaged),
        row!(instead Damaged Run RunDamaged),
        row!(instead Damaged WalkFwd WalkDamaged),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim StandTurnLeft c"stand_turn_ls_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_rs_" Stand Stand),
        row!(anim StandDamaged c"stand_idle_dmg_" Idle Stand),
        row!(anim SitIdle c"sit_idle_" Idle Sit),
        row!(anim Eat c"sit_eat_" Idle Sit),
        row!(anim WalkFwd c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim WalkDamaged c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim Run c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim RunDamaged c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim Attack c"stand_attack_" Stand Stand),
        row!(anim Steal c"stand_steal_" Steal Stand),
        row!(anim CheckCorpse c"stand_check_corpse_" Idle Stand),
        row!(anim Die c"stand_die_" Idle Stand),
        row!(anim StandSitDown c"stand_sit_down_" Idle Stand),
        row!(anim SitStandUp c"sit_stand_up_" Idle Sit),
        row!(anim Sleep c"sit_sleep_" Idle Sit),
        row!(action StandIdle StandIdle),
        row!(action SitIdle SitIdle),
        row!(action LieIdle SitIdle),
        row!(action WalkFwd WalkFwd),
        row!(action WalkBkwd WalkFwd),
        row!(action Run Run),
        row!(action Eat Eat),
        row!(action Sleep Sleep),
        row!(action Rest SitIdle),
        row!(action Drag StandIdle),
        row!(action Attack Attack),
        row!(action Steal Steal),
        row!(action LookAround StandIdle),
        row!(between [Pose Stand] [Pose Sit] StandSitDown),
        row!(between [Pose Sit] [Pose Stand] SitStandUp),
        row!(special CheckCorpse first CheckCorpse),
    ],
};

static POLTERGEIST: Table = Table {
    fx: HitFx::Stand,
    rows: &[
        row!(faster WalkFwd Run),
        row!(instead Damaged WalkFwd WalkDamaged),
        row!(instead Damaged Run RunDamaged),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim StandTurnLeft c"stand_turn_ls_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_rs_" Stand Stand),
        row!(anim WalkFwd c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim Run c"stand_run_fwd_" RunNormal Stand),
        row!(anim Attack c"stand_attack_" Stand Stand),
        row!(numbered 0 Die c"stand_idle_" Idle Stand),
        row!(anim Misc0 c"fall_down_" Idle Stand),
        row!(anim Misc1 c"fly_" Idle Stand),
        row!(anim CheckCorpse c"stand_check_corpse_" Idle Stand),
        row!(anim Eat c"stand_eat_" Idle Stand),
        row!(anim LookAround c"stand_look_around_" Idle Stand),
        row!(anim WalkDamaged c"stand_walk_dmg_" WalkDamaged Stand),
        row!(anim RunDamaged c"stand_walk_dmg_" RunDamaged Stand),
        row!(action StandIdle StandIdle),
        row!(action SitIdle StandIdle),
        row!(action LieIdle StandIdle),
        row!(action WalkFwd WalkFwd),
        row!(action WalkBkwd WalkFwd),
        row!(action Run Run),
        row!(action Eat Eat),
        row!(action Sleep StandIdle),
        row!(action Rest StandIdle),
        row!(action Drag StandIdle),
        row!(action Attack Attack),
        row!(action Steal WalkFwd),
        row!(action LookAround LookAround),
    ],
};

static BLOODSUCKER: Table = Table {
    fx: HitFx::RunFront,
    rows: &[
        row!(instead Damaged Run RunDamaged),
        row!(instead Damaged WalkFwd WalkDamaged),
        row!(instead Damaged StandIdle StandDamaged),
        row!(instead RunTurnLeft Run RunTurnLeft),
        row!(instead RunTurnRight Run RunTurnRight),
        row!(faster WalkFwd Run),
        row!(faster WalkFwd RunTurnLeft),
        row!(faster WalkFwd RunTurnRight),
        row!(faster WalkDamaged RunDamaged),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim StandDamaged c"stand_damaged_" Idle Stand),
        row!(anim StandTurnLeft c"stand_turn_ls_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_rs_" Stand Stand),
        row!(anim Sleep c"lie_sleep_" Idle Lie),
        row!(if_there SleepStanding c"stand_sleep_" Idle Stand),
        row!(anim WalkFwd c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim WalkDamaged c"stand_walk_fwd_dmg_" WalkDamaged Stand),
        row!(anim Run c"stand_run_" RunNormal Stand),
        row!(anim RunDamaged c"stand_run_dmg_" RunDamaged Stand),
        row!(anim RunTurnLeft c"stand_run_turn_left_" RunNormal Stand),
        row!(anim RunTurnRight c"stand_run_turn_right_" RunNormal Stand),
        row!(anim Scared c"stand_scared_" Idle Stand),
        row!(anim CheckCorpse c"stand_check_corpse_" Idle Stand),
        row!(anim Eat c"sit_eat_" Idle Sit),
        row!(anim Die c"stand_idle_" Idle Stand),
        row!(anim Attack c"stand_attack_" Stand Stand),
        row!(anim AttackRun c"stand_attack_run_" RunNormal Stand),
        row!(anim LookAround c"stand_look_around_" Idle Stand),
        row!(anim SitIdle c"sit_idle_" Idle Sit),
        row!(anim SitStandUp c"sit_stand_up_" Idle Sit),
        row!(anim SitToSleep c"sit_sleep_down_" Idle Sit),
        row!(anim StandSitDown c"stand_sit_down_" Idle Stand),
        row!(anim Steal c"stand_steal_" Steal Stand),
        row!(anim Threaten c"stand_threaten_" Idle Stand),
        row!(anim Misc0 c"stand_to_aggressive_" Idle Stand),
        row!(between [Anim StandSitDown] [Anim Sleep] SitToSleep),
        row!(between [Pose Stand] [Anim Sleep] StandSitDown goes_on),
        row!(between [Pose Stand] [Pose Sit] StandSitDown),
        row!(between [Pose Stand] [Pose Lie] StandSitDown),
        row!(between [Pose Sit] [Pose Stand] SitStandUp),
        row!(between [Pose Lie] [Pose Stand] SitStandUp),
        row!(action StandIdle StandIdle),
        row!(action SitIdle SitIdle),
        row!(action LieIdle SitIdle),
        row!(action WalkFwd WalkFwd),
        row!(action WalkBkwd WalkBkwd),
        row!(action Run Run),
        row!(action Eat Eat),
        row!(action Sleep Sleep),
        row!(action Rest SitIdle),
        row!(action Attack Attack),
        row!(action Steal Steal),
        row!(action LookAround LookAround),
        row!(special CheckCorpse first CheckCorpse),
        row!(special Scared LookAround),
        row!(special Threaten Threaten),
    ],
};

static DOG: Table = Table {
    fx: HitFx::None,
    rows: &[
        row!(instead Damaged Run RunDamaged),
        row!(instead Damaged WalkFwd WalkDamaged),
        row!(instead RunTurnLeft Run RunTurnLeft),
        row!(instead RunTurnRight Run RunTurnRight),
        row!(faster WalkFwd Run),
        row!(faster WalkFwd RunTurnLeft),
        row!(faster WalkFwd RunTurnRight),
        row!(faster WalkDamaged RunDamaged),
        row!(anim StandIdle c"stand_idle_" Idle Stand),
        row!(anim StandTurnLeft c"stand_turn_ls_" Stand Stand),
        row!(anim StandTurnRight c"stand_turn_rs_" Stand Stand),
        row!(anim Eat c"stand_eat_" Idle Stand),
        row!(anim Sleep c"lie_sleep_" Idle Lie),
        row!(anim LieIdle c"lie_idle_" Idle Lie),
        row!(anim SitIdle c"sit_idle_" Idle Sit),
        row!(anim Attack c"stand_attack_" Stand Stand),
        row!(anim WalkFwd c"stand_walk_fwd_" WalkNormal Stand),
        row!(anim WalkDamaged c"stand_walk_dmg_" WalkDamaged Stand),
        row!(anim Run c"stand_run_" RunNormal Stand),
        row!(anim RunDamaged c"stand_run_dmg_" RunDamaged Stand),
        row!(anim RunTurnLeft c"stand_run_turn_left_" RunNormal Stand),
        row!(anim RunTurnRight c"stand_run_turn_right_" RunNormal Stand),
        row!(anim CheckCorpse c"stand_check_corpse_" Idle Stand),
        row!(anim DragCorpse c"stand_drage_" Drag Stand),
        row!(numbered 0 JumpGlide c"stand_jump_left_" Idle Stand),
        row!(anim Steal c"stand_walk_fwd_" Steal Stand),
        row!(anim Threaten c"stand_threaten_" Idle Stand),
        row!(anim SitLieDown c"sit_lie_down_" Idle Sit),
        row!(anim StandSitDown c"stand_sit_down_" Idle Stand),
        row!(anim SitStandUp c"sit_stand_up_" Idle Sit),
        row!(anim LieSitUp c"lie_to_sit_" Idle Lie),
        row!(anim JumpLeft c"stand_jump_left_" Idle Stand),
        row!(anim JumpRight c"stand_jump_right_" Idle Stand),
        row!(anim HomeWalkSmelling c"stand_walk_smelling_" WalkSmelling Stand),
        row!(anim HomeWalkGrowl c"stand_growl_walk_" WalkGrowl Stand),
        row!(between [Pose Sit] [Pose Lie] SitLieDown),
        row!(between [Pose Stand] [Pose Sit] StandSitDown),
        row!(between [Pose Sit] [Pose Stand] SitStandUp calm),
        row!(between [Pose Lie] [Pose Sit] LieSitUp calm),
        row!(action StandIdle StandIdle),
        row!(action SitIdle SitIdle),
        row!(action LieIdle LieIdle),
        row!(action WalkFwd WalkFwd),
        row!(action WalkBkwd WalkBkwd),
        row!(action Run Run),
        row!(action Eat Eat),
        row!(action Sleep Sleep),
        row!(action Rest SitIdle),
        row!(action Drag DragCorpse),
        row!(action Attack Attack),
        row!(action Steal Steal),
        row!(action LookAround StandIdle),
        row!(action HomeWalkSmelling HomeWalkSmelling),
        row!(action HomeWalkGrowl HomeWalkGrowl),
        row!(special CheckCorpse first CheckCorpse),
        row!(special Threaten Threaten),
        row!(special Smelling HomeWalkGrowl),
    ],
};

/// `ESoundTypes`, all with `SOUND_TYPE_MONSTER`
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
pub(in crate::mutants) enum Noise {
    Dying = 0x2002_0000,
    Injuring = 0x2001_0000,
    Step = 0x2000_8000,
    Talking = 0x2000_4000,
    Attacking = 0x2000_2000,
}

/// `MonsterSound::EPriority`: the lowest number goes first
const CRITICAL: u32 = 1;
const HIGH: u32 = 1 << 3;
const NORMAL: u32 = 1 << 7;
const LOW: u32 = 1 << 15;

/// `MonsterSound::EVirtualChannels`
const BASE: u32 = 1 << 7;
const INDEPENDENT: u32 = 1 << 15;
const ALL: u32 = u32::MAX;

/// `eMonsterSoundCustom`: from here on every kind has its own
const CUSTOM: u32 = 1 << 14;

/// `SSoundRow`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Sound {
    /// Of the config, with the name of the sound
    pub(in crate::mutants) line: Text,
    /// Where it comes from. None: from the head
    pub(in crate::mutants) bone: Text,
    pub(in crate::mutants) noise: Noise,
    pub(in crate::mutants) priority: u32,
    pub(in crate::mutants) channels: u32,
    pub(in crate::mutants) id: u32,
    pub(in crate::mutants) needed: bool,
}

const fn sound(line: &'static CStr, noise: Noise, priority: u32, channels: u32, id: u32) -> Sound {
    Sound { line: Text::new(line), bone: Text::NONE, noise, priority, channels, id, needed: false }
}

/// One that only a kind of mutant has
const fn own(line: &'static CStr, bone: &'static CStr, priority: u32, channels: u32, id: u32) -> Sound {
    Sound { bone: Text::new(bone), needed: true, ..sound(line, Noise::Attacking, priority, channels, CUSTOM | id) }
}

static EVERY: &[Sound] = &[
    sound(c"sound_idle", Noise::Talking, LOW, BASE, 1),
    sound(c"sound_distant_idle", Noise::Talking, LOW + 1, BASE, 12),
    sound(c"sound_eat", Noise::Talking, NORMAL + 4, BASE, 2),
    sound(c"sound_aggressive", Noise::Attacking, NORMAL + 3, BASE, 3),
    sound(c"sound_attack_hit", Noise::Attacking, HIGH + 1, ALL, 4),
    sound(c"sound_take_damage", Noise::Injuring, HIGH, ALL, 5),
    sound(c"sound_strike", Noise::Attacking, NORMAL, INDEPENDENT, 6),
    sound(c"sound_die", Noise::Dying, CRITICAL, ALL, 7),
    sound(c"sound_die_in_anomaly", Noise::Dying, CRITICAL, ALL, 8),
    sound(c"sound_threaten", Noise::Attacking, NORMAL, BASE, 9),
    sound(c"sound_steal", Noise::Step, NORMAL + 1, BASE, 10),
    sound(c"sound_panic", Noise::Step, NORMAL + 2, BASE, 11),
];

static OF_BLOODSUCKER: &[Sound] = &[
    own(c"Sound_Vampire_Grasp", c"bip01_head", HIGH + 4, BASE, 0),
    own(c"Sound_Vampire_Sucking", c"bip01_head", HIGH + 3, BASE, 1),
    own(c"Sound_Vampire_Hit", c"bip01_head", HIGH + 2, BASE, 2),
    own(c"Sound_Vampire_StartHunt", c"bip01_head", HIGH + 5, BASE, 3),
    own(c"Sound_Invisibility_Change_State", c"bip01_head", NORMAL, INDEPENDENT << 1, 6),
    own(c"Sound_Growl", c"bip01_head", HIGH + 6, BASE, 5),
    own(c"Sound_Alien", c"bip01_head", CRITICAL, ALL, 7),
];

static OF_BURER: &[Sound] = &[
    own(c"sound_gravi_attack", c"head", HIGH + 2, BASE, 0),
    own(c"sound_tele_attack", c"head", HIGH + 3, BASE, 1),
];

static OF_PSEUDODOG: &[Sound] = &[own(c"sound_psy_attack", c"bip01_head", HIGH + 3, BASE, 0)];

/// `SAnimTable`
#[repr(C)]
pub struct Animations {
    rows: *const Row,
    count: u32,
    pub(super) fx: HitFx,
}

impl Animations {
    /// # Safety
    /// There must be `count` of them.
    pub(super) unsafe fn rows(&self) -> &[Row] {
        unsafe { super::control::list(self.rows, self.count) }
    }
}

/// The animations of a kind. The C++ adds them in this order: of two for the same action the first one counts.
#[no_mangle]
pub extern "C" fn xr_rs_mutant_animations(kind: Whole) -> Animations {
    let Table { fx, rows } = match kind {
        Whole::Zombie => &ZOMBIE,
        Whole::Chimera => &CHIMERA,
        Whole::Pseudodog | Whole::PsyDog => &PSEUDODOG,
        Whole::Burer => &BURER,
        Whole::Gigant => &GIGANT,
        Whole::Boar => &BOAR,
        Whole::Flesh => &FLESH,
        Whole::Cat => &CAT,
        Whole::Snork => &SNORK,
        Whole::Tushkano => &TUSHKANO,
        Whole::Fracture => &FRACTURE,
        Whole::Controller => &CONTROLLER,
        Whole::Poltergeist => &POLTERGEIST,
        Whole::Bloodsucker => &BLOODSUCKER,
        Whole::Dog => &DOG,
    };
    Animations { rows: rows.as_ptr(), count: rows.len() as u32, fx: *fx }
}

/// `SSoundTable`
#[repr(C)]
pub struct Sounds {
    pub(in crate::mutants) rows: *const Sound,
    pub(in crate::mutants) count: u32,
}

impl Sounds {
    pub(super) fn all(&self) -> &'static [Sound] {
        // SAFETY: they are one of the tables above.
        unsafe { core::slice::from_raw_parts(self.rows, self.count as usize) }
    }
}

/// The sounds that only this kind has, or (`every`) those of all mutants
#[no_mangle]
pub extern "C" fn xr_rs_mutant_sounds(kind: Whole, every: bool) -> Sounds {
    let rows = match kind {
        _ if every => EVERY,
        Whole::Bloodsucker => OF_BLOODSUCKER,
        Whole::Burer => OF_BURER,
        Whole::Pseudodog | Whole::PsyDog => OF_PSEUDODOG,
        _ => &[],
    };
    Sounds { rows: rows.as_ptr(), count: rows.len() as u32 }
}

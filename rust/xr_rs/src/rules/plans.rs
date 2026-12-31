//! What stalkers and their groups can do, when, and what comes of it: the tables of the planners
//! `stalker_*_planner.cpp`, `smart_cover_*planner*.cpp`, `agent_manager_planner.cpp` and
//! `object_handler_planner*.cpp`. The search through them is [`crate::navigation`]'s.

/// `StalkerDecisionSpace::EWorldProperties`: what is true or not in the world.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Property {
    Alive, Dead, AlreadyDead, ALife, PuzzleSolved, SmartTerrainTask, Items, Enemy, Danger, ItemToKill,
    FoundItemToKill, ItemCanKill, FoundAmmo, ReadyToKill, ReadyToDetour, SeeEnemy, EnemySeeMe, Panic, InCover,
    LookedOut, PositionHolded, EnemyDetoured, UseSuddenness, PureEnemy, UseCrouchToLookOut, EnemyWounded,
    WoundedEnemyReached, WoundedEnemyPrepared, PlayerOnThePath, CriticallyWounded, EnemyCriticallyWounded,
    WoundedEnemyAimed, PausedAfterKill, KilledWounded, TooFarToKillEnemy, EnemyLocationReached,
    AmbushLocationReached, StartedToThrowGrenade, DangerUnknown, DangerInDirection, DangerGrenade,
    DangerBySound, CoverActual, CoverReached, LookedAround, GrenadeExploded, Anomaly, InsideAnomaly,
    ShouldThrowGrenade, LowCover, InSmartCover, LoopholeIdle, LoopholeActual, LoopholeFire,
    LoopholeFireNoLookout, ExitSmartCover, SmartCoverEntered, SmartCoverActual, ReadyToLookout, ReadyToIdle,
    ReadyToFire, ReadyToFireNoLookout, LoopholeLastHitWasLongAgo, LoopholeCanLookout, LoopholeCanFire,
    LoopholeCanFireNoLookout, LoopholeCanStayIdle, LoopholeExitable, PlannerHasTarget,
    LoopholeCanExitWithAnimation, LoopholeUseDefaultBehaviour, LoopholeCanFireAtEnemy,
    LoopholeTooMuchTimeFiring, StayIdle, Script,
}

/// `StalkerDecisionSpace::EWorldOperators`: what a stalker can do.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Dead, Dying, GatherItems, ALifeEmulation, SmartTerrainTask, SolveZonePuzzle, ReachTaskLocation,
    AccomplishTask, ReachCustomerLocation, CommunicateWithCustomer, GetOutOfAnomaly, DetectAnomaly,
    GetItemToKill, FindItemToKill, MakeItemKilling, FindAmmo, AimEnemy, GetReadyToKill, GetReadyToDetour,
    KillEnemy, RetreatFromEnemy, TakeCover, LookOut, HoldPosition, GetDistance, DetourEnemy, SearchEnemy,
    HideFromGrenade, SuddenAttack, KillEnemyIfNotVisible, ReachWoundedEnemy, AimWoundedEnemy,
    PrepareWoundedEnemy, KillWoundedEnemy, PostCombatWait, KillEnemyIfPlayerOnThePath, CriticallyWounded,
    KillEnemyIfCriticallyWounded, PauseAfterKill, ThrowGrenade, RunToCover, WaitInCover, ReachEnemyLocation,
    ReachAmbushLocation, HoldAmbushLocation, LowCover, InSmartCover, SmartCoverEnter, ChangeLoophole,
    GoToLoophole, ExitSmartCover, Animation, SmartCoverIdle, SmartCoverLookout, SmartCoverFire,
    SmartCoverReload, SmartCoverFireNoLookout, SmartCoverExit, SmartCoverIdle2Lookout, SmartCoverLookout2Idle,
    SmartCoverIdle2Fire, SmartCoverFire2Idle, SmartCoverIdle2FireNoLookout, SmartCoverFireNoLookout2Idle,
    LoopholeTargetIdle, LoopholeTargetLookout, LoopholeTargetFire, LoopholeTargetFireNoLookout,
    LoopholeTargetDefaultBehaviour, WaitAfterSmartCoverExit, DangerUnknownPlanner, DangerInDirectionPlanner,
    DangerGrenadePlanner, DangerBySoundPlanner, DangerUnknownTakeCover, DangerUnknownLookAround,
    DangerUnknownSearchEnemy, DangerInDirectionTakeCover, DangerInDirectionLookOut,
    DangerInDirectionHoldPosition, DangerInDirectionDetourEnemy, DangerInDirectionSearchEnemy,
    DangerGrenadeTakeCover, DangerGrenadeWaitForExplosion, DangerGrenadeTakeCoverAfterExplosion,
    DangerGrenadeLookAround, DangerGrenadeSearch, DeathPlanner, ALifePlanner, CombatPlanner, AnomalyPlanner,
    DangerPlanner, Script,
}

/// `AgentManager::EProperties`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GroupProperty {
    Orders, Item, Enemy, Danger, Script,
}

/// `AgentManager::EOperators`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GroupAct {
    NoOrders, GatherItem, KillEnemy, ReactOnDanger, Script,
}

/// `ObjectHandlerSpace::EWorldProperties`: what is true or not for something in the hands.
/// [`HandProperty::ItemID`] means that there is nothing in the hands.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HandProperty {
    ItemID, Hidden, Shown, Strapped, Strapped2Idle, Switch1, Switch2, Aimed1, Aimed2, Aiming1, Aiming2, Empty1,
    Empty2, Full1, Full2, Ready1, Ready2, Firing1, FiringNoReload1, Firing2, Ammo1, Ammo2, Idle, IdleStrap,
    Dropped, QueueWait1, QueueWait2, AimingReady1, AimingReady2, AimForceFull1, AimForceFull2, ThrowStarted,
    ThrowIdle, Throw, Threaten, Prepared, Used, UseEnough,
}

/// `ObjectHandlerSpace::EWorldOperators`: what can be done with it.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HandAct {
    Show, DoShow, Hide, Drop, Strapping, Strapping2Idle, Unstrapping, Unstrapping2Idle, Strapped, Idle, Aim1,
    Aim2, AimForceFull1, AimForceFull2, Reload1, Reload2, ForceReload1, ForceReload2, Fire1, FireNoReload,
    Fire2, Switch1, Switch2, QueueWait1, QueueWait2, AimingReady1, AimingReady2, GetAmmo1, GetAmmo2,
    ThrowStart, ThrowIdle, Throw, Threaten, AfterThreaten, Prepare, Use,
}

/// What one thing to do needs and changes: numbers of properties, and what they have to be or will be.
pub struct Operator {
    pub id: u32,
    pub needs: &'static [(u32, bool)],
    pub gives: &'static [(u32, bool)],
}

macro_rules! is {
    (+) => { true };
    (-) => { false };
}

/// `Act: [+needs, -needs not] => [+gives, -takes];`
macro_rules! plans {
    ($($(#[$doc:meta])* $plan:ident ($act:ident, $property:ident) { $(
        $id:ident: [$($need:tt $needs:ident),*] => [$($give:tt $gives:ident),*];
    )* })*) => {
        /// The planners, in the order of `xr_rs_evaluators::Plan`
        #[repr(u32)]
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Plan { $($(#[$doc])* $plan,)* }

        const PLANS: &[&[Operator]] = &[$(&[$(Operator {
            id: $act::$id as u32,
            needs: &[$(($property::$needs as u32, is!($need))),*],
            gives: &[$(($property::$gives as u32, is!($give))),*],
        },)*],)*];
    };
}

plans! {
    /// What a stalker does
    Stalker (Act, Property) {
        DeathPlanner: [-Alive, -PuzzleSolved] => [+PuzzleSolved];
        ALifePlanner: [+Alive, -Enemy, -Anomaly, -Danger, -Items, -PuzzleSolved] => [+PuzzleSolved];
        CombatPlanner: [+Alive, -Anomaly, +Enemy] => [-Enemy];
        DangerPlanner: [+Alive, -Enemy, -Anomaly, +Danger] => [-Danger];
        AnomalyPlanner: [+Alive, +Anomaly] => [-Anomaly];
        GatherItems: [+Alive, -Enemy, -Anomaly, -Danger, +Items] => [-Items];
    }
    /// Dying
    Death (Act, Property) {
        Dying: [-Dead] => [+Dead];
        Dead: [+Dead] => [+PuzzleSolved];
    }
    /// Living, while nothing is wrong
    Alife (Act, Property) {
        ALifeEmulation: [-ALife, -PuzzleSolved] => [+PuzzleSolved];
        SmartTerrainTask: [+ALife, +SmartTerrainTask] => [-SmartTerrainTask];
        SolveZonePuzzle: [+ALife, -SmartTerrainTask, -PuzzleSolved] => [+PuzzleSolved];
    }
    /// Fighting
    Combat (Act, Property) {
        GetItemToKill: [-CriticallyWounded, +FoundItemToKill, -ItemToKill] => [+ItemToKill, +ItemCanKill];
        MakeItemKilling: [-CriticallyWounded, +FoundAmmo, -ItemCanKill] => [+ItemCanKill];
        RetreatFromEnemy: [] => [-PureEnemy];
        GetReadyToKill: [-CriticallyWounded, -DangerGrenade, -UseSuddenness, +ItemToKill, +ItemCanKill, -ReadyToKill, -EnemyWounded, -PlayerOnThePath, -ShouldThrowGrenade, -LowCover, -InSmartCover] => [+ReadyToKill, -InCover, -LookedOut, -PositionHolded, -EnemyDetoured];
        GetReadyToDetour: [-CriticallyWounded, -DangerGrenade, -UseSuddenness, -InSmartCover, +ItemToKill, +ItemCanKill, -ReadyToDetour, -EnemyWounded, -PlayerOnThePath, -LowCover] => [+ReadyToDetour];
        KillEnemy: [-CriticallyWounded, -DangerGrenade, -UseSuddenness, +ReadyToKill, +SeeEnemy, +InCover, -InSmartCover, -Panic, -EnemyWounded, -LowCover, -TooFarToKillEnemy] => [-PureEnemy, -LookedOut, -PositionHolded, -EnemyDetoured];
        TakeCover: [-CriticallyWounded, -DangerGrenade, -UseSuddenness, +ItemToKill, +ItemCanKill, +ReadyToKill, -InCover, -InSmartCover, -EnemyWounded, -PlayerOnThePath] => [+InCover, -LookedOut, -PositionHolded, -EnemyDetoured];
        LookOut: [-CriticallyWounded, -DangerGrenade, -UseSuddenness, +ReadyToKill, +InCover, -InSmartCover, -LookedOut, -SeeEnemy, -EnemyWounded, -PlayerOnThePath, -ShouldThrowGrenade, -TooFarToKillEnemy, -LowCover] => [+LookedOut];
        HoldPosition: [-CriticallyWounded, -DangerGrenade, -UseSuddenness, +ReadyToKill, +InCover, -InSmartCover, +LookedOut, -SeeEnemy, -PositionHolded, -EnemyWounded, -PlayerOnThePath, -ShouldThrowGrenade, -TooFarToKillEnemy, -LowCover] => [-InCover, +PositionHolded];
        DetourEnemy: [-CriticallyWounded, -DangerGrenade, -UseSuddenness, +ReadyToKill, +ReadyToDetour, -InCover, -EnemyDetoured, -SeeEnemy, +LookedOut, +PositionHolded, -Panic, -EnemyWounded, -PlayerOnThePath, -ShouldThrowGrenade, -TooFarToKillEnemy] => [+EnemyDetoured];
        SearchEnemy: [-CriticallyWounded, -DangerGrenade, -UseSuddenness, +ReadyToKill, -SeeEnemy, -InCover, +LookedOut, +PositionHolded, +EnemyDetoured, -Panic, -EnemyWounded, -PlayerOnThePath, -ShouldThrowGrenade, -TooFarToKillEnemy] => [-PureEnemy];
        KillEnemyIfNotVisible: [-CriticallyWounded, -DangerGrenade, -UseSuddenness, +ReadyToKill, +SeeEnemy, -EnemySeeMe, -InSmartCover, -Panic, -EnemyWounded, -TooFarToKillEnemy] => [-PureEnemy];
        KillEnemyIfCriticallyWounded: [-CriticallyWounded, -DangerGrenade, -UseSuddenness, +ReadyToKill, -InSmartCover, +SeeEnemy, +EnemyCriticallyWounded, -Panic, -EnemyWounded, -TooFarToKillEnemy] => [-PureEnemy];
        PostCombatWait: [-CriticallyWounded, -DangerGrenade, -PureEnemy, +Enemy] => [-Enemy];
        HideFromGrenade: [-CriticallyWounded, +DangerGrenade] => [-Enemy, -InCover, -LookedOut, -PositionHolded, -EnemyDetoured];
        SuddenAttack: [-CriticallyWounded, -DangerGrenade, +UseSuddenness, -EnemyWounded, -InSmartCover, +Enemy] => [-Enemy];
        KillEnemyIfPlayerOnThePath: [-CriticallyWounded, -UseSuddenness, -Panic, +PlayerOnThePath, -EnemyWounded, -TooFarToKillEnemy] => [-Enemy, -InCover, -LookedOut, -PositionHolded, -EnemyDetoured];
        KillWoundedEnemy: [-CriticallyWounded, -DangerGrenade, +EnemyWounded, +Enemy] => [-Enemy];
        CriticallyWounded: [+CriticallyWounded, -Panic] => [-CriticallyWounded];
        ThrowGrenade: [-CriticallyWounded, -Panic, -EnemyWounded, -UseSuddenness, -DangerGrenade, +PureEnemy, +ShouldThrowGrenade, -LowCover] => [-ShouldThrowGrenade];
        GetDistance: [-CriticallyWounded, -DangerGrenade, -UseSuddenness, +ReadyToKill, +InCover, -Panic, -EnemyWounded, -ShouldThrowGrenade, -LowCover, +TooFarToKillEnemy] => [-TooFarToKillEnemy];
        LowCover: [-CriticallyWounded, -DangerGrenade, -UseSuddenness, +ItemToKill, +ItemCanKill, -EnemyWounded, -PlayerOnThePath, +InCover, +LowCover] => [-LowCover];
        InSmartCover: [+PureEnemy, -Panic, -CriticallyWounded, -DangerGrenade, -UseSuddenness, +ItemToKill, +ItemCanKill, -EnemyWounded, +InSmartCover] => [-InSmartCover];
    }
    /// Danger
    Danger (Act, Property) {
        DangerUnknownPlanner: [+DangerUnknown] => [-Danger];
        DangerInDirectionPlanner: [+DangerInDirection] => [-Danger];
        DangerGrenadePlanner: [+DangerGrenade] => [-Danger];
        DangerBySoundPlanner: [+DangerBySound] => [-Danger];
    }
    /// Danger from who knows where
    DangerUnknown (Act, Property) {
        DangerUnknownTakeCover: [] => [+CoverActual, +CoverReached];
        DangerUnknownLookAround: [+CoverActual, +CoverReached, -LookedAround] => [+LookedAround];
        DangerUnknownSearchEnemy: [+CoverActual, +CoverReached, +LookedAround] => [-Danger];
    }
    /// Danger from a known direction
    DangerInDirection (Act, Property) {
        DangerInDirectionTakeCover: [-InCover] => [+InCover];
        DangerInDirectionLookOut: [+InCover, -LookedOut] => [+LookedOut];
        DangerInDirectionHoldPosition: [+LookedOut, -PositionHolded] => [+PositionHolded];
        DangerInDirectionDetourEnemy: [+PositionHolded, -EnemyDetoured] => [+EnemyDetoured];
        DangerInDirectionSearchEnemy: [+EnemyDetoured] => [-Danger];
    }
    /// A grenade
    DangerGrenade (Act, Property) {
        DangerGrenadeTakeCover: [] => [+CoverActual, +CoverReached];
        DangerGrenadeWaitForExplosion: [+CoverActual, +CoverReached, -GrenadeExploded] => [+GrenadeExploded];
        DangerGrenadeTakeCoverAfterExplosion: [+GrenadeExploded] => [+CoverActual, +CoverReached];
        DangerGrenadeLookAround: [+GrenadeExploded, +CoverActual, +CoverReached, -LookedAround] => [+LookedAround];
        DangerGrenadeSearch: [+GrenadeExploded, +CoverActual, +CoverReached, +LookedAround] => [-Danger];
    }
    /// A sound
    DangerBySound (Act, Property) {
        DangerUnknownTakeCover: [] => [-Danger];
    }
    /// Anomalies
    Anomaly (Act, Property) {
        GetOutOfAnomaly: [+InsideAnomaly] => [-InsideAnomaly];
        DetectAnomaly: [-InsideAnomaly, +Anomaly] => [-Anomaly];
    }
    /// Getting away from an enemy who is out of reach
    GetDistance (Act, Property) {
        RunToCover: [-InCover] => [+InCover];
        WaitInCover: [+InCover, +TooFarToKillEnemy] => [-TooFarToKillEnemy];
    }
    /// Killing somebody wounded
    KillWounded (Act, Property) {
        ReachWoundedEnemy: [-PausedAfterKill, +Enemy, -WoundedEnemyReached] => [+WoundedEnemyReached];
        AimWoundedEnemy: [-PausedAfterKill, +WoundedEnemyReached, -WoundedEnemyAimed] => [+WoundedEnemyAimed];
        PrepareWoundedEnemy: [-PausedAfterKill, +WoundedEnemyReached, +WoundedEnemyAimed, -WoundedEnemyPrepared] => [+WoundedEnemyPrepared];
        KillWoundedEnemy: [+WoundedEnemyReached, +WoundedEnemyPrepared, +WoundedEnemyAimed] => [-Enemy];
        PauseAfterKill: [+PausedAfterKill] => [-PausedAfterKill];
    }
    /// Fighting behind low cover
    LowCover (Act, Property) {
        GetReadyToKill: [-ReadyToKill] => [+ReadyToKill];
        KillEnemy: [+ReadyToKill, +SeeEnemy] => [-LowCover];
        HoldPosition: [+ReadyToKill, -SeeEnemy] => [-LowCover];
    }
    /// Looking for an enemy
    Search (Act, Property) {
        ReachEnemyLocation: [-EnemyLocationReached] => [+EnemyLocationReached];
        ReachAmbushLocation: [+EnemyLocationReached, -AmbushLocationReached] => [+AmbushLocationReached];
        HoldAmbushLocation: [+AmbushLocationReached] => [-PureEnemy];
    }
    /// Moving in a smart cover
    SmartCover (Act, Property) {
        ChangeLoophole: [+SmartCoverEntered, -LoopholeActual, +ReadyToIdle, +LoopholeCanExitWithAnimation] => [+LoopholeActual, +LoopholeExitable];
        GoToLoophole: [+SmartCoverEntered, -LoopholeActual, +ReadyToIdle, -LoopholeCanExitWithAnimation] => [+LoopholeActual, +LoopholeExitable];
        ExitSmartCover: [+SmartCoverEntered, +LoopholeExitable, -LoopholeCanExitWithAnimation, +ReadyToIdle] => [+SmartCoverActual];
        SmartCoverExit: [+SmartCoverEntered, +ReadyToIdle, +LoopholeExitable, +LoopholeCanExitWithAnimation] => [+SmartCoverActual];
        SmartCoverIdle: [+SmartCoverActual, +SmartCoverEntered, +LoopholeActual, +ReadyToKill, -LoopholeIdle, +ReadyToIdle] => [+LoopholeIdle];
        SmartCoverLookout: [+SmartCoverActual, +SmartCoverEntered, +LoopholeActual, +ReadyToKill, -LookedOut, +ReadyToLookout] => [+LookedOut];
        SmartCoverFire: [+SmartCoverActual, +SmartCoverEntered, +LoopholeActual, +ReadyToKill, -LoopholeFire, +ReadyToFire] => [+LoopholeFire];
        SmartCoverReload: [+SmartCoverActual, +SmartCoverEntered, +LoopholeActual, -ReadyToKill, +ReadyToIdle] => [+ReadyToKill];
        SmartCoverFireNoLookout: [+SmartCoverActual, +SmartCoverEntered, +LoopholeActual, +ReadyToKill, -LoopholeFireNoLookout, +ReadyToFireNoLookout] => [+LoopholeFireNoLookout];
        SmartCoverIdle2Lookout: [+SmartCoverActual, +SmartCoverEntered, +LoopholeActual, +ReadyToIdle, -ReadyToLookout, +ReadyToKill] => [+ReadyToLookout, -ReadyToIdle];
        SmartCoverLookout2Idle: [+SmartCoverEntered, +ReadyToLookout, -ReadyToIdle] => [+ReadyToIdle, -ReadyToLookout];
        SmartCoverIdle2Fire: [+SmartCoverActual, +SmartCoverEntered, +LoopholeActual, +ReadyToIdle, -ReadyToFire, +ReadyToKill] => [+ReadyToFire, -ReadyToIdle];
        SmartCoverFire2Idle: [+SmartCoverEntered, +ReadyToFire, -ReadyToIdle] => [+ReadyToIdle, -ReadyToFire];
        SmartCoverIdle2FireNoLookout: [+SmartCoverActual, +SmartCoverEntered, +LoopholeActual, +ReadyToIdle, -ReadyToFireNoLookout, +ReadyToKill] => [+ReadyToFireNoLookout, -ReadyToIdle];
        SmartCoverFireNoLookout2Idle: [+SmartCoverEntered, +ReadyToFireNoLookout, -ReadyToIdle] => [+ReadyToIdle, -ReadyToFireNoLookout];
    }
    /// What to do in a smart cover
    SmartCoverTarget (Act, Property) {
        LoopholeTargetIdle: [+LoopholeTooMuchTimeFiring] => [-LoopholeTooMuchTimeFiring];
        LoopholeTargetLookout: [+LoopholeCanLookout, -LoopholeUseDefaultBehaviour, -LookedOut, +LoopholeLastHitWasLongAgo, -PlannerHasTarget] => [+PlannerHasTarget];
        LoopholeTargetFire: [+LoopholeCanFireAtEnemy, +LoopholeCanFire, +LookedOut, +LoopholeLastHitWasLongAgo, -LoopholeTooMuchTimeFiring, -PlannerHasTarget] => [+PlannerHasTarget];
        LoopholeTargetFireNoLookout: [+LoopholeCanFireAtEnemy, +LoopholeCanFireNoLookout, -LoopholeLastHitWasLongAgo, -PlannerHasTarget] => [+PlannerHasTarget];
        LoopholeTargetDefaultBehaviour: [+LoopholeUseDefaultBehaviour, -LoopholeTooMuchTimeFiring, -PlannerHasTarget] => [+PlannerHasTarget];
    }
    /// The same without orders
    SmartCoverDefault (Act, Property) {
        LoopholeTargetIdle: [+LoopholeCanStayIdle, +ReadyToIdle, -PlannerHasTarget] => [+PlannerHasTarget];
        LoopholeTargetLookout: [+LoopholeCanLookout, +ReadyToLookout, -PlannerHasTarget] => [+PlannerHasTarget];
    }
    /// What a group does
    Group (GroupAct, GroupProperty) {
        NoOrders: [-Orders, -Item, -Danger, -Enemy] => [+Orders];
        GatherItem: [+Item, -Enemy, -Danger] => [-Item];
        KillEnemy: [+Enemy] => [-Enemy];
        ReactOnDanger: [-Enemy, +Danger] => [-Danger];
    }
    /// What can be done with a weapon in the hands
    Weapon (HandAct, HandProperty) {
        Show: [+Hidden, +ItemID] => [-ItemID, -Hidden];
        Hide: [-Hidden, -ItemID, -Strapped, -Strapped2Idle] => [+ItemID, +Hidden, -Aimed1, -Aimed2];
        Drop: [-Hidden, -Strapped, -Strapped2Idle] => [+Dropped, -Aimed1, -Aimed2];
        Idle: [-Hidden, -Strapped, -Strapped2Idle] => [+Idle, -Aimed1, -Aimed2];
        Strapping: [-Hidden, -Strapped] => [+Strapped2Idle, +Strapped, -Aimed1, -Aimed2];
        Strapping2Idle: [-Hidden, +Strapped, +Strapped2Idle] => [-Strapped2Idle];
        Unstrapping: [-Hidden, +Strapped] => [-Strapped, +Strapped2Idle];
        Unstrapping2Idle: [-Hidden, -Strapped, +Strapped2Idle] => [-Strapped2Idle];
        Strapped: [-Hidden, +Strapped, -Strapped2Idle, -IdleStrap] => [+IdleStrap];
        Aim1: [-Hidden, +Switch1, -Strapped, -Strapped2Idle] => [+Aimed1, +Aiming1, -Aimed2];
        Aim2: [-Hidden, +Switch2, -Strapped, -Strapped2Idle] => [+Aimed2, +Aiming2, -Aimed1];
        QueueWait1: [-Hidden, +Switch1, -QueueWait1, -Strapped, -Strapped2Idle] => [+QueueWait1, -Aimed2];
        QueueWait2: [-Hidden, +Switch1, -QueueWait2, -Strapped, -Strapped2Idle] => [+QueueWait2, -Aimed1];
        Fire1: [-Hidden, +Ready1, -Empty1, +Aimed1, +Switch1, +QueueWait1, -Strapped, -Strapped2Idle] => [+Firing1];
        FireNoReload: [-Hidden, +Switch1, -Strapped, -Strapped2Idle] => [+FiringNoReload1];
        Fire2: [-Hidden, +Ready2, -Empty2, +Aimed2, +Switch2, +QueueWait2, -Strapped, -Strapped2Idle] => [+Firing2];
        Reload1: [-Hidden, -Ready1, +Ammo1, -Strapped, -Strapped2Idle] => [-Empty1, +Ready1, -Aimed1, -Aimed2];
        Reload2: [-Hidden, -Ready2, +Ammo2, -Strapped, -Strapped2Idle] => [-Empty2, +Ready2, -Aimed1, -Aimed2];
        ForceReload1: [-Hidden, -Full1, +Ammo1, -Strapped, -Strapped2Idle] => [-Empty1, +Ready1, +Full1, -Aimed1, -Aimed2];
        ForceReload2: [-Hidden, -Full2, +Ammo2, -Strapped, -Strapped2Idle] => [-Empty2, +Ready2, +Full2, -Aimed1, -Aimed2];
        Switch1: [-Switch1, +Switch2, -Strapped, -Strapped2Idle] => [+Switch1, -Switch2, -Aimed1, -Aimed2];
        Switch2: [+Switch1, -Switch2, -Strapped, -Strapped2Idle] => [-Switch1, +Switch2, -Aimed1, -Aimed2];
        AimingReady1: [-Hidden, +Switch1, +Ready1, -Strapped, -Strapped2Idle] => [+Aimed1, +AimingReady1, -Aimed2];
        AimingReady2: [-Hidden, +Switch2, -Strapped, -Strapped2Idle] => [+Aimed2, +AimingReady2, -Aimed1];
        AimForceFull1: [-Hidden, +Switch1, +Ready1, +Full1, -Strapped, -Strapped2Idle] => [+Aimed1, +AimForceFull1, -Aimed2];
        AimForceFull2: [-Hidden, +Switch2, +Ready2, +Full2, -Strapped, -Strapped2Idle] => [+Aimed2, +AimForceFull2, -Aimed1];
        GetAmmo1: [-Hidden, -Ammo1, -Strapped, -Strapped2Idle] => [+Ammo1];
        GetAmmo2: [-Hidden, -Ammo2, -Strapped, -Strapped2Idle] => [+Ammo2];
    }
    /// What can be done with a grenade in the hands
    Missile (HandAct, HandProperty) {
        Show: [+Hidden, +ItemID] => [-ItemID, -Hidden];
        Hide: [-Hidden, -ItemID] => [+ItemID, +Hidden];
        Drop: [-Hidden] => [+Dropped];
        Idle: [-Hidden] => [+Idle, -ThrowStarted, -Firing1];
        ThrowStart: [-Hidden, -ThrowStarted] => [+ThrowStarted];
        Throw: [-Hidden, +ThrowStarted, -Throw] => [+Throw];
        Threaten: [+Throw, -Firing1] => [+Firing1];
    }
    /// Having nothing in the hands
    Nothing (HandAct, HandProperty) {
        Idle: [+ItemID] => [+Idle];
    }
}

/// All that can be done in a plan.
pub fn operators(plan: Plan) -> &'static [Operator] {
    PLANS[plan as usize]
}

/// The rules for doing `id` in a plan.
pub fn operator(plan: u32, id: u32) -> Option<&'static Operator> {
    PLANS.get(plan as usize)?.iter().find(|o| o.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wounded_stalker_only_does_what_does_not_mind_it() {
        let wounded = Property::CriticallyWounded as u32;
        let minds = |o: &&Operator| !o.needs.contains(&(wounded, false));
        let left: Vec<_> = PLANS[Plan::Combat as usize].iter().filter(minds).map(|o| o.id).collect();
        assert_eq!(left, [Act::RetreatFromEnemy as u32, Act::CriticallyWounded as u32]);
    }

    #[test]
    fn every_act_is_there_once_and_gives_something() {
        for plan in PLANS {
            for (i, o) in plan.iter().enumerate() {
                assert!(!o.gives.is_empty());
                assert!(plan[..i].iter().all(|p| p.id != o.id));
                for list in [o.needs, o.gives] {
                    assert!(list.iter().enumerate().all(|(i, a)| list[..i].iter().all(|b| a.0 != b.0)));
                }
            }
        }
    }

    #[test]
    fn unknown_plans_have_no_rules() {
        assert!(operator(Plan::Death as u32, Act::KillEnemy as u32).is_none());
        assert!(operator(99, 0).is_none());
    }
}

//! What stalkers do when they fight ([`super::stalker_fight`]), are in danger, live their lives and
//! die ([`super::stalker_calm`]), from the `stalker_*_actions.cpp` files. This is what the rules ask
//! and have him do, and what they share.
//!
//! Each thing to do has three stages: it begins, goes on with every update, and ends. When it is
//! done is up to the planners, with the tables in [`super::plans`]. From one stage to the next one
//! number is remembered, the `note`. What each planner is made of is in [`makeup`].

use super::plans::{Act, Property};
use super::voices::Occasion;
use super::{questions, stalker_calm, stalker_fight, Game};
use crate::math::{angle, Vec3, EPS_L};

pub mod makeup;

questions! {
    /// What the rules ask of the game, and what they have the stalker do.
    pub enum Ask {
        // ---- where he goes ----
        /// Goes to the nearest place that he may be at.
        StayNear,
        /// To the cover that was found last.
        GoToCover,
        IsCoverSmart,
        GoIntoSmartCover,
        /// (1 or 0) Where the enemy is remembered. 1: exactly there.
        IsReachable,
        /// Where the enemy is remembered.
        GoToRemembered,
        /// The same, up to the very place.
        GoToRememberedPlace,
        /// As near to it as he may.
        GoNearRemembered,
        /// The same for the middle of the vertex there.
        GoNearVertex,
        DistanceToTarget,
        /// (distance) Is his destination farther away?
        IsFartherThan,

        // ---- how he goes ----
        /// (what he does, body) Scripts may choose another one.
        SetBodyInFight,

        // ---- where he looks ----
        /// How far he can see, 100 if there is nothing in the way.
        LookDistance,

        // ---- what he holds ----
        /// (what, with what) What his hands are to do.
        Goal,
        GoalInBursts,
        HasActive,
        HasBestWeapon,
        /// Is the best weapon in his hands?
        IsBestActive,
        /// Is the weapon of the second slot in his hands?
        IsSlotActive,
        HasSlotItem,
        IsSlotMagazined,
        /// Does the weapon there have ammo?
        CanSlotKill,
        WeaponType,
        WeaponRange,

        // ---- where things are ----
        /// (place + number * 256, x y or z)
        At,

        // ---- what he knows about the enemy ----
        DoesEnemySeeMe,
        IsFireWorthIt,

        // ---- covers ----
        /// (1 or 0) From the enemy that he remembers, or from the danger. Is there one?
        BestCover,
        /// (kind of search, radius) With the limits set before.
        FindCover,
        InvalidateCovers,
        /// (1 or 0) Does the cover count as his own?
        AffectCover,
        /// Tells them about a new cover.
        TellScripts,

        // ---- his group ----
        IsReadyToDetour,
        /// The cover that his group gave him. Is there one?
        GroupCover,
        /// (0 or 1) The group does not go to its cover for some time, after a detour or an unknown danger.
        AvoidCover,
        HasMemberEnemy,
        /// Can he be at the point?
        IsPointFree,
        GoToPoint,

        // ---- wounded enemies ----
        /// Would he hit the enemy, and no friend?
        HasClearShot,
        /// (with what) Without shooting
        FinishWounded,

        // ---- sounds ----
        PlaySound,
        /// (occasion) What fits, if anything does, see [`voices`](super::voices). Did he say something?
        Say,
        StopSounds,
        /// Does he say something, or is he about to?
        IsSaying,
        SetSoundMask,

        // ---- the action and its planner ----
        /// How long the action goes on at least.
        SetInertia,
        /// Is that time over?
        IsOver,
        IsFirstTime,
        /// (below which number) From the engine's numbers
        Random,
        /// The same from the AI's numbers
        Random32,
        /// The same from the action's numbers
        OwnRandom,

        // ---- grenades and bolts ----
        /// u32::MAX for none
        GrenadeId,
        /// The throw is over.
        EndThrow,
        /// (1 where he is, 0 where he is remembered)
        ThrowAtEnemy,
        ThrowAhead,

        // ---- danger ----
        HasActiveWeapon,
        CanStrapActive,
        /// Is the weapon in his hands the best one?
        IsActiveBest,
        IsActiveStrapped,

        // ---- items ----
        /// (which)
        HasItem,
        GoToItem,
        LookAtItem,
        /// Takes it if he stood on it and did not care before.
        TakeIgnoredItem,
        IsStrapped,
        /// What the smart terrain wants him to do, for all that comes after it.
        FindTask,
        IsAtTask,
        GoTowardsTask,
        IsTaskReachable,
        GoToTask,
        GoNearTask,

        // ---- anomalies ----
        IsKnownToALife,
        ZoneCount,
        IsAnomaly,
        IsRadioactive,
        IsAllowed,
        /// (zone) Notes it for [`Ask::KeepOut`].
        Avoid,
        KeepOut,

        // ---- death ----
        Weight,
        Ammo,
        IsTriggerHeld,
        CanDropWeapon,
        DeathTime,
        StartFire,
        ActiveSlot,
        IsSlotFull,
        /// The weapon shoots until it is empty.
        ShootAll,
        FirstSlot,
        LastSlot,
        PutAway,
        Drop,

        // ---- his planners, see [`makeup`] ----
        ReactToGrenades,
        ReactToDeaths,
        ClearPath,
        /// (1 or 0) May the trigger be held down?
        SetTriggerHeld,
        /// Goes on holding the weapon of the second slot if it is in his hands.
        KeepWeapon,

        // ======== Rust answers these: crate::stalkers::himself. C++ does not know them ========
        /// Is his path at its end?
        HasArrived,
        ForceUpdate,
        StopMoving,
        /// (0 to 3, value) Fewest and most shots, shortest and longest pause for [`Ask::GoalInBursts`].
        SetBurst,
        IsEnemyAlive,
        /// (0 to 2, value) Distances and angle for [`Ask::FindCover`].
        SetLimit,
        IsMemberMe,
        /// (longest, shortest) How long the next sound may wait
        SetSoundStart,
        /// (longest, shortest) Pause after it
        SetSoundStop,
        /// (which) Console variables
        Setting,
        IsInSmartCover,
        DoesCheckKill,
        /// Does he check in smart covers whether he would hit?
        SetCheckKill,
        SetFightInCover,
        WatchAmmoAndEnemy,
        WatchEnemy,
        SelectByMask,
        IsAlive,
        IsGone,

        // ---- where he goes ----
        NoDirection,
        NoPosition,
        SetPathType,
        SmoothPath,

        // ---- how he goes ----
        GetBody,
        SetBody,
        SetMove,
        SetMental,

        // ---- where he looks ----
        /// (kind, 1 for the torso too and 2 for along the path)
        Look,
        /// (x y or z, value) For the next one that takes a point.
        SetPoint,
        LookAtPoint,
        /// (1 or 0 to shoot)
        LookAtEnemy,
        LookAtLastEnemy,
        ClearLooks,
        /// Does his body look where it should?
        HasTurned,
        HeadYaw,
        HeadPitch,
        /// Does his head look where it should?
        IsHeadStill,

        // ---- what he holds ----
        /// (kind of weapon, 1 or 2) From where on it is medium and far.
        BurstDistance,
        /// (kind of weapon * 3 + range, 0 to 3)
        BurstLimit,
        /// (0 for the number of shots, 1 for the pause)
        BurstScale,

        // ---- what he knows about the enemy ----
        HasEnemy,
        /// Looks up what he remembers of the enemy, for all that comes after it. Is it there?
        IsRemembered,
        RememberedSince,
        IsVisible,
        /// Can he see the last enemy?
        IsLastVisible,
        LastSeen,
        HasHit,
        HitTime,
        ForgetEnemy,
        /// May he turn to another enemy?
        MayChangeEnemy,
        SetMayChangeEnemy,

        // ---- covers ----
        ForgetCover,

        // ---- his group ----
        CanDetour,
        IsDetouring,
        SetDetour,
        LeaveGroupCover,
        MemberCount,

        // ---- wounded enemies ----
        IsWoundedDone,
        /// Nobody else has to take care of him.
        SetWoundedDone,
        /// Who takes care of him, 65535 for nobody.
        WoundedBy,
        MyId,

        // ---- the action and its planner ----
        Property,
        SetProperty,
        /// (property, 1 or 0) Of the planner of the fight, one above.
        SetFightProperty,
        Now,

        // ---- danger ----
        HasDanger,
        /// Like [`Ask::IsRemembered`], for who is dangerous. No if nobody knows who it is.
        IsSourceRemembered,
        /// Who is dangerous is not worth a thought any more.
        ForgetDanger,

        // ---- anomalies ----
        /// Since when he looks for anomalies.
        DetectSince,
        SetDetectSince,
        /// Until when he does not mind them.
        IgnoreUntil,

        // ---- his planners, see [`makeup`] ----
        /// Until when he does not mind dangers that are older.
        SetDangerTime,
        /// Does somebody of his squad fight already?
        IsSquadFighting,
        /// He counts as one who fights from now on, or no longer.
        JoinFight,
        LeaveFight,
    }
}

/// What he does. Some actions do the same.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Deed {
    Fight, GetItemToKill, MakeItemKilling, Retreat, GetReadyToKill, GetReadyToDetour, KillEnemy,
    TakeCover, LookOut, HoldPosition, Detour, WaitAfterFight, HideFromGrenade, SuddenAttack,
    KillPlayerInTheWay, CriticalHit, ThrowGrenade, FightFromSmartCover, RunToCover, WaitInCover,
    LowCoverReady, LowCoverKill, LowCoverHold, ReachWounded, AimWounded, PrepareWounded, KillWounded,
    PauseAfterKill, ReachEnemyPlace, ReachAmbush, HoldAmbush, StandStill, GrenadeTakeCover, GrenadeWait,
    GrenadeTakeCoverAfter, GrenadeLookAround, DirectionTakeCover, DirectionLookOut, DirectionHold,
    DirectionDetour, DirectionSearch, UnknownTakeCover, UnknownLookAround, UnknownSearch, LiveOn,
    GatherItems, SolvePuzzle, SmartTerrain, LeaveAnomaly, DetectAnomaly, Die,
    /// Dead already, nothing is left to do.
    LieStill,
}

/// When
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Begin, Go, End,
}

/// What [`Ask::At`] is about
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Own, Enemy, Known, Remembered, Danger, Cover, Member, MemberDirection,
}

/// With what the hands do something
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Held {
    Nothing, Active, Best, Slot, Bolt, Grenade,
}

/// Weapons that shoot alike
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BurstKind {
    Pistol, Shotgun, Sniper, MachineGun, Auto,
}

/// Console variables
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Setting {
    RunToCover, CloseDistance, LookOutTime, HoldTime, HoldRandomTime, SmartCoverTime, AimAngle,
    KeepWeapons,
}

/// How a cover is looked for
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Search {
    Far, Close, CloseSafely, CloseToDanger, BestFromDanger, Angle, AngleToDanger, Ambush, AmbushDanger,
}

/// `xr_rs_stalker::Item`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    ToKill, Ammo, BestToKill, Seen,
}

/// `MonsterSpace::EBodyState`
pub const CROUCH: u32 = 0;
pub const STAND: u32 = 1;

/// `MonsterSpace::EMovementType`
pub const WALK: u32 = 0;
pub const RUN: u32 = 1;
pub const STAY: u32 = 2;

/// `MonsterSpace::EMentalState`
pub const DANGER: u32 = 0;
pub const FREE: u32 = 1;
pub const PANIC: u32 = 2;

/// `MonsterSpace::EObjectAction`: what the hands do
pub mod hands {
    pub const FIRE: u32 = 6;
    pub const IDLE: u32 = 9;
    pub const STRAPPED: u32 = 10;
    pub const AIM_READY: u32 = 12;
    pub const AIM_FORCE_FULL: u32 = 14;
}

/// `SightManager::ESightType`
pub mod looks {
    pub const AHEAD: u32 = 0;
    pub const PATH: u32 = 1;
    pub const COVER: u32 = 5;
    pub const OVER_COVER: u32 = 8;
}

/// `MovementManager::EPathType`
pub mod paths {
    pub const GAME: u32 = 0;
    pub const LEVEL: u32 = 1;
}

/// `StalkerSpace::EStalkerSounds`
pub mod sounds {
    pub const INJURING: u32 = 2;
    pub const HUMMING: u32 = 3;
    pub const KILL_WOUNDED: u32 = 23;
    pub const THROW: u32 = 26;

    /// `StalkerSpace::EStalkerSoundMasks`
    pub const NO_HUMMING: u32 = 1 << 29;
    /// `eStalkerSoundMaskKillWounded`
    pub const ONLY_TO_WOUNDED: u32 = 1 << 12 | 1 << 28 | 1 << 30 | 1 << 31;
}

/// `eWorldPropertyInCover` and so on, false when a fight begins
pub const FIGHT: [Property; 4] =
    [Property::InCover, Property::LookedOut, Property::PositionHolded, Property::EnemyDetoured];

/// All of one stage of an action. Everything that is done in a fight or in danger begins and ends as [`Deed::Fight`]
/// does, which smart covers use alone.
pub fn act(deed: Deed, stage: Stage, note: &mut u32, game: Game<Ask>) {
    use Deed::*;
    let is_calm = matches!(
        deed,
        LiveOn | GatherItems | SolvePuzzle | SmartTerrain | LeaveAnomaly | DetectAnomaly | Die | LieStill
    );
    if !is_calm && deed != Fight && stage != Stage::Go {
        act_alone(Fight, stage, note, game);
    }
    act_alone(deed, stage, note, game);
}

fn act_alone(deed: Deed, stage: Stage, note: &mut u32, game: Game<Ask>) {
    use Deed::*;
    match deed {
        StandStill | GrenadeTakeCover | GrenadeWait | GrenadeTakeCoverAfter | GrenadeLookAround
        | DirectionTakeCover | DirectionLookOut | DirectionHold | DirectionDetour | DirectionSearch
        | UnknownTakeCover | UnknownLookAround | UnknownSearch | LiveOn | GatherItems | SolvePuzzle | SmartTerrain
        | LeaveAnomaly | DetectAnomaly | Die | LieStill => stalker_calm::act(deed, stage, note, game),
        _ => stalker_fight::act(deed, stage, note, game),
    }
}

/// What the rules share
impl Game<'_, Ask> {
    pub(super) fn has(self, property: Property) -> bool {
        self.of(Ask::Property, property as u32)
    }

    pub(super) fn set(self, property: Property, value: bool) {
        self.act_on(Ask::SetProperty, property as u32, value as u32);
    }

    pub(super) fn set_all(self, properties: &[Property], value: bool) {
        properties.iter().for_each(|property| self.set(*property, value));
    }

    pub(super) fn set_fight(self, property: Property, value: bool) {
        self.act_on(Ask::SetFightProperty, property as u32, value as u32);
    }

    pub(super) fn do_it(self, what: Ask) {
        self.act(what, 0);
    }

    pub(super) fn body(self, body: u32) {
        self.act(Ask::SetBody, body);
    }

    pub(super) fn walk(self, how: u32) {
        self.act(Ask::SetMove, how);
    }

    pub(super) fn mental(self, state: u32) {
        self.act(Ask::SetMental, state);
    }

    pub(super) fn body_in_fight(self, act: Act, body: u32) {
        self.act_on(Ask::SetBodyInFight, act as u32, body);
    }

    /// Crouching, if that is how he looks out of his cover.
    pub(super) fn look_out_body(self) -> u32 {
        if self.has(Property::UseCrouchToLookOut) { CROUCH } else { STAND }
    }

    /// Begins to go somewhere.
    pub(super) fn begin_path(self, kind: u32) {
        self.do_it(Ask::NoDirection);
        self.act(Ask::SetPathType, kind);
        self.do_it(Ask::SmoothPath);
    }

    pub(super) fn go_to_cover_or_stay(self, has_cover: bool) {
        self.do_it(if has_cover { Ask::GoToCover } else { Ask::StayNear });
    }

    pub(super) fn set_up_cover(self) {
        self.do_it(if self.is(Ask::IsCoverSmart) { Ask::GoIntoSmartCover } else { Ask::GoToCover });
    }

    pub(super) fn at(self, place: Place) -> Vec3 {
        self.at_number(place, 0)
    }

    pub(super) fn at_number(self, place: Place, number: u32) -> Vec3 {
        let [x, y, z] = [0, 1, 2].map(|i| self.float_of(Ask::At, place as u32 | number << 8, i));
        Vec3::new(x, y, z)
    }

    pub(super) fn distance(self, from: Place, to: Place) -> f32 {
        self.at(from).distance_to(self.at(to))
    }

    pub(super) fn is_at_cover(self, near_enough: f32) -> bool {
        self.at(Place::Cover).similar(self.at(Place::Own), near_enough)
    }

    pub(super) fn setting(self, which: Setting) -> u32 {
        self.number_of(Ask::Setting, which as u32)
    }

    pub(super) fn is_target_close(self) -> bool {
        self.float(Ask::DistanceToTarget) <= f32::from_bits(self.setting(Setting::CloseDistance))
    }

    pub(super) fn look(self, kind: u32) {
        self.act_on(Ask::Look, kind, 0);
    }

    pub(super) fn look_with_torso(self, kind: u32, along_the_path: bool) {
        self.act_on(Ask::Look, kind, 1 | (along_the_path as u32) << 1);
    }

    pub(super) fn set_point(self, point: Vec3) {
        for (i, value) in [point.x, point.y, point.z].into_iter().enumerate() {
            self.act_on(Ask::SetPoint, i as u32, value.to_bits());
        }
    }

    pub(super) fn look_at(self, point: Vec3) {
        self.set_point(point);
        self.do_it(Ask::LookAtPoint);
    }

    pub(super) fn look_at_enemy(self, to_shoot: bool) {
        self.act(Ask::LookAtEnemy, to_shoot as u32);
    }

    /// Nobody stares at the floor or the ceiling because the enemy was there some time ago.
    pub(super) fn look_at_remembered(self) {
        let last_seen = self.number(Ask::LastSeen);
        let now = self.number(Ask::Now);
        let enemy = self.at(Place::Remembered);
        let own = self.at(Place::Own);
        if now >= last_seen.wrapping_add(3000) && (own.y - enemy.y).abs() > 3.5 {
            self.look_at(Vec3::new(enemy.x, own.y + 1.0, enemy.z));
        } else {
            self.look_at(enemy);
        }
    }

    pub(super) fn goal(self, action: u32, held: Held) {
        self.act_on(Ask::Goal, action, held as u32);
    }

    pub(super) fn goal_in_bursts(self, action: u32, held: Held, burst: [u32; 4]) {
        for (i, limit) in burst.into_iter().enumerate() {
            self.act_on(Ask::SetBurst, i as u32, limit);
        }
        self.act_on(Ask::GoalInBursts, action, held as u32);
    }

    /// How long and how often he shoots with his best weapon that far.
    pub(super) fn bursts(self, distance: f32) -> [u32; 4] {
        let weapon = if self.is(Ask::HasBestWeapon) { self.number(Ask::WeaponType) } else { 6 };
        let kind = match weapon {
            5 => BurstKind::Pistol,
            9 => BurstKind::Shotgun,
            11 | 12 => BurstKind::Sniper,
            6..=8 | 10 => BurstKind::MachineGun,
            _ => BurstKind::Auto,
        } as u32;
        let is_beyond = |range| distance > self.float_of(Ask::BurstDistance, kind, range);
        let range = if is_beyond(2) { 2 } else { is_beyond(1) as u32 };
        let limits = [0, 1, 2, 3].map(|i| self.ask(Ask::BurstLimit, kind * 3 + range, i));
        let [size, pause] = [0, 1].map(|i| self.float_of(Ask::BurstScale, i, 0));
        if size == 1.0 && pause == 1.0 {
            return limits;
        }
        let scale = |limit: u32, by: f32| (limit as f32 * by + 0.5) as i64 as u32;
        let fewest = scale(limits[0], size).max(1);
        let shortest = scale(limits[2], pause);
        [fewest, scale(limits[1], size).max(fewest), shortest, scale(limits[3], pause).max(shortest)]
    }

    /// Bursts with the best weapon
    pub(super) fn best_in_bursts(self, action: u32, distance: f32) {
        self.goal_in_bursts(action, Held::Best, self.bursts(distance));
    }

    pub(super) fn aim_ready(self) {
        self.best_in_bursts(hands::AIM_READY, self.distance(Place::Known, Place::Own));
    }

    pub(super) fn aim_ready_force_full(self) {
        self.best_in_bursts(hands::AIM_FORCE_FULL, self.distance(Place::Known, Place::Own));
    }

    /// He shoots only if he looks that way.
    pub(super) fn fire(self) {
        let enemy = self.at(Place::Known);
        let own = self.at(Place::Own);
        let (yaw, _) = enemy.sub(own).hp();
        let difference = angle::difference(-yaw, self.float(Ask::HeadYaw));
        if difference > f32::from_bits(self.setting(Setting::AimAngle)) {
            self.aim_ready();
        } else {
            self.best_in_bursts(hands::FIRE, enemy.distance_to(own));
        }
    }

    pub(super) fn sound(self, kind: u32) {
        self.sound_within(kind, [0, 0], [0, 0]);
    }

    /// Has him say what fits. `stop`: the longest and shortest pause after it, if it is not always the same.
    pub(super) fn say(self, occasion: Occasion, stop: [u32; 2]) -> bool {
        self.act_on(Ask::SetSoundStart, 0, 0);
        self.act_on(Ask::SetSoundStop, stop[0], stop[1]);
        self.of(Ask::Say, occasion as u32)
    }

    /// `start`: how long the sound may wait, `stop`: the pause after it, longest and shortest.
    pub(super) fn sound_within(self, kind: u32, start: [u32; 2], stop: [u32; 2]) {
        self.act_on(Ask::SetSoundStart, start[0], start[1]);
        self.act_on(Ask::SetSoundStop, stop[0], stop[1]);
        self.act(Ask::PlaySound, kind);
    }

    /// `limits`: least and largest distance to the enemy, and an angle, whatever the search needs.
    pub(super) fn set_limits(self, limits: [f32; 3]) {
        for (i, limit) in limits.into_iter().enumerate() {
            self.act_on(Ask::SetLimit, i as u32, limit.to_bits());
        }
    }

    pub(super) fn find_cover(self, search: Search, radius: f32) -> bool {
        self.about(Ask::FindCover, search as u32, radius.to_bits())
    }

    /// Farther away only if there is none near.
    pub(super) fn search_cover(self, search: Search, near: f32, far: f32) -> bool {
        self.find_cover(search, near) || self.find_cover(search, far)
    }

    pub(super) fn has_item(self, item: Item) -> bool {
        self.of(Ask::HasItem, item as u32)
    }

    /// He is silent, or says what he wants again.
    pub(super) fn end_silence(self) {
        if self.is(Ask::IsAlive) {
            self.act(Ask::SetSoundMask, 0);
        }
    }

    /// [`Vec3::similar`] in the engine, if nothing else is said
    pub(super) const SAME: f32 = EPS_L;
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::cell::RefCell;

    /// What a stage has asked and done, with `numbers` for answers. Everything else is 0.
    pub fn log(numbers: &[(Ask, u32)], deed: Deed, stage: Stage, note: &mut u32) -> Vec<(Ask, u32, u32)> {
        let log = RefCell::new(vec![]);
        let game = |what: Ask, a: u32, b: u32| {
            log.borrow_mut().push((what, a, b));
            numbers.iter().find(|n| n.0 == what).map_or(0, |n| n.1)
        };
        act(deed, stage, note, Game(&game));
        log.into_inner()
    }

    #[test]
    fn everything_ends_without_answers() {
        for deed in 0..=Deed::LieStill as u32 {
            for stage in 0..3 {
                let (deed, stage) = unsafe { (std::mem::transmute(deed), std::mem::transmute(stage)) };
                assert!(log(&[], deed, stage, &mut 0).len() < 100);
            }
        }
    }

    #[test]
    fn bursts_are_scaled_but_never_silent() {
        let bursts = |size: f32, pause: f32| {
            let game = move |what: Ask, a: u32, b: u32| match what {
                Ask::BurstLimit => [1, 6, 300, 500][b as usize] + (a == 14) as u32,
                Ask::HasBestWeapon => 1,
                Ask::BurstScale => if a == 0 { size } else { pause }.to_bits(),
                _ => 0,
            };
            Game(&game).bursts(10.0)
        };
        assert_eq!(bursts(1.0, 1.0), [2, 7, 301, 501]);
        assert_eq!(bursts(0.1, 1.0), [1, 1, 301, 501]);
        assert_eq!(bursts(2.0, 0.5), [4, 14, 151, 251]);
    }
}

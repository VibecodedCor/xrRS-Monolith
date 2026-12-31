//! How stalkers use smart covers, from `stalker_movement_manager_smart_cover*.cpp`, `stalker_movement_params.cpp`,
//! `smart_cover_animation_selector.cpp`, `smart_cover_object.cpp`, `smart_cover_loophole_planner_actions.cpp` and
//! `smart_cover_planner_target_provider.cpp`: how they walk to an entrance and between loopholes, where they look and
//! which animation plays. Also the steps of `smart_cover_planner_actions.cpp`.
//!
//! What covers are made of is in [`crate::stalkers::smart_covers`], the way from one loophole to the next in
//! [`crate::stalkers::routes`].

use super::{questions, Game};
use crate::math::scalar::{clamp, max, min};
use crate::math::{Matrix, Plane, Random, Vec3};

questions! {
    /// What these rules ask of the game. "Here" is where the stalker is, "there" where he wants to
    /// be. Numbers with a fraction are given and answered as their bits.
    pub enum Ask {
        // ---- the route ----
        RouteLength,
        IsInCover,
        IsCoverWanted,
        /// Is the cover here the one that is wanted?
        IsCoverThere,
        /// Does the next step lead out of the cover?
        IsExitNext,
        /// Is he at the loophole where he wants to be?
        IsAtLoophole,

        // ---- walking ----
        /// Walks on as without smart covers.
        WalkOn,
        EnterCover,
        /// Does he walk between loopholes, without an animation?
        IsBetween,
        WalkBetween,
        /// Fires at what he is told to.
        TakeTarget,
        ChooseAction,
        /// Can he stand where the entrance is?
        IsFree,
        /// Goes to a place nearby instead.
        GoNear,
        GoToEntrance,
        IsRouteWalkable,
        IsPathReady,
        /// How far it is to the end of the path.
        DistanceLeft,
        LookAlongEntrance,
        /// Walks on with what was set.
        Follow,
        HasArrived,
        LooksThere,
        CanFire,
        HasRifle,
        AreHandsReady,
        TakeWeapon,
        FaceEntrance,
        IsAnimated,
        /// Is inside from now on.
        BeInside,
        PlayEntrance,
        PrepareWalk,
        LookAtLoophole,
        LookAlongPath,
        GoOn,
        /// Has the next action begin.
        FinishWalk,
        StopWalk,
        /// Runs from the next plan on, or on this way between loopholes.
        Run,
        RunBetween,
        SetNextPlace,

        // ---- enemies ----
        /// A place to fire at was given.
        HasPlace,
        /// The same for something to fire at.
        HasThing,
        HasEnemy,
        HasScript,
        ScriptWantsDefault,

        // ---- looking and firing. ([`Target`]) is what it is about ----
        /// ([`Target`]) Can it be seen from the loophole?
        IsTargetInView,
        SeesEnemy,
        /// ([`Target`], [`Look`])
        LookAt,
        UpdateSight,
        TurnNow,
        HasLoopholeThere,
        ChecksForKill,
        MakesFireSense,
        IsTimeUp,
        IsReadyToKill,
        /// (yes or no) Is there a weapon to kill with? Yes, here and below: about the best weapon that he has.
        HasWeapon,
        AmmoLeft,
        MagazineSize,

        // ---- the animations ----
        SetEnded,
        IsPlanned,
        EndAction,
        /// (time) Until where the marks of the animation were looked at.
        SetTime,
        Time,
        UpdatePlan,
        TellNoMark,
        TellMark,
        IsActionAnimated,
        SelectAnimation,
        IsFirst,
        SetNotFirst,
        IsPlaying,
        PlayingTime,
        MarkCount,
        /// (from, to) Is there a mark of the third kind in between?
        IsMarkBetween,
        IsReloading,
        IsWeaponReloading,
        ReloadTimeLeft,

        // ---- the steps between loopholes ----
        /// Does the next step lead out?
        IsLeaving,
        /// Does the next step have an animation?
        HasStepAnimation,
        CloseEyes,
        /// Looks around freely again.
        FreeSight,
        StartBetween,
        NextLoophole,

        // ---- what he does there ([`crate::stalkers::cover_plans`]). "Name" is an animation ----
        /// What all actions begin and end with: no animations of scripts, and he does not hum.
        BeginAct,
        EndAct,
        /// Does he decide himself what to do, because of the fight that he is in?
        FightsHere,
        SeesEnemyFromHere,
        EnemyCount,
        OpenEyes,
        /// Looks where the animation turns him.
        LookAlongAnimation,
        /// (name, which end of it, [`Aim`](crate::stalkers::cover_plans::Aim)) Where the animation leaves weapon or head.
        AimBones,
        AimNoBones,
        /// (yes or no) Bones begin or stop to turn to what he looks at.
        BlendBones,
        FreeBones,
        AimToReload,
        /// Fires the whole magazine.
        Shoot,
        CanFireHere,
        HoldFire,
        StopBetween,
        /// (yes or no) Wants to know of hits.
        ListenToHits,
        HeadSpeed,
        SetHeadSpeed,
        UpdateAnimations,
        /// The function of a script that may choose for him.
        CallScript,
        /// (number, [`News`](crate::stalkers::plans::News)) From the planners.
        Tell,
        /// ([`Act`](super::plans::Act), yes or no) For the log: he goes on with it, or begins.
        LogAct,
    }
}

/// `CRandom::randI(count)`, as the place in a list.
fn draw(random: &mut Random, count: u32) -> u32 {
    random.rand_i_max(count as i32) as u32
}

/// `stalker_movement_manager_smart_cover::update`
pub fn update(game: Game<Ask>) {
    if !game.is(Ask::IsInCover) {
        game.act(if game.is(Ask::IsCoverWanted) { Ask::EnterCover } else { Ask::WalkOn }, 0);
        return;
    }
    if game.is(Ask::IsBetween) {
        game.act(Ask::WalkBetween, 0);
    }
    if !game.is(Ask::IsInCover) {
        game.act(Ask::WalkOn, 0);
        return;
    }
    if game.is(Ask::IsCoverWanted) && game.is(Ask::IsAtLoophole) {
        game.act(Ask::TakeTarget, 0);
    }
    game.act(Ask::ChooseAction, 0);
}

/// `target_approached`
pub fn is_close(limit: f32, game: Game<Ask>) -> bool {
    game.is(Ask::IsRouteWalkable) && game.is(Ask::IsPathReady) && game.float(Ask::DistanceLeft) < limit
}

/// `reach_enter_location`: walks to the entrance, looks the right way, takes a rifle and goes in.
/// `near` is how close he has to be to look along it.
pub fn reach_entrance(near: f32, game: Game<Ask>) {
    if !game.is(Ask::IsFree) {
        game.act(Ask::GoNear, 0);
    }
    game.act(Ask::GoToEntrance, 0);
    if is_close(near, game) {
        game.act(Ask::LookAlongEntrance, 0);
    }
    game.act(Ask::Follow, 0);
    if !game.is(Ask::HasArrived) || !game.is(Ask::LooksThere) {
        return;
    }
    if game.is(Ask::CanFire) && !game.is(Ask::HasRifle) {
        if game.is(Ask::AreHandsReady) {
            game.act(Ask::TakeWeapon, 0);
        }
        return;
    }
    game.act(Ask::FaceEntrance, 0);
    game.act(if game.is(Ask::IsAnimated) { Ask::PlayEntrance } else { Ask::BeInside }, 0);
}

/// `non_animated_change_loophole`: walks from one loophole to the next.
pub fn walk_between(near: f32, game: Game<Ask>) {
    game.act(Ask::PrepareWalk, 0);
    if !game.is(Ask::IsBetween) {
        return;
    }
    game.act(Ask::Follow, 0);
    if !game.is(Ask::IsLeaving) {
        game.act(if is_close(near, game) { Ask::LookAtLoophole } else { Ask::LookAlongPath }, 0);
    }
    if !game.is(Ask::HasArrived) || !game.is(Ask::LooksThere) {
        return;
    }
    game.act(Ask::GoOn, 0);
    if game.is(Ask::IsInCover) {
        game.act(Ask::FinishWalk, 0);
    }
}

/// `setup_movement_params`
pub fn prepare_walk(game: Game<Ask>) {
    if game.number(Ask::RouteLength) == 1 {
        game.act(Ask::StopWalk, 0);
        return;
    }
    game.act(Ask::RunBetween, 0);
    if !game.is(Ask::IsExitNext) {
        game.act(Ask::SetNextPlace, 0);
    }
}

/// What a stalker in a smart cover looks and fires at.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Nothing,
    /// A place that a script gave him.
    Place,
    /// Something that a script gave him.
    Thing,
    /// The same, where he remembers it.
    RememberedThing,
    Enemy,
}

/// `is_position_in_range` and `in_min_acceptable_range`: how far a position is from the loophole.
pub fn distance(cover: &Matrix, loophole: Vec3, position: Vec3) -> f32 {
    cover.transform_tiny(loophole).distance_to(position)
}

/// `default_behaviour`: does the stalker decide himself what to do at the loophole?
pub fn is_default(game: Game<Ask>) -> bool {
    if game.is(Ask::HasScript) {
        game.is(Ask::ScriptWantsDefault)
    } else {
        game.is(Ask::HasThing) || game.is(Ask::HasPlace)
    }
}

/// `nearest_loophole_direction`: the edge of the view that is the closest to a position outside of it.
pub fn edge_of_view(cover: &Matrix, loophole: Vec3, direction: Vec3, view: f32, position: Vec3) -> Vec3 {
    let (h, p) = cover.transform_dir(direction).normalize().hp();
    let half = 0.5 * view;
    let left = Vec3::from_hp(h - half, p);
    let right = Vec3::from_hp(h + half, p);
    let to = position.sub(cover.transform_tiny(loophole)).normalize();
    if left.dot(to) > right.dot(to) {
        left
    } else {
        right
    }
}

impl From<u32> for Target {
    fn from(number: u32) -> Self {
        [Self::Nothing, Self::Place, Self::Thing, Self::RememberedThing, Self::Enemy].into_iter().nth(number as usize).unwrap_or(Self::Nothing)
    }
}

/// How to look at something.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Straight,
    /// As far to its side as the loophole allows.
    Aside,
    /// Where it is remembered.
    Remembered,
}

impl From<u32> for Look {
    fn from(number: u32) -> Self {
        [Self::Straight, Self::Aside, Self::Remembered].into_iter().nth(number as usize).unwrap_or(Self::Straight)
    }
}

/// `setup_sight`: `now` is whether the stalker has to look there at once.
pub fn look(now: bool, game: Game<Ask>) {
    let at = |target: Target, look: Look| game.act_on(Ask::LookAt, target as u32, look as u32);
    let update = || {
        game.act(Ask::UpdateSight, 0);
        if now {
            game.act(Ask::TurnNow, 0);
        }
    };
    let is_in_view = |target: Target| game.of(Ask::IsTargetInView, target as u32);
    if game.is(Ask::HasPlace) {
        if is_in_view(Target::Place) {
            at(Target::Place, Look::Straight);
            update();
        } else {
            at(Target::Place, Look::Aside);
        }
    } else if game.is(Ask::HasThing) {
        at(Target::Thing, if is_in_view(Target::Thing) { Look::Straight } else { Look::Aside });
        update();
    } else if !game.is(Ask::HasEnemy) {
        at(Target::Nothing, Look::Straight);
        update();
        if now && game.is(Ask::IsCoverThere) {
            // Nothing comes of it, but asking may choose the loophole
            game.is(Ask::HasLoopholeThere);
        }
    } else {
        at(
            Target::Enemy,
            if !is_in_view(Target::Enemy) {
                Look::Aside
            } else if game.is(Ask::SeesEnemy) {
                Look::Straight
            } else {
                Look::Remembered
            },
        );
        update();
    }
}

/// `loophole_fire::execute`: does he shoot now? Once he does not, he waits until the animation ends.
pub fn is_shooting(is_firing: bool, game: Game<Ask>) -> bool {
    game.is(Ask::LooksThere) && is_firing && (!game.is(Ask::ChecksForKill) || game.is(Ask::MakesFireSense))
}

/// Which of the animations that do the same.
pub fn choose_any(count: u32, random: &mut Random) -> u32 {
    draw(random, count)
}

/// `default_idle_interval` and `default_lookout_interval`, from seconds to milliseconds.
pub fn interval(least: f32, most: f32, random: &mut Random) -> u32 {
    (1000.0 * random.rand_f_range(least, most)) as i64 as u32
}

/// `target_fire::initialize`: for how long he fires before he hides. 0 is as long as he wants.
pub fn fire_time(enemies: u32, random: &mut Random) -> u32 {
    if enemies > 1 {
        6000 + draw(random, 3000)
    } else {
        0
    }
}

/// `target_fire::execute`: has he fired for too long? `time` is from [`fire_time`].
pub fn has_fired_enough(time: u32, game: Game<Ask>) -> bool {
    if time == 0 || !game.is(Ask::IsTimeUp) {
        return false;
    }
    // He goes on until the magazine is nearly empty and has to be changed
    !(game.is(Ask::IsReadyToKill)
        && game.is(Ask::HasWeapon)
        && game.number(Ask::AmmoLeft) as i32 <= game.number(Ask::MagazineSize) as i32 / 6)
}

/// `animation_selector::select_animation`, when one has ended: the action goes on or another one
/// begins. Returns whether that has an animation of its own.
pub fn next_animation(game: Game<Ask>) -> bool {
    if game.is(Ask::IsPlanned) {
        game.act(Ask::EndAction, 0);
        game.act(Ask::SetEnded, 0);
        game.act(Ask::SetTime, 0f32.to_bits());
        if !game.is(Ask::IsPlanned) {
            return false;
        }
    }
    game.act(Ask::UpdatePlan, 0);
    if !game.is(Ask::IsPlanned) {
        return false;
    }
    game.act(Ask::TellNoMark, 0);
    if !game.is(Ask::IsActionAnimated) {
        return false;
    }
    game.act(Ask::SelectAnimation, 0);
    true
}

/// The same while one plays: the marks in it say when to fire. The first two kinds are footsteps.
pub fn follow_marks(game: Game<Ask>) {
    if game.is(Ask::IsFirst) {
        game.act(Ask::SetNotFirst, 0);
        game.act(Ask::SetTime, 0f32.to_bits());
        game.act(Ask::TellNoMark, 0);
        return;
    }
    if !game.is(Ask::IsPlaying) {
        game.act(Ask::SetTime, 0f32.to_bits());
        game.act(Ask::TellNoMark, 0);
        return;
    }
    if game.number(Ask::MarkCount) < 3 {
        game.act(Ask::TellNoMark, 0);
        return;
    }
    let before = game.float(Ask::Time);
    let time = game.float(Ask::PlayingTime) + 0.1;
    game.act(Ask::SetTime, time.to_bits());
    // The time of an animation can go back to 0
    let before = clamp(before, 0.0, time);
    let is_mark = game.about(Ask::IsMarkBetween, before.to_bits(), time.to_bits());
    game.act(if is_mark { Ask::TellMark } else { Ask::TellNoMark }, 0);
}

/// `modify_animation`: how fast the animation plays. When he reloads, it ends together with the one
/// of the weapon. `left` is how much is left of it.
pub fn animation_speed(speed: f32, left: f32, game: Game<Ask>) -> f32 {
    if !game.is(Ask::IsReloading) || !game.is(Ask::IsWeaponReloading) {
        return speed;
    }
    let weapon = game.float(Ask::ReloadTimeLeft);
    if weapon <= 0.0 {
        return speed;
    }
    min(speed, max(left, 0.0) / (weapon + 0.1))
}

/// `CCF_Shape::shape_def`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Shape {
    pub kind: u32,
    /// The center and the radius of a ball, or the box and its inverse.
    pub data: [f32; 32],
}

/// `smart_cover::object::inside`, with all its oddities: the center of a ball is not brought into the
/// world, and one side of a box is enough.
pub fn is_inside(cover: &Matrix, shapes: &[Shape], position: Vec3) -> bool {
    shapes.iter().any(|shape| {
        let d = &shape.data;
        if shape.kind == 0 {
            return Vec3::new(d[0], d[1], d[2]).distance_to(position) <= d[3];
        }
        // SAFETY: a matrix is 16 floats
        let form = cover.mul_43(unsafe { &*d.as_ptr().cast::<Matrix>() });
        let corners = [(-0.5, -0.5, -0.5), (-0.5, -0.5, 0.5), (-0.5, 0.5, 0.5), (-0.5, 0.5, -0.5), (0.5, 0.5, 0.5), (0.5, 0.5, -0.5), (0.5, -0.5, 0.5)]
            .map(|(x, y, z)| form.transform_tiny(Vec3::new(x, y, z)));
        [(0, 3, 5), (1, 2, 3), (6, 5, 4), (4, 2, 1), (3, 2, 4), (1, 0, 6)]
            .iter()
            .any(|&(a, b, c)| Plane::from_points(corners[a], corners[b], corners[c]).classify(position) <= 0.0)
    })
}

/// `non_animated_change_loophole::initialize`: he runs to the next loophole.
pub fn begin_run(game: Game<Ask>) {
    game.act(Ask::CloseEyes, 0);
    game.act(Ask::FreeSight, 0);
    game.act(Ask::Run, 0);
    game.act(Ask::StartBetween, 0);
}

/// `exit::initialize`
pub fn begin_exit(game: Game<Ask>) {
    if game.is(Ask::HasStepAnimation) {
        game.act(Ask::CloseEyes, 0);
    }
}

/// `exit::execute`: without an animation he is out at once.
pub fn exit(game: Game<Ask>) {
    if !game.is(Ask::HasStepAnimation) {
        end_exit(game);
    }
}

/// `exit::on_animation_end`
pub fn end_exit(game: Game<Ask>) {
    game.act(Ask::FreeSight, 0);
    game.act(Ask::NextLoophole, 0);
    game.act(Ask::Run, 0);
}

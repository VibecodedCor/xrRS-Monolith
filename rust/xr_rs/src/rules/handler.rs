//! What stalkers do with the weapon or grenade in their hands: drawing and hiding, putting a weapon
//! on the back, reloading, and how long they shoot and pause. From `object_handler.cpp`,
//! `object_handler_planner.cpp`, `object_actions.cpp` and `object_property_evaluators.cpp`.
//!
//! In what order things are done is up to the planner, with the tables in [`super::plans`].

use super::plans::{HandAct, HandProperty};
use super::{questions, Game};

questions! {
    /// What the rules ask of the game. "It" is the weapon or grenade that a rule is about.
    pub enum Ask {
        // ---- what is there ----
        /// Is anything in the hands?
        HasActive,
        /// Is it in the hands?
        IsActive,
        /// Can what is in the hands be drawn and hidden?
        IsHudItem,
        IsHidden,
        IsShowing,
        /// Does it still finish what it did before?
        IsPending,
        /// 0: its slot is empty, 1: it is there itself, 2: something else.
        SlotHas,
        PutSlotAway,
        PutInSlot,
        ActivateSlot,
        /// Stops the animation. It is just there from now on.
        StopHiding,
        /// Puts away whatever is in the hands.
        HideAll,
        Drop,

        // ---- goals ----
        HasItem,
        /// Is it a weapon that cannot be put on the back?
        CannotStrap,
        /// (from, to) A number out of the engine's random ones.
        Random,
        SetBurst,
        SetPause,

        // ---- shooting ----
        CouldHitFriend,
        IsFiring,
        StartFire,
        StopFire,
        /// Can it shoot in bursts?
        IsMagazined,
        /// Has it shot its burst?
        IsBurstOver,
        BeginBurst,
        /// Is it time to go on?
        IsTimeUp,
        IsJammed,

        // ---- reloading ----
        Ammo,
        AmmoWithBoxes,
        MagazineSize,
        IsReloading,
        Reload,
        AmmoTypes,
        Boxes,
        /// (type, box) Is it a box of that type that is not full?
        IsBoxOpen,
        FillBox,

        // ---- throwing ----
        IsThrowing,
        IsThrown,
        BeginThrow,
        EndThrow,
        /// (`f32`) How far away the target is.
        ThrowDistance,

        // ---- on the back ----
        IsWeapon,
        CanStrap,
        /// (property) What the planner has noted.
        Property,
        /// (property, 1 or 0)
        SetProperty,
        /// (1 or 0) Tells the weapon that it is on the back.
        SetStrapped,
        IsStrapped,
        ListenToAnimation,
        StopListening,

        // ---- the log ----
        /// (number of the property; `plans::News`) What the planner has to say.
        Tell,
        /// (one of [`super::plans::HandAct`]; 1: it goes on) What he does now.
        LogAct,

        // ---- tables of the planner ----
        AddCondition,
        AddEffect,
    }
}

/// `MonsterSpace::EObjectAction`
pub fn goal_of(action: u32) -> Option<HandProperty> {
    use HandProperty::*;
    Some(match action {
        0 => Switch1,
        1 => Switch2,
        4 => AimingReady1,
        5 => Aiming2,
        6 => Firing1,
        7 => FiringNoReload1,
        8 => Firing2,
        9 | 16 => Idle,
        10 => IdleStrap,
        11 => Dropped,
        12 => AimingReady1,
        13 => AimingReady2,
        14 => AimForceFull1,
        15 => AimForceFull2,
        18 => Used,
        _ => return None,
    })
}

/// `CObjectHandlerPlanner::set_goal`: what has to become true. `None`: having nothing in the hands.
pub fn goal(action: u32, game: Game<Ask>) -> Option<HandProperty> {
    if !game.is(Ask::HasItem) {
        return None;
    }
    let goal = goal_of(action)?;
    if goal == HandProperty::IdleStrap && game.is(Ask::CannotStrap) {
        return Some(HandProperty::Idle);
    }
    Some(goal)
}

/// How stalkers shoot, `CObjectHandlerPlanner`
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bursts {
    /// Smallest and largest number of shots, shortest and longest pause.
    pub limits: [u32; 4],
    pub size: u32,
    pub pause: u32,
    pub next_change: u32,
}

/// Every now and then the number of shots and the pause between them change.
pub fn change_bursts(bursts: &mut Bursts, limits: &[u32; 4], now: u32, game: Game<Ask>) {
    if bursts.limits == *limits && bursts.next_change > now {
        return;
    }
    let one_of = |from: u32, to: u32| if from == to { from } else { game.ask(Ask::Random, from, to) };
    let [min_size, max_size, min_pause, max_pause] = *limits;
    let size = (one_of(min_size, max_size) as i32).max(1) as u32;
    let pause = one_of(min_pause, max_pause);
    *bursts = Bursts { limits: *limits, size, pause, next_change: now.wrapping_add(pause) };
    game.act(Ask::SetBurst, size);
    game.act(Ask::SetPause, if pause != 0 { pause } else { 300 });
}

// ---- what the planner asks ----

/// The questions of the planner, `CObjectPropertyEvaluator*`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fact {
    WeaponHidden,
    WeaponReady,
    WeaponFull,
    /// Has the next burst begun?
    BurstBegun,
    NothingInHands,
    MissileHidden,
}

pub fn is(fact: Fact, game: Game<Ask>) -> bool {
    match fact {
        Fact::WeaponHidden => !game.is(Ask::IsActive) || game.is(Ask::IsShowing),
        Fact::WeaponReady => !game.is(Ask::IsJammed) && game.is(Ask::Ammo) && !game.is(Ask::IsReloading),
        Fact::WeaponFull => game.number(Ask::Ammo) == game.number(Ask::MagazineSize),
        Fact::BurstBegun => !game.is(Ask::IsMagazined) || !game.is(Ask::IsBurstOver),
        Fact::NothingInHands => {
            !game.is(Ask::HasActive)
                || !game.is(Ask::IsHudItem)
                || game.is(Ask::IsHidden)
                || game.is(Ask::IsShowing)
        }
        Fact::MissileHidden => !game.is(Ask::IsActive) || game.is(Ask::IsHidden) || game.is(Ask::IsShowing),
    }
}

// ---- what is done ----

/// `CObjectActionShow::initialize`: takes the slot for it.
pub fn begin_to_show(game: Game<Ask>) {
    match game.number(Ask::SlotHas) {
        1 => return,
        0 => {}
        _ => game.act(Ask::PutSlotAway, 0),
    }
    game.act(Ask::PutInSlot, 0);
}

/// `CObjectActionShow::execute`
pub fn show(game: Game<Ask>) {
    if game.is(Ask::IsActive) {
        return;
    }
    if !game.is(Ask::IsHudItem) {
        game.act(Ask::PutInSlot, 0);
        game.act(Ask::ActivateSlot, 0);
    } else if !game.is(Ask::IsPending) {
        begin_to_show(game);
    }
}

/// `CObjectActionHide::finalize`: whatever is not hidden by now stays.
pub fn end_hiding(game: Game<Ask>) {
    if game.is(Ask::HasActive) && !game.is(Ask::IsHidden) {
        game.act(Ask::StopHiding, 0);
    }
}

/// `try_advance_ammo`: who never runs out of ammo gets one box filled before he reloads.
pub fn fill_box(game: Game<Ask>) -> bool {
    for kind in 0..game.number(Ask::AmmoTypes) {
        for i in 0..game.number(Ask::Boxes) {
            if game.ask(Ask::IsBoxOpen, kind, i) != 0 {
                game.act(Ask::FillBox, i);
                return true;
            }
        }
    }
    false
}

/// `CObjectActionReload::execute`: tries again as long as something fits in.
pub fn reload(game: Game<Ask>) {
    if game.is(Ask::IsPending) {
        return;
    }
    let ammo = game.number(Ask::Ammo);
    if ammo != 0 && (game.number(Ask::AmmoWithBoxes) == ammo || game.number(Ask::MagazineSize) == ammo) {
        return;
    }
    game.act(Ask::Reload, 0);
}

/// `initialize` of `CObjectActionFire` and `CObjectActionFireNoReload`
pub fn begin_to_fire(game: Game<Ask>) {
    game.act(if game.is(Ask::CouldHitFriend) { Ask::StopFire } else { Ask::StartFire }, 0);
}

/// `CObjectActionFire::execute`
pub fn fire(game: Game<Ask>) {
    if game.is(Ask::CouldHitFriend) {
        game.act(Ask::StopFire, 0);
    } else if !game.is(Ask::IsFiring) {
        game.act(Ask::StartFire, 0);
    }
}

/// `CObjectActionFireNoReload::execute`: once it has fired it does not start again.
pub fn fire_once(has_fired: &mut bool, game: Game<Ask>) {
    let could_hit_friend = game.is(Ask::CouldHitFriend);
    if *has_fired {
        if could_hit_friend {
            game.act(Ask::StopFire, 0);
        }
        return;
    }
    if could_hit_friend {
        return;
    }
    if !game.is(Ask::IsFiring) {
        game.act(Ask::StartFire, 0);
    }
    *has_fired = game.is(Ask::IsFiring);
}

/// The next burst may begin after the pause, or when somebody who waits stops waiting before that:
/// `CObjectActionQueueWait` and `CObjectActionAim`.
pub fn wait_for_burst(is_end: bool, game: Game<Ask>) {
    if (!is_end || game.is(Ask::IsActive)) && game.is(Ask::IsMagazined) && game.is(Ask::IsTimeUp) != is_end {
        game.act(Ask::BeginBurst, 0);
    }
}

/// `CObjectActionThrowMissile`: how long a stalker holds the grenade before he throws it that far.
pub fn throw_delay(distance: f32, base: u32, step: u32) -> u32 {
    let steps = [15.0, 30.0, 45.0].iter().filter(|far| distance > **far).count() as u32;
    base.wrapping_add(step.wrapping_mul(steps))
}

/// Putting a weapon on the back and taking it from there, each in two animations:
/// `CObjectActionStrapping`, `CObjectActionStrappingToIdle` and so on
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Strapping {
    Strap,
    StrapToIdle,
    Unstrap,
    UnstrapToIdle,
}

#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Moment {
    Begin,
    AnimationEnd,
    End,
}

/// `is_listening`: does it wait for the end of the animation?
pub fn strap(what: Strapping, moment: Moment, is_listening: &mut bool, game: Game<Ask>) {
    let set = |property: HandProperty, value: bool| game.act_on(Ask::SetProperty, property as u32, value as u32);
    match moment {
        Moment::Begin => {
            if game.is(Ask::HasActive) && !game.is(Ask::IsHidden) {
                game.act(Ask::StopHiding, 0);
            }
            if matches!(what, Strapping::Strap | Strapping::Unstrap) {
                set(HandProperty::Strapped2Idle, true);
            }
            game.act(Ask::ListenToAnimation, 0);
            *is_listening = true;
        }
        Moment::AnimationEnd => {
            match what {
                Strapping::Strap => set(HandProperty::Strapped, true),
                Strapping::Unstrap => set(HandProperty::Strapped, false),
                _ => set(HandProperty::Strapped2Idle, false),
            }
            game.act(Ask::StopListening, 0);
            *is_listening = false;
        }
        Moment::End => {
            if *is_listening {
                game.act(Ask::StopListening, 0);
                *is_listening = false;
            }
        }
    }
}

/// `actualize_strap_mode`: tells the weapon where it is.
fn update_strapped(game: Game<Ask>) -> bool {
    let is_strapped = game.of(Ask::Property, HandProperty::Strapped as u32);
    game.act(Ask::SetStrapped, is_strapped as u32);
    is_strapped
}

/// Is the weapon on the back, `weapon_strapped`, or in the hands, `weapon_unstrapped`? While
/// `doing` something about it, it is neither, until the last animation is over.
pub fn is_strapped(wanted: bool, doing: u32, game: Game<Ask>) -> bool {
    if !game.is(Ask::CanStrap) {
        return !wanted;
    }
    let last = if wanted { HandAct::Strapping2Idle } else { HandAct::Unstrapping2Idle } as u32;
    let all = [HandAct::Strapping, HandAct::Strapping2Idle, HandAct::Unstrapping, HandAct::Unstrapping2Idle];
    if all.iter().any(|act| *act as u32 == doing)
        && (doing != last || game.of(Ask::Property, HandProperty::Strapped2Idle as u32))
    {
        return false;
    }
    update_strapped(game);
    game.is(Ask::IsStrapped) == wanted
}

/// `weapon_bones`: is the weapon held by the back?
pub fn is_held_by_back(game: Game<Ask>) -> bool {
    game.is(Ask::IsWeapon) && update_strapped(game)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// What a rule has done, with `yes` and `numbers` for answers.
    fn log(yes: &[Ask], numbers: &[(Ask, u32)], rule: impl FnOnce(Game<Ask>)) -> Vec<(Ask, u32)> {
        let log = RefCell::new(vec![]);
        let game = |what: Ask, a: u32, _: u32| {
            log.borrow_mut().push((what, a));
            let number = numbers.iter().find(|n| n.0 == what).map(|n| n.1);
            number.unwrap_or(yes.contains(&what) as u32)
        };
        rule(Game(&game));
        log.into_inner()
    }

    #[test]
    fn bursts_change_only_after_the_pause() {
        let mut bursts = Bursts { limits: [3, 3, 0, 0], size: 3, pause: 0, next_change: 100 };
        assert!(log(&[], &[], |game| change_bursts(&mut bursts, &[3, 3, 0, 0], 99, game)).is_empty());
        let done = log(&[], &[], |game| change_bursts(&mut bursts, &[3, 3, 0, 0], 100, game));
        assert_eq!(done, [(Ask::SetBurst, 3), (Ask::SetPause, 300)]);
        let done = log(&[], &[(Ask::Random, 7)], |game| change_bursts(&mut bursts, &[5, 9, 50, 50], 100, game));
        assert_eq!(done, [(Ask::Random, 5), (Ask::SetBurst, 7), (Ask::SetPause, 50)]);
        assert_eq!(bursts.next_change, 150);
        log(&[], &[], |game| change_bursts(&mut bursts, &[u32::MAX, u32::MAX, 50, 50], 100, game));
        assert_eq!(bursts.size, 1);
    }

    #[test]
    fn grenades_are_held_longer_for_far_throws() {
        let delays = [15.0, 15.1, 31.0, 46.0].map(|distance| throw_delay(distance, 100, 10));
        assert_eq!(delays, [100, 110, 120, 130]);
    }

    #[test]
    fn a_weapon_is_on_the_back_after_the_second_animation() {
        let doing = HandAct::Strapping2Idle as u32;
        let answer = |property: HandProperty, wanted| {
            let game = move |what: Ask, a: u32, _: u32| match what {
                Ask::Property => (a == property as u32) as u32,
                _ => 1,
            };
            is_strapped(wanted, doing, Game(&game))
        };
        assert!(answer(HandProperty::Strapped, true));
        assert!(!answer(HandProperty::Strapped2Idle, true));
        assert!(!answer(HandProperty::Strapped, false));
    }

    #[test]
    fn he_does_not_shoot_friends() {
        assert_eq!(log(&[Ask::CouldHitFriend], &[], fire)[1].0, Ask::StopFire);
        let mut has_fired = false;
        let done = log(&[Ask::CouldHitFriend], &[], |game| fire_once(&mut has_fired, game));
        assert_eq!(done.len(), 1);
    }
}

//! What stalkers do when something is dangerous, when nothing is, in anomalies and when they die: from
//! the `stalker_danger_*_actions.cpp` files, `stalker_alife_actions.cpp`, `stalker_alife_task_actions.cpp`,
//! `stalker_anomaly_actions.cpp` and `stalker_death_actions.cpp`.

use super::plans::Property;
use super::stalker::*;
use super::stalker_fight::{find_cover_to_look_out, go_round};
use super::Game;

/// `INV_SLOT_3`: rifles on the back, and `BOLT_SLOT`
const RIFLE_SLOT: u32 = 3;
const BOLT_SLOT: u32 = 6;

pub fn act(deed: Deed, stage: Stage, note: &mut u32, game: Game<Ask>) {
    use Deed::*;
    match stage {
        Stage::Begin => match deed {
            StandStill => {
                game.begin_path(paths::LEVEL);
                game.do_it(Ask::StayNear);
                be(STAND, STAY, DANGER, game);
                game.look(looks::AHEAD);
                game.goal(hands::IDLE, Held::Nothing);
            }
            GrenadeTakeCover => {
                begin_cover(game);
                game.begin_path(paths::LEVEL);
                game.walk(RUN);
            }
            GrenadeTakeCoverAfter | UnknownTakeCover => {
                begin_cover(game);
                game.begin_path(paths::LEVEL);
                game.mental(DANGER);
                // does he look along his way?
                *note = game.number_of(Ask::Random, 2);
            }
            GrenadeWait | GrenadeLookAround | UnknownLookAround => {
                if deed != GrenadeWait {
                    game.act(Ask::SetInertia, 15000);
                }
                game.begin_path(paths::LEVEL);
                game.walk(STAY);
                game.mental(DANGER);
                game.body(CROUCH);
                match deed {
                    GrenadeWait => game.goal(hands::IDLE, Held::Best),
                    GrenadeLookAround => game.goal(hands::AIM_READY, Held::Best),
                    _ => {}
                }
            }
            DirectionTakeCover => {
                game.mental(DANGER);
                game.body(STAND);
                game.act(Ask::SetPathType, paths::LEVEL);
                game.do_it(Ask::SmoothPath);
                game.walk(if game.of(Ask::Random, 2) { RUN } else { WALK });
                aim_at_danger(game);
            }
            DirectionLookOut => {
                game.set(Property::UseCrouchToLookOut, game.of(Ask::OwnRandom, 2));
                game.begin_path(paths::LEVEL);
                game.mental(DANGER);
                game.body(game.look_out_body());
                game.walk(WALK);
                game.do_it(Ask::StayNear);
                aim_at_danger(game);
                game.act(Ask::SetInertia, 1000);
            }
            DirectionHold => {
                game.begin_path(paths::LEVEL);
                game.do_it(Ask::StayNear);
                game.mental(DANGER);
                game.body(game.look_out_body());
                game.walk(STAY);
                aim_at_danger(game);
                game.act(Ask::SetInertia, 5000 + game.number_of(Ask::Random32, 5000));
            }
            DirectionDetour | DirectionSearch => {
                if deed == DirectionDetour {
                    game.act(Ask::SetDetour, 1);
                }
                game.begin_path(paths::LEVEL);
                be(STAND, WALK, DANGER, game);
                aim_at_danger(game);
                game.do_it(Ask::LeaveGroupCover);
            }
            LiveOn => {
                game.do_it(Ask::NoPosition);
                begin_to_stroll(game);
                *note = weapon_time(game);
            }
            SolvePuzzle => {
                *note = weapon_time(game);
                begin_to_stroll(game);
            }
            GatherItems => {
                game.begin_path(paths::LEVEL);
                be(STAND, WALK, DANGER, game);
                game.act(Ask::StopSounds, sounds::NO_HUMMING);
                game.goal(hands::IDLE, if game.is(Ask::HasActive) { Held::Active } else { Held::Nothing });
                game.do_it(Ask::TakeIgnoredItem);
            }
            SmartTerrain => {
                game.do_it(Ask::NoDirection);
                game.act(Ask::SelectByMask, 1);
                game.do_it(Ask::SmoothPath);
                be(STAND, WALK, FREE, game);
                game.look(looks::PATH);
                game.goal(hands::IDLE, Held::Nothing);
                if game.is(Ask::HasBestWeapon) && !game.is(Ask::IsStrapped) {
                    game.goal(hands::IDLE, Held::Best);
                }
            }
            LeaveAnomaly => {
                game.act(Ask::StopSounds, sounds::NO_HUMMING);
                game.begin_path(paths::LEVEL);
                be(STAND, WALK, DANGER, game);
                game.look(looks::AHEAD);
                let keeps_weapon = game.is(Ask::HasEnemy) && game.is(Ask::IsBestActive);
                game.goal(hands::IDLE, if keeps_weapon { Held::Best } else { Held::Nothing });
                game.set(Property::Anomaly, true);
            }
            DetectAnomaly => {
                game.act(Ask::StopSounds, sounds::NO_HUMMING);
                *note = 5000 + game.number_of(Ask::Random32, 3000);
                game.act(Ask::SetInertia, *note);
                if game.number(Ask::DetectSince) == 0 {
                    game.act(Ask::SetDetectSince, game.number(Ask::Now));
                }
                game.do_it(Ask::ThrowAhead);
            }
            Die => begin_to_die(game),
            _ => {}
        },
        Stage::Go => match deed {
            GrenadeTakeCover => run_from_grenade(game),
            GrenadeTakeCoverAfter | UnknownTakeCover => take_group_cover(*note != 0, game),
            GrenadeWait | GrenadeLookAround | UnknownLookAround => {
                if !game.is(Ask::HasDanger) {
                    return;
                }
                game.look_with_torso(if game.is(Ask::HasTurned) { looks::OVER_COVER } else { looks::COVER }, false);
                if deed != GrenadeWait && game.is(Ask::IsOver) {
                    game.set(Property::LookedAround, true);
                }
            }
            DirectionTakeCover => {
                if !game.is(Ask::HasDanger) {
                    return;
                }
                game.look_at(game.at(Place::Danger));
                game.set_limits([10.0, 170.0, 10.0]);
                let has_cover = game.search_cover(Search::BestFromDanger, 10.0, 30.0);
                game.go_to_cover_or_stay(has_cover);
                if game.is(Ask::HasArrived) {
                    game.set(Property::InCover, true);
                }
            }
            DirectionLookOut => look_out(game),
            DirectionHold => hold_position(game),
            DirectionDetour => {
                if game.is(Ask::IsSourceRemembered) {
                    go_round(Search::AngleToDanger, game);
                    game.look_at(game.at(Place::Remembered));
                }
            }
            DirectionSearch => search(game),
            UnknownSearch => {
                if game.is(Ask::GroupCover) {
                    game.act(Ask::AvoidCover, 1);
                } else {
                    begin_cover(game);
                }
            }
            LiveOn => {
                humming(game);
                put_weapon_away(*note, game);
            }
            SolvePuzzle => put_weapon_away(*note, game),
            GatherItems => {
                if game.has_item(Item::Seen) {
                    game.act(Ask::GoToItem, Item::Seen as u32);
                    game.act(Ask::LookAtItem, Item::Seen as u32);
                }
            }
            SmartTerrain => work(game),
            LeaveAnomaly => leave_anomaly(game),
            DetectAnomaly => detect_anomaly(*note, game),
            Die => die(game),
            _ => {}
        },
        Stage::End => match deed {
            LiveOn => {
                game.do_it(Ask::NoPosition);
                end_humming(game);
            }
            SolvePuzzle => end_humming(game),
            GatherItems => {
                game.look(looks::PATH);
                game.do_it(Ask::NoPosition);
                game.end_silence();
            }
            SmartTerrain => game.act(Ask::SelectByMask, 0),
            LeaveAnomaly => game.end_silence(),
            DetectAnomaly if game.is(Ask::IsAlive) => {
                game.goal(hands::IDLE, Held::Nothing);
                game.act(Ask::SetSoundMask, 0);
            }
            _ => {}
        },
    }
}

fn be(body: u32, way: u32, mental: u32, game: Game<Ask>) {
    game.body(body);
    game.walk(way);
    game.mental(mental);
}

// ---- danger ----

fn begin_cover(game: Game<Ask>) {
    game.set(Property::CoverReached, false);
    game.set(Property::LookedAround, false);
}

fn go_to_group_cover(game: Game<Ask>) {
    let has_cover = game.is(Ask::GroupCover);
    game.go_to_cover_or_stay(has_cover);
}

fn aim_at_danger(game: Game<Ask>) {
    game.best_in_bursts(hands::AIM_READY, game.distance(Place::Danger, Place::Own));
}

fn is_far_from_cover(game: Game<Ask>) -> bool {
    game.of(Ask::IsFartherThan, 2f32.to_bits())
}

/// He runs away in panic only with free hands.
fn run_from_grenade(game: Game<Ask>) {
    if !game.is(Ask::HasDanger) {
        return;
    }
    go_to_group_cover(game);
    let panics = if !game.is(Ask::HasActive) {
        game.goal(hands::IDLE, Held::Nothing);
        true
    } else if game.is(Ask::HasActiveWeapon) && game.is(Ask::CanStrapActive) && game.is(Ask::IsActiveBest) {
        game.goal(hands::STRAPPED, Held::Active);
        game.is(Ask::IsActiveStrapped)
    } else {
        game.goal(hands::IDLE, Held::Nothing);
        false
    };
    if game.is(Ask::HasArrived) {
        game.set(Property::CoverReached, true);
        return;
    }
    game.body(STAND);
    if is_far_from_cover(game) {
        game.mental(if panics { PANIC } else { DANGER });
        game.look_with_torso(looks::PATH, true);
    } else {
        game.mental(DANGER);
        game.look_with_torso(looks::COVER, true);
    }
}

fn take_group_cover(looks_along_the_path: bool, game: Game<Ask>) {
    if !game.is(Ask::HasDanger) {
        return;
    }
    go_to_group_cover(game);
    game.goal(hands::AIM_READY, Held::Best);
    if game.is(Ask::HasArrived) {
        game.set(Property::CoverReached, true);
        return;
    }
    game.body(STAND);
    game.walk(RUN);
    let kind = if looks_along_the_path && is_far_from_cover(game) { looks::PATH } else { looks::COVER };
    game.look_with_torso(kind, true);
}

fn look_out(game: Game<Ask>) {
    if !game.is(Ask::HasDanger) {
        return;
    }
    game.look_at(game.at(Place::Danger));
    if game.float(Ask::LookDistance) >= 3.0 {
        game.do_it(Ask::StayNear);
        game.set(Property::LookedOut, true);
        return;
    }
    game.set_limits([10.0, 170.0, 10.0]);
    let has_cover = find_cover_to_look_out(Search::CloseToDanger, game);
    game.go_to_cover_or_stay(has_cover);
    if has_cover && game.is_at_cover(0.5) && game.is(Ask::HasArrived) {
        game.set(Property::LookedOut, true);
        game.do_it(Ask::StayNear);
    }
}

fn hold_position(game: Game<Ask>) {
    if !game.is(Ask::HasDanger) {
        return;
    }
    if game.float(Ask::LookDistance) < 3.0 {
        game.set(Property::LookedOut, false);
    }
    game.look_at(game.at(Place::Danger));
    if game.is(Ask::IsOver) && game.is(Ask::CanDetour) {
        game.set(Property::PositionHolded, true);
        game.set(Property::InCover, false);
    }
    aim_at_danger(game);
}

fn search(game: Game<Ask>) {
    if !game.is(Ask::IsSourceRemembered) {
        return;
    }
    if game.is(Ask::HasArrived) {
        game.set_limits([10.0, 0.0, 0.0]);
        let has_cover = game.search_cover(Search::AmbushDanger, 10.0, 30.0);
        game.go_to_cover_or_stay(has_cover);
        if game.is(Ask::HasArrived) && game.is(Ask::IsOver) {
            game.do_it(Ask::ForgetDanger);
        }
    }
    game.look_at(game.at(Place::Remembered));
}

// ---- nothing happens ----

fn begin_to_stroll(game: Game<Ask>) {
    game.begin_path(paths::GAME);
    be(STAND, WALK, FREE, game);
    game.act_on(Ask::Look, looks::COVER, 2);
}

fn humming(game: Game<Ask>) {
    game.sound_within(sounds::HUMMING, [60000, 10000], [0, 0]);
}

fn end_humming(game: Game<Ask>) {
    if game.is(Ask::IsAlive) {
        game.act(Ask::StopSounds, sounds::NO_HUMMING);
    }
}

/// Until when he keeps the weapon in his hands.
fn weapon_time(game: Game<Ask>) -> u32 {
    let now = game.number(Ask::Now);
    if game.is(Ask::IsBestActive) {
        now.wrapping_add(game.number_of(Ask::Random32, 30000)).wrapping_add(30000)
    } else {
        now
    }
}

fn put_weapon_away(until: u32, game: Game<Ask>) {
    if game.number(Ask::Now) < until {
        game.goal(hands::IDLE, Held::Best);
    } else if game.is(Ask::HasBestWeapon) {
        game.goal(hands::STRAPPED, Held::Best);
    } else {
        game.goal(hands::IDLE, Held::Nothing);
    }
}

/// What the smart terrain wants
fn work(game: Game<Ask>) {
    if game.is(Ask::IsOver) {
        game.goal(hands::STRAPPED, Held::Best);
    }
    humming(game);
    game.do_it(Ask::FindTask);
    if !game.is(Ask::IsAtTask) {
        game.act(Ask::SetPathType, paths::GAME);
        game.do_it(Ask::GoTowardsTask);
        return;
    }
    game.act(Ask::SetPathType, paths::LEVEL);
    game.do_it(if game.is(Ask::IsTaskReachable) { Ask::GoToTask } else { Ask::GoNearTask });
}

// ---- anomalies ----

fn leave_anomaly(game: Game<Ask>) {
    game.act(Ask::SetPathType, paths::LEVEL);
    game.do_it(Ask::SmoothPath);
    be(STAND, WALK, DANGER, game);
    if !game.is(Ask::IsKnownToALife) {
        return;
    }
    for i in 0..game.number(Ask::ZoneCount) {
        if game.of(Ask::IsAnomaly, i) && !game.of(Ask::IsRadioactive, i) && !game.of(Ask::IsAllowed, i) {
            game.act(Ask::Avoid, i);
        }
    }
    game.do_it(Ask::KeepOut);
    game.do_it(Ask::StayNear);
}

/// He throws bolts for some time, then he does not care for a minute.
fn detect_anomaly(time: u32, game: Game<Ask>) {
    let since = game.number(Ask::DetectSince);
    let now = game.number(Ask::Now);
    if since.wrapping_add(time) <= now || game.is(Ask::HasEnemy) {
        game.act(Ask::IgnoreUntil, now.wrapping_add(60000));
        game.act(Ask::SetDetectSince, 0);
        game.set(Property::Anomaly, false);
    } else if game.of(Ask::IsSlotFull, BOLT_SLOT) {
        game.goal(hands::FIRE, Held::Bolt);
    }
}

// ---- death ----

/// The finger is still on the trigger.
fn still_shoots(game: Game<Ask>) -> bool {
    let weight = game.float(Ask::Weight);
    (weight > 0.0 || weight.is_nan())
        && game.is(Ask::HasActiveWeapon)
        && game.is(Ask::Ammo)
        && game.is(Ask::IsTriggerHeld)
        && (!game.is(Ask::CanDropWeapon)
            || game.number(Ask::Now).wrapping_sub(game.number(Ask::DeathTime)) <= 500)
}

fn slots(game: Game<Ask>) -> impl Iterator<Item = u32> {
    let first = game.number(Ask::FirstSlot);
    (first..=game.number(Ask::LastSlot)).filter(|slot| *slot != BOLT_SLOT)
}

fn begin_to_die(game: Game<Ask>) {
    if game.is(Ask::IsGone) || !still_shoots(game) {
        return;
    }
    game.do_it(Ask::StartFire);
    let active = game.number(Ask::ActiveSlot);
    if active == RIFLE_SLOT && game.of(Ask::IsSlotFull, active) {
        game.do_it(Ask::ShootAll);
    }
    for slot in slots(game) {
        if slot != game.number(Ask::ActiveSlot) && game.of(Ask::IsSlotFull, slot) {
            game.act(Ask::PutAway, slot);
        }
    }
}

/// He drops the weapon from his hands. The rest stays in his bag.
fn die(game: Game<Ask>) {
    if game.is(Ask::IsGone) {
        return;
    }
    game.do_it(Ask::StopMoving);
    if still_shoots(game) || !game.is(Ask::CanDropWeapon) {
        return;
    }
    for slot in slots(game) {
        if game.of(Ask::IsSlotFull, slot) {
            let drops = slot == game.number(Ask::ActiveSlot) && game.setting(Setting::KeepWeapons) == 0;
            game.act(if drops { Ask::Drop } else { Ask::PutAway }, slot);
        }
    }
    game.set(Property::Dead, true);
}

#[cfg(test)]
mod tests {
    use super::super::stalker::tests::log;
    use super::*;

    #[test]
    fn only_the_weapon_in_the_hands_is_dropped() {
        let answers = [(Ask::CanDropWeapon, 1), (Ask::LastSlot, 7), (Ask::ActiveSlot, 2), (Ask::IsSlotFull, 1)];
        let done = log(&answers, Deed::Die, Stage::Go, &mut 0);
        let slots = |what| done.iter().filter(|done| done.0 == what).map(|done| done.1).collect::<Vec<_>>();
        assert_eq!(slots(Ask::Drop), [2]);
        assert_eq!(slots(Ask::PutAway), [0, 1, 3, 4, 5, 7]);
    }

    #[test]
    fn panic_needs_free_hands() {
        let mental = |answers: &[(Ask, u32)]| {
            let mut all = vec![(Ask::HasDanger, 1), (Ask::IsFartherThan, 1)];
            all.extend(answers);
            let done = log(&all, Deed::GrenadeTakeCover, Stage::Go, &mut 0);
            done.iter().find(|done| done.0 == Ask::SetMental).unwrap().1
        };
        assert_eq!(mental(&[]), PANIC);
        let armed = [(Ask::HasActive, 1), (Ask::HasActiveWeapon, 1), (Ask::CanStrapActive, 1), (Ask::IsActiveBest, 1)];
        assert_eq!(mental(&armed), DANGER);
        assert_eq!(mental(&[&armed[..], &[(Ask::IsActiveStrapped, 1)]].concat()), PANIC);
    }

    #[test]
    fn he_looks_for_anomalies_only_for_some_time() {
        let mut time = 0;
        log(&[(Ask::Random32, 7)], Deed::DetectAnomaly, Stage::Begin, &mut time);
        assert_eq!(time, 5007);
        let ignores = |now| {
            let answers = [(Ask::Now, now), (Ask::DetectSince, 100)];
            log(&answers, Deed::DetectAnomaly, Stage::Go, &mut { time }).contains(&(Ask::IgnoreUntil, now + 60000, 0))
        };
        assert!(!ignores(5106) && ignores(5107));
    }
}

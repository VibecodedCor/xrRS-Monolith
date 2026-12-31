//! What stalkers do when they fight: from `stalker_combat_actions.cpp`, `stalker_low_cover_actions.cpp`,
//! `stalker_get_distance_actions.cpp`, `stalker_kill_wounded_actions.cpp` and
//! `stalker_search_actions.cpp`.

use super::plans::{Act, Property};
use super::stalker::*;
use super::voices::Occasion;
use super::Game;
use crate::math::{crt, Vec3, PI_DIV_8};

pub fn act(deed: Deed, stage: Stage, note: &mut u32, game: Game<Ask>) {
    use Deed::*;
    match stage {
        Stage::Begin => match deed {
            Fight => game.act(Ask::StopSounds, sounds::NO_HUMMING),
            GetItemToKill => {
                game.act(Ask::StopSounds, sounds::NO_HUMMING);
                game.act(Ask::LookAtItem, Item::ToKill as u32);
                game.mental(DANGER);
            }
            MakeItemKilling => {
                game.act(Ask::StopSounds, sounds::NO_HUMMING);
                game.do_it(Ask::ClearLooks);
                game.do_it(Ask::WatchAmmoAndEnemy);
                game.mental(DANGER);
            }
            GetReadyToKill | GetReadyToDetour => begin_to_get_ready(deed == GetReadyToKill, note, game),
            KillEnemy => begin_to_kill(game),
            TakeCover => begin_to_take_cover(note, game),
            LookOut => begin_to_look_out(note, game),
            HoldPosition => begin_to_hold_position(game),
            Detour => begin_detour(game),
            WaitAfterFight => begin_to_wait_after_fight(game),
            HideFromGrenade => {
                game.set(Property::UseSuddenness, false);
                game.begin_path(paths::LEVEL);
                game.mental(DANGER);
                game.body_in_fight(Act::HideFromGrenade, STAND);
                game.walk(RUN);
                game.do_it(Ask::InvalidateCovers);
                game.set_all(&FIGHT, false);
            }
            SuddenAttack => {
                game.begin_path(paths::LEVEL);
                game.mental(DANGER);
                if game.is(Ask::HasEnemy) {
                    game.aim_ready();
                }
            }
            KillPlayerInTheWay => {
                game.mental(DANGER);
                game.walk(STAY);
                game.act(Ask::ForceUpdate, 1);
                game.set_all(&FIGHT, false);
                attack_sound(game);
                game.act(Ask::AffectCover, 1);
            }
            CriticalHit => begin_critical_hit(game),
            ThrowGrenade => {
                game.mental(DANGER);
                *note = game.number(Ask::GrenadeId);
                game.walk(STAY);
                game.body_in_fight(Act::ThrowGrenade, STAND);
                game.sound(sounds::THROW);
                game.set(Property::StartedToThrowGrenade, true);
            }
            FightFromSmartCover => {
                *note = game.number(Ask::DoesCheckKill);
                game.act(Ask::SetCheckKill, 1);
                game.act(Ask::SetFightInCover, 1);
            }
            RunToCover => begin_to_run_to_cover(game),
            WaitInCover => {
                game.mental(DANGER);
                game.walk(STAY);
                let crouches = game.number(Ask::GetBody) != STAND || game.of(Ask::Random, 2);
                game.body(if crouches { CROUCH } else { STAND });
                game.goal(hands::IDLE, Held::Best);
                game.do_it(Ask::ClearLooks);
                game.look(looks::PATH);
                game.act(Ask::SetInertia, 1000 + game.number_of(Ask::Random, 2000));
            }
            LowCoverReady => game.act(Ask::AffectCover, 1),
            LowCoverKill => {
                game.body(STAND);
                game.act(Ask::AffectCover, 1);
                attack_sound(game);
            }
            LowCoverHold => {
                game.act(Ask::AffectCover, 1);
                game.body(STAND);
                game.aim_ready();
                game.act(Ask::SetInertia, 1000 + game.number_of(Ask::Random32, 2000));
            }
            ReachWounded => {
                game.set(Property::WoundedEnemyPrepared, false);
                game.set(Property::WoundedEnemyAimed, false);
                game.begin_path(paths::LEVEL);
                game.body(STAND);
                game.mental(FREE);
                game.look(looks::PATH);
                game.walk(WALK);
                shoot_once(hands::IDLE, game);
            }
            AimWounded => {
                begin_to_stand(game);
                shoot_once(hands::AIM_READY, game);
                game.look_at_enemy(false);
                game.do_it(Ask::SetWoundedDone);
                if !game.is(Ask::IsVisible) {
                    game.walk(WALK);
                }
            }
            PrepareWounded => {
                begin_to_stand(game);
                game.sound(sounds::KILL_WOUNDED);
                shoot_once(hands::AIM_READY, game);
            }
            KillWounded => {
                game.set(Property::PausedAfterKill, true);
                begin_to_stand(game);
            }
            PauseAfterKill => {
                begin_to_stand(game);
                shoot_once(hands::AIM_READY, game);
                game.look_with_torso(looks::AHEAD, false);
            }
            ReachEnemyPlace => {
                game.begin_path(paths::LEVEL);
                game.mental(DANGER);
                game.body(STAND);
                game.walk(WALK);
                game.aim_ready();
                game.do_it(Ask::LeaveGroupCover);
                *note = last_hit(game);
            }
            ReachAmbush => *note = last_hit(game),
            HoldAmbush => {
                *note = last_hit(game);
                game.body(CROUCH);
                game.look_with_torso(looks::OVER_COVER, false);
            }
            _ => {}
        },
        Stage::Go => match deed {
            GetItemToKill => fetch_item(deed, game),
            MakeItemKilling => fetch_item(deed, game),
            Retreat => retreat(game),
            GetReadyToKill | GetReadyToDetour => get_ready(deed == GetReadyToKill, game),
            KillEnemy => kill(game),
            TakeCover => take_cover(*note, game),
            LookOut => look_out(game),
            HoldPosition => hold_position(game),
            Detour => detour(game),
            HideFromGrenade => hide_from_grenade(game),
            SuddenAttack => attack_suddenly(game),
            KillPlayerInTheWay => {
                if !game.is(Ask::HasEnemy) {
                    return;
                }
                game.look_at_enemy(true);
                game.fire();
                if game.is(Ask::IsRemembered) && game.is(Ask::BestCover) {
                    game.set_up_cover();
                }
            }
            ThrowGrenade => throw_grenade(*note, game),
            FightFromSmartCover => fight_from_smart_cover(game),
            RunToCover => {
                if game.is(Ask::IsVisible) {
                    game.look_at_enemy(true);
                    game.fire();
                } else {
                    game.goal(hands::IDLE, Held::Best);
                    game.look(looks::PATH);
                }
                if game.is(Ask::HasArrived) {
                    game.set(Property::InCover, true);
                }
            }
            WaitInCover => {
                if game.is(Ask::IsOver) || game.is(Ask::IsVisible) {
                    game.set(Property::InCover, false);
                }
            }
            LowCoverReady => {
                game.body(CROUCH);
                game.look(looks::AHEAD);
                game.aim_ready_force_full();
            }
            LowCoverKill => {
                game.look_at_enemy(true);
                game.fire();
                renew_cover(game);
            }
            LowCoverHold => hold_low_cover(game),
            ReachWounded => reach_wounded(game),
            AimWounded => {
                if !game.is(Ask::IsFirstTime)
                    && game.is(Ask::IsOver)
                    && is_mine(game)
                    && game.is(Ask::IsHeadStill)
                    && game.is(Ask::IsVisible)
                {
                    game.set(Property::WoundedEnemyAimed, true);
                }
            }
            PrepareWounded => prepare_wounded(game),
            KillWounded => kill_wounded(game),
            PauseAfterKill => {
                if game.is(Ask::IsOver) {
                    game.set(Property::PausedAfterKill, false);
                }
            }
            ReachEnemyPlace | ReachAmbush | HoldAmbush => search(deed, *note, game),
            _ => {}
        },
        Stage::End => match deed {
            Fight | Retreat => game.end_silence(),
            GetItemToKill | MakeItemKilling => {
                game.do_it(Ask::ClearLooks);
                game.look(looks::PATH);
                game.end_silence();
            }
            GetReadyToKill => game.act(Ask::SetMayChangeEnemy, *note),
            Detour => {
                if game.is(Ask::IsAlive) {
                    game.act(Ask::SetDetour, 0);
                }
            }
            KillPlayerInTheWay => game.act(Ask::ForceUpdate, 0),
            CriticalHit => game.set(Property::CriticallyWounded, false),
            ThrowGrenade => game.set(Property::StartedToThrowGrenade, false),
            FightFromSmartCover => {
                game.act(Ask::SetCheckKill, *note);
                game.act(Ask::SetFightInCover, 0);
            }
            WaitInCover => {
                game.set(Property::InCover, false);
                game.do_it(Ask::ForgetCover);
            }
            LowCoverReady | LowCoverKill | LowCoverHold => game.act(Ask::AffectCover, 0),
            PrepareWounded => game.act(Ask::SetSoundMask, 0),
            _ => {}
        },
    }
}

// ---- weapons and ammo that lie around ----

fn fetch_item(deed: Deed, game: Game<Ask>) {
    let (item, act) = match deed {
        Deed::GetItemToKill => (Item::ToKill, Act::GetItemToKill),
        _ => (Item::Ammo, Act::MakeItemKilling),
    };
    if !game.has_item(item) {
        return;
    }
    game.act(Ask::GoToItem, item as u32);
    game.begin_path(paths::LEVEL);
    let crouches = deed == Deed::GetItemToKill && game.number(Ask::GetBody) == CROUCH;
    game.body_in_fight(act, if crouches { CROUCH } else { STAND });
    game.walk(WALK);
    if deed == Deed::MakeItemKilling {
        game.do_it(Ask::WatchEnemy);
    }
    game.goal(hands::IDLE, Held::Nothing);
}

// ---- the fight ----

/// Is there an enemy, and does he remember where?
fn knows_enemy(game: Game<Ask>) -> bool {
    game.is(Ask::HasEnemy) && game.is(Ask::IsRemembered)
}

fn renew_cover(game: Game<Ask>) {
    if knows_enemy(game) {
        game.do_it(Ask::BestCover);
    }
}

fn is_near_cover(game: Game<Ask>) -> bool {
    game.distance(Place::Own, Place::Cover) < 1.0
}

fn attack_sound(game: Game<Ask>) {
    game.say(Occasion::Attack, [6000, 4000]);
}

/// Is it time to leave the place where he waits?
fn is_waiting_over(game: Game<Ask>) -> bool {
    game.is(Ask::CanDetour) || !game.is(Ask::IsDetouring) || !game.is(Ask::IsFireWorthIt)
}

/// While others go round the enemy he shoots, so that the enemy stays where he is.
fn cover_detour(game: Game<Ask>) {
    if game.say(Occasion::NeedBackup, [0, 0]) {
        game.fire();
    } else {
        game.aim_ready();
    }
}

fn retreat(game: Game<Ask>) {
    if !game.is(Ask::HasEnemy) {
        return;
    }
    game.walk(RUN);
    game.act(Ask::SetPathType, paths::LEVEL);
    game.do_it(Ask::SmoothPath);
    game.mental(DANGER);
    game.body_in_fight(Act::RetreatFromEnemy, STAND);

    let has_cover = game.is(Ask::IsRemembered) && {
        game.set_limits([0.0, 300.0, 0.0]);
        game.search_cover(Search::Far, 30.0, 50.0)
    };
    if has_cover {
        game.do_it(Ask::GoToCover);
        game.goal(hands::IDLE, Held::Nothing);
        game.look(looks::PATH);
    } else if game.is(Ask::IsVisible) {
        game.mental(DANGER);
        game.fire();
        game.look_at_enemy(true);
    } else {
        game.goal(hands::IDLE, Held::Nothing);
        game.look_with_torso(looks::COVER, false);
    }
    game.say(Occasion::Panic, [10000, 0]);
}

/// `affects`: does the fight begin? Otherwise he gets ready for a detour.
fn begin_to_get_ready(affects: bool, note: &mut u32, game: Game<Ask>) {
    let body = game.number(Ask::GetBody);
    game.begin_path(paths::LEVEL);
    game.do_it(Ask::StayNear);
    game.mental(DANGER);
    game.body_in_fight(Act::GetReadyToKill, body);
    if affects {
        game.set_all(&FIGHT, false);
        *note = game.number(Ask::MayChangeEnemy);
        game.act(Ask::SetMayChangeEnemy, 0);
    }
}

fn get_ready(affects: bool, game: Game<Ask>) {
    if !game.has_item(Item::BestToKill) || !game.is(Ask::HasEnemy) {
        return;
    }
    if game.float(Ask::DistanceToTarget) < 2.0 {
        game.walk(WALK);
        game.look(looks::AHEAD);
    } else {
        game.walk(RUN);
        game.look(looks::PATH);
    }
    if !game.is_target_close() {
        game.body_in_fight(Act::GetReadyToKill, STAND);
    }

    if game.is(Ask::IsRemembered) {
        if game.is(Ask::BestCover) {
            game.set_up_cover();
            let is_there = game.is(Ask::HasArrived) || is_near_cover(game);
            game.act(Ask::AffectCover, is_there as u32);
        } else {
            game.act(Ask::AffectCover, 1);
            game.walk(STAY);
            game.do_it(Ask::StayNear);
        }
    }

    if affects {
        game.aim_ready();
    } else {
        game.aim_ready_force_full();
    }
    if game.is(Ask::HasArrived) {
    }
}

fn begin_to_kill(game: Game<Ask>) {
    game.begin_path(paths::LEVEL);
    game.do_it(Ask::StayNear);
    game.mental(DANGER);
    game.walk(STAY);
    game.set_all(&FIGHT[1..], false);
    attack_sound(game);
    game.act(Ask::AffectCover, 1);
}

/// He does not shoot at the wall behind which the enemy is.
fn kill(game: Game<Ask>) {
    if !game.is(Ask::HasEnemy) || !game.is(Ask::IsEnemyAlive) {
        game.look_with_torso(looks::PATH, true);
        return;
    }
    let is_remembered = game.is(Ask::IsRemembered);
    if is_remembered {
        game.do_it(Ask::BestCover);
    }
    if game.is(Ask::IsVisible) {
        game.look_at_enemy(true);
        game.fire();
        return;
    }
    game.aim_ready();
    if is_remembered {
        game.look_at(game.at(Place::Remembered));
    }
}

fn way_to_cover(game: Game<Ask>) -> u32 {
    if game.setting(Setting::RunToCover) != 0 { RUN } else { WALK }
}

fn begin_to_take_cover(note: &mut u32, game: Game<Ask>) {
    let body = game.number(Ask::GetBody);
    *note = way_to_cover(game);
    game.begin_path(paths::LEVEL);
    game.mental(DANGER);
    game.body_in_fight(Act::TakeCover, body);
    game.walk(*note);
    game.set_all(&FIGHT[1..], false);
    game.say(Occasion::TakeCover, [0, 0]);
}

fn take_cover(way: u32, game: Game<Ask>) {
    if !knows_enemy(game) {
        return;
    }
    if game.is_target_close() {
        game.walk(way);
    } else {
        game.body_in_fight(Act::TakeCover, STAND);
    }

    if game.is(Ask::BestCover) {
        game.set_up_cover();
        game.do_it(Ask::TellScripts);
        let is_there = game.is(Ask::HasArrived) && is_near_cover(game);
        game.act(Ask::AffectCover, is_there as u32);
    } else {
        if !go_behind_member(game) {
            game.do_it(Ask::StayNear);
        }
        game.act(Ask::AffectCover, 1);
    }

    if game.is(Ask::HasArrived) {
        game.set(Property::InCover, true);
    }

    if game.is(Ask::IsVisible) {
        game.look_at_enemy(true);
        game.fire();
    } else {
        game.aim_ready();
        game.look_at_remembered();
    }
}

/// Without a cover, somebody who fights will do.
fn go_behind_member(game: Game<Ask>) -> bool {
    let count = game.number(Ask::MemberCount);
    if count <= 1 {
        return false;
    }
    for i in 0..count {
        if game.of(Ask::IsMemberMe, i) || !game.of(Ask::HasMemberEnemy, i) {
            continue;
        }
        let position = game.at_number(Place::Member, i);
        let direction = game.at_number(Place::MemberDirection, i);
        game.set_point(position.mad(direction, -1.2));
        if game.is(Ask::IsPointFree) {
            game.do_it(Ask::GoToPoint);
            return true;
        }
    }
    false
}

fn begin_to_look_out(note: &mut u32, game: Game<Ask>) {
    let now = game.number(Ask::Now);
    if now >= note.wrapping_add(game.setting(Setting::LookOutTime)) {
        game.set(Property::UseCrouchToLookOut, game.of(Ask::OwnRandom, 2));
        *note = now;
    }
    game.begin_path(paths::LEVEL);
    game.mental(DANGER);
    game.body_in_fight(Act::LookOut, game.look_out_body());
    game.walk(way_to_cover(game));
    game.do_it(Ask::StayNear);
    if game.is(Ask::IsReadyToDetour) {
        game.aim_ready();
    } else {
        game.aim_ready_force_full();
        game.walk(STAY);
    }
    game.act(Ask::SetInertia, 1000);
    game.act(Ask::AffectCover, 1);
}

fn look_out(game: Game<Ask>) {
    if !knows_enemy(game) {
        return;
    }
    game.look_at_remembered();
    game.do_it(Ask::BestCover);
    if game.float(Ask::LookDistance) >= 3.0 {
        game.do_it(Ask::StayNear);
        game.set(Property::LookedOut, true);
        return;
    }
    game.set_limits([0.0, 170.0, 10.0]);
    let has_cover = find_cover_to_look_out(Search::Close, game);
    game.go_to_cover_or_stay(has_cover);
}

/// Another cover than the one where he is already.
pub(super) fn find_cover_to_look_out(search: Search, game: Game<Ask>) -> bool {
    let is_near = game.find_cover(search, 10.0) && !(game.is_at_cover(Game::SAME) && game.is(Ask::HasArrived));
    is_near || game.find_cover(search, 30.0)
}

fn begin_to_hold_position(game: Game<Ask>) {
    game.begin_path(paths::LEVEL);
    game.do_it(Ask::StayNear);
    game.mental(DANGER);
    game.body_in_fight(Act::HoldPosition, game.look_out_body());
    game.walk(STAY);
    game.aim_ready();
    let time = game.setting(Setting::HoldTime);
    let random = game.number_of(Ask::Random32, game.setting(Setting::HoldRandomTime));
    game.act(Ask::SetInertia, time.wrapping_add(random));
    game.act(Ask::AffectCover, 1);
}

fn hold_position(game: Game<Ask>) {
    if !knows_enemy(game) {
        return;
    }
    game.do_it(Ask::BestCover);
    if game.float(Ask::LookDistance) < 3.0 {
        game.set(Property::LookedOut, false);
    }
    game.look_at_remembered();
    if game.is(Ask::IsOver) && is_waiting_over(game) {
        game.set(Property::PositionHolded, true);
        game.set(Property::InCover, false);
    }
    cover_detour(game);
}

fn hold_low_cover(game: Game<Ask>) {
    if !game.is(Ask::IsRemembered) {
        return;
    }
    game.look_at(game.at(Place::Remembered));
    if game.is(Ask::IsOver) && is_waiting_over(game) {
        game.set_fight(Property::LookedOut, true);
        game.set_fight(Property::PositionHolded, true);
        game.set_fight(Property::InCover, false);
    }
    cover_detour(game);
    renew_cover(game);
}

fn begin_detour(game: Game<Ask>) {
    game.act(Ask::SetDetour, 1);
    game.begin_path(paths::LEVEL);
    game.mental(DANGER);
    game.body_in_fight(Act::DetourEnemy, STAND);
    game.walk(RUN);
    game.aim_ready();
    if game.is(Ask::GroupCover) {
        game.act(Ask::AvoidCover, 0);
    }
    game.do_it(Ask::LeaveGroupCover);
    game.say(Occasion::Detour, [0, 0]);
}

fn detour(game: Game<Ask>) {
    if !knows_enemy(game) {
        return;
    }
    go_round(Search::Angle, game);
    game.look_at_remembered();
}

/// From cover to cover, until he does not get any further.
pub(super) fn go_round(search: Search, game: Game<Ask>) {
    if !game.is(Ask::HasArrived) {
        return;
    }
    game.set_limits([10.0, game.float(Ask::WeaponRange), 0.0]);
    let has_cover = game.search_cover(search, 10.0, 30.0);
    game.go_to_cover_or_stay(has_cover);
    if game.is(Ask::HasArrived) {
        game.set(Property::EnemyDetoured, true);
    }
}

fn begin_to_wait_after_fight(game: Game<Ask>) {
    if game.is(Ask::IsInSmartCover) {
        return;
    }
    game.walk(RUN);
    let action = if game.has(Property::KilledWounded) { hands::IDLE } else { hands::AIM_READY };
    if game.is(Ask::IsBestActive) {
        game.goal(action, Held::Best);
    } else if game.is(Ask::IsSlotActive) {
        game.goal(action, Held::Slot);
    }
    if !game.has(Property::KilledWounded) && game.is(Ask::IsLastVisible) {
        game.do_it(Ask::LookAtLastEnemy);
    }
}

fn hide_from_grenade(game: Game<Ask>) {
    if !game.is(Ask::HasDanger) {
        return;
    }
    let grenade = game.at(Place::Danger);
    if game.of(Ask::BestCover, 1) {
        game.set_up_cover();
        game.walk(RUN);
    } else {
        game.walk(STAY);
        game.body_in_fight(Act::HideFromGrenade, CROUCH);
    }

    if !game.is(Ask::HasEnemy) {
        game.look_with_torso(looks::PATH, true);
    } else if !game.is(Ask::IsRemembered) {
        game.look_with_torso(looks::PATH, true);
        game.aim_ready();
    } else if !game.is(Ask::IsVisible) {
        if grenade.distance_to_sqr(game.at(Place::Own)) < 5.0 * 5.0 {
            game.look_with_torso(looks::PATH, true);
        } else {
            game.look_at(game.at(Place::Remembered));
        }
        game.aim_ready();
    } else {
        game.look_at_enemy(true);
        game.fire();
    }
    game.body_in_fight(Act::HideFromGrenade, CROUCH);
}

/// The nearer he is, the more he sneaks.
fn attack_suddenly(game: Game<Ask>) {
    if !knows_enemy(game) {
        game.set(Property::UseSuddenness, false);
        return;
    }
    let is_visible = game.is(Ask::IsVisible);
    if is_visible {
        game.look_at_enemy(false);
    } else {
        game.look_at_remembered();
    }
    game.do_it(if game.is(Ask::IsReachable) { Ask::GoToRemembered } else { Ask::GoNearVertex });

    let distance = game.distance(Place::Own, Place::Remembered);
    let (body, way) = match distance {
        d if d >= 15.0 => (STAND, RUN),
        d if d >= 8.0 => (STAND, WALK),
        d if d >= 4.0 || !is_visible => (CROUCH, RUN),
        _ => (CROUCH, STAY),
    };
    game.body_in_fight(Act::SuddenAttack, body);
    game.walk(way);
    if way == STAY {
        game.fire();
    }

    if !game.is(Ask::IsEnemyAlive) || game.is(Ask::DoesEnemySeeMe) {
        game.set(Property::UseSuddenness, false);
    }
}

fn begin_critical_hit(game: Game<Ask>) {
    game.act(Ask::AffectCover, 0);
    game.walk(STAY);
    if game.is(Ask::IsBestActive) {
        if game.is(Ask::HasEnemy) {
            game.best_in_bursts(hands::IDLE, game.distance(Place::Known, Place::Own));
        } else {
            game.goal(hands::IDLE, Held::Best);
        }
    }
    game.look_with_torso(looks::AHEAD, true);
    game.sound(sounds::INJURING);
}

/// `begun_with`: the grenade that he took in his hands
fn throw_grenade(begun_with: u32, game: Game<Ask>) {
    let grenade = game.number(Ask::GrenadeId);
    if grenade == u32::MAX || grenade != begun_with {
        game.do_it(Ask::EndThrow);
        game.set(Property::StartedToThrowGrenade, false);
        return;
    }
    if !knows_enemy(game) {
        game.set(Property::StartedToThrowGrenade, false);
        return;
    }
    let is_visible = game.is(Ask::IsVisible);
    let enemy = game.at(if is_visible { Place::Enemy } else { Place::Remembered });
    if is_visible {
        game.look_at_enemy(true);
    } else {
        game.look_at(enemy);
    }

    let own = game.at(Place::Own);
    let to_enemy = enemy.sub(own).normalize_safe();
    let yaw = game.float(Ask::HeadYaw);
    let looks_to = Vec3::from_hp(-yaw, -game.float(Ask::HeadPitch));
    if crt::acosf(looks_to.dot(to_enemy)).abs() >= PI_DIV_8 {
        return;
    }
    game.act(Ask::ThrowAtEnemy, is_visible as u32);
    game.goal_in_bursts(hands::FIRE, Held::Grenade, game.bursts(enemy.distance_to(own)));
}

fn fight_from_smart_cover(game: Game<Ask>) {
    if !knows_enemy(game) {
        return;
    }
    if !game.is(Ask::BestCover) {
        game.walk(STAY);
        game.do_it(Ask::StayNear);
        return;
    }
    game.set_up_cover();
    let waits_until = game.number(Ask::LastSeen).wrapping_add(game.setting(Setting::SmartCoverTime));
    if waits_until < game.number(Ask::Now) && !is_waiting_over(game) {
        game.set(Property::PositionHolded, true);
        game.set(Property::InCover, false);
    }
}

fn begin_to_run_to_cover(game: Game<Ask>) {
    game.mental(DANGER);
    game.walk(RUN);
    game.body(STAND);
    game.goal(hands::IDLE, Held::Best);
    game.look(looks::PATH);

    game.is(Ask::IsRemembered);
    game.set_limits([0.0, game.distance(Place::Own, Place::Remembered), 10.0]);
    game.do_it(if game.search_cover(Search::CloseSafely, 10.0, 30.0) {
        Ask::GoToCover
    } else if game.of(Ask::IsReachable, 1) {
        Ask::GoToRememberedPlace
    } else {
        Ask::GoNearRemembered
    });
}

// ---- wounded enemies ----

const NOBODY: u32 = 0xffff;

fn begin_to_stand(game: Game<Ask>) {
    game.begin_path(paths::LEVEL);
    game.mental(DANGER);
    game.body(STAND);
    game.walk(STAY);
}

/// The weapon of the second slot, if it is loaded.
fn weapon_to_kill(game: Game<Ask>) -> Held {
    if game.is(Ask::HasSlotItem) && game.is(Ask::IsSlotMagazined) && game.is(Ask::CanSlotKill) {
        Held::Slot
    } else {
        Held::Best
    }
}

fn shoot_once(action: u32, game: Game<Ask>) {
    game.goal_in_bursts(action, weapon_to_kill(game), [0, 1, 1000, 1500]);
}

/// Does he take care of the wounded enemy, or could he?
fn is_mine(game: Game<Ask>) -> bool {
    if game.is(Ask::IsWoundedDone) {
        return false;
    }
    let by = game.number(Ask::WoundedBy);
    by == NOBODY || by == game.number(Ask::MyId)
}

fn reach_wounded(game: Game<Ask>) {
    if !game.is(Ask::HasEnemy) {
        return;
    }
    if game.is(Ask::IsWoundedDone) || !game.is(Ask::IsRemembered) {
        game.walk(STAY);
        return;
    }
    game.do_it(if game.is(Ask::IsReachable) { Ask::GoToRemembered } else { Ask::GoNearVertex });
    if is_mine(game) {
        game.walk(WALK);
        return;
    }
    // Somebody else takes care of him: not too near, but not far either
    let stays = game.number(Ask::WoundedBy) == NOBODY
        || game.at(Place::Own).distance_to_sqr(game.at(Place::Remembered)) < 3.0 * 3.0;
    game.walk(if stays { STAY } else { WALK });
}

/// He says something to him first.
fn prepare_wounded(game: Game<Ask>) {
    if !game.is(Ask::HasEnemy) {
        return;
    }
    if !is_mine(game) {
        game.act(Ask::SetSoundMask, sounds::ONLY_TO_WOUNDED);
        return;
    }
    if game.number(Ask::WoundedBy) != game.number(Ask::MyId) {
        return;
    }
    game.look_at_enemy(false);
    if !game.is(Ask::IsSaying) {
        game.set(Property::WoundedEnemyPrepared, true);
    }
}

/// If he cannot hit him, the enemy dies all the same.
fn kill_wounded(game: Game<Ask>) {
    if !game.is(Ask::HasEnemy) {
        return;
    }
    game.look_at_enemy(false);
    shoot_once(hands::FIRE, game);
    if game.is(Ask::HasActive) && !(game.is(Ask::IsVisible) && game.is(Ask::HasClearShot)) {
        game.act(Ask::FinishWounded, weapon_to_kill(game) as u32);
    }
}

// ---- the enemy is gone ----

/// When the enemy hit him last, 0 for never.
fn last_hit(game: Game<Ask>) -> u32 {
    if game.is(Ask::HasHit) { game.number(Ask::HitTime) } else { 0 }
}

fn search(deed: Deed, last_hit: u32, game: Game<Ask>) {
    if !game.is(Ask::IsRemembered) {
        return;
    }
    if game.is(Ask::HasHit) && game.number(Ask::HitTime) > last_hit {
        FIGHT[1..].iter().for_each(|property| game.set_fight(*property, false));
        return;
    }
    match deed {
        Deed::ReachEnemyPlace => {
            let has_arrived = game.is(Ask::HasArrived);
            if has_arrived {
                game.do_it(if game.is(Ask::IsReachable) { Ask::GoToRemembered } else { Ask::GoNearRemembered });
            }
            game.look_at(game.at(Place::Remembered).add(Vec3::new(0.0, 0.5, 0.0)));
            if has_arrived && game.is(Ask::HasArrived) {
                game.set(Property::EnemyLocationReached, true);
                game.say(Occasion::Search, [10000, 10000]);
            }
        }
        Deed::ReachAmbush => {
            game.set_limits([10.0, 0.0, 0.0]);
            let has_cover = game.search_cover(Search::Ambush, 10.0, 30.0);
            game.go_to_cover_or_stay(has_cover);
            if game.is(Ask::HasArrived) {
                game.set(Property::AmbushLocationReached, true);
            } else {
                game.say(Occasion::EnemyLost, [10000, 10000]);
            }
        }
        _ => {
            if game.is(Ask::IsOver)
                && game.number(Ask::RememberedSince).wrapping_add(60000) >= game.number(Ask::Now)
            {
                game.do_it(Ask::ForgetEnemy);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::stalker::tests::log;
    use super::*;

    #[test]
    fn he_waits_in_a_smart_cover_only_so_long() {
        let answers = [Ask::HasEnemy, Ask::IsRemembered, Ask::BestCover, Ask::IsDetouring, Ask::IsFireWorthIt];
        let after = |now| {
            let answers: Vec<_> = answers.iter().map(|ask| (*ask, 1)).chain([(Ask::Now, now)]).collect();
            log(&answers, Deed::FightFromSmartCover, Stage::Go, &mut 0).last().unwrap().0
        };
        assert_eq!(after(0), Ask::Now);
        assert_eq!(after(1), Ask::SetProperty);
    }

    #[test]
    fn a_new_hit_ends_the_search() {
        let answers = [(Ask::IsRemembered, 1), (Ask::HasHit, 1), (Ask::HitTime, 5)];
        for deed in [Deed::ReachEnemyPlace, Deed::ReachAmbush, Deed::HoldAmbush] {
            let mut note = 0;
            log(&answers, deed, Stage::Begin, &mut note);
            assert_eq!(note, 5);
            let is_over = |note| log(&answers, deed, Stage::Go, &mut { note }).iter().any(|done| done.0 == Ask::SetFightProperty);
            assert!(!is_over(5) && is_over(4));
        }
    }

    #[test]
    fn somebody_else_takes_care_of_the_wounded() {
        let walks = |by, me| {
            let answers = [(Ask::HasEnemy, 1), (Ask::IsRemembered, 1), (Ask::WoundedBy, by), (Ask::MyId, me)];
            log(&answers, Deed::ReachWounded, Stage::Go, &mut 0).last() == Some(&(Ask::SetMove, WALK, 0))
        };
        assert!(walks(NOBODY, 1) && walks(1, 1) && !walks(2, 1));
    }
}

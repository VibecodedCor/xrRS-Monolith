//! How stalkers go around what stands in their way. From `moving_objects_static.cpp`,
//! `static_obstacles_avoider.cpp` and `stalker_movement_manager_obstacles_path.cpp`.
//!
//! What cells an obstacle covers is in `navigation/obstacles.rs`. That NPCs wait for each other
//! (`moving_objects_dynamic.cpp`) is switched off in the C++ of every version that people play.

use super::{questions, Game};
use crate::math::scalar::i_floor;
use crate::math::{Vec3, EPS};

questions! {
    /// What the rules ask of the game.
    pub enum Ask {
        // ---- what is in the way ----
        IsIgnored,
        IsObstacle,
        /// (x, y as numbers) First part of the next question.
        Middle,
        /// (z, radius as numbers) Finds what is around there, and returns how much.
        Find,
        /// (number) How much room he needs.
        Room,
        /// (time as a number) Works out where he will be.
        Predict,
        /// (number; axis)
        Predicted,
        /// (number; thing, axis)
        Place,
        /// (number; thing)
        Radius,
        AvoidAll,

        // ---- another way? ----
        HasObstacles,
        HasArea,
        IsNew,
        HasPathFailed,
        /// (whether it goes by the time) Adds the new things to those that he knows.
        Learn,
        /// Does he go around all that he knows?
        IsUpToDate,
        /// Is there a way around all that he knows?
        CanAvoidKnown,
        AvoidKnown,
        FindNewPath,
        HasMoved,
        Keep,
        /// Looks where the things are now.
        LookAgain,
        CanAvoid,
        Restore,
        UpdateKnown,
        RefreshKnown,

        // ---- the way before he goes ----
        HasArrived,
        LookAround,
        /// Is what was found no reason to go no further?
        CanGoOn,
        Fail,
        NeedsNewPath,
        /// One second further on the way.
        Walk,
        HasFailed,
        Build,
        IsNoWay,
        /// All that he goes around.
        Forget,
        /// Is there something on the new way? See [`is_way_free`].
        IsWayBlocked,
    }
}

/// `step_to_check`, in seconds. He looks one second ahead.
const STEP: f32 = 0.5;
/// `additional_radius`
const MORE: f32 = 2.0;

fn vec(ask: impl Fn(u32) -> f32) -> Vec3 {
    Vec3::new(ask(0), ask(1), ask(2))
}

/// `ignore_predicate`
pub fn is_ignored(game: Game<Ask>) -> bool {
    game.is(Ask::IsIgnored) || !game.is(Ask::IsObstacle)
}

/// `moving_objects::query_action_static`: if something is in his way, he goes around all that is near.
pub fn look_ahead(position: Vec3, start: Vec3, target: Vec3, game: Game<Ask>) {
    let middle = start.average(target);
    let radius = target.distance_to(middle);
    let find = |radius: f32| {
        game.act_on(Ask::Middle, middle.x.to_bits(), middle.y.to_bits());
        game.ask(Ask::Find, middle.z.to_bits(), radius.to_bits())
    };
    let count = find(radius + EPS);
    if count == 0 || !is_blocked(position, target, count, game) {
        return;
    }
    find(radius + MORE + EPS);
    game.act(Ask::AvoidAll, 0);
}

/// `moving_objects::collided_static`
fn is_blocked(position: Vec3, target: Vec3, count: u32, game: Game<Ask>) -> bool {
    let room = game.float(Ask::Room);
    let is_hit = |at: Vec3| {
        (0..count).any(|thing| {
            let place = vec(|axis| game.float_of(Ask::Place, thing, axis));
            place.distance_to(at) <= game.float_of(Ask::Radius, thing, 0) + room
        })
    };
    let steps = i_floor(target.distance_to(position) / STEP + 0.5) as u32;
    (0..steps).any(|i| {
        is_hit(if i == 0 {
            position
        } else if i + 1 == steps {
            target
        } else {
            game.act(Ask::Predict, (i as f32 * STEP).to_bits());
            vec(|axis| game.float_of(Ask::Predicted, axis, 0))
        })
    })
}

/// `static_obstacles_avoider::process_query`: takes note of what was found. `is_walking`: he may take
/// another way. Returns whether he can go on.
pub fn decide(is_walking: bool, game: Game<Ask>) -> bool {
    if !has_found_more(game) {
        return !is_walking || refresh(game);
    }
    let is_up_to_date = !is_walking || game.is(Ask::IsUpToDate);
    if !game.of(Ask::Learn, is_walking as u32) {
        if is_up_to_date {
            game.act(Ask::AvoidKnown, 0);
        }
        return !is_walking || refresh(game);
    }
    if !game.is(Ask::CanAvoidKnown) {
        return is_walking && refresh(game);
    }
    game.act(Ask::AvoidKnown, 0);
    game.act(Ask::FindNewPath, 0);
    true
}

/// `static_obstacles_avoider::new_obstacles_found`
fn has_found_more(game: Game<Ask>) -> bool {
    game.is(Ask::HasObstacles) && game.is(Ask::HasArea) && (game.is(Ask::IsNew) || game.is(Ask::HasPathFailed))
}

/// `static_obstacles_avoider::refresh_objects`: has something that he goes around moved?
fn refresh(game: Game<Ask>) -> bool {
    if !game.is(Ask::HasMoved) {
        return true;
    }
    game.act(Ask::Keep, 0);
    if !game.is(Ask::LookAgain) {
        return true;
    }
    if !game.is(Ask::CanAvoid) {
        game.act(Ask::Restore, 0);
        if game.is(Ask::IsUpToDate) {
            game.act(Ask::RefreshKnown, 0);
        }
        return false;
    }
    game.act(Ask::UpdateKnown, 0);
    game.act(Ask::FindNewPath, 0);
    true
}

/// `stalker_movement_manager_obstacles::simulate_path_navigation`: walks along the way in his mind. Returns
/// whether nothing is there that he does not go around yet.
pub fn is_way_free(game: Game<Ask>) -> bool {
    while !game.is(Ask::HasArrived) {
        game.act(Ask::LookAround, 0);
        if !game.is(Ask::CanGoOn) {
            game.act(Ask::Fail, 0);
            return false;
        }
        if game.is(Ask::NeedsNewPath) {
            return false;
        }
        game.act(Ask::Walk, 0);
    }
    true
}

/// `stalker_movement_manager_obstacles::build_level_path`: looks for ways until nothing is in his way. If there
/// is none around it all, he forgets it once.
pub fn find_way(game: Game<Ask>) {
    let mut has_forgotten = false;
    loop {
        if game.is(Ask::HasFailed) {
            return;
        }
        game.act(Ask::Build, 0);
        if game.is(Ask::IsNoWay) {
            // Only once. After that he takes any way, as far as he found one then.
            if !has_forgotten {
                has_forgotten = true;
                game.act(Ask::Forget, 0);
                game.act(Ask::Build, 0);
                if game.is(Ask::IsNoWay) {
                    return;
                }
            }
        }
        if !game.is(Ask::IsWayBlocked) {
            return;
        }
    }
}

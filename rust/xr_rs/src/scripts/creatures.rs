//! What scripts ask mutants and set for them: what one knows and feels, where it lives, how it jumps and attacks, what it plays, and
//! what only burers, bloodsuckers, chimeras, controllers, poltergeists, snorks and zombies have.
//!
//! What a mutant knows, its home, its controls and what each kind can do are Rust's own (`src/mutants`), so most of this reads or
//! writes it where it lies. The engine is asked for what needs its models, covers and states, or a call that goes through the controls.
//! A number below 0 leaves a setting as it is.

use super::bind::offer::{offer, overload, New, Nothing, Pointer, Text};
use super::lua::State;
use super::objects::{name_of, object, stands, there, Name};
use super::owners::{complain, given, shown, Miss, Object, Try, G};
use super::records::{Enemy, GameObject, Home as HomeInfo, LastHit, LastSound, Movement};
use crate::leftovers::rules::behind_from;
use crate::math::Vec3;
use crate::mutants::beast::told::{face, Mutant, Told};
use crate::mutants::common::Gift;
use crate::mutants::kind::Kind;
use crate::mutants::memory::{hit_from, is_alarming};
use crate::mutants::powers::bloodsucker::Bloodsucker;
use crate::mutants::powers::burer::Burer;
use crate::mutants::powers::controller::Controller;
use crate::mutants::powers::ghost::Ghost;
use crate::mutants::powers::snork::Snork;
use crate::mutants::states::Chimera;
use core::ptr::null_mut;

/// A mutant as what it is, with what Rust has of that kind
struct Kin<T: 'static> {
    it: Told,
    own: &'static T,
}

/// What Rust has of a kind
trait OfKind: Sized + 'static {
    fn of(kind: &Kind) -> Option<&Self>;
}

macro_rules! kinds {
    ($($what:ident: $of:ident),*) => {
        $(impl OfKind for $what {
            fn of(kind: &Kind) -> Option<&Self> {
                kind.$of()
            }
        })*
    };
}
kinds! { Bloodsucker: sucker, Burer: burer, Chimera: chimera, Controller: controller, Ghost: ghost, Snork: snork }

/// `EControlType`
mod control {
    pub const TURNING_JUMP: u32 = 7;
    pub const RUN_ATTACK: u32 = 8;
    pub const THREAT: u32 = 9;
}

const NO_CELL: u32 = u32::MAX;
/// `CAI_Bloodsucker::full_visibility`
const SEEN: i32 = 2;

unsafe fn mutant(o: *mut Object) -> Option<Mutant> {
    Told::of(o.cast()).map(Told::shows)
}

/// Does something with a mutant, or says that it is none.
unsafe fn with<T>(g: G, miss: Miss, otherwise: T, does: impl FnOnce(Mutant) -> T) -> Try<T> {
    let o = object(g)?;
    Ok(match mutant(o) {
        Some(it) => does(it),
        None => {
            miss.tell(o);
            otherwise
        }
    })
}

/// The same for functions that also answer for what is gone
unsafe fn quietly<T>(g: G, miss: Miss, otherwise: T, does: impl FnOnce(Mutant) -> T) -> T {
    match there(g).and_then(|o| mutant(o)) {
        Some(it) => does(it),
        None => {
            // No line of these names the object.
            miss.tell(null_mut());
            otherwise
        }
    }
}

unsafe fn kin<T: OfKind>(o: *mut Object) -> Option<Kin<T>> {
    let it = Told::of(o.cast())?;
    Some(Kin { it, own: T::of(it.kind()?)? })
}

unsafe fn of_kind<K: OfKind, T>(g: G, miss: Miss, otherwise: T, does: impl FnOnce(Kin<K>) -> T) -> Try<T> {
    let o = object(g)?;
    Ok(match kin(o) {
        Some(it) => does(it),
        None => {
            miss.tell(o);
            otherwise
        }
    })
}

unsafe fn quietly_of_kind<K: OfKind, T>(g: G, miss: Miss, otherwise: T, does: impl FnOnce(Kin<K>) -> T) -> T {
    match there(g).and_then(|o| kin(o)) {
        Some(it) => does(it),
        None => {
            miss.tell(null_mut());
            otherwise
        }
    }
}

// ---- what a mutant knows ----

unsafe fn last_sound(g: G) -> Try<New<LastSound>> {
    let none = LastSound { who: Pointer(null_mut()), position: Vec3::ZERO, power: 0.0, time: 0, dangerous: 0, kind: 0, count: 0 };
    with(g, Miss::Member("CScriptGameObject", "GetSoundInfo"), None, |it| it.knows.noise()).map(|noise| {
        New(noise.map_or(none, |(noise, count)| LastSound {
            who: Pointer(face(noise.who)),
            position: noise.place,
            power: noise.power,
            time: noise.time as i32,
            dangerous: is_alarming(noise.danger).into(),
            kind: noise.danger as i32,
            count: count as i32,
        }))
    })
}

unsafe fn last_hit(g: G) -> Try<New<LastHit>> {
    let none = LastHit { who: Pointer(null_mut()), direction: Vec3::new(0.0, 0.0, 1.0), time: 0, position: Vec3::ZERO, count: 0 };
    let hit = with(g, Miss::Member("CScriptGameObject", "GetMonsterHitInfo"), None, |it| {
        it.knows.hit().map(|(hit, count)| {
            let looks = it.it.looks();
            LastHit {
                who: Pointer(hit.map_or(null_mut(), |hit| face(hit.who))),
                direction: hit.map_or(looks, |hit| hit_from(looks, hit.side)),
                time: hit.map_or(0, |hit| hit.time as i32),
                position: hit.map_or(Vec3::ZERO, |hit| hit.place),
                count: count as i32,
            }
        })
    });
    hit.map(|hit| New(hit.unwrap_or(none)))
}

unsafe fn enemy(g: G) -> Try<New<Enemy>> {
    let none = Enemy {
        enemy: Pointer(null_mut()),
        position: Vec3::ZERO,
        vertex: NO_CELL,
        time_last_seen: 0,
        count: 0,
        my_vertex: NO_CELL,
        its_vertex: NO_CELL,
    };
    with(g, Miss::Line("CScriptGameObject : cannot access class member GetMonsterEnemyInfo!"), none, |it| {
        let (who, position, [vertex, my_vertex, its_vertex], time) = it.knows.chosen();
        Enemy {
            enemy: Pointer(face(who)),
            position,
            vertex,
            time_last_seen: time as i32,
            count: it.knows.count_enemies() as i32,
            my_vertex,
            its_vertex,
        }
    })
    .map(New)
}

unsafe fn home(g: G) -> Try<New<HomeInfo>> {
    let o = object(g)?;
    let Some(home) = mutant(o).map(|it| it.home) else {
        complain("CScriptGameObject : cannot access class member GetMonsterHomeInfo!".into());
        return Ok(New(HomeInfo {
            point: Vec3::ZERO,
            radius_min: 0.0,
            radius_mid: 0.0,
            radius_max: 0.0,
            aggressive: false,
            has_home: false,
            at_home: false,
        }));
    };
    let (point, [radius_min, radius_mid, radius_max], aggressive, has_home, at_home) = home.told(stands(o).0);
    Ok(New(HomeInfo { point, radius_min, radius_mid, radius_max, aggressive, has_home, at_home }))
}

unsafe fn movement(g: G) -> Try<New<Movement>> {
    let none =
        Movement { velocity_current: 0.0, velocity_target: 0.0, real_velocity: 0.0, path_completed: false, path_actual: false, path_capturer: -1 };
    with(g, Miss::Line("CScriptGameObject : cannot access class member GetMonsterMovementInfo!"), none, |it| {
        let (velocity_current, velocity_target) = it.controls.speeds();
        let (path_completed, path_actual, real_velocity) = it.it.goes();
        let path_capturer = it.controls.captor_of_path().map_or(-1, |by| by as i32);
        Movement { velocity_current, velocity_target, real_velocity, path_completed, path_actual, path_capturer }
    })
    .map(New)
}

// ---- what a script has it do ----

/// `CBaseMonster : cannot access class member try_monster_jump!`
macro_rules! no_mutant {
    ($member:literal) => {
        Miss::Line(concat!("CBaseMonster : cannot access class member ", $member, "!"))
    };
}

unsafe fn influence(g: G, miss: Miss, aura: usize) -> Try<f32> {
    with(g, miss, -1.0, |it| it.auras[aura].power(it.it.to_actor()))
}

unsafe fn ability(g: G, miss: Miss, which: Gift) -> Try<bool> {
    with(g, miss, false, |it| it.common.can(which))
}

unsafe fn try_control(g: G, miss: Miss, control: u32) -> Try<bool> {
    with(g, miss, false, |it| it.it.try_control(control))
}

/// A script takes one of the parts that move the mutant, but none from another script and none in a jump.
unsafe fn capture(it: Mutant, control: u32) -> bool {
    if it.it.is_scripted() || it.controls.is_body_taken() || !it.controls.has_part(control) {
        return false;
    }
    it.it.capture(control);
    it.controls.is_scripts(control)
}

unsafe fn release(it: Mutant, control: u32) -> bool {
    if !it.controls.has_part(control) {
        return false;
    }
    it.it.release(control);
    !it.controls.is_scripts(control)
}

unsafe fn set_aura(it: Mutant, name: Text, params: [f32; 4]) {
    let aura = match shown(name).as_str() {
        "psy" => 0,
        "radiation" => 1,
        "fire" => 2,
        "base" => 3,
        _ => return complain("CBaseMonster : unknown aura name for set_monster_aura_params!".into()),
    };
    it.auras[aura].set(params);
}

/// # Safety
/// `l` is a state in which C++ has registered the class `game_object`, and `with_host` what the engine has.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scripts_offer_creatures(l: *mut State) {
    use Miss::{Line, Member, Quiet};

    macro_rules! functions {
        ($($name:literal => $(|$g:ident $(, $a:ident: $t:ty)*| $does:expr),+;)*) => {
            vec![$(($name, vec![$(overload(|$g: G $(, $a: $t)*| unsafe { $does })),+])),*]
        };
    }
    /// Does something with a mutant.
    macro_rules! tell_it {
        ($g:ident, $miss:expr, |$it:ident| $does:expr) => {
            with($g, $miss, Nothing, |$it| {
                $does;
                Nothing
            })
        };
    }
    macro_rules! tell_quietly {
        ($g:ident, $miss:expr, |$it:ident| $does:expr) => {
            quietly($g, $miss, Nothing, |$it| {
                $does;
                Nothing
            })
        };
    }
    /// The same with one of a kind
    macro_rules! tell_kin {
        ($g:ident, $kind:ident, $miss:expr, |$it:ident| $does:expr) => {
            of_kind($g, $miss, Nothing, |$it: Kin<$kind>| {
                $does;
                Nothing
            })
        };
    }
    /// `CController : cannot access class member set_controller_stamina_hit!`
    macro_rules! no_kin {
        ($class:literal, $member:literal) => {
            Line(concat!($class, " : cannot access class member ", $member, "!"))
        };
    }

    let functions = functions! {
        // What it is and feels
        c"get_monster_state" => |g| {
            let mut state = -1;
            if !mutant(object(g)?).is_some_and(|it| it.it.state(&mut state)) {
                complain("CBaseMonster : cannot access class member get_monster_state!".into());
            }
            Try::Ok(f64::from(state))
        };
        c"get_monster_rank" => |g| with(g, no_mutant!("get_monster_rank"), -1, |it| it.it.rank()).map(f64::from);
        c"get_monster_morale" => |g| with(g, no_mutant!("get_monster_morale"), -1.0, |it| it.knows.feels());
        c"get_sound_info" => |g| last_sound(g);
        c"get_monster_hit_info" => |g| last_hit(g);
        c"get_monster_enemy_info" => |g| enemy(g);
        c"get_monster_home_info" => |g| home(g);
        c"get_monster_movement_info" => |g| movement(g);
        c"get_psy_influence" => |g| influence(g, no_mutant!("get_psy_influence"), 0);
        c"get_radiation_influence" => |g| influence(g, no_mutant!("get_radiation_influence"), 1);
        c"get_fire_influence" => |g| influence(g, no_mutant!("get_fire_influence"), 2);
        c"set_monster_aura_params" => |g, name: Text, linear: f32, quadratic: f32, power: f32, distance: f32|
            tell_it!(g, no_mutant!("set_monster_aura_params"), |it| set_aura(it, name, [linear, quadratic, power, distance]));
        c"ability_invisibility" => |g| ability(g, no_mutant!("ability_invisibility"), Gift::Invisibility);
        c"ability_can_drag" => |g| ability(g, no_mutant!("ability_can_drag"), Gift::Drag);
        c"ability_psi_attack" => |g| ability(g, no_mutant!("ability_psi_attack"), Gift::PsiAttack);
        c"ability_earthquake" => |g| ability(g, no_mutant!("ability_earthquake"), Gift::Earthquake);
        c"ability_can_jump" => |g| with(g, no_mutant!("ability_can_jump"), false, |_| false);
        c"ability_distant_feel" => |g| ability(g, no_mutant!("ability_distant_feel"), Gift::FeelsFar);
        c"ability_run_attack" => |g| with(g, no_mutant!("ability_run_attack"), false, |_| false);
        c"ability_rotation_jump" => |g| with(g, no_mutant!("ability_rotation_jump"), false, |_| false);
        c"ability_jump_over_physics" => |g| ability(g, no_mutant!("ability_jump_over_physics"), Gift::JumpsOverPhysics);
        c"skip_transfer_enemy" => |g, on: bool| tell_quietly!(g, Quiet, |it| it.common.keeps_enemies.set(on));
        c"set_max_hear_dist" => |g, distance: f32| tell_it!(g, Quiet, |it| it.common.hears_up_to.set(distance));
        c"restore_max_hear_dist" => |g| tell_it!(g, Quiet, |it| it.common.hears_up_to.set(-1.0));
        c"berserk" => |g| quietly(g, Quiet, Nothing, |_| Nothing); // It does nothing.
        c"set_custom_panic_threshold" => |g, value: f32| tell_quietly!(g, Quiet, |it| (*it.panic)[0] = value);
        c"set_default_panic_threshold" => |g| tell_quietly!(g, Quiet, |it| (*it.panic)[0] = (*it.panic)[1]);
        c"set_force_anti_aim" => |g, on: bool|
            tell_quietly!(g, Line("object is not CBaseMonster to call set_force_anti_aim"), |it| it.common.is_defence_forced.set(on));
        c"get_force_anti_aim" => |g|
            quietly(g, Line("object is not CBaseMonster to call get_force_anti_aim"), false, |it| it.common.is_defence_forced.get());

        // Where it lives and goes
        c"set_home" =>
            |g, path: Text, least: f32, most: f32, is_aggressive: bool, middle: f32|
                tell_quietly!(g, Quiet, |it| it.it.live_on_path(path, &[least, most, middle], is_aggressive)),
            |g, cell: u32, least: f32, most: f32, is_aggressive: bool, middle: f32|
                tell_quietly!(g, Quiet, |it| it.it.live_at(cell, &[least, most, middle], is_aggressive));
        c"remove_home" => |g| tell_quietly!(g, Quiet, |it| it.it.no_home());
        c"get_monster_cover_vertex" => |g, enemy: Vec3, least: f32, most: f32| {
            let mut cell = NO_CELL;
            if !mutant(object(g)?).is_some_and(|it| it.it.cover(&enemy, least, most, &mut cell)) {
                complain("CBaseMonster : cannot access class member get_monster_cover_vertex!".into());
            }
            Try::Ok(f64::from(cell))
        };
        c"set_monster_dest" => |g, place: Vec3| tell_it!(g, no_mutant!("set_monster_dest"), |it| it.controls.send(Some(place)));
        c"clear_monster_dest" => |g| tell_it!(g, no_mutant!("clear_monster_dest"), |it| it.controls.send(None));
        c"set_monster_turn_factor" => |g, factor: f32|
            tell_it!(g, no_mutant!("set_monster_turn_factor"), |it| it.controls.set_turn_factor(factor));

        // How it jumps and attacks
        c"is_monster_jumping" => |g| with(g, no_mutant!("is_monster_jumping"), false, |it| it.controls.is_jumping());
        // `EFlags` of control_jump.h of the jump it is in: 2 comes without a warning, 256 steers at its enemy. 0 while it does not jump.
        c"get_monster_jump_flags" => |g|
            with(g, no_mutant!("get_monster_jump_flags"), 0, |it| it.controls.jump_flags()).map(f64::from);
        c"set_monster_jump_params" => |g, least: f32, most: f32, angle: f32, height: f32, delay: f32|
            tell_it!(g, no_mutant!("set_monster_jump_params"), |it| {
                if !it.controls.set_jump_reach([least, most, angle, height, delay]) {
                    complain("CBaseMonster : no jump control for set_monster_jump_params!".into());
                }
            });
        // These flags come on top of the ones its attack chose. With an aim of 0 or more, that is how strongly it steers in the air:
        // most configs have 0 there, and then the flag alone steers nothing.
        c"set_monster_jump_flags" => |g, aims: bool, prepares_in_move: bool, skips_ground: bool, aim: f32|
            tell_it!(g, no_mutant!("set_monster_jump_flags"), |it| {
                if !it.controls.want_jumps(aims, prepares_in_move, skips_ground, aim) {
                    complain("CBaseMonster : no jump control for set_monster_jump_flags!".into());
                }
            });
        c"set_monster_run_attack_params" => |g, least: f32, most: f32, least_delay: f32, most_delay: f32|
            tell_it!(g, no_mutant!("set_monster_run_attack_params"), |it| {
                if !it.controls.set_run_attack([least, most], [least_delay, most_delay]) {
                    complain("CBaseMonster : no run-attack control for set_monster_run_attack_params!".into());
                }
            });
        c"set_monster_attack_dist" => |g, usual: f32, farthest: f32|
            tell_it!(g, no_mutant!("set_monster_attack_dist"), |it| it.melee.set_reach(usual, farthest));
        c"can_attack_on_move" => |g| with(g, no_mutant!("can_attack_on_move"), false, |it| (*it.attack_on_move).enabled);
        c"set_monster_attack_on_move_params" => |g, longest: f32, far: f32, prepare: f32, prepare_time: f32, attack: f32, side: f32, ahead: f32|
            tell_it!(g, no_mutant!("set_monster_attack_on_move_params"), |it|
                (*it.attack_on_move).take([longest, far, prepare, prepare_time, attack, side, ahead]));
        c"set_monster_melee_strike" => |g, left: Text, right: Text, arc: f32| tell_it!(g, Quiet, |it| {
            if it.it.set_strikes(left, right) {
                let behind = behind_from(arc);
                if behind > 0.0 {
                    it.common.melee_angle.set(behind);
                }
            }
        });
        c"try_monster_jump" => |g, place: Vec3, force: f32, skips_prepare: bool|
            with(g, no_mutant!("try_monster_jump"), false, |it| it.it.try_jump(&place, force, skips_prepare));
        c"try_monster_rotation_jump" => |g| try_control(g, no_mutant!("try_monster_rotation_jump"), control::TURNING_JUMP);
        c"try_monster_run_attack" => |g| try_control(g, no_mutant!("try_monster_run_attack"), control::RUN_ATTACK);
        c"try_monster_threaten" => |g| try_control(g, no_mutant!("try_monster_threaten"), control::THREAT);
        c"monster_capture_control" => |g, control: i32|
            with(g, no_mutant!("monster_capture_control"), false, |it| capture(it, control as u32));
        c"monster_release_control" => |g, control: i32|
            with(g, no_mutant!("monster_release_control"), false, |it| release(it, control as u32));

        // What it plays
        c"set_override_animation" =>
            |g, name: Text| tell_quietly!(g, Line("set_override_animation: object is not of CBaseMonster class!"), |it|
                it.it.order_animation_named(name)),
            |g, animation: u32, variant: u32| tell_quietly!(g, Line("set_override_animation: object is not of CBaseMonster class!"), |it|
                it.it.order_animation(animation, variant));
        c"clear_override_animation" => |g|
            tell_quietly!(g, Line("clear_override_animation: object is not of CBaseMonster class!"), |it| it.controls.play_what_it_wants());

        // Bloodsuckers
        c"force_visibility_state" => |g, state: i32|
            tell_kin!(g, Bloodsucker, Member("CAI_Bloodsucker", "force_visibility_state"), |it| it.it.show_sucker(state));
        c"get_visibility_state" => |g|
            of_kind(g, Member("CAI_Bloodsucker", "get_visibility_state"), SEEN, |it: Kin<Bloodsucker>| it.own.shows())
                .map(f64::from);
        c"set_bloodsucker_vis_timing" => |g, delay: f32|
            tell_kin!(g, Bloodsucker, no_kin!("CAI_Bloodsucker", "set_bloodsucker_vis_timing"), |it| it.own.set_visibility_delay(delay));
        c"bloodsucker_set_force_vampire" => |g, on: bool|
            tell_kin!(g, Bloodsucker, no_kin!("CAI_Bloodsucker", "bloodsucker_set_force_vampire"), |it| it.own.is_forced_to_drink.set(on));
        c"bloodsucker_get_force_vampire" => |g|
            of_kind(g, Quiet, false, |it: Kin<Bloodsucker>| it.own.is_forced_to_drink.get());
        c"bloodsucker_set_veto_vampire" => |g, on: bool|
            tell_kin!(g, Bloodsucker, no_kin!("CAI_Bloodsucker", "bloodsucker_set_veto_vampire"), |it| it.own.may_not_drink.set(on));
        c"bloodsucker_get_veto_vampire" => |g|
            of_kind(g, Quiet, false, |it: Kin<Bloodsucker>| it.own.may_not_drink.get());
        c"force_stand_sleep_animation" => |g, variant: u32|
            tell_kin!(g, Bloodsucker, Member("CAI_Bloodsucker", "force_stand_sleep_animation"), |it| it.it.sleep_sucker(variant));
        c"release_stand_sleep_animation" => |g| {
            let o = object(g)?;
            match kin::<Bloodsucker>(o).and_then(|_| mutant(o)) {
                Some(it) => it.controls.play_what_it_wants(),
                None => Member("CAI_Bloodsucker", "release_stand_sleep_animation").tell(o),
            }
            Try::Ok(Nothing)
        };
        c"set_invisible" => |g, on: bool|
            tell_kin!(g, Bloodsucker, Member("CAI_Bloodsucker", "set_invisible"), |it| it.it.hides(on));
        // It has done nothing for long.
        c"set_manual_invisibility" => |g, _on: bool|
            tell_kin!(g, Bloodsucker, Member("CAI_Bloodsucker", "set_manual_invisibility"), |_it| ());
        c"set_alien_control" => |g, on: bool|
            tell_kin!(g, Bloodsucker, Member("CAI_Bloodsucker", "set_alien_control"), |it| it.it.lends_eyes(on));
        c"set_vis_state" => |g, state: f32|
            tell_kin!(g, Bloodsucker, Member("CAI_Bloodsucker", "set_vis_state"), |it| {
                if state == 1.0 || state == -1.0 {
                    it.it.is_predator(state == -1.0);
                }
            });
        c"set_collision_off" => |g, on: bool|
            tell_kin!(g, Bloodsucker, Member("CAI_Bloodsucker", "off_collision"), |it| it.own.has_no_body.set(on));
        c"set_enemy" => |g, whom: Pointer<GameObject>| {
            let o = object(g)?;
            match kin::<Bloodsucker>(o) {
                Some(it) => it.it.fight(given(whom)?.cast()),
                None => Member("CAI_Bloodsucker", "set_enemy").tell(o),
            }
            Try::Ok(Nothing)
        };
        c"set_capture_anim" => |g, whom: Pointer<GameObject>, animation: Text, place: Vec3, force: f32| {
            match kin::<Bloodsucker>(object(g)?) {
                Some(it) => it.it.drag(given(whom)?.cast(), animation, &place, force),
                None => complain("bloodsucker_drag_jump: CScriptGameObject : cannot process drag, anim, jump for CAI_Bloodsucker!".into()),
            }
            Try::Ok(Nothing)
        };

        // Burers
        c"burer_set_force_gravi_attack" => |g, on: bool|
            quietly_of_kind(g, Line("object is not CBurer to call burer_set_force_gravi_attack"), Nothing, |it: Kin<Burer>| {
                it.own.wave_is_forced.set(on);
                Nothing
            });
        c"burer_get_force_gravi_attack" => |g|
            quietly_of_kind(g, Line("object is not CBurer to call burer_get_force_gravi_attack"), false, |it: Kin<Burer>|
                it.own.wave_is_forced.get());
        // Unlike with force, it still has to see and face its enemy in reach, and raises its shield first. Only the cooldown does not count.
        // It forgets the request when it strikes.
        c"burer_set_request_gravi_attack" => |g, on: bool|
            quietly_of_kind(g, Line("object is not CBurer to call burer_set_request_gravi_attack"), Nothing, |it: Kin<Burer>| {
                it.own.wave_is_asked.set(on);
                Nothing
            });
        c"burer_get_request_gravi_attack" => |g|
            quietly_of_kind(g, Line("object is not CBurer to call burer_get_request_gravi_attack"), false, |it: Kin<Burer>|
                it.own.wave_is_asked.get());
        c"get_burer_shield_active" => |g| of_kind(g, Quiet, false, |it: Kin<Burer>| it.own.is_shielded.get());
        c"set_burer_gravi_params" => |g, cooldown: f32, least: f32, most: f32, speed: f32, radius: f32, power: f32|
            tell_kin!(g, Burer, no_kin!("CBurer", "set_burer_gravi_params"), |it| it.own.set_wave([cooldown, least, most, speed, radius, power]));
        c"set_burer_tele_params" => |g, most_things: i32, radius: f32, least: f32, most: f32, speed: f32|
            tell_kin!(g, Burer, no_kin!("CBurer", "set_burer_tele_params"), |it| it.own.set_lifting(most_things, [radius, least, most, speed]));
        // When it raises the shield is its own matter: it lost about 1 % of its health, and the cooldown is over.
        c"set_burer_shield_params" => |g, cooldown: f32, time: f32|
            tell_kin!(g, Burer, no_kin!("CBurer", "set_burer_shield_params"), |it| it.own.set_shield(cooldown, time));

        // Chimeras
        // 1 as it circles its enemy, 2 as it winds up for the leap, 0 outside of a fight
        c"get_chimera_attack_phase" => |g| of_kind(g, Quiet, 0, |it: Kin<Chimera>| it.own.phase.get() as i32).map(f64::from);
        c"set_chimera_attack_params" => |g, radius: f32, prepare_time: f32, attack_time: f32, prepare_jumps: i32, attack_jumps: i32|
            tell_kin!(g, Chimera, no_kin!("CChimera", "set_chimera_attack_params"), |it|
                it.own.set_attack([radius, prepare_time, attack_time], prepare_jumps, attack_jumps));

        // Controllers
        c"set_controller_tube_params" => |g, damage: f32, see_time: f32, delay: f32, distance: f32|
            tell_kin!(g, Controller, no_kin!("CController", "set_controller_tube_params"), |it| it.own.set_pull([damage, see_time, delay, distance]));
        c"set_controller_stamina_hit" => |g, value: f32|
            tell_kin!(g, Controller, no_kin!("CController", "set_controller_stamina_hit"), |it| it.own.set_stamina_hit(value));
        // Only if it could do it by itself: it has seen its enemy long enough, is far enough and ready.
        c"try_controller_tube" => |g|
            of_kind(g, no_kin!("CController", "try_controller_tube"), false, |it: Kin<Controller>| it.it.pull());
        // It no longer does it by itself, but `try_controller_tube` works.
        c"controller_set_veto_tube" => |g, on: bool|
            tell_kin!(g, Controller, no_kin!("CController", "controller_set_veto_tube"), |it| it.own.is_vetoed.set(on));
        c"controller_get_veto_tube" => |g| of_kind(g, Quiet, false, |it: Kin<Controller>| it.own.is_vetoed.get());

        // Poltergeists
        c"poltergeist_set_actor_ignore" => |g, on: bool|
            quietly_of_kind(g, Line("object is not Poltergeist to call poltergeist_set_actor_ignore"), Nothing, |it: Kin<Ghost>| {
                it.own.ignores_actor.set(on);
                Nothing
            });
        c"poltergeist_get_actor_ignore" => |g|
            quietly_of_kind(g, Line("object is not Poltergeist to call poltergeist_get_actor_ignore"), false, |it: Kin<Ghost>|
                it.own.ignores_actor.get());
        c"get_poltergeist_hidden" => |g| of_kind(g, Quiet, false, |it: Kin<Ghost>| it.it.is_hidden());
        c"get_poltergeist_subtype" => |g| of_kind(g, Quiet, 0, |it: Kin<Ghost>| it.it.ghost_attacks()).map(f64::from);
        c"set_poltergeist_detection_params" => |g, near: f32, far: f32, far_range: f32, speed: f32, loose_speed: f32|
            of_kind(g, no_kin!("CPoltergeist", "set_poltergeist_detection_params"), Nothing, |it: Kin<Ghost>| {
                it.own.set_detection([near, far, far_range, speed, loose_speed]);
                Nothing
            });
        c"set_poltergeist_height_params" => |g, least: f32, most: f32, speed: f32, least_time: f32, most_time: f32|
            of_kind(g, no_kin!("CPoltergeist", "set_poltergeist_height_params"), Nothing, |it: Kin<Ghost>| {
                it.own.set_heights([least, most, speed, least_time, most_time]);
                Nothing
            });

        // Snorks and zombies
        // For one roar: roaring takes it away again. The game itself never allows it.
        c"set_snork_roar_enabled" => |g, on: bool|
            tell_kin!(g, Snork, no_kin!("CSnork", "set_snork_roar_enabled"), |it| it.own.may_roar.set(on));
        c"get_snork_roar_enabled" => |g| of_kind(g, Quiet, false, |it: Kin<Snork>| it.own.may_roar.get());
        c"fake_death_fall_down" => |g|
            zombie(g, "fake_death_fall_down").map(|it| it.is_some_and(|it| it.fall()));
        c"fake_death_stand_up" => |g| zombie(g, "fake_death_stand_up").map(|it| {
            it.into_iter().for_each(|it| it.rise());
            Nothing
        });
    };
    offer::<GameObject>(l, functions);
}

/// Rust has nothing of a zombie that scripts want.
unsafe fn zombie(g: G, member: &str) -> Try<Option<Told>> {
    let o = object(g)?;
    let it = Told::of(o.cast()).filter(|it| it.is_zombie());
    if it.is_none() {
        complain(format!("CZombie [{}]: cannot access class member {member}!", shown(name_of(o, Name::Section))));
    }
    Ok(it)
}

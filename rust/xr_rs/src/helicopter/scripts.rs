//! What scripts ask the helicopter, and tell it to do: `CHelicopter`
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::Heli;
use crate::creatures::{health, set_health};
use crate::level_space;
use crate::math::Vec3;
use crate::scripts::bind::offer::{offer, offer_fields, only_read, property, ByValue, New, Pointer, Text, There};
use crate::scripts::game_class::{done, functions, game_class, GameClass};
use crate::scripts::listeners::there;
use crate::scripts::lua::State;
use crate::scripts::records::GameObject;

game_class! {
    /// `CHelicopter`
    ForHeli = "CHelicopter@";
}

unsafe fn heli(it: *mut ForHeli) -> Result<*mut Heli, &'static str> {
    ForHeli::whole::<Heli>(it).ok_or("there is no helicopter")
}

/// # Safety
/// `l` is a state in which the class is registered.
pub unsafe fn offer_helicopters(l: *mut State) {
    ForHeli::begin(l);
    offer::<ForHeli>(l, functions! { ForHeli, heli;
        c"GetState" => |it| f64::from((*it).state as i32);
        c"GetMovementState" => |it| f64::from((*it).movement.kind as i32);
        c"GetHuntState" => |it| f64::from((*it).enemy.kind as i32);
        c"GetBodyState" => |it| f64::from((*it).body.kind as i32);
        c"GetfHealth" => |it| health((*it).me.object);
        c"SetfHealth" => |it, to: f32| { set_health((*it).me.object, to); to };
        c"Die" => |it| done!(super::die(it));
        c"StartFlame" => |it| done!(super::burn(it));
        c"Explode" => |it| done!(super::explode(it));
        c"TurnLighting" => |it, on: bool| done!(super::shine(it, on));
        c"TurnEngineSound" => |it, on: bool| done!(super::hum(it, on));

        // Flying
        c"GetCurrVelocity" => |it| (*it).movement.speed;
        c"GetCurrVelocityVec" => |it| New(Vec3::from_hp((*it).movement.heading, (*it).movement.pitch).normalize_safe());
        c"GetMaxVelocity" => |it| (*it).movement.max_speed;
        c"SetMaxVelocity" => |it, to: f32| done!((*it).movement.max_speed = to);
        c"SetLinearAcc" => |it, forward: f32, back: f32| done!(((*it).movement.speeds_up, (*it).movement.slows_down) = (forward, back));
        c"GetSpeedInDestPoint" => |it, _unused: f32| super::speed_there(it);
        c"SetSpeedInDestPoint" => |it, to: f32| done!((*it).movement.speed_there = to);
        c"GetOnPointRangeDist" => |it| (*it).movement.range;
        c"SetOnPointRangeDist" => |it, to: f32| done!((*it).movement.range = to);
        c"GetDistanceToDestPosition" => |it| (*it).movement.target.distance_to((*it).movement.place);
        c"GetRealAltitude" => |it| super::altitude(it);
        c"GetSafeAltitude" => |it| level_space::bounds().max.y + (*it).movement.safe_height;
        c"SetDestPosition" => |it, place: There<Pointer<Vec3>>| done!(super::fly_to(it, *place.0.0));
        c"GoPatrolByPatrolPath" => |it, path: Text, first: i32| done!(super::fly_along(it, path.bytes(), first));
        c"GoPatrolByRoundPath" => |it, center: ByValue<Vec3>, radius: f32, clockwise: bool| done!(super::fly_circle(it, center.0, radius, clockwise));
        c"LookAtPoint" => |it, place: ByValue<Vec3>, on: bool| done!(super::look_at(it, place.0, on));

        // Hunting
        c"SetEnemy" => |it, whom: Pointer<GameObject>| {
            let whom = there(whom.0).ok_or("SetEnemy: there is no such object")?;
            done!(super::hunt(it, whom.id()))
        }, |it, place: There<Pointer<Vec3>>| done!(super::shoot_at(it, *place.0.0));
        c"ClearEnemy" => |it| done!(super::hunt_nobody(it));
        c"isVisible" => |it, whom: Pointer<GameObject>| super::sees(it, there(whom.0).ok_or("isVisible: there is no such object")?);
        c"SetBarrelDirTolerance" => |it, to: f32| done!((*it).gun_tolerance = to);
        c"SetFireTrailLength" => |it, to: f32| done!((*it).enemy.longest_trail = to);
        c"UseFireTrail" => |it| (*it).enemy.has_trail, |it, on: bool| done!(super::use_trail(it, on));
    });

    /// A helicopter always has its part here.
    unsafe fn of(it: *mut ForHeli) -> *mut Heli {
        ForHeli::whole(it).expect("a helicopter is Rust")
    }
    macro_rules! changes {
        ($name:literal, $kind:ty, $($field:tt)+) => {
            property($name, |it: *mut ForHeli| unsafe { (*of(it)).$($field)+ }, |it: *mut ForHeli, to: $kind| unsafe { (*of(it)).$($field)+ = to })
        };
    }
    macro_rules! shows {
        ($name:literal, $field:ident) => {
            only_read($name, |it: *mut ForHeli| unsafe { (*of(it)).$field })
        };
    }
    offer_fields::<ForHeli>(l, vec![
        changes!(c"m_use_rocket_on_attack", bool, uses_rockets),
        changes!(c"m_use_mgun_on_attack", bool, uses_gun),
        property(
            c"m_time_between_rocket_attack",
            |it: *mut ForHeli| unsafe { f64::from((*of(it)).rocket_pause) },
            |it: *mut ForHeli, to: u32| unsafe { (*of(it)).rocket_pause = to },
        ),
        changes!(c"m_syncronize_rocket", bool, both_sides),
        shows!(c"m_flame_started", is_smoking),
        shows!(c"m_light_started", has_light),
        shows!(c"m_exploded", has_exploded),
        shows!(c"m_dead", is_dead),
        changes!(c"m_min_rocket_dist", f32, rocket_range.x),
        changes!(c"m_max_rocket_dist", f32, rocket_range.y),
        changes!(c"m_min_mgun_dist", f32, gun_range.x),
        changes!(c"m_max_mgun_dist", f32, gun_range.y),
    ]);
}

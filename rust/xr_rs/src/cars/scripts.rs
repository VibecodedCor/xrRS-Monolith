//! What scripts ask cars, and tell them to do: `CCar`, with what they know of `explosive`
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::{doors::What as Door, life, rules, sight, Car, What};
use crate::creatures::{health, set_health};
use crate::items::explosion;
use crate::math::Vec3;
use crate::object::Object;
use crate::scripts::bind::offer::{offer, ByValue, New, Pointer, Text, There};
use crate::scripts::game_class::{done, functions, game_class, GameClass};
use crate::scripts::listeners::there;
use crate::scripts::lua::State;
use crate::scripts::records::GameObject;
use crate::vehicles::seats;
use core::ffi::CStr;

game_class! {
    /// `CCar`
    ForCar = "CCar@";
}

unsafe fn car(it: *mut ForCar) -> Result<*mut Car, &'static str> {
    ForCar::whole::<Car>(it).ok_or("there is no car")
}

unsafe fn me(c: *mut Car) -> Object {
    (*c).me.object
}

/// `SetParam`: its gun shall look at a place.
pub(crate) unsafe fn aim(c: *mut Car, how: i32, at: Vec3) {
    const PLACE: i32 = 2; // `eWpnDesiredPos`
    if how == PLACE {
        life::aim_gun_at(c, at);
    }
}

/// # Safety
/// `l` is a state in which the class is registered.
pub unsafe fn offer_cars(l: *mut State) {
    ForCar::begin(l);
    offer::<ForCar>(l, functions! { ForCar, car;
        // The engine and the gears
        c"StartEngine" => |c| done!(super::act(c, What::StartEngine));
        c"StopEngine" => |c| done!(super::act(c, What::StopEngine));
        c"IsActiveEngine" => |c| (*c).is_on;
        c"EnginePower" => |c| super::power_now(c);
        c"EngineCurTorque" => |c| (*c).power / (*c).rpm;
        c"GetRPM" => |c| (*c).rpm;
        c"SetRPM" => |c, to: f32| done!((*c).rpm = to);
        c"TransmissionUp" => |c| done!(super::act(c, What::GearUp));
        c"TransmissionDown" => |c| done!(super::act(c, What::GearDown));
        c"Transmission" => |c, gear: u64| done!(super::change_gear(c, gear as u32));
        c"CurrentTransmission" => |c| f64::from((*c).gear);
        c"RefWheelMaxSpeed" => |c| (*c).max_rpm / (*c).ratio;

        // Driving
        c"CurrentVel" => |c| New(life::velocity(c, false));
        c"GetSpeed" => |c| life::speed(c);
        c"SetTargetSpeed" => |c, meters_a_second: f32| done!(((*c).target, (*c).keeps_speed) = (meters_a_second, true));
        c"ClearTargetSpeed" => |c| done!((*c).keeps_speed = false);
        c"SetThrottle" => |c, part: f32| done!((*c).throttle = if part < 0.0 { 0.0 } else if part > 1.0 { 1.0 } else { part });
        c"SetSteer" => |c, part: f32| done!(super::steer(c, rules::steer_to(part)));
        c"HandBreak" => |c| done!(super::act(c, What::HandBrake));
        c"ReleaseHandBreak" => |c| done!(super::act(c, What::ReleaseHandBrake));
        c"GetWheelFriction" => |c| (&(*c).wheels).first().map_or(0.0, |wheel| wheel.grip.friction);
        c"SetWheelFriction" => |c, as_many_times: f32| done!((&mut (*c).wheels).iter_mut().for_each(|wheel| wheel.grip.friction = as_many_times));

        // Fuel
        c"GetfFuel" => |c| (*c).fuel;
        c"SetfFuel" => |c, to: f32| done!((*c).fuel = to);
        c"GetfFuelTank" => |c| (*c).tank;
        c"SetfFuelTank" => |c, to: f32| done!((*c).tank = to);
        c"GetfFuelConsumption" => |c| (*c).consumption;
        c"SetfFuelConsumption" => |c, to: f32| done!((*c).consumption = to);
        c"ChangefFuel" => |c, by: f32| done!((*c).fuel = rules::refill((*c).fuel, by, (*c).tank));

        // How it is, fire and explosions
        c"GetfHealth" => |c| health(me(c));
        c"SetfHealth" => |c, to: f32| { set_health(me(c), to); to };
        c"ChangefHealth" => |c, by: f32| done!(set_health(me(c), rules::refill(health(me(c)), by, 1.0)));
        c"PlayDamageParticles" => |c| done!(super::act(c, What::Smoke));
        c"StopDamageParticles" => |c| done!(super::act(c, What::NoSmoke));
        c"SetExplodeTime" => |c, milliseconds: u32| done!(super::set_fire(c, milliseconds));
        c"ExplodeTime" => |c| f64::from(super::fire(c));
        c"CarExplode" => |c| done!(life::explode(c));
        c"explode" => |c| done!(explosion::explode((*c).blast.at(), me(c)));
        c"Initiator" => |c| f64::from(life::initiator(c));
        c"SetInitiator" => |c, id: u16| done!((*(*c).blast.at()).blast.by = id);
        c"LoadExplosiveSection" => |c, section: There<Text>| done!(explosion::read((*c).blast.at(), CStr::from_ptr(section.0.0)));

        // Doors
        c"DoorOpen" => |c, bone: u16| super::turn_found_door(c, bone, Door::Open);
        c"DoorClose" => |c, bone: u16| super::turn_found_door(c, bone, Door::Close);
        c"DoorUse" => |c, bone: u16| super::turn_found_door(c, bone, Door::Use);
        c"DoorSwitch" => |c, bone: u16| super::turn_found_door(c, bone, Door::Switch);
        c"IsDoor" => |c, bone: u16| super::is_door(c, bone);

        // Its gun
        c"Action" => |c, what: u16, how: u32| done!((*c).act_gun(what, how == 1));
        c"SetParam" => |c, how: i32, at: ByValue<Vec3>| done!(aim(c, how, at.0));
        c"HasWeapon" => |c| (*c).gun.is_some();
        c"CanHit" => |c| (&(*c).gun).as_ref().is_some_and(|gun| gun.ready);
        c"FireDirDiff" => |c| (&(*c).gun).as_ref().map_or(0.0, |gun| gun.away());
        c"IsObjectVisible" => |c, whom: Pointer<GameObject>| life::sees(c, there(whom.0));

        // What the driver sees
        c"SetUseAction" => |c, hint: Text| done!(seats::set_hint(me(c), (!hint.0.is_null()).then(|| CStr::from_ptr(hint.0))));
        c"GetZoomFactor" => |c| (*c).sight.view().zoom;
        c"GetViewportNear" => |c| (*c).nearest;
        c"SetViewportNear" => |c, to: f32| done!((*c).nearest = to);
        c"IsScopeEnable" => |c| sight::count(c) > 0;
        c"GetScopeSize" => |c| f64::from(sight::count(c) as u16);
        c"GetScopeActive" => |c| f64::from((*c).sight.scope as u16);
        c"SetScopeActive" => |c, scope: u16| done!((*c).sight.choose(scope.into()));
        c"VisualCamera_GetDesireAngle" => |c| {
            let wish = (*c).turret.wish;
            New(Vec3::new(wish.x, wish.y, 0.0))
        };
        c"VisualCamera_GetRotXCur" => |c| -(*c).turret.now.x;
        c"VisualCamera_GetRotYCur" => |c| -(*c).turret.now.y;

        // How well it obeys if it flies
        c"CCarDrone_GetPowerEfficiency" => |c| (&(*c).drone).as_ref().map_or(0.0, |drone| drone.power);
        c"CCarDrone_SetPowerEfficiency" => |c, to: i32| done!(if let Some(drone) = &mut (*c).drone { drone.power = to as f32 });
    });
}

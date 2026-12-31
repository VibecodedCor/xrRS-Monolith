//! What scripts ask zones and set for them: anomalies, zones that keep people in or out, ways to another level, and what is said of
//! something that one can use.
//!
//! Anomalies and zones are Rust's own ([`Anomaly`], [`Restrictor`]), so this reads and writes them where they lie.

use super::bind::offer::{offer, overload, Nothing, Text};
use super::listeners::{self, Listeners};
use super::lua::State as Lua;
use super::objects::{form, name_of, object, there, Name};
use super::owners::{complain, shown, Miss, Object, Try, G};
use super::records::GameObject;
use crate::math::sphere::Sphere;
use crate::math::{Vec3, EPS_L};
use crate::common_npc::Npc;
use crate::navigation::movement::xr_rs_movement_mind_zones;
use crate::object::Kind;
use crate::stalkers::fighter::{Fighter, Setting};
use crate::stalkers::parts::Parts;
use crate::way_out::WayOut;
use crate::zones::restrictor::{Restrictor, ScriptZone};
use crate::zones::rules::State;
use crate::zones::{has_moved, rename_idle, switch_to, Anomaly};
use core::ffi::c_void;

/// `RestrictionSpace::ERestrictorTypes`: whom a zone keeps in or out
mod keeps {
    /// 0 is nobody, 1 keeps everybody in and 2 out.
    pub const NOBODY: u8 = 3;
    pub const OUT: u8 = 5;
    /// What no zone is
    pub const NO_ZONE: u8 = u8::MAX;
}

const NO_ANOMALY: &str = "this is no anomaly";

unsafe fn anomaly(g: G) -> Try<*mut Anomaly> {
    known(object(g)?).and_then(|o| o.whole::<Anomaly>()).ok_or(NO_ANOMALY)
}

/// Null for what is no zone
unsafe fn restrictor_of(o: *mut Object) -> Option<*mut Restrictor> {
    // C++ gives the zone as Rust has it, and that begins with its restrictor.
    part(o, Kind::Restrictor).map(|zone| *zone.cast::<*mut Restrictor>())
}

unsafe fn restrictor(g: G) -> Option<*mut Restrictor> {
    there(g).and_then(|o| restrictor_of(o))
}

unsafe fn part(o: *mut Object, kind: Kind) -> Option<*mut c_void> {
    known(o)?.part(kind).map(|part| part.as_ptr())
}

fn known(o: *mut Object) -> Option<crate::object::Object> {
    crate::object::Object::new(o.cast())
}

/// Where one leaves the level
unsafe fn way_out(g: G) -> Option<*mut WayOut> {
    known(there(g)?)?.whole::<WayOut>()
}

/// Those who walk here get to know it only once: whoever changes it twice this way has two of it.
unsafe fn set_keeps(g: G, keeps: u8) {
    if let Some(zone) = restrictor(g) {
        (*zone).keeps = keeps;
        if keeps != keeps::NOBODY {
            (*zone).register();
        }
    }
}

/// Also those who walk here forget what it was.
unsafe fn change_keeps(g: G, keeps: u8) {
    let Some(zone) = restrictor(g) else { return };
    if keeps > keeps::OUT {
        let section = there(g).map_or(String::new(), |o| shown(name_of(o, Name::Section)));
        return complain(format!("ForceSetRestrictionType: CGameObject [{section}]: invalid restrictor type [{keeps}]!"));
    }
    let before = (*zone).keeps;
    if before == keeps {
        return;
    }
    if before != keeps::NOBODY {
        (*zone).unregister();
    }
    (*zone).keeps = keeps;
    if keeps != keeps::NOBODY {
        (*zone).register();
    }
}

unsafe fn is_inside(g: G, place: Vec3, radius: f32) -> Try<bool> {
    let o = object(g)?;
    Ok(match restrictor_of(o) {
        Some(zone) => (*zone).zone().touches(&Sphere { p: place, r: radius }),
        None => {
            Miss::Member("CSpaceRestrictor", "inside").tell(o);
            false
        }
    })
}

unsafe fn stalker(o: *mut Object) -> Option<&'static Parts> {
    Parts::of(crate::object::Object::new(o.cast())?)
}

unsafe fn fighter(g: G, member: &'static str) -> Try<Option<&'static Fighter>> {
    let o = object(g)?;
    let him = stalker(o).map(|him| him.fighter);
    if him.is_none() {
        Miss::Member("CGameObject", member).tell(o);
    }
    Ok(him)
}

unsafe fn has(g: G, member: &'static str, what: Setting) -> Try<bool> {
    Ok(fighter(g, member)?.is_some_and(|him| him.get(what) != 0))
}

unsafe fn set(g: G, member: &'static str, what: Setting, on: bool) -> Try<Nothing> {
    if let Some(him) = fighter(g, member)? {
        him.set(what, on.into());
    }
    Ok(Nothing)
}

unsafe fn usable(g: G, does: impl FnOnce(&Listeners), otherwise: &str) {
    match listeners::there(g) {
        Some(o) => does(o.listeners()),
        None => complain(otherwise.into()),
    }
}

/// # Safety
/// `l` is a state in which C++ has registered the class `game_object`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scripts_offer_zones(l: *mut Lua) {

    macro_rules! functions {
        ($($name:literal => $(|$g:ident $(, $a:ident: $t:ty)*| $does:expr),+;)*) => {
            vec![$(($name, vec![$(overload(|$g: G $(, $a: $t)*| unsafe { $does })),+])),*]
        };
    }
    macro_rules! tell_it {
        ($g:ident, |$it:ident| $does:expr) => {
            anomaly($g).map(|$it| {
                $does;
                Nothing
            })
        };
    }
    let functions = functions! {
        // Anomalies
        c"enable_anomaly" => |g| tell_it!(g, |it| switch_to(it, State::Idle));
        c"disable_anomaly" => |g| tell_it!(g, |it| switch_to(it, State::Disabled));
        c"is_enabled_anomaly" => |g| anomaly(g).map(|it| (*it).is_on());
        c"set_idle_particles" => |g, name: Text, with_light: bool| tell_it!(g, |it| rename_idle(it, name.0, with_light));
        c"get_anomaly_power" => |g| anomaly(g).map(|it| (*it).strength().max);
        c"set_anomaly_power" => |g, power: f32| tell_it!(g, |it| (*it).strength().max = power);
        c"get_anomaly_radius" => |g| anomaly(g).map(|it| (*it).strength().reach);
        c"set_anomaly_radius" => |g, part: f32| tell_it!(g, |it| (*it).strength().reach = part);
        c"set_anomaly_position" => |g, place: Vec3| {
            let it = anomaly(g)?;
            (*form(object(g)?)).c = place;
            has_moved(it);
            Try::Ok(Nothing)
        };
        c"inside_anomaly" => |g| {
            let o = object(g)?;
            let Some(him) = stalker(o) else {
                complain("CGameObject : cannot call inside_anomaly (not a CAI_Stalker)!".into());
                return Try::Ok(false);
            };
            Ok(him.is_in_anomaly())
        };
        // Whether a stalker walks around them, and whether they harm him
        c"get_enable_anomalies_pathfinding" => |g| has(g, "get_enable_anomalies_pathfinding", Setting::MindsAnomalies);
        c"set_enable_anomalies_pathfinding" => |g, on: bool| set(g, "set_enable_anomalies_pathfinding", Setting::MindsAnomalies, on);
        c"get_enable_anomalies_damage" => |g| has(g, "get_enable_anomalies_damage", Setting::IsHurtByAnomalies);
        c"set_enable_anomalies_damage" => |g, on: bool| set(g, "set_enable_anomalies_damage", Setting::IsHurtByAnomalies, on);

        // Whom a zone keeps in or out
        c"set_restrictor_type" => |g, keeps: u8| {
            set_keeps(g, keeps);
            Nothing
        };
        c"force_set_restrictor_type" => |g, keeps: u8| {
            change_keeps(g, keeps);
            Nothing
        };
        c"get_restrictor_type" => |g| f64::from(restrictor(g).map_or(keeps::NO_ZONE, |zone| (*zone).keeps));
        c"invalidate_restrictions" => |g| {
            let o = object(g)?;
            if let Some(npc) = crate::object::Object::new(o.cast()).and_then(Npc::of) {
                xr_rs_movement_mind_zones(&*npc.movement, false);
            } else {
                let section = shown(name_of(o, Name::Section));
                complain(format!("InvalidateRestrictions: CGameObject [{section}]: cannot invalidate restrictions (not a CCustomMonster)!"));
            }
            Try::Ok(Nothing)
        };
        c"inside" => |g, place: Vec3, radius: f32| is_inside(g, place, radius), |g, place: Vec3| is_inside(g, place, EPS_L);
        c"active_zone_contact" => |g, id: u16| {
            let o = object(g)?;
            Try::Ok(match part(o, Kind::ScriptZone) {
                Some(zone) => (*zone.cast::<ScriptZone>()).inside().iter().any(|thing| thing.id() == id),
                None => {
                    Miss::Member("CScriptZone", "active_zone_contact").tell(o);
                    false
                }
            })
        };

        // Where one leaves the level
        c"enable_level_changer" => |g, on: bool| {
            if let Some(way) = way_out(g) {
                (*way).is_open = on;
            }
            Nothing
        };
        c"is_level_changer_enabled" => |g| way_out(g).is_some_and(|way| (*way).is_open);
        c"set_level_changer_invitation" => |g, text: Text| {
            if let Some(way) = way_out(g) {
                (*way).invite(text.0);
            }
            Nothing
        };

        // What one can use
        c"set_tip_text" => |g, text: Text| {
            usable(g, |it| it.set_tip(text), "SetTipText. Reason: the object is not usable");
            Nothing
        };
        c"set_tip_text_default" => |g| {
            usable(g, |it| it.set_tip(Text(core::ptr::null())), "SetTipTextDefault . Reason: the object is not usable");
            Nothing
        };
        c"set_nonscript_usable" => |g, on: bool| {
            usable(g, |it| it.set_works_by_itself(on), "SetNonscriptUsable . Reason: the object is not usable");
            Nothing
        };
    };
    offer::<GameObject>(l, functions);
}

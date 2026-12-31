//! What scripts do with things by themselves: cartridges and what is on a weapon, how worn something is, what an artefact gives,
//! food, the PDA and other devices. And how fast the player is.
//!
//! They were in `script_game_object*.cpp`. All of these numbers are kept in [`crate::items`] and [`crate::actor_movement`].

use super::bind::offer::{known, offer, overload, Choice, New, Nothing, Pointer};
use super::lua::State;
use super::owners::{carrier, given, id_of, item, object, of_item, seen, Miss, Object, Try, G};
use super::records::GameObject;
use crate::actor_movement::Movement;
use crate::anomalies::artefact::Artefact as Found;
use crate::items::addons::{LAUNCHER, SCOPE, SILENCER};
use crate::items::carried::Artefact;
use crate::items::device::Tool;
use crate::items::gun::Arm;
use crate::items::hand_calls::Hand;
use crate::items::item::Item;
use crate::items::numbers::Numbers;
use crate::items::pda::{Pda, Phone};
use crate::items::bag::Carried;
use crate::items::stand::scripts::Mounted;
use crate::items::{magazine, small};
use crate::math::rect::Rect;
use crate::player::Player;
use crate::player_update::Update;
use core::ptr::null_mut;

known!(Rect = "?$_rect@M@");

/// `CHudItem::fl_inertion_enable`
const SWAYS: u16 = 1 << 2;

/// Where C++ ended the game
const NO_ARTEFACT: &str = "this is no artefact";
const NO_HIT: &str = "there is no hit of this kind";

type Finds<T> = unsafe fn(crate::object::Object) -> Option<&'static mut T>;

/// Does something with a part, or gives `otherwise` and says nothing.
unsafe fn quiet<P: 'static, T>(g: G, find: Finds<P>, otherwise: T, does: impl FnOnce(&mut P) -> T) -> Try<T> {
    Ok(seen(object(g)?).and_then(|o| find(o)).map_or(otherwise, does))
}

/// The same, with a line in the log
unsafe fn told<P: 'static, T>(g: G, find: Finds<P>, miss: Miss, otherwise: T, does: impl FnOnce(&mut P) -> T) -> Try<T> {
    let o = object(g)?;
    Ok(match seen(o).and_then(|o| find(o)) {
        Some(it) => does(it),
        None => {
            miss.tell(o);
            otherwise
        }
    })
}

unsafe fn movement(o: crate::object::Object) -> Option<&'static mut Movement> {
    Player::of(o).map(|player| &mut *core::ptr::from_mut(player.movement()))
}
unsafe fn update(o: crate::object::Object) -> Option<&'static mut Update> {
    Player::of(o).map(|player| &mut *core::ptr::from_mut(player.update()))
}
unsafe fn found(o: crate::object::Object) -> Option<&'static mut Artefact> {
    o.whole::<Found>().map(|it| Found::for_scripts(it))
}
/// What it is in the hands: [`InHands::flags`](crate::items::in_hands::InHands)
unsafe fn in_hands(o: crate::object::Object) -> Option<&'static mut u16> {
    Hand::of(o).map(|hand| &mut hand.state().flags)
}

// ---- weapons ----

/// A weapon, or a machine gun on a stand
#[derive(Clone, Copy)]
enum Gun {
    Carried(Arm),
    OnStand(Mounted),
}

/// The same of both
macro_rules! both {
    ($gun:expr, $it:ident => $does:expr) => {
        match $gun {
            Gun::Carried($it) => $does,
            Gun::OnStand($it) => $does,
        }
    };
}

unsafe fn gun(o: *mut Object) -> Option<Gun> {
    let o = seen(o)?;
    Mounted::of(o).map(Gun::OnStand).or_else(|| Arm::of(o).map(Gun::Carried))
}

impl Gun {
    fn ammo<'a>(self) -> &'a mut magazine::Head {
        both!(self, it => it.magazine())
    }
    fn kinds(self) -> usize {
        both!(self, it => it.kinds_count())
    }
    fn set_kind(self, kind: u8) {
        match self {
            Gun::Carried(it) => it.magazine().kind = kind,
            Gun::OnStand(it) => it.set_kind(kind),
        }
    }
}

unsafe fn any_gun<T>(g: G, otherwise: T, does: impl FnOnce(Gun) -> T) -> Try<T> {
    Ok(gun(object(g)?).map_or(otherwise, does))
}

/// One that somebody can carry
unsafe fn weapon<T>(g: G, otherwise: T, does: impl FnOnce(&mut Numbers, Arm) -> T) -> Try<T> {
    Ok(match seen(object(g)?).and_then(Arm::of) {
        Some(arm) => does(arm.numbers_for_scripts(), arm),
        None => otherwise,
    })
}

/// The same, with a line in the log
unsafe fn known_weapon<T>(g: G, member: &'static str, otherwise: T, does: impl FnOnce(&mut Numbers, Arm) -> T) -> Try<T> {
    let mut does = Some(does);
    let answer = weapon(g, None, |numbers, gun| does.take().map(|does| does(numbers, gun)))?;
    if answer.is_none() {
        Miss::Member("CWeapon", member).tell(object(g)?);
    }
    Ok(answer.unwrap_or(otherwise))
}

unsafe fn has_addon(g: G, member: &'static str, kind: u8) -> Try<bool> {
    known_weapon(g, member, false, |_, gun| gun.has_addon(kind))
}

// ---- things ----

unsafe fn whole_item(thing: Carried) -> *mut Item {
    Item::of_class(thing.item())
}

unsafe fn picture(g: G, member: &'static str, of_upgrades: bool) -> Try<New<Rect>> {
    let o = object(g)?;
    let Some(thing) = item(o) else {
        Miss::Line(member).tell(o);
        return Ok(New(Rect::new(0.0, 0.0, 0.0, 0.0)));
    };
    let [x, y, wide, high] = Item::icon_place(whole_item(thing), of_upgrades).map(|side| side as f32);
    let [x1, y1, x2, y2] = [x, y, wide, high];
    Ok(New(Rect { x1, y1, x2, y2 }))
}

/// The server's object
unsafe fn known_as<'a>(id: u16) -> Option<crate::entities::fields::Entity<'a>> {
    use crate::alife::{game::{life, life_of}, life::List};
    if life().is_null() { None } else { life_of(List::Objects, id) }
}

unsafe fn set_condition(g: G, condition: f32) -> Try<Nothing> {
    of_item(g, "SetCondition", Nothing, |it| {
        let thing = it.thing();
        thing.wear(condition - thing.condition);
        // Mirrored on the server's object, so that saves and switching it offline keep it
        if let Some(record) = known_as(id_of(it)) {
            if record.is(crate::entities::kinds::Kind::ALifeInventoryItem) {
                record.of::<crate::entities::fields::ALifeInventoryItemFields>().condition = it.thing().condition;
            }
        }
        Nothing
    })
}

unsafe fn eat(g: G, thing: Pointer<GameObject>) -> Try<Nothing> {
    let o = object(g)?;
    let thing = if thing.0.is_null() { None } else { item(given(thing)?) };
    match thing.zip(carrier(o)) {
        Some((thing, owner)) => {
            owner.bag().eat(thing);
        }
        None => Miss::Member("CSciptEntity", "eat").tell(o),
    }
    Ok(Nothing)
}

unsafe fn artefact<'a>(g: G, number: fn(&'a mut Artefact) -> &'a mut f32) -> Try<&'a mut f32> {
    seen(object(g)?).and_then(|o| found(o)).map(number).ok_or(NO_ARTEFACT)
}

/// How well an artefact protects from a kind of hit
unsafe fn immunity<'a>(g: G, hit: Choice) -> Try<&'a mut f32> {
    let all = &mut seen(object(g)?).and_then(|o| found(o)).ok_or(NO_ARTEFACT)?.immunities;
    usize::try_from(hit.0).ok().and_then(|hit| all.get_mut(hit)).ok_or(NO_HIT)
}

/// Whether scripts have switched it on: a PDA, or something else in the other hand
unsafe fn is_on<'a>(g: G) -> Try<Option<&'a mut bool>> {
    let Some(o) = seen(object(g)?) else { return Ok(None) };
    Ok(match Phone::seen(o) {
        Some(pda) => Some(&mut pda.enabled),
        None => Tool::for_scripts(o).map(|device| &mut device.enabled),
    })
}

/// # Safety
/// `l` is a state in which C++ has registered the class `game_object`, after [`people`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scripts_offer_things(l: *mut State) {

    macro_rules! one {
        ($($name:literal => |$g:ident $(, $a:ident: $t:ty)*| $does:expr;)*) => {
            vec![$(($name, vec![overload(|$g: G $(, $a: $t)*| unsafe { $does })])),*]
        };
    }
    /// A number that scripts read and write, or only read
    macro_rules! numbers {
        ($($get:literal $(, $set:literal)? => $of:expr;)*) => {{
            let mut all = Vec::new();
            $(
                all.push(($get, vec![overload(|g: G| unsafe { $of(g).map(|it: &mut f32| *it) })]));
                $(all.push(($set, vec![overload(|g: G, to: f32| unsafe {
                    $of(g).map(|it: &mut f32| {
                        *it = to;
                        Nothing
                    })
                })]));)?
            )*
            all
        }};
    }
    /// The same of the player. For others the log says so.
    macro_rules! of_player {
        ($part:ident: $t:ty, $class:expr; $($get:literal $get_member:literal, $set:literal $set_member:literal => $($field:ident).+;)*) => {
            vec![$(
                ($get, vec![overload(|g: G| unsafe { told(g, $part, $class($get_member), 0.0, |it: &mut $t| it.$($field).+) })]),
                ($set, vec![overload(|g: G, to: f32| unsafe {
                    told(g, $part, $class($set_member), Nothing, |it: &mut $t| {
                        it.$($field).+ = to;
                        Nothing
                    })
                })]),
            )*]
        };
    }
    const PLAYER: fn(&'static str) -> Miss = |member| Miss::Member("CActor", member);

    let mut functions = one! {
        c"get_ammo_in_magazine" => |g| any_gun(g, 0.0, |gun| f64::from(gun.ammo().loaded as u32));
        c"set_ammo_elapsed" => |g, count: i32| any_gun(g, Nothing, |gun| {
            both!(gun, it => it.set_count(count));
            Nothing
        });
        c"get_ammo_count_for_type" => |g, kind: u8| any_gun(g, 0.0, |gun| {
            if usize::from(kind) < gun.kinds() { both!(gun, it => it.carried_of(kind)).into() } else { 0.0 }
        });
        c"set_ammo_type" => |g, kind: u8| any_gun(g, Nothing, |gun| {
            gun.set_kind(kind);
            Nothing
        });
        c"get_ammo_type" => |g| any_gun(g, 255.0, |gun| f64::from(gun.ammo().kind));
        c"has_ammo_type" => |g, kind: u8| any_gun(g, false, |gun| usize::from(kind) < gun.kinds());
        c"get_ammo_total" => |g| weapon(g, 0.0, |_, gun| f64::from(gun.carried_of_all() as u32));
        c"set_main_weapon_type" => |g, kind: u32| weapon(g, Nothing, |numbers, _| {
            numbers.main_kind = kind;
            Nothing
        });
        c"set_weapon_type" => |g, kind: u32| weapon(g, Nothing, |numbers, _| {
            numbers.kind = kind;
            Nothing
        });
        c"get_main_weapon_type" => |g| weapon(g, 255.0, |numbers, _| f64::from(numbers.main_kind));
        c"get_weapon_type" => |g| weapon(g, 255.0, |numbers, _| f64::from(numbers.kind));
        c"get_weapon_substate" => |g| weapon(g, 255.0, |_, gun| f64::from(gun.states_for_scripts().step));
        c"set_queue_size" => |g, size: u32| {
            let o = object(g)?;
            match seen(o).and_then(Arm::with_magazine) {
                Some(arm) => arm.states_for_scripts().queue = size as i32,
                None => Miss::Member("CWeaponMagazined", "SetQueueSize").tell(o),
            }
            Try::Ok(Nothing)
        };
        c"weapon_in_grenade_mode" => |g| weapon(g, false, |_, gun| gun.has_launcher_class() && gun.states_for_scripts().launcher);
        c"weapon_is_grenadelauncher" => |g| has_addon(g, "Weapon_IsGrenadeLauncherAttached", LAUNCHER);
        c"weapon_is_scope" => |g| has_addon(g, "Weapon_IsScopeAttached", SCOPE);
        c"weapon_is_silencer" => |g| has_addon(g, "Weapon_IsSilencerAttached", SILENCER);
        c"weapon_grenadelauncher_status" => |g| known_weapon(g, "Weapon_GrenadeLauncher_Status", 0.0, |numbers, _| f64::from(numbers.launcher_status as i32));
        c"weapon_scope_status" => |g| known_weapon(g, "Weapon_Scope_Status", 0.0, |numbers, _| f64::from(numbers.scope_status as i32));
        c"weapon_silencer_status" => |g| known_weapon(g, "Weapon_Silencer_Status", 0.0, |numbers, _| f64::from(numbers.silencer_status as i32));
        c"hud_inertion_enabled" => |g| quiet(g, in_hands, false, |flags: &mut u16| *flags & SWAYS != 0);
        c"set_hud_inertion_enabled" => |g, on: bool| quiet(g, in_hands, Nothing, |flags: &mut u16| {
            *flags = if on { *flags | SWAYS } else { *flags & !SWAYS };
            Nothing
        });

        c"ammo_get_count" => |g| quiet(g, small::cartridges, 0.0, |all| f64::from(all.left));
        c"ammo_set_count" => |g, count: u16| quiet(g, small::cartridges, Nothing, |all| {
            all.left = count;
            Nothing
        });
        c"ammo_box_size" => |g| quiet(g, small::cartridges, 0.0, |all| f64::from(all.size));

        c"cost" => |g| of_item(g, "Cost", 0.0, |thing| f64::from(Item::costs(whole_item(thing))));
        c"get_inv_grid_rect" => |g| picture(g, "CInventoryItem : cannot access class member get_inv_grid_rect!", false);
        c"get_upgr_icon_rect" => |g| picture(g, "CInventoryItem : cannot access class member get_upgr_icon_rect!", true);
        c"condition" => |g| of_item(g, "GetCondition", 0.0, |thing| thing.thing().condition);
        c"set_condition" => |g, condition: f32| set_condition(g, condition);
        c"power_critical" => |g| of_item(g, "GetPowerCritical", 0.0, |thing| thing.thing().least_charge);
        c"eat" => |g, thing: Pointer<GameObject>| eat(g, thing);
        c"get_remaining_uses" => |g| quiet(g, small::food, 0.0, |food| f64::from(food.left));
        c"set_remaining_uses" => |g, left: u8| quiet(g, small::food, Nothing, |food| {
            if left <= food.most {
                food.left = left;
            }
            Nothing
        });
        c"get_max_uses" => |g| quiet(g, small::food, 0.0, |food| f64::from(food.most));

        c"psy_factor" => |g| told(g, Phone::seen, Miss::Member("CSciptEntity", "GetPsyFactor"), 0.0, |pda: &mut Pda| pda.interference);
        c"set_psy_factor" => |g, factor: f32| told(g, Phone::seen, Miss::Member("CSciptEntity", "SetPsyFactor"), Nothing, |pda: &mut Pda| {
            pda.interference = factor;
            Nothing
        });
        c"GetPdaBrightness" => |g| quiet(g, Phone::seen, 1.0, |pda: &mut Pda| pda.brightness);
        c"SetPdaBrightness" => |g, brightness: f32| quiet(g, Phone::seen, Nothing, |pda: &mut Pda| {
            pda.fix_brightness(brightness);
            Nothing
        });
        c"ResetPdaBrightness" => |g| quiet(g, Phone::seen, Nothing, |pda: &mut Pda| {
            pda.is_fixed = false;
            pda.brightness = 1.0;
            Nothing
        });
        c"is_device_enabled" => |g| is_on(g).map(|on| on.is_some_and(|on| *on));
        c"set_device_enabled" => |g, to: bool| is_on(g).map(|on| {
            if let Some(on) = on {
                *on = to;
            }
            Nothing
        });

        c"get_artefact_immunity" => |g, hit: Choice| immunity(g, hit).map(|it| *it);
        c"set_artefact_immunity" => |g, hit: Choice, to: f32| immunity(g, hit).map(|it| {
            *it = to;
            Nothing
        });
        c"get_actor_jump_speed" => |g| told(g, movement, PLAYER("GetActorJumpSpeed"), 0.0, |all: &mut Movement| all.jump_speed);
        c"set_actor_jump_speed" => |g, speed: f32| told(g, movement, PLAYER("SetActorJumpSpeed"), Nothing, |all: &mut Movement| {
            all.jump_speed = speed;
            if let Some(player) = seen(object(g).unwrap_or(null_mut())).and_then(Player::of) {
                crate::physics::walker::xr_rs_mover_set_jump(&mut *player.mover(), speed);
            }
            Nothing
        });
    };
    functions.extend(numbers! {
        c"get_artefact_health", c"set_artefact_health" => |g| artefact(g, |it| &mut it.health);
        c"get_artefact_radiation", c"set_artefact_radiation" => |g| artefact(g, |it| &mut it.radiation);
        c"get_artefact_satiety", c"set_artefact_satiety" => |g| artefact(g, |it| &mut it.satiety);
        c"get_artefact_power", c"set_artefact_power" => |g| artefact(g, |it| &mut it.power);
        c"get_artefact_bleeding", c"set_artefact_bleeding" => |g| artefact(g, |it| &mut it.bleeding);
        c"get_artefact_additional_inventory_weight", c"set_artefact_additional_inventory_weight" => |g| artefact(g, |it| &mut it.more_weight);
    });
    functions.extend(of_player! { movement: Movement, PLAYER;
        c"get_actor_walk_accel" "GetActorWalkAccel", c"set_actor_walk_accel" "SetActorWalkAccel" => speeds.walk;
        c"get_actor_run_coef" "GetActorRunCoef", c"set_actor_run_coef" "SetActorRunCoef" => speeds.run;
        c"get_actor_runback_coef" "GetActorRunBackCoef", c"set_actor_runback_coef" "SetActorRunBackCoef" => speeds.run_back;
        c"get_actor_walk_back_coef" "GetActorWalkBackCoef", c"set_actor_walk_back_coef" "SetActorWalkBackCoef" => speeds.walk_back;
        c"get_actor_crouch_coef" "GetActorCrouchCoef", c"set_actor_crouch_coef" "SetActorCrouchCoef" => speeds.crouch;
        c"get_actor_climb_coef" "GetActorClimbCoef", c"set_actor_climb_coef" "SetActorClimbCoef" => speeds.climb;
        c"get_actor_sprint_koef" "GetActorSprintKoef", c"set_actor_sprint_koef" "SetActorSprintKoef" => speeds.sprint;
        c"get_actor_walk_strafe_coef" "GetActorWalkStrafeCoef", c"set_actor_walk_strafe_coef" "SetActorWalkStrafeCoef" => speeds.walk_strafe;
        c"get_actor_run_strafe_coef" "GetActorRunStrafeCoef", c"set_actor_run_strafe_coef" "SetActorRunStrafeCoef" => speeds.run_strafe;
        c"get_actor_sprint_strafe_coef" "GetActorSprintStrafeCoef", c"set_actor_sprint_strafe_coef" "SetActorSprintStrafeCoef" => speeds.sprint_strafe;
        c"get_actor_lookout_coef" "GetActorLookoutCoef", c"set_actor_lookout_coef" "SetActorLookoutCoef" => lookout;
    });
    functions.extend(of_player! { update: Update, Miss::Line;
        c"get_actor_damage_stagger_time_factor" "CActor : cannot access class member GetActorDamageStaggerTimeFactor!",
        c"set_actor_damage_stagger_time_factor" "CActor : cannot access class member SetActorDamageStaggerTimeFactor!" => stagger;
    });
    offer::<GameObject>(l, functions);
}

//! What scripts ask weapons and change about them: `CWeapon` and the classes derived from it. How they shoot, jam, zoom and kick, their
//! addons and cartridges, and how the hands that hold them lag behind.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::{named, Arm, Gun};
use crate::game_settings::g_SingleGameDifficulty;
use crate::items::addons::{Fits, LAUNCHER, SCOPE, SILENCER};
use crate::items::held::Inertion;
use crate::items::item::Item;
use crate::items::knife::Attack;
use crate::items::numbers::Numbers;
use crate::items::{magazine, states};
use crate::math::{Matrix, Vec3, Vec4};
use crate::object::Object;
use crate::scripts::bind::offer::{offer, overload, Answer, ByValue, LuaFunction, New, Nothing, Pointer, Text};
use crate::scripts::game_class::{game_class, GameClass};
use crate::scripts::lua::{lua, State};
use core::ffi::{c_int, CStr};

game_class! {
    /// `CWeapon`
    Weapon = "CWeapon@";
    /// `CWeaponMagazined`
    Magazined = "CWeaponMagazined@";
    /// `CWeaponMagazinedWGrenade`
    WithLauncher = "CWeaponMagazinedWGrenade@";
    /// `CWeaponKnife`
    Blade = "CWeaponKnife@";
}

type W = Pointer<Weapon>;
type Try<T> = Result<T, &'static str>;

/// Where C++ ended the game
const NO_WEAPON: &str = "there is no weapon";
const NOT_IN_HANDS: &str = "the weapon is not in the hands";

/// What the rest of Rust does with a weapon for scripts
impl Arm {
    /// `CWeaponMagazined`: not a knife
    pub(crate) fn with_magazine(object: Object) -> Option<Arm> {
        Arm::of(object).filter(|arm| arm.is(states::kind::MAGAZINED))
    }

    pub(crate) fn has_launcher_class(self) -> bool {
        self.is(states::kind::LAUNCHER)
    }

    pub(crate) fn numbers_for_scripts<'a>(self) -> &'a mut Numbers {
        self.numbers()
    }

    pub(crate) fn states_for_scripts<'a>(self) -> &'a mut states::Head {
        self.states()
    }

    pub(crate) fn magazine<'a>(self) -> &'a mut magazine::Head {
        &mut self.ammo().head
    }

    pub(crate) fn has_addon(self, addon: u8) -> bool {
        self.has(addon)
    }

    /// How many kinds of cartridges fit
    pub(crate) fn kinds_count(self) -> usize {
        self.kinds(false).len()
    }

    /// How many of a kind the one who has it carries
    pub(crate) fn carried_of(self, kind: u8) -> u32 {
        self.count_of(self.kind_name(false, kind))
    }

    /// With those that it is loaded with, and on their way
    pub(crate) fn carried_of_all(self) -> i32 {
        self.all_ammo(true)
    }

    /// Puts so many cartridges in.
    pub(crate) fn set_count(self, count: i32) {
        self.with_loader(|loader| loader.set_count(count.max(0) as u32));
    }

    pub(crate) fn empty(self, keep: bool) {
        self.unload(keep);
    }

    /// 0 if it launches nothing
    pub(crate) fn launch_speed(self) -> f32 {
        self.gun().launcher.as_ref().map_or(0.0, |launcher| launcher.launcher.speed)
    }

    /// `CanAttach` and `Attach`: nothing happens with what does not fit.
    pub(crate) unsafe fn attach(self, addon: Object) {
        use crate::object::Kind;
        let is = [(Kind::Scope, SCOPE), (Kind::Silencer, SILENCER), (Kind::GrenadeLauncher, LAUNCHER)];
        let is = is.into_iter().filter(|(kind, _)| addon.is(*kind)).fold(0, |all, (_, bit)| all | bit);
        if self.can_put(addon.section().c_str().unwrap_or_default(), is) == Fits::Yes {
            self.put_on(addon, is, true);
        }
    }

    /// `CanDetach` and `Detach`. `gives`: it goes to who has the weapon.
    pub(crate) unsafe fn detach(self, addon: &CStr, gives: bool) {
        if self.can_take(addon) == Fits::Yes && self.take_off(addon) && gives {
            Item::give(self.item(), addon);
        }
    }

    pub(crate) fn presses_reload(self) {
        self.key(RELOAD, PRESSED);
    }

    pub(crate) fn scope_picture(self) -> crate::interface::window_tree::Face {
        self.picture()
    }

    /// Good until it is set again
    pub(crate) fn scope_picture_name<'a>(self) -> &'a CStr {
        &self.gun().scope_texture
    }

    pub(crate) fn set_scope_picture(self, name: &CStr) {
        self.set_picture(name);
    }

    pub(crate) fn drop_scope_picture(self) {
        self.drop_picture();
    }

    /// `SetGrenadeLauncherMode`
    fn use_launcher(self, on: bool) {
        if self.has(LAUNCHER) && on != self.states().launcher {
            self.does().change_barrel();
        }
    }
}

/// `kWPN_RELOAD` and `CMD_START`
const RELOAD: u32 = 34;
const PRESSED: u32 = 1;

/// Of a class of weapons
unsafe fn arm<C: GameClass>(gun: *mut C) -> Try<Arm> {
    C::whole::<Gun>(gun).map(Arm).ok_or(NO_WEAPON)
}

unsafe fn look(gun: W) -> Try<Arm> {
    arm(gun.0)
}

unsafe fn numbers<'a>(gun: W) -> Try<&'a mut Numbers> {
    look(gun).map(Arm::numbers)
}

unsafe fn ammo<'a, C: GameClass>(gun: Pointer<C>) -> Try<&'a mut magazine::Head> {
    arm(gun.0).map(Arm::magazine)
}

unsafe fn states<'a, C: GameClass>(gun: Pointer<C>) -> Try<&'a mut states::Head> {
    arm(gun.0).map(Arm::states)
}

unsafe fn inertion<'a>(gun: W) -> Try<&'a mut Inertion> {
    look(gun)?.on_screen().as_mut().map(|item| &mut item.measures.inertion).ok_or(NOT_IN_HANDS)
}

/// Another zoom, which begins at once
unsafe fn zoom(gun: W, change: impl FnOnce(&mut Numbers)) -> Try<Nothing> {
    let arm = look(gun)?;
    change(arm.numbers());
    arm.reset_zoom();
    Ok(Nothing)
}

/// A name that is not there is an empty one.
fn or_empty(name: &Option<std::ffi::CString>) -> Text {
    Text(name.as_deref().unwrap_or_default().as_ptr())
}

unsafe fn given<'a>(name: Text) -> &'a CStr {
    if name.0.is_null() { c"" } else { CStr::from_ptr(name.0) }
}

/// Shows a script the kinds of cartridges, until it says that it is enough.
unsafe fn each_kind(gun: Arm, other: bool, ask: LuaFunction) -> Nothing {
    for kind in 0..gun.kinds(other).len() as u8 {
        if ask.ask::<bool>((f64::from(kind), Text(gun.kind_name(other, kind)))) {
            break;
        }
    }
    Nothing
}

/// How many shots each fire mode has, counted from 1
struct Modes(Arm);

impl Answer for Modes {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().createtable)(l, 0, 0);
        let modes = if self.0.states().has_modes { &self.0.gun().modes[..] } else { &[1] };
        for (at, shots) in (1..).zip(modes) {
            (lua().pushnumber)(l, f64::from(at));
            (lua().pushnumber)(l, f64::from(*shots));
            (lua().rawset)(l, -3);
        }
        1
    }
}

/// Where it hangs, turned by so many degrees
fn placed(at: Vec3, turned: Vec3) -> Matrix {
    let [h, p, b] = [turned.x, turned.y, turned.z].map(|degrees| degrees * (core::f32::consts::PI / 180.0));
    Matrix { c: at, ..Matrix::from_hpb(h, p, b) }
}

/// `cvttss2si`: what does not fit is the lowest number.
fn whole(x: f32) -> i32 {
    if (-2_147_483_648.0..2_147_483_648.0).contains(&x) {
        x as i32
    } else {
        i32::MIN
    }
}

fn difficulty() -> usize {
    g_SingleGameDifficulty.get() as usize
}

/// Shots per minute from the seconds between them, and back
fn per_minute(x: f32) -> f32 {
    60.0 / x
}

macro_rules! one {
    ($($name:literal => |$g:ident: $of:ty $(, $a:ident: $t:ty)*| $does:expr;)*) => {
        vec![$(($name, vec![overload(|$g: *mut $of $(, $a: $t)*| unsafe {
            let $g = Pointer($g);
            $does
        })])),*]
    };
}

/// # Safety
/// `l` is a state in which C++ has registered `CWeapon` and nothing derived from it yet, and `with` is what the engine has.
pub unsafe fn offer_weapons(l: *mut State) {
    Weapon::begin(l);

    /// Numbers that scripts read, write or both: `get, set => where`
    macro_rules! each {
        ($of:ident: $t:ty; $($get:literal, $set:literal => $($field:ident).+;)*) => {
            vec![$(
                ($get, vec![overload(|g: *mut Weapon| unsafe { $of(Pointer(g)).map(|it| it.$($field).+) })]),
                ($set, vec![overload(|g: *mut Weapon, to: $t| unsafe {
                    $of(Pointer(g)).map(|it| {
                        it.$($field).+ = to;
                        Nothing
                    })
                })]),
            )*]
        };
    }
    /// The same of three numbers
    macro_rules! places {
        ($($set:literal => $field:ident;)*) => {
            vec![$(($set, vec![overload(|g: *mut Weapon, to: ByValue<Vec3>| unsafe {
                numbers(Pointer(g)).map(|it| {
                    it.$field = to.0.into();
                    Nothing
                })
            })])),*]
        };
    }
    let mut functions = one! {
        c"IsGrenadeLauncherAttached" => |g: Weapon| look(g).map(|gun| gun.has(LAUNCHER));
        c"IsScopeAttached" => |g: Weapon| look(g).map(|gun| gun.has(SCOPE));
        c"IsSilencerAttached" => |g: Weapon| look(g).map(|gun| gun.has(SILENCER));
        c"GrenadeLauncherAttachable" => |g: Weapon| look(g).map(|gun| gun.fit().takes(LAUNCHER));
        c"ScopeAttachable" => |g: Weapon| look(g).map(|gun| gun.fit().takes(SCOPE));
        c"SilencerAttachable" => |g: Weapon| look(g).map(|gun| gun.fit().takes(SILENCER));
        c"GetGrenadeLauncherName" => |g: Weapon| look(g).map(|gun| gun.addons().name(LAUNCHER).map(|name| Text(name.as_ptr())));
        c"GetSilencerName" => |g: Weapon| look(g).map(|gun| gun.addons().name(SILENCER).map(|name| Text(name.as_ptr())));
        c"IsSilencerBoneHidden" => |g: Weapon| look(g).map(|gun| gun.addons().now.hides_silencer);
        c"GetZoomType" => |g: Weapon| look(g).map(|gun| f32::from(gun.addons().now.sights));
        c"ForceSetZoomType" => |g: Weapon, to: f32| look(g).map(|gun| {
            gun.addons().now.sights = whole(to) as u8;
            Nothing
        });

        c"IsZoomEnabled" => |g: Weapon| numbers(g).map(|it| it.zoom.can);
        c"IsZoomed" => |g: Weapon| numbers(g).map(|it| it.zoom.on);
        c"IsDynamicZoom" => |g: Weapon| numbers(g).map(|it| f64::from(it.zoom.changes));
        c"SetDynamicZoom" => |g: Weapon, to: bool| zoom(g, |it| it.zoom.changes = to.into());
        c"GetScopeZoomFactor" => |g: Weapon| numbers(g).map(|it| it.zoom.scope);
        c"SetScopeZoomFactor" => |g: Weapon, to: f32| zoom(g, |it| it.zoom.scope = to);
        c"GetMinScopeZoomFactor" => |g: Weapon| numbers(g).map(|it| it.zoom.widest);
        c"SetMinScopeZoomFactor" => |g: Weapon, to: f32| zoom(g, |it| it.zoom.widest = to);
        c"GetZoomStepCount" => |g: Weapon| numbers(g).map(|it| it.zoom.steps);
        c"SetZoomStepCount" => |g: Weapon, to: f32| zoom(g, |it| it.zoom.steps = to);

        c"SetLightShotDisabled" => |g: Weapon, off: bool| numbers(g).map(|it| {
            it.has_light = !off;
            Nothing
        });
        c"IsSingleHanded" => |g: Weapon| numbers(g).map(|it| it.one_hand);
        c"set_ef_main_weapon_type" => |g: Weapon, to: u32| numbers(g).map(|it| {
            it.main_kind = to;
            Nothing
        });
        c"set_ef_weapon_type" => |g: Weapon, to: u32| numbers(g).map(|it| {
            it.kind = to;
            Nothing
        });

        c"RealRPM" => |g: Weapon| numbers(g).map(|it| per_minute(it.shot_time));
        c"SetRealRPM" => |g: Weapon, to: f32| numbers(g).map(|it| {
            it.shot_time = per_minute(to);
            Nothing
        });
        c"ModeRealRPM" => |g: Weapon| numbers(g).map(|it| per_minute(it.mode_shot_time));
        c"SetModeRealRPM" => |g: Weapon, to: f32| numbers(g).map(|it| {
            it.mode_shot_time = per_minute(to);
            Nothing
        });
        c"GetHitPower" => |g: Weapon| numbers(g).map(|it| it.power[difficulty()]);
        c"SetHitPower" => |g: Weapon, to: f32| numbers(g).map(|it| {
            it.power = [to; 4];
            Nothing
        });
        c"GetHitPowerCritical" => |g: Weapon| numbers(g).map(|it| it.critical_power[difficulty()]);
        c"SetHitPowerCritical" => |g: Weapon, to: f32| numbers(g).map(|it| {
            it.critical_power = [to; 4];
            Nothing
        });

        c"GetAmmoElapsed" => |g: Weapon| ammo(g).map(|it| f64::from(it.loaded));
        c"GetAmmoMagSize" => |g: Weapon| ammo(g).map(|it| f64::from(it.size));
        c"SetAmmoMagSize" => |g: Weapon, to: i32| look(g).map(|gun| {
            gun.magazine().size = to.max(0);
            if gun.magazine().loaded > to {
                gun.set_count(to);
            }
            Nothing
        });
        c"GetAmmoType" => |g: Weapon| ammo(g).map(|it| f32::from(it.kind));
        c"GetAmmoName" => |g: Weapon| look(g).map(|gun| {
            let name = gun.kind_name(false, gun.magazine().kind);
            Text(if name.is_null() { c"".as_ptr() } else { name })
        });
        c"IsMisfire" => |g: Weapon| states(g).map(|it| it.jammed);
        c"SetMisfire" => |g: Weapon, to: bool| states(g).map(|it| {
            it.jammed = to;
            Nothing
        });

        c"Get_mOffset" => |g: Weapon| numbers(g).map(|it| New(it.offset));
        c"Get_mStrapOffset" => |g: Weapon| numbers(g).map(|it| New(it.back_offset));
        c"Get_strap_bone0" => |g: Weapon| numbers(g).map(|it| Text(it.strap_bones[0]));
        c"Get_strap_bone1" => |g: Weapon| numbers(g).map(|it| Text(it.strap_bones[1]));

        c"can_kill" => |g: Weapon| look(g).map(|gun| gun.all_ammo(true) != 0 || gun.kinds(false).is_empty());
        c"GetScopeName" => |g: Weapon| look(g).map(|gun| gun.scope_item());
        c"SetSilencerName" => |g: Weapon, name: Text| look(g).map(|gun| !name.0.is_null() && gun.rename_silencer(&given(name).to_owned()));
        c"SetSilencerBoneHidden" => |g: Weapon, hidden: bool| look(g).map(|gun| {
            gun.hide_silencer(hidden);
            Nothing
        });
        c"StopZoom" => |g: Weapon| look(g).map(|gun| gun.does().stop_zoom());
        c"IsTextureZoomActive" => |g: Weapon| look(g).map(|gun| gun.looks_through_picture());
        c"GetInertionAimFactor" => |g: Weapon| numbers(g).map(|it| 1.0 - it.zoom.raised);
        c"GetZoomPostprocess" => |g: Weapon| look(g).map(|gun| or_empty(&gun.gun().names.zoom_effect));
        c"SetZoomPostprocess" => |g: Weapon, name: Text| look(g).map(|gun| {
            gun.set_night_effect(&given(name).to_owned());
            Nothing
        });
        c"GetScopeAliveDetector" => |g: Weapon| look(g).map(|gun| or_empty(&gun.gun().names.alive_detector));
        c"SetScopeAliveDetector" => |g: Weapon, name: Text| look(g).map(|gun| {
            gun.set_alive_detector(&given(name).to_owned());
            Nothing
        });
        c"SetFlameParticles" => |g: Weapon, name: Text| look(g).map(|gun| {
            gun.gun().names.flame_now = named(given(name));
            Nothing
        });
        c"SetSmokeParticles" => |g: Weapon, name: Text| look(g).map(|gun| {
            gun.gun().names.smoke_now = named(given(name));
            Nothing
        });
        c"GetBaseDispersion" => |g: Weapon, cartridge: f32| look(g).map(|gun| gun.own_spread(cartridge));
        c"GetSuitableAmmoTotal" => |g: Weapon, with_coming: bool| look(g).map(|gun| f64::from(gun.all_ammo(with_coming)));
        c"SetAmmoElapsed" => |g: Weapon, count: i32| look(g).map(|gun| {
            gun.set_count(count);
            Nothing
        });
        c"SwitchAmmoType" => |g: Weapon, keys: u32| look(g).map(|gun| gun.does().change_ammo(keys & PRESSED != 0));
        c"GetMagazineWeight" => |g: Weapon| look(g).map(|gun| gun.with_loader(|loader| loader.weight(false)));
        c"SetAmmoType" => |g: Weapon, kind: u8| ammo(g).map(|it| {
            it.kind = kind;
            Nothing
        });
        c"SetAmmoType" => |g: Weapon, name: Text| look(g).map(|gun| {
            let name = given(name);
            if let Some(kind) = gun.kinds(false).iter().position(|kind| kind.c_str().unwrap_or_default() == name) {
                gun.magazine().kind = kind as u8;
            }
            Nothing
        });
        c"AmmoTypeForEach" => |g: Weapon, ask: LuaFunction| look(g).map(|gun| each_kind(gun, false, ask));
        c"GetFireMode" => |g: Weapon| look(g).map(|gun| f64::from(gun.fire_mode()));
        c"GetFireModeIndex" => |g: Weapon| states(g).map(|it| f64::from(it.mode));
        c"GetFireModes" => |g: Weapon| look(g).map(Modes);

        c"get_CurrentFirePoint" => |g: Weapon| look(g).map(|gun| {
            let at = gun.points();
            New(if gun.fit().takes(SILENCER) && gun.has(SILENCER) { at.silencer } else { at.muzzle })
        });
        c"get_CurrentFirePoint2" => |g: Weapon| look(g).map(|gun| New(gun.points().muzzle_2));
        c"get_CurrentFirePointSilencer" => |g: Weapon| look(g).map(|gun| New(gun.points().silencer));
        c"UseCustomHudOffset" => |g: Weapon, on: bool| look(g).map(|gun| {
            gun.gun().head.own_offset = on;
            Nothing
        });
        c"Set_mOffset" => |g: Weapon, at: ByValue<Vec3>, turned: ByValue<Vec3>| numbers(g).map(|it| {
            it.offset = placed(at.0, turned.0);
            Nothing
        });
        c"Set_mStrapOffset" => |g: Weapon, at: ByValue<Vec3>, turned: ByValue<Vec3>| numbers(g).map(|it| {
            it.back_offset = placed(at.0, turned.0);
            Nothing
        });
        c"Get_strapped_mode" => |g: Weapon| look(g).map(|gun| gun.gun().head.is_strapped);
        c"HandDependence" => |g: Weapon| numbers(g).map(|it| f64::from(it.hands));
        c"Cost" => |g: Weapon| look(g).map(|gun| f64::from(Item::costs(gun.item())));
        c"Weight" => |g: Weapon| look(g).map(|gun| Item::weighs(gun.item()));
        c"IsPending" => |g: Weapon| look(g).map(|gun| gun.state().is_pending());
        c"SetPending" => |g: Weapon, on: bool| look(g).map(|gun| {
            gun.state().set_pending(on);
            Nothing
        });

        c"GetInertionOffsetLRUD" => |g: Weapon| inertion(g).map(|it| New(it.limit));
        c"GetInertionOffsetLRUDAim" => |g: Weapon| inertion(g).map(|it| New(it.limit_aim));
    };
    functions.push((
        c"GetAmmoCount_forType",
        vec![
            overload(|g: *mut Weapon, kind: Text| unsafe {
                look(Pointer(g)).map(|gun| f64::from(gun.count_of(kind.0)))
            }),
            overload(|g: *mut Weapon, kind: u8| unsafe {
                look(Pointer(g)).map(|gun| f64::from(if usize::from(kind) < gun.kinds_count() { gun.carried_of(kind) } else { 0 }))
            }),
        ],
    ));
    macro_rules! limits {
        ($($set:literal => $field:ident;)*) => {$(
            functions.push(($set, vec![
                overload(|g: *mut Weapon, to: ByValue<Vec4>| unsafe {
                    inertion(Pointer(g)).map(|it| {
                        it.$field = to.0;
                        Nothing
                    })
                }),
                overload(|g: *mut Weapon, left: f32, right: f32, up: f32, down: f32| unsafe {
                    inertion(Pointer(g)).map(|it| {
                        it.$field = Vec4 { x: left, y: right, z: up, w: down };
                        Nothing
                    })
                }),
            ]));
        )*};
    }
    limits! {
        c"SetInertionOffsetLRUD" => limit;
        c"SetInertionOffsetLRUDAim" => limit_aim;
    }
    functions.extend(places! {
        c"Set_mFirePoint" => fire_point;
        c"Set_mFirePoint2" => second_fire_point;
        c"Set_mFirePointSilencer" => silencer_fire_point;
        c"Set_mShellPoint" => shell_point;
    });
    functions.extend(each! { numbers: f32;
        c"GetZoomFactor", c"SetZoomFactor" => zoom.now;
        c"GetZoomRotateTime", c"SetZoomRotateTime" => zoom.time;
        c"GetFireDispersion", c"SetFireDispersion" => spread;
        c"GetMisfireStartCondition", c"SetMisfireStartCondition" => jams_from;
        c"GetMisfireEndCondition", c"SetMisfireEndCondition" => jams_to;
        c"RPM", c"SetRPM" => shot_time;
        c"ModeRPM", c"SetModeRPM" => mode_shot_time;
        c"GetFirstBulletDisp", c"SetFirstBulletDisp" => first_bullet.spread;
        c"GetHitImpulse", c"SetHitImpulse" => impulse;
        c"GetFireDistance", c"SetFireDistance" => distance;

        c"Get_PDM_Base", c"Set_PDM_Base" => sway.base;
        c"Get_PDM_Vel_F", c"Set_PDM_Vel_F" => sway.by_speed;
        c"Get_PDM_Accel_F", c"Set_PDM_Accel_F" => sway.by_turn;
        c"Get_PDM_Crouch", c"Set_PDM_Crouch" => sway.crouched;
        c"Get_PDM_Crouch_NA", c"Set_PDM_Crouch_NA" => sway.crouched_still;
        c"Get_PDM_BuckShot", c"Set_PDM_BuckShot" => sway.of_pellets;
        c"GetCrosshairInertion", c"SetCrosshairInertion" => crosshair_inertion;
        c"Get_Silencer_PDM_Base", c"Set_Silencer_PDM_Base" => silencer_now.addon.sway;
        c"Get_Silencer_PDM_Vel", c"Set_Silencer_PDM_Vel" => silencer_now.addon.sway_by_speed;
        c"Get_Silencer_PDM_Accel", c"Set_Silencer_PDM_Accel" => silencer_now.addon.sway_by_turn;
        c"Get_Silencer_CrosshairInertion", c"Set_Silencer_CrosshairInertion" => silencer_now.addon.crosshair;
        c"Get_Scope_PDM_Base", c"Set_Scope_PDM_Base" => scope_now.sway;
        c"Get_Scope_PDM_Vel", c"Set_Scope_PDM_Vel" => scope_now.sway_by_speed;
        c"Get_Scope_PDM_Accel", c"Set_Scope_PDM_Accel" => scope_now.sway_by_turn;
        c"Get_Scope_CrosshairInertion", c"Set_Scope_CrosshairInertion" => scope_now.crosshair;
        c"Get_Launcher_PDM_Base", c"Set_Launcher_PDM_Base" => launcher_now.sway;
        c"Get_Launcher_PDM_Vel", c"Set_Launcher_PDM_Vel" => launcher_now.sway_by_speed;
        c"Get_Launcher_PDM_Accel", c"Set_Launcher_PDM_Accel" => launcher_now.sway_by_turn;
        c"Get_Launcher_CrosshairInertion", c"Set_Launcher_CrosshairInertion" => launcher_now.crosshair;

        c"GetCamRelaxSpeed", c"SetCamRelaxSpeed" => recoil.relax;
        c"GetCamRelaxSpeed_AI", c"SetCamRelaxSpeed_AI" => recoil.relax_of_stalkers;
        c"GetCamDispersion", c"SetCamDispersion" => recoil.spread;
        c"GetCamDispersionInc", c"SetCamDispersionInc" => recoil.spread_more;
        c"GetCamDispersionFrac", c"SetCamDispersionFrac" => recoil.spread_part;
        c"GetCamMaxAngleVert", c"SetCamMaxAngleVert" => recoil.most_up;
        c"GetCamMaxAngleHorz", c"SetCamMaxAngleHorz" => recoil.most_aside;
        c"GetCamStepAngleHorz", c"SetCamStepAngleHorz" => recoil.step_aside;
        c"GetZoomCamRelaxSpeed", c"SetZoomCamRelaxSpeed" => aimed_recoil.relax;
        c"GetZoomCamRelaxSpeed_AI", c"SetZoomCamRelaxSpeed_AI" => aimed_recoil.relax_of_stalkers;
        c"GetZoomCamDispersion", c"SetZoomCamDispersion" => aimed_recoil.spread;
        c"GetZoomCamDispersionInc", c"SetZoomCamDispersionInc" => aimed_recoil.spread_more;
        c"GetZoomCamDispersionFrac", c"SetZoomCamDispersionFrac" => aimed_recoil.spread_part;
        c"GetZoomCamMaxAngleVert", c"SetZoomCamMaxAngleVert" => aimed_recoil.most_up;
        c"GetZoomCamMaxAngleHorz", c"SetZoomCamMaxAngleHorz" => aimed_recoil.most_aside;
        c"GetZoomCamStepAngleHorz", c"SetZoomCamStepAngleHorz" => aimed_recoil.step_aside;
    });
    functions.extend(each! { inertion: f32;
        c"GetInertionTendtoSpeed", c"SetInertionTendtoSpeed" => speed;
        c"GetInertionTendtoAimSpeed", c"SetInertionTendtoAimSpeed" => speed_aim;
        c"GetInertionTendtoRetSpeed", c"SetInertionTendtoRetSpeed" => return_speed;
        c"GetInertionTendtoRetAimSpeed", c"SetInertionTendtoRetAimSpeed" => return_speed_aim;
        c"GetInertionMinAngle", c"SetInertionMinAngle" => least;
        c"GetInertionMinAngleAim", c"SetInertionMinAngleAim" => least_aim;
    });
    offer::<Weapon>(l, functions);
}

/// Of those with a magazine. Their class is derived from that of all weapons, so it comes after its functions are there.
///
/// # Safety
/// As above, which was called before.
pub unsafe fn offer_magazines(l: *mut State) {
    Magazined::begin(l);
    offer::<Magazined>(
        l,
        one! {
            c"SetFireMode" => |g: Magazined, to: i32| arm(g.0).map(|gun| {
                gun.set_mode(to);
                Nothing
            });
            c"SetShootSound" => |g: Magazined, name: Text| arm(g.0).map(|gun| {
                gun.gun().shot_sound = given(name).to_owned();
                Nothing
            });
        },
    );
}

/// Of those that can have a launcher under the barrel, whose class is derived from the one above
///
/// # Safety
/// As above.
pub unsafe fn offer_launchers(l: *mut State) {
    WithLauncher::begin(l);
    offer::<WithLauncher>(
        l,
        one! {
            c"GetGrenadeLauncherMode" => |g: WithLauncher| states(g).map(|it| it.launcher);
            c"SetGrenadeLauncherMode" => |g: WithLauncher, on: bool| arm(g.0).map(|gun| {
                gun.use_launcher(on);
                Nothing
            });
            c"GetAmmoElapsed2" => |g: WithLauncher| ammo(g).map(|it| f32::from(it.other_loaded));
            c"SetAmmoElapsed2" => |g: WithLauncher, count: i32| arm(g.0).map(|gun| {
                gun.with_loader(|loader| loader.set_other_count(count as u8));
                Nothing
            });
            c"GetAmmoMagSize2" => |g: WithLauncher| ammo(g).map(|it| f64::from(it.other_size));
            c"GetAmmoType2" => |g: WithLauncher| ammo(g).map(|it| f32::from(it.other_kind));
            c"SetAmmoType2" => |g: WithLauncher, to: u8| ammo(g).map(|it| {
                it.other_kind = to;
                Nothing
            });
            c"AmmoTypeForEach2" => |g: WithLauncher, ask: LuaFunction| arm(g.0).map(|gun| each_kind(gun, true, ask));
        },
    );
}

/// Of knives
///
/// # Safety
/// `l` is a state in which their class is registered.
pub unsafe fn offer_knives(l: *mut State) {
    Blade::begin(l);
    unsafe fn attack<'a>(gun: *mut Blade, which: usize) -> Try<&'a mut Attack> {
        arm(gun).map(|gun| &mut gun.knife().head.attacks[which])
    }
    macro_rules! numbers {
        ($($get:literal, $set:literal => $which:literal $field:ident;)*) => {
            vec![$(
                ($get, vec![overload(|g: *mut Blade| unsafe { attack(g, $which).map(|it| it.$field) })]),
                ($set, vec![overload(|g: *mut Blade, to: f32| unsafe {
                    attack(g, $which).map(|it| {
                        it.$field = to;
                        Nothing
                    })
                })]),
            )*]
        };
    }
    offer::<Blade>(l, numbers! {
        c"GetHit1Power", c"SetHit1Power" => 0 power;
        c"GetHit2Power", c"SetHit2Power" => 1 power;
        c"GetHit1PowerCritical", c"SetHit1PowerCritical" => 0 critical_power;
        c"GetHit2PowerCritical", c"SetHit2PowerCritical" => 1 critical_power;
        c"GetHit1Impulse", c"SetHit1Impulse" => 0 impulse;
        c"GetHit2Impulse", c"SetHit2Impulse" => 1 impulse;
    });
}

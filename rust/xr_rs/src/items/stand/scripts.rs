//! What scripts ask the machine gun on a stand and change about it: `CWeaponStatMgun`, and the ammunition of `game_object`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::{name, Gun, Stand};
use crate::items::magazine;
use crate::math::{Vec2, Vec3};
use crate::object::Object;
use crate::scripts::calls::Function;
use crate::scripts::bind::offer::{offer, overload, ByValue, New, Nothing, Pointer, Text};
use crate::scripts::game_class::{game_class, GameClass};
use crate::scripts::lua::State;
use crate::scripts::records::GameObject;
use core::ptr::{null, null_mut};
use core::sync::atomic::Ordering::Relaxed;

game_class! {
    /// `CWeaponStatMgun`
    OnStand = "CWeaponStatMgun@";
}

type Try<T> = Result<T, &'static str>;
const NO_GUN: &str = "there is no gun on a stand";

/// One that the rest of Rust works on for scripts
#[derive(Clone, Copy)]
pub struct Mounted(Gun);

impl Mounted {
    pub(crate) fn of(object: Object) -> Option<Mounted> {
        object.whole::<Stand>().map(|it| Mounted(Gun(it)))
    }
    pub(crate) fn magazine<'a>(self) -> &'a mut magazine::Head {
        &mut self.0.it().ammo.head
    }
    /// How many kinds of cartridges fit
    pub(crate) fn kinds_count(self) -> usize {
        self.0.kinds() as usize
    }
    /// How many of a kind the one who stands there carries
    pub(crate) fn carried_of(self, kind: u8) -> u32 {
        self.0.count_of(kind.into())
    }
    /// `Action`, `SetParam`
    pub(crate) fn act(self, what: u32, on: bool) {
        self.0.act(what, on);
    }
    pub(crate) fn looks(self, how: i32, at: Vec3) {
        self.0.looks(how, at);
    }
    pub(crate) fn set_count(self, count: i32) {
        self.0.set_count(count);
    }
    pub(crate) fn set_kind(self, kind: u8) {
        self.0.set_kind(kind);
    }
    pub(crate) fn empty(self, keep: bool) {
        self.0.unload(keep);
    }
}

/// Whether a function of a script says that loading takes cartridges from whoever stands there. It is given the gun as what it is, too.
pub(super) unsafe fn takes_ammo(gun: Object, function: &[u8], owner: Option<Object>) -> bool {
    let as_gun = Pointer(gun.address().wrapping_byte_offset(-OnStand::place().load(Relaxed)).cast::<OnStand>());
    let owner = owner.map_or(Pointer(null_mut()), |owner| owner.for_scripts());
    Function::find_for::<bool>(function).is_some_and(|takes| takes.ask((gun.for_scripts(), as_gun, owner)))
}

unsafe fn gun(it: *mut OnStand) -> Try<Gun> {
    OnStand::whole::<Stand>(it).map(Gun).ok_or(NO_GUN)
}

/// The two ends of how far it turns, as scripts have them: the other way round and with the other sign
fn turned(limits: Vec2) -> New<Vec2> {
    New(Vec2 { x: -limits.y, y: -limits.x })
}

/// # Safety
/// `l` is a state in which the class is registered.
pub unsafe fn offer_stands(l: *mut State) {
    OnStand::begin(l);
    macro_rules! one {
        ($($name:literal => |$g:ident $(, $a:ident: $t:ty)*| $does:expr;)*) => {
            vec![$(($name, vec![overload(|$g: *mut OnStand $(, $a: $t)*| unsafe {
                #[allow(unused_variables)]
                let $g = gun($g)?;
                Try::Ok($does)
            })])),*]
        };
    }
    offer::<OnStand>(l, one! {
        c"Action" => |g, what: u16, how: u32| {
            g.act(what.into(), how == 1);
            Nothing
        };
        c"SetParam" => |g, how: i32, to: ByValue<Vec3>| {
            g.looks(how, to.0);
            Nothing
        };
        c"ExitPosition" => |g| New(g.leaves_at());
        c"IsWorking" => |g| f64::from(u8::from(g.it().works));
        c"GetState" => |g| f64::from(g.it().turret.head.state as u16);
        c"GetStateDelay" => |g| g.it().turret.head.reloads_for;
        c"GetReloadDelay" => |g| g.it().turret.head.reload_time;
        c"GetOwner" => |g| match g.it().owner {
            Some(owner) => owner.for_scripts(),
            None => Pointer::<GameObject>(null_mut()),
        };
        c"GetFirePos" => |g| New(g.it().turret.head.fire_at);
        c"GetFireDir" => |g| New(g.it().turret.head.fire_dir);
        c"GetTraverseLimitHorz" => |g| turned(g.it().turret.head.limits[1]);
        c"SetTraverseLimitHorz" => |g, to: ByValue<Vec2>| {
            g.it().turret.set_limits(1, to.0);
            Nothing
        };
        c"GetTraverseLimitVert" => |g| turned(g.it().turret.head.limits[0]);
        c"SetTraverseLimitVert" => |g, to: ByValue<Vec2>| {
            g.it().turret.set_limits(0, to.0);
            Nothing
        };
        c"GetActorOffsets" => |g| New(g.it().turret.head.stands);
        c"SetActorOffsets" => |g, to: ByValue<Vec3>| {
            g.it().turret.head.stands = to.0;
            Nothing
        };
        c"GetBaseDispersion" => |g, cartridge: f32| g.own_spread(cartridge);
        c"GetFireDispersion" => |g, with_cartridge: bool, _for_crosshair: bool| g.spread(with_cartridge);
        c"GetAnimation" => |g, of: i32| Text(g.it().poses.get(usize::from(of as u8)).map_or(null(), |pose| pose.as_ptr()));
        c"SetAnimation" => |g, of: i32, motion: Text| {
            if let Some(pose) = g.it().poses.get_mut(usize::from(of as u8)).filter(|_| !motion.0.is_null()) {
                *pose = name(motion.0).to_owned();
            }
            Nothing
        };
        c"GetAmmoMagSize" => |g| f64::from(g.it().ammo.head.size);
        c"GetAmmoElapsed" => |g| f64::from(g.it().ammo.head.loaded);
        c"SetAmmoElapsed" => |g, count: i32| {
            g.set_count(count);
            Nothing
        };
        c"GetAmmoType" => |g| f64::from(g.it().ammo.head.kind);
        c"SetAmmoType" => |g, kind: u8| {
            g.set_kind(kind);
            Nothing
        };
        c"SetNextAmmoTypeOnReload" => |g, kind: u8| {
            g.it().turret.load_next(kind);
            Nothing
        };
    });
}

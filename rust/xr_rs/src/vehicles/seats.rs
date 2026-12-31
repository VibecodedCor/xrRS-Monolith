//! Whatever somebody can sit in or stand at, for whoever does: a car, a gun on a stand or a seat that scripts make. `CHolderCustom`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::seat::Seat;
use crate::cars::{self, sight, Car};
use crate::configs::{self, SharedStr};
use crate::items::stand::{self, scripts::Mounted, Stand};
use crate::engine_cpp::imports;
use crate::math::Vec3;
use crate::scripts::bind::offer::{offer, ByValue, Pointer};
use crate::scripts::game_class::{done, functions, game_class};
use crate::scripts::lua::State;
use crate::scripts::records::GameObject;
use crate::object::Object;
use crate::physics::hands;
use crate::whole::What;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{from_ref, null_mut};

/// Who sits somewhere, and what scripts lock: `XrRsPlace` in `src/xrGame/holder_custom.h`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Taken {
    who: Option<Object>,
    nobody_enters: bool,
    nobody_leaves: bool,
}

const _: () = assert!(core::mem::offset_of!(Taken, nobody_leaves) == 9);

/// A place where somebody can sit or stand
#[derive(Clone, Copy)]
pub struct Place {
    taken: Taken,
    /// What is said to who looks at it
    hint: SharedStr,
}

impl Default for Place {
    fn default() -> Place {
        Place { taken: Taken::default(), hint: SharedStr::NULL }
    }
}

/// How a key goes, as [`What::Steered`] has it
#[derive(Clone, Copy)]
pub(crate) enum Key {
    Release,
    Press,
    Hold,
}

/// One of these
#[derive(Clone, Copy)]
pub(crate) struct Ride(Object);

// SAFETY of all blocks: whoever has one knows that the object is there, and that it is one of these.
impl Ride {
    pub(crate) fn of(object: Object) -> Option<Ride> {
        place_of(object).map(|_| Ride(object))
    }
    fn place(self) -> Place {
        place_of(self.0).map_or_else(Place::default, |place| unsafe { *place })
    }
    fn car(self) -> Option<*mut Car> {
        self.0.whole()
    }
    fn does<T>(self, what: What, with: *mut T) -> bool {
        unsafe { self.0.does(what, 0, with) }
    }

    /// `EnterLocked`, `ExitLocked`, `Engaged`
    pub(crate) fn lets_nobody_in(self) -> bool {
        self.place().taken.nobody_enters
    }
    pub(crate) fn lets_nobody_out(self) -> bool {
        self.place().taken.nobody_leaves
    }
    pub(crate) fn is_taken(self) -> bool {
        self.place().taken.who.is_some()
    }
    fn gun(self) -> Option<Mounted> {
        Mounted::of(self.0)
    }
    fn who(self) -> Option<Object> {
        self.place().taken.who
    }
    /// Nobody can get in, or out, until a script says so.
    fn lock_in(self, on: bool) {
        place_of(self.0).into_iter().for_each(|place| unsafe { (*place).taken.nobody_enters = on });
    }
    fn lock_out(self, on: bool) {
        place_of(self.0).into_iter().for_each(|place| unsafe { (*place).taken.nobody_leaves = on });
    }
    /// What is said to who looks at it
    pub(crate) fn hint(self) -> *const c_char {
        self.place().hint.c_str().map_or(core::ptr::null(), CStr::as_ptr)
    }

    /// `Use`: whether the player, who stands there, looks at the right part of it
    pub(crate) fn lets_use(self, feet: Vec3) -> bool {
        let numbers = unsafe { &(*crate::engine_device::data()).numbers };
        let (from, dir) = (numbers.position, numbers.direction);
        let mut seen = [from_ref(&from), from_ref(&dir), from_ref(&feet)];
        self.does(What::Used, &raw mut seen)
    }
    /// `attach_Actor`: whether it takes them
    pub(crate) fn takes(self, who: Object) -> bool {
        self.does(What::Boards, who.address())
    }
    /// `detach_Actor`
    pub(crate) fn lets_go(self) {
        self.does(What::Alights, null_mut::<c_void>());
    }
    /// Where they get out, and how fast they are then
    pub(crate) fn way_out(self) -> (Vec3, Vec3) {
        let mut at = Vec3::ZERO;
        self.does(What::WayOut, &raw mut at);
        (at, self.car().map_or(Vec3::ZERO, |car| unsafe { cars::life::velocity(car, true) }))
    }
    /// `allowWeapon`
    pub(crate) fn lets_shoot(self) -> bool {
        self.does(What::MayShoot, null_mut::<c_void>())
    }
    /// `HUDView`
    pub(crate) fn is_seen_from_inside(self) -> bool {
        self.does(What::IsInside, null_mut::<c_void>())
    }
    /// `UpdateEx`: a frame, with the field of view
    pub(crate) fn frame(self, mut fov: f32) {
        self.does(What::Ridden, &raw mut fov);
    }
    pub(crate) fn key(self, action: u32, how: Key) {
        unsafe { self.0.does(What::Steered, action << 2 | how as u32, null_mut::<c_void>()) };
    }
    pub(crate) fn mouse(self, mut by: [i32; 2]) {
        self.does(What::Mouse, &raw mut by);
    }
    /// Whether it has sights to choose from
    pub(crate) fn wheel(self, direction: i32) -> bool {
        let Some(car) = self.car() else { return false };
        unsafe {
            if sight::count(car) == 0 {
                return false;
            }
            sight::wheel(car, direction);
        }
        true
    }
    /// A car with a driver, not one that is driven from afar
    pub(crate) fn is_driven(self) -> bool {
        self.car().is_some_and(|car| unsafe { !(*car).goes_by_itself })
    }
    /// How the driver of a car sits
    pub(crate) fn driver_pose(self) -> u32 {
        self.car().map_or(0, |car| unsafe { (*car).pose.into() })
    }
    /// Whoever stands at it moves as the gun wants.
    pub(crate) fn poses(self) {
        if let Some(gun) = self.0.whole::<Stand>() {
            unsafe { stand::poses(gun) };
        }
    }
    /// Its body may break into parts, or not while somebody looks for room beside it.
    pub(crate) fn may_split(self, on: bool) {
        if let Some(shell) = self.0.body() {
            unsafe { hands::may_split(shell, on) };
        }
    }
}

fn place_of(object: Object) -> Option<*mut Place> {
    // SAFETY: as above
    unsafe {
        if let Some(car) = object.whole::<Car>() {
            Some(&raw mut (*car).place)
        } else if let Some(gun) = object.whole::<Stand>() {
            Some(&raw mut (*gun).place)
        } else {
            object.whole::<Seat>().map(|seat| &raw mut (*seat).place)
        }
    }
}

/// Whoever looks for it reads this: `use_action_hint`
pub(crate) unsafe fn set_hint(object: Object, hint: Option<&CStr>) {
    if let Some(place) = place_of(object) {
        (*place).hint = hint.map_or(SharedStr::NULL, |hint| configs::shared(hint.to_bytes()));
    }
}

/// `attach_Actor`, `detach_Actor`
pub(super) unsafe fn seat(object: Object, who: Option<Object>) {
    if let Some(place) = place_of(object) {
        (*place).taken.who = who;
    }
}

pub(crate) unsafe fn lock(object: Object, enter: bool, leave: bool) {
    if let Some(place) = place_of(object) {
        ((*place).taken.nobody_enters, (*place).taken.nobody_leaves) = (enter, leave);
    }
}

// ---- for scripts ----

game_class! {
    /// `CHolderCustom`
    ForRide = "CHolderCustom@";
}

unsafe fn ride(it: *mut ForRide) -> Result<Ride, &'static str> {
    <ForRide as crate::scripts::game_class::GameClass>::object(it).and_then(Ride::of).ok_or("there is nothing to sit in")
}

/// # Safety
/// `l` is a state in which the class is registered.
pub unsafe fn offer_rides(l: *mut State) {
    offer::<ForRide>(l, functions! { ForRide, ride;
        c"engaged" => |it| it.is_taken();
        c"Action" => |it, what: u16, how: u32| done!(match it.car() {
            Some(c) => (*c).act_gun(what, how == 1),
            None => if let Some(gun) = it.gun() { gun.act(what.into(), how == 1) },
        });
        c"SetParam" => |it, how: i32, at: ByValue<Vec3>| done!(match it.car() {
            Some(c) => cars::scripts::aim(c, how, at.0),
            None => if let Some(gun) = it.gun() { gun.looks(how, at.0) },
        });
        c"SetEnterLocked" => |it, on: bool| done!(it.lock_in(on));
        c"SetExitLocked" => |it, on: bool| done!(it.lock_out(on));
        c"Owner" => |it| match it.who() {
            Some(who) => who.for_scripts(),
            None => Pointer::<GameObject>(null_mut()),
        };
    });
}

// ---- C interface: src/xrGame/holder_custom.h ----

/// `Camera`. Null for no vehicle
#[no_mangle]
pub extern "C-unwind" fn xr_rs_ride_camera(object: Option<Object>) -> *mut c_void {
    let mut eyes = null_mut::<c_void>();
    if let Some(ride) = object.and_then(Ride::of) {
        ride.does(What::Eyes, &raw mut eyes);
    }
    eyes
}

//! The kinds of objects in the world, and what each does when it is asked for its part of a step: `CPHShell`, `CPHCharacter`,
//! `CPHActivationShape` and `CPHStaticGeomShell`, as far as they are a `CPHObject`.
//!
//! Each of them is in Rust, so a step goes from one to the next without the game. It is only asked where an object is in the grid of all
//! objects, and told what it has to know: [`super::holders`].

#![allow(clippy::missing_safety_doc)] // All of it works on objects of C++ that point to each other.

use super::contacts::{near_level, Meeting};
use super::figure::{xr_rs_ph_figure_near_ladder, Figure};
use super::geometry::{shapes_as_one, GameShape, PartShapes};
use super::holders::{holders, Holder};
use super::islands;
use super::ladder::Rungs;
use super::objects::*;
use super::ode::bodies::{dBodyDisable, dBodyEnable};
use super::ode::spaces::Geom;
use super::room::Room;
use super::shapes::data_of;
use super::shells::Shell;
use super::world::{world, World};
use std::ffi::c_void;
use std::ptr::addr_of_mut;

/// `XrRsPhObject::Kind`
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Still,
    Shell,
    Figure,
    Room,
    #[cfg(feature = "rigs")]
    Any,
}

/// The same with what it is
#[derive(Clone, Copy)]
pub(super) enum Is {
    Still(*mut Still),
    Shell(*mut Shell),
    Figure(*mut Figure),
    Room(*mut Room),
    #[cfg(feature = "rigs")]
    Any(*mut GameObject, &'static rig::Asks),
}

/// `XrRsPhStill`, which a `CPHStaticGeomShell` has: something that does not move until it breaks, or a ladder
#[repr(C)]
pub struct Still {
    object: *mut Object,
    shapes: *mut PartShapes,
    /// Or null
    ladder: *const Rungs,
    /// It never is among the objects that are awake. Whoever touches it makes that it is told about the end of the step.
    updated: Updated,
}

const _: () = assert!(size_of::<Still>() == 64);

static STILL: Own = Own { tune: |_| {}, update: |s| unsafe { was_touched(s.cast()) }, forget: |_, _| {} };

/// `CPHStaticGeomShell::PhDataUpdate`
unsafe fn was_touched(s: *mut Still) {
    let island = addr_of_mut!((*(*s).object).island);
    islands::step_island(island, World::step_time());
    islands::unmerge(island);
    (holders().touched)((*(*s).shapes).holder.cast());
    xr_rs_ph_updated_set(addr_of_mut!((*s).updated), false);
}

// The game may change an object whenever it is asked something, so these hold no references to objects while they ask.

/// The space or shape that has all of it. Null: it has none now
pub(super) unsafe fn shape(o: *mut Object) -> *mut Geom {
    match Object::is_what(o) {
        Is::Still(s) => shapes_as_one(&*(*s).shapes),
        Is::Shell(s) => (*s).space.cast(),
        Is::Figure(f) => (*f).space.cast(),
        Is::Room(r) => (*r).shape,
        #[cfg(feature = "rigs")]
        Is::Any(o, asks) => (asks.shape)(o),
    }
}

/// `Collide`
pub(super) unsafe fn meet_all(o: *mut Object) {
    match Object::is_what(o) {
        Is::Figure(f) => Figure::meet_all(f),
        #[cfg(feature = "rigs")]
        Is::Any(any, asks) => {
            (asks.meets)(any);
            collide(o);
        }
        // `CPHSplitedShell`
        _ if (*o).only_level => near_level(shape(o), o),
        _ => collide(o),
    }
}

/// `PhTune`: before a step
pub(super) unsafe fn tune(o: *mut Object) {
    match Object::is_what(o) {
        Is::Shell(s) => (*s).tune(),
        Is::Figure(f) => Figure::before_step(f),
        Is::Still(_) | Is::Room(_) => {}
        #[cfg(feature = "rigs")]
        Is::Any(o, asks) => (asks.tune)(o, World::step_time()),
    }
}

/// `PhDataUpdate`: after a step
pub(super) unsafe fn update(o: *mut Object) {
    match Object::is_what(o) {
        Is::Shell(s) => (*s).after_step(),
        Is::Figure(f) => (*f).update(),
        Is::Room(r) => (*r).update(),
        Is::Still(_) => {}
        #[cfg(feature = "rigs")]
        Is::Any(o, asks) => (asks.update)(o, World::step_time()),
    }
}

/// `vis_update_activate`, `vis_update_deactivate`: it begins or ends to move.
pub(super) unsafe fn moves(o: *mut Object, is: bool) {
    match Object::is_what(o) {
        Is::Shell(s) => Shell::moves(s, is),
        #[cfg(feature = "rigs")]
        Is::Any(o, asks) => (asks.moves)(o, is),
        _ => {}
    }
}

/// `FreezeContent`, `UnFreezeContent`: only the object itself, not the lists
pub(super) unsafe fn freeze(o: *mut Object, is: bool) {
    match Object::is_what(o) {
        Is::Figure(f) if is => dBodyDisable((*f).body),
        Is::Figure(f) => dBodyEnable((*f).body),
        #[cfg(feature = "rigs")]
        Is::Any(o, asks) => (asks.freezes)(o, is),
        _ => {}
    }
    assert!((*o).is(flag::FROZEN) != is, "an object is frozen, or not, already");
    (*o).set(flag::FROZEN, is);
    (*o).set(flag::ACTIVE, !is);
    moves(o, !is);
    if let Is::Shell(s) = Object::is_what(o) {
        (*s).freeze(is);
    }
}

/// `ClearRecentlyDeactivated`
pub(super) unsafe fn forget_near(o: *mut Object) {
    match Object::is_what(o) {
        Is::Shell(s) => (*s).forget_near(),
        #[cfg(feature = "rigs")]
        Is::Any(o, asks) => (asks.forget_near)(o),
        _ => {}
    }
}

/// `CutVelocity`
pub(super) unsafe fn cut_speed(o: *mut Object, speed: f32, turn: f32) {
    match Object::is_what(o) {
        Is::Shell(s) => (*s).cut_speed(speed, turn),
        Is::Figure(f) => (*f).cut_speed(speed),
        Is::Room(r) => (*r).cut_speed(speed),
        Is::Still(_) => {}
        #[cfg(feature = "rigs")]
        Is::Any(o, asks) => (asks.cut_speed)(o, speed, turn),
    }
}

/// `near_callback`: a character is told of a ladder that it is near.
pub(super) unsafe fn is_near(o: *mut Object, other: *mut Object) {
    match (Object::is_what(o), Object::is_what(other)) {
        (Is::Still(s), Is::Figure(f)) if !(*s).ladder.is_null() => xr_rs_ph_figure_near_ladder(&mut *f, (*s).ladder),
        #[cfg(feature = "rigs")]
        (Is::Any(o, asks), _) => (asks.is_near)(o, (*other).game),
        _ => {}
    }
}

/// `EnableObject`
pub(super) unsafe fn wake_up(o: *mut Object) {
    match Object::is_what(o) {
        Is::Shell(s) => (*s).wake(),
        Is::Figure(f) => (*f).wake_object(),
        Is::Still(s) => xr_rs_ph_updated_set(addr_of_mut!((*s).updated), true),
        Is::Room(_) => wake(o),
        #[cfg(feature = "rigs")]
        Is::Any(o, asks) => (asks.wake)(o),
    }
}

/// `InitContact`: it may change a contact, and whether there is one.
pub(super) unsafe fn touches(o: *mut Object, c: *mut Meeting, collides: &mut bool, materials: [u16; 2]) {
    match Object::is_what(o) {
        Is::Figure(f) => (*f).touches(c, collides, materials),
        #[cfg(feature = "rigs")]
        Is::Any(o, asks) => (asks.touches)(o, c, collides, materials[0], materials[1]),
        _ => {}
    }
}

/// `CastActorCharacter`
pub(super) unsafe fn is_player(o: *mut Object) -> bool {
    match Object::is_what(o) {
        Is::Figure(f) => (*f).is_player,
        #[cfg(feature = "rigs")]
        Is::Any(o, asks) => (asks.is_player)(o),
        _ => false,
    }
}

/// `MoveStorage`: shape number `i` of those whose way in a step is looked at too
pub(super) unsafe fn fast_shape(o: *mut Object, i: usize) -> Option<*mut GameShape> {
    let shape = match Object::is_what(o) {
        Is::Shell(s) => (&(*s).traced).get(i).copied(),
        #[cfg(feature = "rigs")]
        Is::Any(o, asks) => Some((asks.fast_shape)(o, i as u32)),
        _ => None,
    };
    shape.filter(|shape| !shape.is_null())
}

/// The `CPHObject` that has something to do with a shape, as a character. Null if it is something else
pub(super) unsafe fn figure_of(o: *mut GameObject) -> *mut Figure {
    if o.is_null() {
        return std::ptr::null_mut();
    }
    match Object::is_what(object_of(o)) {
        Is::Figure(f) => f,
        _ => std::ptr::null_mut(),
    }
}

/// What C++ keeps of one of them
pub(super) unsafe fn object_of(o: *mut GameObject) -> *mut Object {
    o.cast::<u8>().add((*(*world()).game).object_at).cast()
}

impl Shell {
    /// `PhysicsRefObject`
    pub(super) unsafe fn holder(&self) -> *mut Holder {
        self.parts.first().map_or(std::ptr::null_mut(), |&root| (*(*root).shapes).holder.cast())
    }
}

/// Objects of a rig, which do whatever it wants them to: `oracle/physics_world`. The engine has none.
#[cfg(feature = "rigs")]
pub(super) mod rig {
    use super::*;

    type Fn<A> = unsafe extern "C-unwind" fn(*mut GameObject, A);

    #[repr(C)]
    pub struct Asks {
        pub(super) shape: unsafe extern "C-unwind" fn(*mut GameObject) -> *mut Geom,
        /// It begins to collide.
        pub(super) meets: unsafe extern "C-unwind" fn(*mut GameObject),
        pub(super) tune: Fn<f32>,
        pub(super) update: Fn<f32>,
        pub(super) moves: Fn<bool>,
        pub(super) freezes: Fn<bool>,
        pub(super) forget_near: unsafe extern "C-unwind" fn(*mut GameObject),
        pub(super) cut_speed: unsafe extern "C-unwind" fn(*mut GameObject, f32, f32),
        pub(super) is_near: Fn<*mut GameObject>,
        pub(super) wake: unsafe extern "C-unwind" fn(*mut GameObject),
        pub(super) touches: unsafe extern "C-unwind" fn(*mut GameObject, *mut Meeting, *mut bool, u16, u16),
        pub(super) is_player: unsafe extern "C-unwind" fn(*mut GameObject) -> bool,
        pub(super) fast_shape: unsafe extern "C-unwind" fn(*mut GameObject, u32) -> *mut GameShape,
    }

    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_ph_object_is_any(o: *mut Object, asks: *mut Asks) {
        Object::become_kind(o, Kind::Any, asks.cast());
    }
}

// ---- C interface: src/xrPhysics/xr_rs_ph_world.h ----------------------------------------------

/// `dSpacedGeom`
pub(crate) unsafe fn xr_rs_ph_object_shape(o: *mut Object) -> *mut Geom {
    shape(o)
}

/// `ObjectContactCallback` of a ladder: only characters touch it, and only those that are in front of it.
pub(crate) unsafe extern "C-unwind" fn xr_rs_ph_ladder_touched(collides: *mut bool, is_first: bool, touch: *mut Meeting, _: *mut c_void, _: *mut c_void) {
    let of = |second: bool| {
        let data = data_of((*touch).geom.shapes[usize::from(second)]);
        if data.is_null() { std::ptr::null_mut() } else { (*data).object }
    };
    let who = figure_of(of(is_first));
    if who.is_null() {
        *collides = false;
        return;
    }
    let ladder = of(!is_first);
    if ladder.is_null() {
        return;
    }
    if let Is::Still(still) = Object::is_what(object_of(ladder)) {
        if let Some(ladder) = (*still).ladder.as_ref() {
            *collides &= ladder.is_before(&(*who).on_ladder(), -0.1);
        }
    }
}

/// `ladder`: null for what is none
pub(crate) unsafe fn xr_rs_ph_still_init(s: *mut Still, o: *mut Object, shapes: *mut PartShapes, ladder: *const Rungs) {
    s.write(Still { object: o, shapes, ladder, updated: Updated::of(&STILL) });
    (*s).updated.game = s.cast();
    Object::become_kind(o, Kind::Still, s.cast());
}

/// It is not told about steps any more.
pub(crate) unsafe fn xr_rs_ph_still_rest(s: *mut Still) {
    xr_rs_ph_updated_set(addr_of_mut!((*s).updated), false);
}

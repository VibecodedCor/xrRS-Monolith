//! Every object of a level as C++ has it, `CObject` and `CGameObject`: who and where it is, how it looks, who holds it, and
//! as what it can be taken. The fields are read and written in place, without a call of C++.
//!
//! An [`Object`] is a `CObject*` that is not null, so functions for C++ can take one, or an `Option` of it for a pointer that may be null.
//! Any thread can ask: nothing is held or locked, and what never changes while the game runs is kept in atomics. That an object is
//! not destroyed meanwhile is up to whoever asks, as with the pointer.
//!
//! C++ has the same names and numbers in `src/xrGame/xr_rs_object.h` and does not build if a field is elsewhere.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::configs::SharedStr;
use crate::alive::deeds::Body;
use crate::alive::Being;
use crate::attached::host::Face;
use crate::condition::Condition;
use crate::follow::leader::Leader;
use crate::game_object::life::Watchers;
use crate::graphics::hands as models;
use crate::items::gun;
use crate::items::states::kind as weapon;
use crate::math::{Box3, Matrix, Vec3};
use crate::physics::hands::{self, Shell};
use crate::rules::ffi::exports;
use crate::scheduler::Planned;
use crate::solids::Solid;
use crate::spatial::{Shared, Thing};
use made::Made;
use crate::things;
use core::ffi::{c_void, CStr};
use core::mem::{offset_of, size_of};
use core::ptr::{addr_of, addr_of_mut, null, null_mut, NonNull};
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};

pub use crate::things::bits;
pub(crate) mod kinds;
pub(crate) mod made;

/// `renderable`
#[repr(C)]
pub struct Form {
    /// `XFORM`
    pub place: Matrix,
    /// `IRenderVisual`
    pub visual: *mut c_void,
    /// `IRender_ObjectSpecific`
    pub light: *mut c_void,
    pub may_have_light: i32,
    /// Of the shader bus
    pub bus_mask: u32,
    pub bus_values: *mut c_void,
}

/// Where [`Form`] is in an `IRenderable`, as `src/xrEngine/xr_rs_things.cpp` checks
pub(crate) const FORM_OF_DRAWN: usize = 16;
/// `IRenderable::renderable`
pub(crate) unsafe fn form_of(drawn: *mut c_void) -> *mut Form {
    drawn.byte_add(FORM_OF_DRAWN).cast()
}

/// Where it was at a time, as the server says
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moment {
    pub time: u32,
    pub place: Vec3,
}

/// `CObject` from `Props` on
#[repr(C, packed(4))]
pub struct State {
    pub bits: u32,
    pub name: SharedStr,
    pub section: SharedStr,
    pub visual_name: SharedStr,
    /// `m_ForceDestroy`
    pub is_forced: bool,
    pub parent: Option<Object>,
    pub moments: [Moment; 4],
    pub moments_count: u32,
    /// The frame in which it was updated last, and in which it became a crow
    pub updated: u32,
    pub crow_since: u32,
    /// [`crate::numbers`]
    pub number: u64,
    /// `BulletCheckVisual`
    pub bullets_ask_model: bool,
}

/// `CGameObject` from `m_lua_game_object` on
#[repr(C, packed(4))]
pub struct Life {
    /// What scripts have for it, `CScriptGameObject`. Null until one asks
    pub face: *mut c_void,
    /// `CAI_ObjectLocation`
    pub ground: *mut c_void,
    /// `CInifile` with the lines that the level has for it. May be null
    pub ini: *mut c_void,
    /// If an animation moves it
    pub mover: *mut Leader,
    /// What stalkers walk around, a `Footprint`
    pub obstacle: *mut c_void,
    /// [`Listeners`](crate::scripts::listeners::Listeners)
    pub listeners: *mut c_void,
    pub watchers: *mut Watchers,
    /// `m_instance_holder`: the `script_attachment` that shows its model. May be null
    pub shown_by: *mut Face,
    /// What hangs on it, see [`crate::attached::owner`]
    pub attachments: crate::attached::owner::Named,
    pub server_flags: u32,
    pub story: u32,
    /// `clsid` of the scripts
    pub script_class: i32,
    pub spawned_at: u32,
    pub is_spawned: bool,
    /// `m_bObjectRemoved`
    pub is_removed: bool,
    /// `m_ready_to_destroy` of a `CPhysicItem`: it does not fall any more when somebody lets go of it.
    pub may_go: bool,
    /// What Rust has of it, if it is one of [`crate::whole`]: only [`Object::whole`] reads them.
    pub whole_kind: u32,
    pub whole: *mut c_void,
}

const _: () = {
    assert!(offset_of!(Form, visual) == 64 && offset_of!(Form, light) == 72 && offset_of!(Form, may_have_light) == 80);
    assert!(offset_of!(Form, bus_mask) == 84 && offset_of!(Form, bus_values) == 88 && size_of::<Form>() == 96);
    assert!(offset_of!(State, name) == 4 && offset_of!(State, section) == 20 && offset_of!(State, visual_name) == 36);
    assert!(offset_of!(State, is_forced) == 52 && offset_of!(State, parent) == 56 && offset_of!(State, moments) == 64);
    assert!(offset_of!(State, moments_count) == 128 && offset_of!(State, updated) == 132 && offset_of!(State, crow_since) == 136);
    assert!(offset_of!(State, number) == 140 && offset_of!(State, bullets_ask_model) == 148 && size_of::<Moment>() == 16);
    assert!(offset_of!(Life, ground) == 8 && offset_of!(Life, ini) == 16 && offset_of!(Life, mover) == 24 && offset_of!(Life, obstacle) == 32);
    assert!(offset_of!(Life, listeners) == 40 && offset_of!(Life, watchers) == 48 && offset_of!(Life, shown_by) == 56 && offset_of!(Life, attachments) == 64);
    assert!(offset_of!(Life, server_flags) == 88 && offset_of!(Life, story) == 92 && offset_of!(Life, script_class) == 96);
    assert!(offset_of!(Life, spawned_at) == 100 && offset_of!(Life, is_spawned) == 104 && offset_of!(Life, is_removed) == 105);
    assert!(offset_of!(Life, whole_kind) == 108 && offset_of!(Life, whole) == 112);
};

/// What Rust has of a `CEntity`: `XrRsLiving`
#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct Living {
    pub being: *mut Being,
    pub condition: *mut Condition,
}

/// `whole_kind` until it is known
pub const NO_WHOLE: u32 = u32::MAX;

const VISIBLE_FOR_AI: u32 = 1 << 3;

macro_rules! kinds {
    ($($(#[$note:meta])* $name:ident,)*) => {
        /// What an object can be, as the `cast_...` functions of C++ call it
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Kind { $($(#[$note])* $name,)* }

        #[cfg(test)]
        const ALL: &[Kind] = &[$(Kind::$name),*];
    };
}

kinds! {
    GameObject, Actor, InventoryOwner, InventoryItem, Entity, EntityAlive, Missile,
    PhysicsShellHolder, Weapon, Torch, CustomDevice,
    Artefact,
    Outfit, Helmet, WeaponAmmo, Stalker, Pda, InventoryBox, CustomZone, Restrictor,
    Silencer, Scope, GrenadeLauncher, Projector, LevelChanger,
    EatableItem, ScriptZone, Helicopter, HangingLamp, Holder, Car, BaseMonster,
    CustomMonster, PhysicObject,
    ScriptEntity, Flashlight, Explosive,
    ExplosiveRocket, Phantom, Trader,
}

/// An object of a level: the address of its [`Made`]
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Object(NonNull<c_void>);

/// Reads a field in place. The engine packs its classes to 4 bytes, so it may lie at any of these.
macro_rules! get {
    ($part:expr, $($field:ident).+) => {{
        let part = $part;
        // SAFETY: whoever has an `Object` knows that it exists, and C++ has said where the part is.
        unsafe { addr_of!((*part).$($field).+).read_unaligned() }
    }};
}
macro_rules! set {
    ($part:expr, $($field:ident).+, $value:expr) => {{
        let (part, value) = ($part, $value);
        // SAFETY: as for `get`.
        unsafe { addr_of_mut!((*part).$($field).+).write_unaligned(value) }
    }};
}

/// A part of its [`Made`]
macro_rules! at {
    ($it:expr, $part:ident) => {
        // SAFETY: only its place
        unsafe { addr_of_mut!((*$it.made()).$part) }
    };
}

impl Object {
    pub fn new(object: *mut c_void) -> Option<Object> {
        NonNull::new(object).map(Object)
    }

    pub fn address(self) -> *mut c_void {
        self.0.as_ptr()
    }

    pub(crate) fn made(self) -> *mut Made {
        self.address().cast()
    }

    /// Where the fields are, for one that has no function here. They change at any time, so no reference to them must be made.
    pub fn form(self) -> *mut Form {
        at!(self, form)
    }

    pub fn state(self) -> *mut State {
        at!(self, state)
    }

    /// Only of a `CGameObject`, which all objects of the game are
    pub fn life(self) -> *mut Life {
        at!(self, life)
    }

    /// Where [`State`] and [`Object::class`] are in every object
    pub(crate) const fn places() -> [u32; 2] {
        [offset_of!(Made, state) as u32, offset_of!(Made, class) as u32]
    }
    /// The frame in which it was updated last
    pub(crate) fn set_updated(self, frame: u32) {
        set!(self.state(), updated, frame)
    }
    /// `SetTmpPreDestroy`: it leaves the world with whoever lets it go.
    pub(crate) fn set_goes_soon(self, on: bool) {
        self.change(|bits, _| *bits = *bits & !things::bits::GOES_SOON | if on { things::bits::GOES_SOON } else { 0 });
    }
    /// `H_SetParent`, but nobody is told
    pub(crate) fn set_parent(self, parent: Option<Object>) {
        set!(self.state(), parent, parent)
    }
    pub(crate) fn set_visual(self, visual: *mut c_void) {
        set!(self.form(), visual, visual)
    }
    /// `cNameVisual`, and nothing else happens
    pub(crate) fn set_visual_name(self, name: SharedStr) {
        set!(self.state(), visual_name, name);
    }
    pub(crate) fn set_section(self, name: SharedStr) {
        set!(self.state(), section, name);
    }
    pub(crate) fn set_name(self, name: SharedStr) {
        set!(self.state(), name, name);
    }
    /// What the tree of the level has of it. Null before it has a place there
    pub(crate) fn in_tree(self) -> *mut Thing {
        // SAFETY: as for `get`. As in C++, it is there as long as its owner is.
        unsafe { (*self.made()).thing.as_ref().map_or(null_mut(), Shared::thing) }
    }
    // ---- who it is ----

    /// `ID`: its number in the network. 0xffff is nobody's.
    pub fn id(self) -> u16 {
        self.bits() as u16
    }

    /// Never given again: [`crate::numbers`]
    pub fn number(self) -> u64 {
        get!(self.state(), number)
    }

    /// `CLS_ID`, eight letters
    pub fn class(self) -> u64 {
        // SAFETY: as for `get`.
        unsafe { (*self.made()).class }
    }

    /// `cName`
    pub fn name(self) -> SharedStr {
        get!(self.state(), name)
    }

    /// `cNameSect`
    pub fn section(self) -> SharedStr {
        get!(self.state(), section)
    }

    /// `cNameVisual`
    pub fn visual_name(self) -> SharedStr {
        get!(self.state(), visual_name)
    }

    /// `story_id`
    pub fn story(self) -> u32 {
        get!(self.life(), story)
    }

    // ---- where it is ----

    /// `XFORM`
    pub fn place_at(self) -> *mut Matrix {
        unsafe { &raw mut (*self.form()).place }
    }

    pub fn place(self) -> Matrix {
        get!(self.form(), place)
    }

    pub(crate) fn place_pointer(self) -> *const Matrix {
        // SAFETY: only its address
        unsafe { &raw const (*self.form()).place }
    }

    pub fn set_place(self, place: Matrix) {
        set!(self.form(), place, place)
    }

    /// `Position`
    pub fn position(self) -> Vec3 {
        get!(self.form(), place.c)
    }

    /// Where the engine keeps it, as long as it is there
    pub fn position_pointer(self) -> *const Vec3 {
        // SAFETY: as in `get`
        unsafe { addr_of!((*self.form()).place.c) }
    }

    pub fn set_position(self, position: Vec3) {
        set!(self.form(), place.c, position)
    }

    /// `Direction`
    pub fn direction(self) -> Vec3 {
        get!(self.form(), place.k)
    }

    /// `spawn_time`: the frame in which it came
    pub fn spawned_at(self) -> u32 {
        get!(self.life(), spawned_at)
    }

    /// The object that holds it, `H_Parent`
    pub fn parent(self) -> Option<Object> {
        get!(self.state(), parent)
    }

    /// Itself, or who holds it in the end: `H_Root`
    pub fn root(self) -> Object {
        let mut root = self;
        while let Some(parent) = root.parent() {
            root = parent;
        }
        root
    }

    // ---- how it is ----

    /// All of [`bits`]
    pub fn bits(self) -> u32 {
        get!(self.state(), bits)
    }

    pub fn has(self, bit: u32) -> bool {
        self.bits() & bit != 0
    }

    pub fn set_bit(self, bit: u32, on: bool) {
        set!(self.state(), bits, if on { self.bits() | bit } else { self.bits() & !bit })
    }

    /// `setID`
    pub fn set_id(self, id: u16) {
        set!(self.state(), bits, self.bits() & !0xffff | u32::from(id))
    }

    /// `getVisible`
    pub fn is_visible(self) -> bool {
        self.has(bits::VISIBLE)
    }

    /// `getEnabled`
    pub fn is_enabled(self) -> bool {
        self.has(bits::ENABLED)
    }

    /// `getDestroy`: it is to be destroyed.
    pub fn goes(self) -> bool {
        self.has(bits::GOES)
    }

    /// `Local`
    pub fn is_local(self) -> bool {
        self.has(bits::LOCAL)
    }

    /// `getReady`
    pub fn is_ready(self) -> bool {
        self.has(bits::READY)
    }

    /// `processing_enabled`: it is updated each frame.
    pub fn is_active(self) -> bool {
        self.has(bits::ACTIVE)
    }

    /// `IRenderVisual`. Null if nothing is seen of it
    pub fn visual(self) -> *mut c_void {
        get!(self.form(), visual)
    }

    /// `ICollisionForm`. Null if nothing can hit it
    pub fn shape(self) -> *mut c_void {
        // SAFETY: as for `get`.
        unsafe { (*self.made()).shape.cast() }
    }

    /// Another one instead of that one, which is freed. Null: nothing can hit it any more.
    ///
    /// # Safety
    /// `shape` belongs to nobody else, and nobody uses the old one.
    pub(crate) unsafe fn set_shape(self, shape: *mut crate::collide_form::Form) {
        crate::collide_form::xr_rs_form_free(self.shape().cast());
        (*self.made()).shape = shape;
    }

    /// The object of which the scheduler knows this
    pub(crate) unsafe fn of_planned(planned: usize) -> Object {
        Object(NonNull::new_unchecked((planned - offset_of!(Made, planned)) as *mut c_void))
    }
    /// `ISheduled`: what the scheduler knows of it
    pub(crate) fn planned(self) -> *mut Planned {
        at!(self, planned)
    }

    /// `setVisible`, `setEnabled`: it can be seen or touched, if there is something of it.
    pub fn show(self, on: bool) {
        self.change(|bits, kind| things::show(bits, kind, bits::VISIBLE, things::DRAWN, on, !self.visual().is_null()));
    }

    pub fn enable(self, on: bool) {
        self.change(|bits, kind| things::show(bits, kind, bits::ENABLED, things::SOLID, on, !self.shape().is_null()));
    }

    fn change(self, change: impl FnOnce(&mut u32, Option<&mut u32>)) {
        // SAFETY: it is there as long as the object is.
        let kind = unsafe { self.in_tree().as_mut() };
        let mut bits = self.bits();
        change(&mut bits, kind.map(Thing::kind_mut));
        set!(self.state(), bits, bits);
    }

    // ---- its model and its body ----

    /// `BoundingBox`: in its own place. None without a model
    pub fn bounds(self) -> Option<Box3> {
        // SAFETY: the model stays while the object has it.
        NonNull::new(self.visual()).map(|look| unsafe { *models::range(look.as_ptr().cast()) })
    }

    /// `SpatialComponent->spatial.type`: what it is for those who look for things around them
    pub fn sorts(self) -> u32 {
        // SAFETY: as for `get`. It is there as long as the object.
        unsafe { *(*self.in_tree()).kind_mut() }
    }

    /// `Radius`. None without a model
    pub fn radius(self) -> Option<f32> {
        // SAFETY: as above
        NonNull::new(self.visual()).map(|look| unsafe { (*models::ball(look.as_ptr().cast())).r })
    }

    /// `Center`. None without a model
    pub fn center(self) -> Option<Vec3> {
        // SAFETY: as above
        NonNull::new(self.visual()).map(|look| self.place().transform_tiny(unsafe { (*models::ball(look.as_ptr().cast())).p }))
    }

    /// What it is as one who can die, a `CEntity`
    pub fn living(self) -> Option<Body> {
        self.is(Kind::Entity).then(|| self.as_living())
    }
    /// The same of one that is known to be a [`Kind::Entity`]
    pub fn as_living(self) -> Body {
        // SAFETY: as for `get`.
        let Living { being, condition } = unsafe { (*self.made()).living };
        Body { it: self, being, condition }
    }

    /// What a `CPhysicsShellHolder` has for its body. Only of one that is a [`Kind::PhysicsShellHolder`]
    pub fn solid(self) -> *mut Solid {
        at!(self, solid)
    }

    /// `PPhysicsShell`: its body, if it has one now. Only as for [`Object::solid`]
    pub fn body(self) -> Option<Shell> {
        // SAFETY: as for `get`.
        let shell = unsafe { Solid::shell_of(self.solid()) };
        (!shell.is_null()).then_some(shell)
    }

    /// The speed of its body: `PHGetLinearVell` of things that do not walk
    pub fn speed(self) -> Vec3 {
        let mut speed = Vec3::ZERO;
        if let Some(body) = self.body() {
            // SAFETY: it is there.
            unsafe { hands::speed(body, &mut speed) };
        }
        speed
    }

    /// As what the physics know it. Only as for [`Object::solid`]
    pub fn holder(self) -> *mut c_void {
        self.address()
    }

    /// `ph_ref_object`: whoever has shapes in the world
    pub fn of_holder(holder: *mut c_void) -> Option<Object> {
        Object::new(holder)
    }

    /// `STYPE_VISIBLEFORAI`: creatures may see it
    pub fn show_to_ai(self, on: bool) {
        // SAFETY: the object has it as long as it lives.
        if let Some(thing) = unsafe { self.in_tree().as_mut() } {
            let kind = thing.kind_mut();
            *kind = if on { *kind | VISIBLE_FOR_AI } else { *kind & !VISIBLE_FOR_AI };
        }
    }

    /// `STYPE_VISIBLEFORAI`: may creatures see it?
    pub fn is_shown_to_ai(self) -> bool {
        // SAFETY: as above
        unsafe { self.in_tree().as_mut() }.is_some_and(|thing| *thing.kind_mut() & VISIBLE_FOR_AI != 0)
    }

    /// The object of an `XrRsSolid`
    pub fn of_solid(solid: *mut Solid) -> Object {
        Object::new(solid.cast::<c_void>().wrapping_byte_sub(offset_of!(Made, solid))).expect("an object")
    }

    // ---- as what it can be taken ----

    /// What stalkers walk around because of it, `xr_rs_footprint`
    pub(crate) fn footprint(self) -> *mut c_void {
        get!(self.life(), obstacle)
    }

    /// What it is as this: the thing that Rust has, or the class of C++, whose address can be another one than its own.
    pub fn part(self, kind: Kind) -> Option<NonNull<c_void>> {
        if !self.is(kind) {
            return None;
        }
        // SAFETY: as for `get`. The parts are there as long as the object is.
        let made = unsafe { &*self.made() };
        NonNull::new(match kind {
            Kind::Restrictor | Kind::ScriptZone | Kind::Torch | Kind::CustomDevice | Kind::Pda | Kind::Artefact | Kind::PhysicObject => get!(self.life(), whole),
            Kind::Stalker => get!(self.life(), whole),
            Kind::InventoryOwner => at!(self, owner).cast(),
            Kind::ScriptEntity => made.orders.cast(),
            Kind::CustomMonster => made.npc.cast_mut().cast(),
            Kind::InventoryItem | Kind::Missile | Kind::Weapon | Kind::Outfit | Kind::Helmet | Kind::WeaponAmmo => at!(self, item).cast(),
            Kind::Silencer | Kind::Scope | Kind::GrenadeLauncher | Kind::EatableItem | Kind::Flashlight => at!(self, item).cast(),
            _ => self.address(),
        })
    }

    /// Its class says it. Before that is known, while the object is being made, it is only an object.
    pub fn is(self, kind: Kind) -> bool {
        use crate::whole::Kind as Whole;
        let number = get!(self.life(), whole_kind);
        if number == NO_WHOLE || kind == Kind::GameObject {
            return kind == Kind::GameObject;
        }
        // SAFETY: only `make` of the wholes writes another number there.
        let whole = unsafe { core::mem::transmute::<u32, Whole>(number) };
        whole.is(kind)
    }
}

impl SharedStr {
    /// As C++ gives it to a function that takes a text: null has none.
    pub fn c_str(&self) -> Option<&CStr> {
        let text = self.c_text();
        // SAFETY: entries of the store are complete and stay.
        (text != null()).then(|| unsafe { CStr::from_ptr(text) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{align_of, ManuallyDrop, MaybeUninit};

    fn whole(id: u16, parent: Option<Object>) -> ManuallyDrop<Box<Made>> {
        // SAFETY: all of it may be zero.
        let mut it: Box<Made> = Box::new(unsafe { MaybeUninit::zeroed().assume_init() });
        it.class = 7;
        it.shape = 0x30 as _;
        it.form.place = Matrix::IDENTITY;
        it.form.visual = 0x20 as _;
        it.state.bits = u32::from(id) | bits::VISIBLE | 2 << 16;
        it.state.parent = parent;
        it.state.number = 1 << 40;
        it.life.story = 11;
        it.life.whole_kind = NO_WHOLE;
        // Not all that is in it can be dropped as zeros.
        ManuallyDrop::new(it)
    }

    #[test]
    fn fields_and_kinds() {
        use crate::whole::Kind as Class;
        let mut holder = whole(5, None);
        let holder = Object::new((&raw mut **holder).cast()).unwrap();
        let mut held = whole(6, Some(holder));
        let object = Object::new((&raw mut **held).cast()).unwrap();
        assert_eq!((object.id(), object.class(), object.number(), object.story()), (6, 7, 1 << 40, 11));
        assert_eq!((object.parent(), object.root(), holder.parent(), holder.root()), (Some(holder), holder, None, holder));
        assert!(object.is_visible() && object.is_active() && !object.is_enabled() && !object.goes());
        assert!(object.visual() == 0x20 as _ && object.shape() == 0x30 as _);
        assert!(object.name().c_str().is_none() && object.name().text().is_empty());

        object.set_position(Vec3::new(1.0, 2.0, 3.0));
        assert_eq!((object.position(), object.place().c, object.direction()), (Vec3::new(1.0, 2.0, 3.0), Vec3::new(1.0, 2.0, 3.0), Vec3::new(0.0, 0.0, 1.0)));

        assert!(object.is(Kind::GameObject) && !object.is(Kind::Trader) && !object.is(Kind::PhysicsShellHolder));
        for (it, others) in [
            (Class::Outfit, &[Kind::InventoryItem, Kind::Outfit][..]),
            (Class::Player, &[Kind::Actor, Kind::Entity, Kind::EntityAlive, Kind::InventoryOwner]),
            (Class::Crow, &[Kind::Entity]),
            (Class::Seat, &[Kind::Holder]),
        ] {
            held.life.whole_kind = it as u32;
            let is: Vec<Kind> = ALL.iter().copied().filter(|&kind| object.is(kind)).collect();
            let mut said = [&[Kind::GameObject, Kind::PhysicsShellHolder], others].concat();
            said.sort_by_key(|&kind| kind as u32);
            assert_eq!(is, said, "{it:?}");
        }
        held.life.whole_kind = Class::Outfit as u32;
        assert_eq!(object.part(Kind::Outfit).unwrap().as_ptr(), Object::made(object).wrapping_byte_add(offset_of!(Made, item)).cast());
        assert_eq!(object.part(Kind::PhysicsShellHolder).unwrap().as_ptr(), object.address());
        assert_eq!((align_of::<State>(), size_of::<Option<Object>>()), (4, 8));
    }
}

/// Where [`npc_memory`](crate::npc_memory) reads of an object what it may be asked about by a rig too
pub(crate) fn fields() -> crate::npc_memory::Fields {
    let (state, form) = (offset_of!(Made, state) as u32, offset_of!(Made, form) as u32);
    crate::npc_memory::Fields {
        props: state + offset_of!(State, bits) as u32,
        parent: state + offset_of!(State, parent) as u32,
        destroy_bit: bits::GOES,
        place: form + (offset_of!(Form, place) + offset_of!(Matrix, c)) as u32,
        moments: state + offset_of!(State, moments) as u32,
    }
}

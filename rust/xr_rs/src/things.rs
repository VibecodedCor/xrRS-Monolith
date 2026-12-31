//! The life of everything in a level, and the order in which it goes: a thing gets its name and model, comes into the
//! world, is taken and let go, and leaves again. Port of `CObject` (`src/xrEngine/xr_object.cpp`). What an object of the game does besides is in
//! [`crate::game_object`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::collide_form::xr_rs_form_of_model;
use crate::scheduler::Planned;
use crate::configs::{shared, stop, Config, Item, SharedStr};
use crate::engine_cpp;
use crate::engine_device::data;
use crate::engine_rest::{stays_awake, Places};
use crate::graphics::hands as models;
use crate::graphics::model_pool::xr_rs_pool_create;
use crate::math::scalar::similar;
use crate::math::{Box3, Vec3};
use crate::numbers::{xr_rs_object_born, xr_rs_object_gone};
use crate::game_object::questions::THINKS;
use crate::object::{Object, State};
use crate::whole::{Deed, Kind, What};
use crate::object_lists;
use crate::rules::ffi::exports;
use crate::spatial::Space;
use core::ffi::{c_char, c_void, CStr};
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering, Ordering::Relaxed};

/// A new object of a class of the game, or none if there is no such class
pub(crate) fn make(class: u64) -> Option<Object> {
    // SAFETY: the game knows its classes.
    unsafe { crate::scripts::class_makers::make_client_object(class) }
}
/// `Load`: it is made, and learns what its section says.
pub(crate) unsafe fn reads(o: Object, section: *const c_char) {
    Planned::set_table(o.planned(), &THINKS);
    o.is_told(Deed::of(What::Reads, 0, section.cast_mut()));
}
fn does(o: Object, what: What, which: u32) {
    // SAFETY: who has an `Object` knows that it exists. These have nothing with them.
    unsafe { o.is_told(Deed::of(what, which, core::ptr::null_mut::<()>())) };
}
/// The thread that is there for all updates calls this once a frame.
pub(crate) fn frame_of(o: Object) {
    does(o, What::Frame, 0);
}
/// `net_Destroy`
pub(crate) fn leaves(o: Object) {
    does(o, What::Goes, 0);
}

/// `pSettings`
pub(crate) fn settings() -> &'static Config {
    // SAFETY: they are read before there are objects, and stay as long.
    unsafe { &*engine_cpp::settings() }
}
/// A line of `system.ltx`
pub(crate) fn line(section: &[u8], name: &[u8]) -> Option<&'static Item> {
    settings().section(section)?.line(name)
}

fn frame() -> u32 {
    // SAFETY: the engine keeps it.
    unsafe { (*data()).frame }
}

// ---- its model ----
/// `cNameVisual_set`
pub(crate) fn change_model(o: Object, name: SharedStr) {
    let has_name = !name.text().is_empty();
    if has_name && o.visual_name().c_text() == name.c_text() {
        return;
    }
    let old = o.visual();
    // SAFETY: models stay until they are given back.
    unsafe {
        if has_name {
            o.set_visual_name(name);
            o.set_visual(xr_rs_pool_create(name.c_text(), false).cast());
            watch_as(o, old.cast(), o.visual().cast());
        } else {
            o.set_visual(core::ptr::null_mut());
            o.set_visual_name(SharedStr::NULL);
        }
        does(o, What::LookChanged, 0);
        // The old one goes last, because those who are told may still look at it.
        crate::engine_device::card::give_back(old.cast(), false);
    }
}
/// Whoever listens to the old bones listens to the new ones, if both models have some. Marks go on too.
#[cfg_attr(not(windows), allow(unused_variables))]
unsafe fn watch_as(o: Object, old: models::Look, new: models::Look) {
    if old.is_null() || new.is_null() {
        return;
    }
    let (from, to) = (models::bones(old), models::bones(new));
    if !from.is_null() && !to.is_null() {
        models::watch_as(to, from);
        #[cfg(windows)] // where the renderer of the game is
        crate::graphics::game::take_marks(&*to, &*from, o.place_pointer());
    }
}

// ---- coming and going ----
/// `Load`
pub(crate) fn load(o: Object, section: &CStr) {
    let text = section.to_bytes();
    o.set_name(shared(text));
    o.set_section(shared(text));
    if let Some(model) = line(text, b"visual") {
        let model = model.second.text();
        let model = &model[..model.iter().rposition(|&c| c == b'.').unwrap_or(model.len())];
        change_model(o, shared(&model.to_ascii_lowercase()));
    }
    o.show(false);
    let asks = line(text, b"bullet_check_visual").is_some_and(|line| is_on(line.second.text()));
    unsafe { (&raw mut (*o.state()).bullets_ask_model).write(asks) }
}
fn is_on(text: &[u8]) -> bool {
    [b"on" as &[u8], b"yes", b"true", b"1"].iter().any(|on| text.eq_ignore_ascii_case(on))
}
/// `spatial_register`, `spatial_unregister`: whether the tree of the level has it
fn space(o: Object, enters: bool) {
    // SAFETY: the object is there.
    unsafe {
        if enters { Space::enter(measured(o)) } else { Space::leave(o.in_tree()) }
    }
}
/// `net_Spawn`
pub(crate) fn comes(o: Object) {
    unsafe { (&raw mut (*o.state()).moments_count).write_unaligned(0) };
    let section = o.section();
    if let (true, Some(model)) = (o.visual().is_null(), line(section.text(), b"visual")) {
        change_model(o, model.second);
    }
    if o.shape().is_null() && line(section.text(), b"cform").is_some() {
        if o.visual_name().text().is_empty() {
            stop(&[b"Model isn't assigned for object, but cform requisted: ", o.name().text()].concat());
        }
        unsafe { o.set_shape(xr_rs_form_of_model(o.address(), false)) };
    }
    o.enter_space(true);
    if o.is_planned() {
        o.plan(true);
    }
    activate(o);
    doom(o, false);
    be_crow(o);
}
/// `net_Destroy`
pub(crate) fn goes(o: Object) {
    unsafe { o.set_shape(core::ptr::null_mut()) };
    if o.is_planned() {
        o.plan(false);
    }
    o.enter_space(false);
    change_model(o, SharedStr::NULL);
}
/// `H_SetParent`
pub(crate) fn change_parent(o: Object, parent: Option<Object>, as_it_goes: bool) -> Option<Object> {
    let old = o.parent();
    if parent != old {
        if old.is_some() {
            does(o, What::BeforeLetGo, as_it_goes.into());
        } else {
            does(o, What::BeforeTaken, 0);
        }
        o.enter_space(parent.is_none());
        o.set_parent(parent);
        does(o, if old.is_some() { What::AfterLetGo } else { What::AfterTaken }, 0);
        be_crow(o);
    }
    old
}

// ---- how often it is updated ----
/// One of [`bits::ACTIVE`]
const ONE_ACTIVE: u32 = 1 << 16;
/// `processing_activate`, `processing_deactivate`
pub(crate) fn has_frames(o: Object, on: bool) {
    if on { activate(o) } else { deactivate(o) }
}
/// `processing_activate`
pub(crate) fn activate(o: Object) {
    let bits = o.bits();
    if bits & bits::ACTIVE == bits::ACTIVE {
        stop(&[b"Invalid sequence of processing enable/disable calls: overflow: ", o.name().text()].concat());
    }
    set_bits(o, bits + ONE_ACTIVE);
    if bits & bits::ACTIVE == 0 {
        lists().wake(o, true);
    }
}
/// `processing_deactivate`
pub(crate) fn deactivate(o: Object) {
    let bits = o.bits();
    if bits & bits::ACTIVE == 0 {
        stop(&[b"Invalid sequence of processing enable/disable calls: underflow: ", o.name().text()].concat());
    }
    set_bits(o, bits - ONE_ACTIVE);
    if bits & bits::ACTIVE == ONE_ACTIVE {
        lists().wake(o, false);
    }
}
fn set_bits(o: Object, to: u32) {
    // SAFETY: it exists.
    unsafe { (&raw mut (*o.state()).bits).write_unaligned(to) }
}
fn lists() -> &'static object_lists::ObjectLists {
    object_lists::of_level().expect("an object without a level")
}
/// `MakeMeCrow`: it is updated in the next frame.
pub(crate) fn be_crow(o: Object) {
    let state: *mut State = o.state();
    // SAFETY: both are aligned for a number, as `CObject` has them at a multiple of 4.
    if unsafe { becomes_crow(&mut *(&raw mut (*state).bits), &*(&raw mut (*state).crow_since).cast(), frame()) } {
        lists().add_crow(o);
    }
}
/// `setDestroy`
pub(crate) fn doom(o: Object, on: bool) {
    let mut bits = o.bits();
    // SAFETY: it is there as long as the object is.
    let is_new = dooms(&mut bits, unsafe { o.in_tree().as_mut() }.map(|it| it.kind_mut()), on);
    set_bits(o, bits);
    if is_new {
        lists().doom_thing(o, unsafe { (&raw const (*o.state()).is_forced).read() });
    }
}

// ---- where it is ----
const EPS: f32 = 0.05;
/// `spatial_update`
fn moved(o: Object, eps_p: f32, eps_r: f32) {
    if o.goes() {
        return;
    }
    let state = o.state();
    // SAFETY: `State` has them as `Places`: four, and how many of them count.
    let is_new = unsafe {
        let places: *mut Places = (&raw mut (*state).moments).cast();
        let mut now = places.read_unaligned();
        let is_new = now.update(o.position(), (*data()).time.global_ms, eps_p);
        places.write_unaligned(now);
        is_new
    };
    // SAFETY: it is there as long as the object is.
    let old = unsafe { o.in_tree().as_ref() }.filter(|it| it.is_listed()).map(|it| it.ball());
    let is_new = is_new
        || old.is_some_and(|old| {
            let now = o.bounds_now();
            !similar(now.r, old.r, eps_r) || !now.p.similar(old.p, eps_p)
        });
    if is_new {
        does(o, What::Moves, 0);
    }
}
/// `UpdateCL`
pub(crate) fn update(o: Object) {
    moved(o, EPS * 5.0, EPS * 5.0);
    // SAFETY: the model stays while the object has it.
    let drawn = (!o.visual().is_null()).then(|| unsafe { models::seen_last(o.visual().cast()) });
    let camera = unsafe { (*data()).numbers.position };
    let is_near = || stays_awake(camera.distance_to_sqr(o.position()), drawn, frame());
    if o.parent().map_or(core::ptr::null_mut(), Object::address) == xr_rs_players[1].load(Relaxed) || unsafe { o.is_lively() } || is_near() {
        be_crow(o);
    }
}
/// `shedule_Update`. It becomes a crow, so that the other update comes at least as often.
pub(crate) fn planned_update(o: Object) {
    moved(o, EPS, EPS);
    be_crow(o)
}
/// `spatial_move`
pub(crate) fn move_in_tree(o: Object) {
    if !o.goes() {
        // SAFETY: it is there as long as the object is.
        unsafe { Space::moved(measured(o)) }
    }
}
/// `OnChangeVisual`
pub(crate) fn looks_else(o: Object) {
    if let Some(lists) = object_lists::of_level() {
        lists.tell(object_lists::News::LooksElse, o.address() as usize);
    }
}
unsafe fn measured(o: Object) -> *mut crate::spatial::Thing {
    let it = o.in_tree();
    (*it).set_ball(o.bounds_now());
    it
}

/// Whom the level belongs to now, and who is looked through: `CurrentEntity` and `CurrentViewEntity`. C++ reads them.
#[no_mangle]
#[allow(non_upper_case_globals)]
pub static xr_rs_players: [AtomicPtr<c_void>; 2] = [const { AtomicPtr::new(core::ptr::null_mut()) }; 2];

/// `CurrentEntity`
pub(crate) fn owner() -> Option<Object> {
    Object::new(xr_rs_players[0].load(Relaxed))
}

/// `CurrentControlEntity`: whom the player steers. Before the player is there, the level may belong to an NPC.
pub(crate) fn controlled() -> Option<Object> {
    owner().filter(|who| who.is(crate::object::Kind::Actor))
}

/// `CurrentViewEntity`: through whose eyes we look
pub(crate) fn viewer() -> Option<Object> {
    Object::new(xr_rs_players[1].load(Relaxed))
}

fn follow(who: Option<Object>) {
    if let Some(who) = who.filter(|who| who.whole_kind() == Some(Kind::Player)) {
        // SAFETY: it is there.
        unsafe { crate::player::Player::of(who).expect("the player").is_followed() };
    }
}

/// Bits of `CObject::Props`, [`crate::object::State::bits`]. The lowest 16 are the number in the network.
pub mod bits {
    /// How many want it to be updated each frame
    pub const ACTIVE: u32 = 0xff << 16;
    pub const ENABLED: u32 = 1 << 24;
    pub const VISIBLE: u32 = 1 << 25;
    /// `bDestroy`
    pub const GOES: u32 = 1 << 26;
    pub const LOCAL: u32 = 1 << 27;
    pub const READY: u32 = 1 << 28;
    /// `net_SV_Update`
    pub const FROM_SERVER: u32 = 1 << 29;
    pub const CROW: u32 = 1 << 30;
    /// `bPreDestroy`
    pub const GOES_SOON: u32 = 1 << 31;
}
use bits as props;

/// `STYPE_RENDERABLE`, `STYPE_COLLIDEABLE`: what the tree of the level finds it as
pub(crate) const DRAWN: u32 = 1 << 0;
pub(crate) const SOLID: u32 = 1 << 2;

fn set(bits: &mut u32, bit: u32, on: bool) {
    *bits = if on { *bits | bit } else { *bits & !bit };
}

/// `setEnabled` and `setVisible`: it can be touched or seen, if it has a shape or a model. `kind` is null before it has a place in the tree.
pub(crate) fn show(props: &mut u32, kind: Option<&mut u32>, bit: u32, as_what: u32, on: bool, has: bool) {
    if *props & props::GOES != 0 {
        return;
    }
    set(props, bit, on);
    if let Some(kind) = kind.filter(|_| !on || has) {
        set(kind, as_what, on);
    }
}

/// `setDestroy`: true if it is to be put into the list of those that go.
fn dooms(props: &mut u32, kind: Option<&mut u32>, goes: bool) -> bool {
    if goes == (*props & props::GOES != 0) {
        return false;
    }
    if goes {
        show(props, kind, props::VISIBLE, DRAWN, false, false);
    }
    set(props, props::GOES, goes);
    goes
}
/// `MakeMeCrow`: true for the first one who wants it to have its update in this frame. Other threads may ask too.
fn becomes_crow(props: &mut u32, since: &AtomicU32, frame: u32) -> bool {
    if *props & props::CROW != 0 || *props & props::ACTIVE == 0 || since.swap(frame, Ordering::SeqCst) == frame {
        return false;
    }
    *props |= props::CROW;
    true
}

// ---- for C++: src/xrEngine/xr_object.h ----
exports! {
    fn xr_rs_thing_born(o: Object) -> u64 {
        xr_rs_object_born(o.address() as usize)
    }
    /// The end of its destructor
    fn xr_rs_thing_ends(o: Object, number: u64) {
        xr_rs_object_gone(number);
        change_model(o, SharedStr::NULL);
    }
    fn xr_rs_thing_model(o: Object, name: *const SharedStr) {
        change_model(o, *name)
    }
    /// The parent that it had
    fn xr_rs_thing_parent(o: Object, parent: Option<Object>, as_it_goes: bool) -> Option<Object> {
        change_parent(o, parent, as_it_goes)
    }
    fn xr_rs_thing_activate(o: Object, on: bool) {
        has_frames(o, on)
    }
    fn xr_rs_thing_crow(o: Object) {
        be_crow(o)
    }
    fn xr_rs_thing_doom(o: Object, on: bool) {
        doom(o, on)
    }
    fn xr_rs_thing_show(o: Object, on: bool) {
        o.show(on)
    }
    fn xr_rs_thing_enable(o: Object, on: bool) {
        o.enable(on)
    }
    /// `Center`
    fn xr_rs_thing_center(o: Object, to: *mut Vec3) {
        to.write_unaligned(o.bounds_now().p)
    }
    /// `Radius`
    fn xr_rs_thing_radius(o: Object) -> f32 {
        o.bounds_now().r
    }
    /// `SetEntity`: the level belongs to somebody else, who is also looked through.
    fn xr_rs_level_belongs_to(who: Option<Object>) {
        follow(who);
        let who = who.map_or(core::ptr::null_mut(), Object::address);
        xr_rs_players.iter().for_each(|place| place.store(who, Relaxed));
    }
    /// `SetViewEntity`
    fn xr_rs_level_looks_through(who: Option<Object>) {
        follow(who);
        xr_rs_players[1].store(who.map_or(core::ptr::null_mut(), Object::address), Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_before_it_goes() {
        let (mut props, mut kind) = (props::VISIBLE | props::ENABLED | 7, DRAWN | SOLID);
        assert!(dooms(&mut props, Some(&mut kind), true) && !dooms(&mut props, Some(&mut kind), true));
        assert_eq!((props, kind), (props::ENABLED | props::GOES | 7, SOLID));
        show(&mut props, Some(&mut kind), props::VISIBLE, DRAWN, true, true);
        assert_eq!(kind, SOLID);
        assert!(!dooms(&mut props, None, false));
        show(&mut props, Some(&mut kind), props::VISIBLE, DRAWN, true, false);
        assert_eq!((props, kind), (props::VISIBLE | props::ENABLED | 7, SOLID));
    }

    #[test]
    fn a_crow_once_a_frame() {
        let (mut props, since) = (1 << 16, AtomicU32::new(4));
        assert!(becomes_crow(&mut props, &since, 5) && !becomes_crow(&mut props, &since, 6));
        props = 1 << 16;
        assert!(!becomes_crow(&mut props, &since, 5) && becomes_crow(&mut props, &since, 7));
        assert!(!becomes_crow(&mut 0, &since, 9));
    }
}

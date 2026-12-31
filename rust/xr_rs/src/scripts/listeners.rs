//! What scripts have of an object of the game: the functions that they want called when something happens to it (`callback`), the binder that they
//! have put on it, what is said of it to who looks at it, and whether one can use it without them; and what they know it by, `game_object`.
//! Before: `CGameObject::callback`, `CScriptBinder`, `CUsableScriptObject` and `CScriptGameObject`.
//!
//! ```ignore
//! object.tell(Event::Hit, (object.for_scripts(), blow.power, Pointer(by)));
//! ```

use super::bind::offer::{New, Pointer, Text};
use super::bound::{self, Binder};
use super::calls::{Callback, Function, Given};
use super::engine::engine;
use super::names::Name;
use super::readers::Reader;
use super::records::GameObject;
use crate::configs::log;
use crate::doors::Door;
use crate::hit::Blow;
use crate::net_packet::NetPacket;
use crate::object::Object;
use crate::weather_config::Section;
use core::cell::{Cell, UnsafeCell};
use core::ffi::{c_char, CStr};
use core::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// `GameObject::ECallbackType`, of which scripts know the numbers: `callback` in `level_classes.rs`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    /// The player sold (true) or bought a thing for so much.
    TradeThing = 2,
    /// What a trader takes and gives
    Trade = 3,
    ZoneEnter = 4,
    ZoneExit = 5,
    Death = 8,
    PatrolPoint = 9,
    /// The player learns something.
    Info = 11,
    TaskChanged = 13,
    MarkAdded = 14,
    Use = 15,
    Hit = 16,
    Sound = 17,
    OrderMove = 18,
    OrderLook = 19,
    OrderOver = 20,
    OrderMotion = 21,
    OrderSound = 22,
    OrderParticles = 23,
    OrderObject = 24,
    HelicopterAtPoint = 26,
    HelicopterHit = 27,
    ScriptAnimation = 30,
    /// What it does next with its body, and with its head while it speaks
    TraderBody = 31,
    TraderHead = 32,
    TraderSoundEnd = 33,
    /// `eActorHudAnimationEnd`: the player hears that what is in the hands has ended a motion.
    HudMotionEnds = 36,
    ChestTake = 34,
    NoAmmo = 35,
    ZoomIn = 45,
    ZoomOut = 46,
    Jammed = 47,
    Fired = 48,
    MagazineEmpty = 49,
    KeyPress = 37,
    KeyRelease = 38,
    KeyHold = 39,
    MouseMove = 40,
    MouseWheel = 41,
    ActorBeforeDeath = 50,
    FootStep = 54,
}

/// What a script knows an object by, `CScriptGameObject`. It goes with the object, but a script may keep it: then nothing says that the
/// object is the one that it was, except that this knows it.
#[repr(C)]
pub struct Known {
    object: Object,
    /// If a script has made a door of it
    pub(super) door: Cell<*const Door>,
}

/// Of each object. The engine makes it with the object.
pub struct Listeners {
    /// Those below 128 that somebody listens to, for any thread
    heard: [AtomicU64; 2],
    // The rest is only for the thread of the scripts. Nothing of it is held while they run.
    all: UnsafeCell<Vec<(u32, Callback)>>,
    binder: Cell<*mut Binder>,
    tip: UnsafeCell<Name>,
    /// Also without a script
    works_by_itself: Cell<bool>,
}

impl Listeners {
    fn new() -> Self {
        Self {
            heard: [AtomicU64::new(0), AtomicU64::new(0)],
            all: UnsafeCell::default(),
            binder: Cell::new(null_mut()),
            tip: UnsafeCell::new(Name::NONE),
            works_by_itself: Cell::new(true),
        }
    }

    fn note(&self, event: u32, on: bool) {
        if let Some(events) = self.heard.get(event as usize / 64) {
            let bit = 1 << (event % 64);
            if on { events.fetch_or(bit, Relaxed) } else { events.fetch_and(!bit, Relaxed) };
        }
    }

    unsafe fn hears(&self, event: u32) -> bool {
        match self.heard.get(event as usize / 64) {
            Some(events) => events.load(Relaxed) >> (event % 64) & 1 != 0,
            None => (*self.all.get()).iter().any(|(of, _)| *of == event),
        }
    }

    /// Instead of the one before. An empty one takes it away.
    pub(super) unsafe fn set(&self, event: u32, callback: Callback) {
        let is_set = callback.is_set();
        let all = &mut *self.all.get();
        let place = all.iter().position(|(of, _)| *of == event);
        let before = match place {
            Some(at) if is_set => Some((event, std::mem::replace(&mut all[at].1, callback))),
            Some(at) => Some(all.swap_remove(at)),
            None if is_set => {
                all.push((event, callback));
                None
            }
            None => None,
        };
        self.note(event, is_set);
        drop(before);
    }

    pub(crate) unsafe fn forget_all(&self) {
        self.heard.iter().for_each(|events| events.store(0, Relaxed));
        drop(std::mem::take(&mut *self.all.get()));
    }

    /// A share of it, which stays if the script changes its mind while it runs
    unsafe fn get(&self, event: u32) -> Option<Callback> {
        if !self.hears(event) {
            return None;
        }
        (*self.all.get()).iter().find(|(of, _)| *of == event).map(|(_, callback)| callback.clone())
    }

    pub(super) unsafe fn set_tip(&self, text: Text) {
        (*self.tip.get()).set(text);
    }

    pub(super) fn set_works_by_itself(&self, on: bool) {
        self.works_by_itself.set(on);
    }

    pub(super) fn binder(&self) -> *mut Binder {
        self.binder.get()
    }

    pub(super) fn bind(&self, binder: *mut Binder) {
        self.binder.set(binder);
    }

    unsafe fn bound<'a>(&self) -> Option<&'a Binder> {
        self.binder.get().as_ref()
    }
}

impl Drop for Listeners {
    fn drop(&mut self) {
        // SAFETY: the object goes, on the thread of the scripts. A binder went before, when it left the level.
        unsafe { self.forget_all() };
    }
}

/// What is known by this, if it is still there
///
/// # Safety
/// `known` came from an object. It may be gone, but then nothing else is there yet: as it always was.
pub(crate) unsafe fn there(known: *const GameObject) -> Option<Object> {
    let object = known.cast::<Known>().as_ref()?.object;
    ((*object.life()).face.cast_const().cast() == known).then_some(object)
}

#[allow(clippy::missing_safety_doc)] // All of it is for the thread of the scripts, and may run any of them.
impl Object {
    pub(crate) fn listeners<'a>(self) -> &'a Listeners {
        // SAFETY: it is there as long as the object.
        unsafe { &*(*self.life()).listeners.cast() }
    }

    /// Scripts want to hear of this. For any thread
    pub fn is_heard(self, event: Event) -> bool {
        // SAFETY: all of them are below 128.
        unsafe { self.listeners().hears(event as u32) }
    }

    /// Scripts hear of it, if they want to.
    pub unsafe fn tell(self, event: Event, given: impl Given) {
        if let Some(callback) = self.listeners().get(event as u32) {
            Callback::call(&raw const callback, given);
        }
    }

    /// What scripts know it by. Null for one that has not come yet or has left.
    pub unsafe fn for_scripts(self) -> Pointer<GameObject> {
        let life = self.life();
        if !(*life).is_spawned {
            log(format!("! you are trying to use a destroyed object [{}]", self.id()).as_bytes());
            engine().print_stack();
            return Pointer(null_mut());
        }
        if (*life).face.is_null() {
            (*life).face = Box::into_raw(Box::new(Known { object: self, door: Cell::new(null()) })).cast();
        }
        Pointer((*life).face.cast())
    }

    /// Scripts that want to hear of this event of it are told, `with` whom.
    pub unsafe fn call_back(self, event: u32, with: Option<Object>) {
        if let Some(callback) = self.listeners().get(event) {
            Callback::call(&raw const callback, (with.map_or(Pointer(null_mut()), |with| with.for_scripts()),));
        }
    }

    /// Scripts hear that something hits it.
    pub(crate) unsafe fn tell_hit(self, blow: &Blow) {
        let who = blow.who.map_or(Pointer(null_mut()), |who| who.for_scripts());
        self.tell(Event::Hit, (self.for_scripts(), blow.power, New(blow.dir), who, f64::from(blow.bone)));
    }

    /// Scripts hear that it is destroyed.
    pub(crate) unsafe fn tell_death(self, by: Option<Object>) {
        self.call_back_with_me(Event::Death, by);
    }

    /// Scripts hear of this event, with it and somebody or nobody.
    pub(crate) unsafe fn call_back_with_me(self, event: Event, other: Option<Object>) {
        let other = other.map_or(Pointer(null_mut()), |other| other.for_scripts());
        self.tell(event, (self.for_scripts(), other));
    }

    /// Calls a function of the scripts with it, if there is one.
    pub unsafe fn tell_scripts(self, function: &CStr) {
        if let Some(function) = Function::find(function.to_bytes()) {
            function.call((self.for_scripts(),));
        }
    }

    /// What is said of it to who looks at it
    pub(super) unsafe fn tip(self) -> Text {
        (*self.listeners().tip.get()).text()
    }

    /// The same. Null for nothing
    pub(crate) unsafe fn set_tip(self, text: *const c_char) {
        self.listeners().set_tip(Text(text));
    }

    /// The door that a script has made of it, if it still knows it
    pub(crate) unsafe fn door(self) -> Option<*const Door> {
        let known = (*self.life()).face.cast::<Known>().as_ref()?;
        Some(known.door.get()).filter(|door| !door.is_null())
    }

    // ---- the binder ----

    /// Its section may name a function that binds something to it.
    pub(crate) unsafe fn bind_again(self) {
        let config = crate::whole::config();
        let section = self.section();
        let Some(section) = section.c_str() else { return };
        let Some(function) = Section::new(&config, section).ask_text(c"script_binding", false) else { return };
        bound::make(self.for_scripts().0, function);
        if let Some(binder) = self.listeners().bound() {
            binder.reload(Text(section.as_ptr()));
        }
    }

    /// `reinit`: nobody listens any more
    pub(crate) unsafe fn reinit_for_scripts(self) {
        if let Some(binder) = self.listeners().bound() {
            binder.reinit();
        }
    }

    /// `net_spawn` of its script, which may say that it does not come
    pub(crate) unsafe fn comes_for_scripts(self, known: &crate::entities::fields::Entity) -> bool {
        if !known.is(crate::entities::kinds::Kind::ALifeObject) {
            return true;
        }
        self.listeners().bound().is_none_or(|binder| binder.comes(known))
    }

    /// Scripts have nothing of it any more.
    pub(crate) unsafe fn goes_for_scripts(self) {
        let listeners = self.listeners();
        if let Some(binder) = listeners.bound() {
            binder.goes();
            drop(Box::from_raw(listeners.binder.replace(null_mut())));
        }
        let life = self.life();
        let known = (*life).face.cast::<Known>();
        if !known.is_null() {
            crate::doors::forget((*known).door.replace(null()));
            (*life).face = null_mut();
            drop(Box::from_raw(known));
        }
    }

    pub(crate) fn has_binder(self) -> bool {
        !self.listeners().binder().is_null()
    }
}

// ---- for C++, src/xrGame/xr_rs_listeners.h ----

#[no_mangle]
pub extern "C" fn xr_rs_listeners_new() -> *mut Listeners {
    Box::into_raw(Box::new(Listeners::new()))
}

/// # Safety
/// It came from [`xr_rs_listeners_new`], as for all below.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_listeners_free(it: *mut Listeners) {
    drop(Box::from_raw(it));
}

/// Null without any
#[no_mangle]
pub unsafe extern "C" fn xr_rs_listeners_tip(it: &Listeners) -> *const c_char {
    (*it.tip.get()).text().0
}

#[no_mangle]
pub extern "C" fn xr_rs_listeners_work_by_themselves(it: &Listeners) -> bool {
    it.works_by_itself.get()
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_listeners_update(it: &Listeners, milliseconds: u32) {
    if let Some(binder) = it.bound() {
        binder.update(milliseconds);
    }
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_listeners_save(it: &Listeners, packet: *mut NetPacket) {
    if let Some(binder) = it.bound() {
        binder.save(packet);
    }
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_listeners_load(it: &Listeners, from: *mut Reader) {
    if let Some(binder) = it.bound() {
        binder.load(from);
    }
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_listeners_are_saved(it: &Listeners) -> bool {
    it.bound().is_some_and(|binder| binder.is_saved())
}

/// `lua_game_object`. Null for null, too
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_object_for_scripts(object: Option<Object>) -> *mut GameObject {
    object.map_or(null_mut(), |object| object.for_scripts().0)
}

/// Null if it is gone
#[no_mangle]
pub unsafe extern "C" fn xr_rs_object_known_as(known: *const GameObject) -> Option<Object> {
    there(known)
}

/// `use`: somebody uses it, of which scripts hear. False for a door that an NPC keeps as it is
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_object_is_used(object: Object, by: Object) -> bool {
    let me = object.for_scripts();
    if object.door().is_some_and(|door| (*door).is_blocked()) {
        return false;
    }
    object.tell(Event::Use, (me, by.for_scripts()));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_who_is_heard() {
        let it = Listeners::new();
        it.note(Event::Sound as u32, true);
        it.note(100, true);
        unsafe {
            assert!(it.hears(17) && it.hears(100) && !it.hears(16) && !it.hears(36) && !it.hears(500));
            it.note(100, false);
            assert!(!it.hears(100) && it.hears(17));
            it.forget_all();
            assert!(!it.hears(17));
        }
    }
}

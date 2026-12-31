//! What something attached asks the engine: models, objects, items in the hands, and its place in the tree of the level

pub use crate::graphics::hands::{Bones, Look, Moves};
use crate::configs;
use crate::engine_device::data;
use crate::gear::attachment::Bounds;
use crate::graphics::light_track::Track;
/// `IDSGraphManager`
pub use crate::graphics::scene::Scene as Graph;
use crate::graphics::{hands as models, model_pool};
use crate::items::hand_calls::Hand;
use crate::object::{Form, Kind, Object as Known};
pub use crate::physics::hands::Shell;
use crate::physics::hands;
use crate::scripts::bind::offer::Text;
use crate::scripts::records::GameObject;
use crate::spatial::{Space, Thing as Place};
use core::ffi::{c_char, CStr};
use core::ptr::{null, null_mut};

macro_rules! of_the_engine {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$($(#[$doc])* pub struct $name([u8; 0]);)*};
}
of_the_engine! {
    /// `CGameObject`
    Object,
    /// `AttachmentScriptLight`
    Light,
    /// `IRenderable`
    Drawn,
}

/// `script_attachment`, as scripts and objects have it
pub type Face = super::Thing;

/// A text in the engine's store, where it stays. The first is its place there, by which it is known.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Name {
    pub id: usize,
    pub text: *const c_char,
}

impl Name {
    pub const NONE: Name = Name { id: 0, text: null() };

    /// For the log
    pub fn shown(self) -> String {
        // SAFETY: it stays.
        if self.text.is_null() { String::new() } else { unsafe { CStr::from_ptr(self.text) }.to_string_lossy().into_owned() }
    }
}

pub fn name(text: Text) -> Name {
    if text.0.is_null() {
        return Name::NONE;
    }
    // SAFETY: a text of a script or of C++, which ends with 0
    let shared = configs::shared(unsafe { CStr::from_ptr(text.0) }.to_bytes());
    let name = Name { id: shared.place(), text: shared.c_text() };
    core::mem::forget(shared); // It stays, see [`Name`].
    name
}

// ---- in the tree of the level

pub unsafe fn tree(t: super::T) -> *mut Place {
    (*t).tree.thing()
}
/// As what the tree of the level finds it
pub unsafe fn tree_kinds(t: super::T) -> *mut u32 {
    (*tree(t)).kind_mut()
}
unsafe fn bounds(t: super::T) -> Bounds {
    Bounds { place: *(*t).at, ball: *models::ball(look(t)), known: *(*tree(t)).ball_mut() }
}
pub unsafe fn tree_in(t: super::T) {
    *(*tree(t)).ball_mut() = (*t).whole.ball(&bounds(t));
    Space::enter(tree(t));
}
pub unsafe fn tree_out(t: super::T) {
    Space::leave(tree(t));
}
pub unsafe fn tree_moved(t: super::T) {
    let tree = tree(t);
    if (*tree).is_listed() {
        *(*tree).ball_mut() = (*t).whole.ball(&bounds(t));
        Space::moved(tree);
    }
}
/// The same, but the tree hears only of moves that matter.
pub unsafe fn tree_updated(t: super::T) {
    let tree = tree(t);
    if (*tree).is_listed() {
        let mut bounds = bounds(t);
        if (*t).whole.moves(&mut bounds) {
            *(*tree).ball_mut() = bounds.known;
            Space::moved(tree);
        }
    }
}

// ---- objects

/// What hangs on it, or in the level for null
pub unsafe fn object_things(o: *mut Object) -> *mut super::owner::Named {
    if o.is_null() { crate::the_level::attachments() } else { (&raw mut (*known(o).life()).attachments).cast() }
}
pub unsafe fn object_shown_by(o: *mut Object) -> *mut *mut Face {
    &raw mut (*known(o).life()).shown_by
}
/// Whether its model asks from now on for room in its box, see [`super::owner::grow`]
pub unsafe fn object_follows(o: *mut Object, on: bool) {
    crate::game_object::life::has_room(known(o), on);
    if let Some(item) = item_of(o) {
        item.has_room(on.then_some(super::life::room_in_hands));
    }
}

/// Whose `renderable` this is
pub unsafe fn of_form<F>(form: *const F) -> super::T {
    form.byte_sub(crate::object::FORM_OF_DRAWN).cast_mut().cast()
}
/// `renderable`: its own model, and what the renderer knows of it
pub unsafe fn form(t: super::T) -> *mut Form {
    (*t).at.cast()
}
pub unsafe fn own_look(t: super::T) -> Look {
    (*form(t)).visual.cast()
}
/// Its model, or that of what it stands for. May be null
pub unsafe fn look(t: super::T) -> Look {
    if !(*t).item.is_null() {
        models::look((*Hand::new((*t).item).on_screen()).bones.cast())
    } else if !(*t).object.is_null() {
        object_look((*t).object)
    } else {
        own_look(t)
    }
}
pub unsafe fn drop_model(t: super::T) {
    model_pool::give_back_if_there(own_look(t), false);
    (*form(t)).visual = null_mut();
}
pub unsafe fn make_model(t: super::T, model: Name) -> Look {
    let name = if model.text.is_null() { c"".as_ptr() } else { model.text };
    let look = model_pool::xr_rs_pool_create(name, false);
    (*form(t)).visual = look.cast();
    assert!(!look.is_null() && !models::bones(look).is_null(), "'{}' is no model with bones", CStr::from_ptr(name).to_string_lossy());
    look
}
/// `IRenderable`, which it begins with
pub unsafe fn drawn(t: super::T) -> *mut Drawn {
    t.cast()
}

/// Its `IRenderable`
pub fn drawn_object(thing: Known) -> *mut Drawn {
    thing.form().wrapping_byte_sub(crate::object::FORM_OF_DRAWN).cast()
}
/// How it is lit. Null if it is not to know
pub unsafe fn light(thing: *mut Drawn) -> *mut Track {
    crate::graphics::light_track::xr_rs_light_of(crate::object::form_of(thing.cast()).cast())
}

/// That is there
pub fn known(o: *mut Object) -> Known {
    Known::new(o.cast()).expect("an object")
}
pub fn object_look(o: *mut Object) -> Look {
    known(o).visual().cast()
}
pub fn is_player(o: *mut Object) -> bool {
    known(o).is(Kind::Actor)
}
pub unsafe fn object_script(o: *mut Object) -> *mut GameObject {
    known(o).for_scripts().0
}
/// The body of an object, if it can have more solids. Null if it has none
pub unsafe fn object_body(o: *mut Object) -> Shell {
    let body = Some(known(o)).filter(|o| o.is(Kind::PhysicsShellHolder)).and_then(Known::body);
    body.filter(|&body| hands::is_active(body)).unwrap_or(null_mut())
}

/// An object as an item for the hands
pub unsafe fn item_of(o: *mut Object) -> Option<Hand> {
    Hand::of(crate::object::Object::new(o.cast())?)
}

/// The model that it has in the hands. Null if there is none
pub unsafe fn item_bones(item: Hand) -> Bones {
    item.on_screen().as_ref().map_or(null_mut(), |held| held.bones.cast())
}

/// The number of this frame
pub fn frame() -> u32 {
    // SAFETY: the engine has it for good.
    unsafe { (*data()).frame }
}

/// Milliseconds of the game
pub fn now() -> u32 {
    // SAFETY: as before
    unsafe { (*data()).time.global_ms }
}

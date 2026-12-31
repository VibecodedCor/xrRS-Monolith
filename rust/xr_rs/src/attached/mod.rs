//! What scripts attach to an object, to each other or to the level (`script_attachment`): what hangs on what and under which
//! name, where that puts it, whose model it shows, which motion it plays, which of its bones follow something else, and what
//! scripts can do with it ([`doors`]). The sums are in [`crate::gear::attachments`].
//!
//! The engine draws a thing, finds it in the tree of the level and shoots at it. It is made and goes in [`life`].
//!
//! Almost everything here can run a script, which may do anything to the same thing. So there are no references to a [`Thing`],
//! only its place, and children are looked up anew after each one.

pub mod body;
pub mod bones;
pub mod doors;
pub mod family;
pub mod host;
pub mod life;
pub mod owner;
pub mod place;
pub mod shape;
pub mod show;

use crate::gear::attachment::Whole;
use crate::math::Matrix;
use bones::Follow;
use crate::physics::hands::Solid;
use crate::scripts::calls::{Function, Kept};
use crate::interface::window_tree;
use crate::items::hand_calls::Item;
use host::{Light, Name, Object, Shell};
use crate::collide_form::Form as Solids;
use crate::object::{Form, FORM_OF_DRAWN};
use crate::spatial::Shared;
use std::collections::BTreeMap;

/// The value of `eSA_HUD` and so on
pub const HUD: u16 = 0;
pub const WORLD: u16 = 1;
pub const CAMERA: u16 = 2;
/// No kind yet
pub const NO_KIND: u16 = 3;
/// `BI_NONE`
pub const NO_BONE: u16 = u16::MAX;

/// `script_attachment`. It begins as an `IRenderable`, see [`crate::drawn`].
#[repr(C)]
pub struct Thing {
    /// Of C++: it has none.
    _functions: usize,
    /// Its place in the tree of the level
    pub(crate) tree: Shared,
    pub form: Form,
    /// What rays hit of it
    solid: *mut Solids,
    pub whole: Whole,
    /// Where it is in the world: `form.place`
    pub at: *mut Matrix,
    pub name: Name,
    pub model: Name,
    /// Whose model it shows instead of its own: one of these or none
    pub object: *mut Object,
    pub item: Item,
    /// The object that all of it hangs on
    pub top: *mut Object,
    /// Its body in the physics, or null
    pub body: Shell,
    pub light: *mut Light,

    /// What it hangs on: one of these, or the level
    pub parent: *mut Thing,
    pub parent_object: *mut Object,
    pub children: owner::Named,
    pub follows: BTreeMap<u16, *mut Follow>,
    /// No longer in `follows`, perhaps while their function runs
    pub gone: Vec<*mut Follow>,
    /// No longer followed either, but a bone of a model that it does not show now may still ask.
    pub lost: Vec<*mut Follow>,
    pub motion: Name,
    /// What the body of its object has got from it
    pub solids: Vec<Solid>,
    /// Its screen, and where scripts have it from
    pub window: Option<window_tree::Face>,
    pub screen: Name,

    /// The table that scripts keep with it
    pub userdata: Option<Kept>,
    /// Hears what its body touches.
    pub on_touch: Option<Function>,
    /// Hears that its motion is over, once.
    pub on_end: Option<Function>,
}

/// The place of one. All functions of this module want one that is there.
pub type T = *mut Thing;

const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(Thing, tree) == crate::drawn::PLACE && offset_of!(Thing, form) == FORM_OF_DRAWN);
};

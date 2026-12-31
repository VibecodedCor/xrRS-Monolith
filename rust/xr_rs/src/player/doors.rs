//! What the player asks of other parts of the game.

use super::Player;
use crate::graphics::hands::{self as models, Bones, Moves};
use crate::items::hand_calls::Hand;
use crate::items::in_hands::InHands;
use crate::object::Object;
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;

/// What an item knows of the hands, if it is one for them. The item keeps it.
pub(crate) unsafe fn in_hands_of<'a>(thing: Object) -> Option<&'a mut InHands> {
    Hand::of(thing).map(Hand::state)
}

/// Those that they touch now
pub(crate) unsafe fn touched(who: Player) -> Vec<Object> {
    who.touching().all().into_iter().filter_map(Object::new).collect()
}

pub(crate) unsafe fn bones_of(who: Object) -> Bones {
    let look = who.visual();
    if look.is_null() { null_mut() } else { models::bones(look.cast()) }
}
pub(crate) unsafe fn moves_of(who: Object) -> Moves {
    let bones = bones_of(who);
    if bones.is_null() { null_mut() } else { models::moves(bones) }
}
pub(crate) unsafe fn bone(bones: Bones, name: &CStr) -> u16 {
    models::find(bones, name.as_ptr())
}

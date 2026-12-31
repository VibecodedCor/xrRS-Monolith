//! What a test sees of a lamp, and puts into it. Not in the game.
#![allow(clippy::missing_safety_doc)]

use super::*;
use crate::graphics::light::Bounce;

#[repr(C)]
pub struct Inside {
    view: Matrix,
    project: Matrix,
    combine: Matrix,
    place: Matrix,
    frustum: Frustum,
    size: u32,
    x: u32,
    y: u32,
    translucent: u32,
    next_test: u32,
    visible: u32,
    pending: u32,
    seen_distance: f32,
    filling: u32,
    question: Object,
    fade: f32,
    distance: f32,
    drawn: u32,
    number: i32,
    walls_wanted: u32,
    slot: i32,
    whole: *mut Lamp,
    first: *mut Lamp,
    sides: [*mut Lamp; 6],
    walls: *const Bounce,
    wall_count: u32,
    rooms: *const u32,
    room_count: u32,
}

type Add = unsafe extern "C" fn(ctx: *mut c_void, *const c_void);

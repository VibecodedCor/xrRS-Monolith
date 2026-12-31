//! Objects of C++ whose functions scripts replace (for those of Rust see [`super::calls::Script`]): what a script binds to an object, effects on the
//! picture. Behind each is an object of C++, a face, that asks here when the engine calls one of these functions. It knows its script by a
//! reference that does not keep it alive, and by one that does once the engine has it.

use super::bind::class::Destructor;
use super::bind::call::call_script;
use super::bind::object::{select, Object};
use super::bind::offer::{known, Answer, Known, Pointer, Text};
use super::bind::registry::{class_of, TypeInfo};
use super::bind::weak::Weak;
use super::lua::{lua, State};
use super::readers::Reader;
use super::records::{GameObject, Picture};
use crate::net_packet::NetPacket;
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::null_mut;

/// `xr_rs_face_class`: a class of C++ with such objects
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Class {
    pub info: TypeInfo,
    pub destroy: Destructor,
    /// For objects that the engine takes over, which then keep their script alive. None if scripts cannot derive from it
    pub adopt: Option<Destructor>,
    /// Null for an object that no script has made
    pub script: unsafe extern "C" fn(*const c_void) -> *const *const Weak,
}

/// An object of such a class, as the engine has it: a script gets back the one that it has made. Null is nil.
pub struct Shown<T>(pub *mut T, pub &'static Class);

impl<T: Known> Answer for Shown<T> {
    unsafe fn give(self, l: *mut State) -> c_int {
        let script = if self.0.is_null() { null_mut() } else { (self.1.script)(self.0.cast()).cast_mut() };
        if script.is_null() {
            return Pointer(self.0).give(l);
        }
        (**script).get(l);
        1
    }
}

/// What something is that the engine gives to a script
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Kind {
    Number,
    Text,
    GameObject,
    Packet,
    Reader,
    Picture,
    ServerObject,
    /// A number with a sign
    Whole,
    /// The bits of an `f32`
    Real,
}

/// `xr_rs_face_value`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Value {
    kind: Kind,
    number: u32,
    at: *mut c_void,
    /// What a script has for an object of the server, null if none has made it
    script: *const *const Weak,
}

struct ServerObject;
known!(ServerObject = "CSE_ALifeObject");

impl Value {
    unsafe fn push(&self, l: *mut State) {
        match self.kind {
            Kind::Number => (lua().pushnumber)(l, f64::from(self.number)),
            Kind::Whole => (lua().pushnumber)(l, f64::from(self.number as i32)),
            Kind::Real => (lua().pushnumber)(l, f64::from(f32::from_bits(self.number))),
            Kind::Text => drop(Text(self.at.cast()).give(l)),
            Kind::GameObject => drop(Pointer::<GameObject>(self.at.cast()).give(l)),
            Kind::Packet => drop(Pointer::<NetPacket>(self.at.cast()).give(l)),
            Kind::Reader => drop(Pointer::<Reader>(self.at.cast()).give(l)),
            Kind::Picture => drop(Pointer::<Picture>(self.at.cast()).give(l)),
            Kind::ServerObject if self.at.is_null() => (lua().pushnil)(l),
            Kind::ServerObject if !self.script.is_null() => (**self.script).get(l),
            Kind::ServerObject => Object::push(l, self.at, &*class_of(l, ServerObject::type_info()), 0, None),
        }
    }
}

/// What a script answers
#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub enum Wanted {
    Nothing,
    /// 1 for true and 0 for anything else
    Truth,
    /// As C++ makes a `u16` of it
    Number,
}

/// Calls the function `name` of the script that `me` is, or what the engine does itself if the script has none. An error in it ends the game.
///
/// # Safety
/// `me` comes from a face whose Lua is still open, and `given` are so many values.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_face_call(me: &Weak, name: *const c_char, given: *const Value, count: u32, wanted: Wanted) -> i32 {
    let lua = lua();
    let l = me.state;
    let top = (lua.gettop)(l);
    me.get(l);
    // It is there as long as the engine has the object, and while a script calls it.
    (lua.pushvalue)(l, -1);
    select(l, CStr::from_ptr(name));
    (lua.insert)(l, -2);
    for at in 0..count as usize {
        (*given.add(at)).push(l);
    }
    call_script(l, count as c_int + 1, (wanted != Wanted::Nothing) as c_int);
    let answer = match wanted {
        Wanted::Nothing => 0,
        Wanted::Truth => ((lua.toboolean)(l, -1) == 1) as i32,
        Wanted::Number => <u16 as super::bind::offer::Argument>::get(l, -1).into(),
    };
    (lua.settop)(l, top);
    answer
}

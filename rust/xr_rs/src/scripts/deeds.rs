//! Functions of C++ that scripts call as they are, by what C++ tells of each: `src/xrGame/xr_rs_script_deeds.h`. Its compiler works out what a
//! function takes and gives, so that nothing has to be kept in step. Which function fits, what is a mistake of the script, and everything
//! that has to do with Lua is here.

use super::bind::call::{Callable, OnStack, Overload};
use super::bind::ffi::{xr_rs_bind_cast, xr_rs_bind_fits, xr_rs_bind_push_value, Constness};
use super::bind::object::{Object, CONSTANT};
use super::bind::offer::{cut_u64, Answer, Any, Argument, Choice, LuaFunction, Text};
use super::bind::registry::{canonical, class_of, TypeInfo};
use super::lua::{lua, State, NIL};
use core::ffi::{c_char, c_int, c_void, CStr};
use core::mem::MaybeUninit;
use core::ptr::null;

/// `XrRsTaken::Kind`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
#[allow(dead_code)] // C++ makes them
pub enum Kind {
    Nothing,
    Truth,
    Whole,
    Signed,
    Real,
    Choice,
    Text,
    Copy,
    Object,
    There,
    Function,
    Any,
}

/// What a function takes or gives
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Taken {
    kind: Kind,
    /// Of a whole number, or of what is copied
    size: u32,
    constant: bool,
    info: TypeInfo,
}

const _: () = assert!(size_of::<Taken>() == 24 && size_of::<Deed>() == 232);

/// `XrRsGiven`: a value on its way
#[repr(C)]
pub struct Given {
    value: [u64; 2],
    /// C++ has put it on the stack.
    pushed: bool,
}

/// `XrRsDeed`
#[repr(C)]
pub struct Deed {
    name: *const c_char,
    run: unsafe extern "C-unwind" fn(&Deed, *mut c_void, *mut State, *const Given, *mut Given),
    /// Null if it belongs to nothing
    owner: TypeInfo,
    constant: bool,
    count: u32,
    answer: Taken,
    given: [Taken; MOST],
    _function: [u64; 4],
}

const MOST: usize = 6;

impl Taken {
    /// How far a value is from fitting, as luabind counts it
    unsafe fn fits(&self, l: *mut State, i: c_int) -> c_int {
        let object = |constness| xr_rs_bind_fits(l, i, self.info, constness);
        match self.kind {
            Kind::Truth => bool::fits(l, i),
            Kind::Whole | Kind::Signed | Kind::Real => f32::fits(l, i),
            Kind::Choice => Choice::fits(l, i),
            Kind::Text => Text::fits(l, i),
            Kind::Function => LuaFunction::fits(l, i),
            Kind::Any => Any::fits(l, i),
            Kind::Object if (lua().kind)(l, i) == NIL => 0,
            Kind::Object | Kind::There | Kind::Copy if self.constant => object(Constness::RatherConstant),
            Kind::Object | Kind::There => object(Constness::NoConstant),
            Kind::Copy => object(Constness::Any),
            Kind::Nothing => -1,
        }
    }

    unsafe fn get(&self, l: *mut State, i: c_int) -> Given {
        let value = match self.kind {
            Kind::Truth => u64::from(bool::get(l, i)),
            Kind::Real => u64::from(f32::get(l, i).to_bits()),
            Kind::Choice => i32::get(l, i) as i64 as u64,
            Kind::Signed => match self.size {
                1 => i8::get(l, i) as i64 as u64,
                2 => i16::get(l, i) as i64 as u64,
                4 => i32::get(l, i) as i64 as u64,
                _ => i64::get(l, i) as u64,
            },
            Kind::Whole => match self.size {
                1 => u64::from(u8::get(l, i)),
                2 => u64::from(u16::get(l, i)),
                4 => u64::from(u32::get(l, i)),
                _ => cut_u64((lua().tonumber)(l, i)),
            },
            Kind::Text => Text::get(l, i).0 as u64,
            Kind::Function | Kind::Any => i as u64,
            Kind::Object if (lua().kind)(l, i) == NIL => 0,
            Kind::Object | Kind::There | Kind::Copy => place(l, i, self.info) as u64,
            Kind::Nothing => 0,
        };
        Given { value: [value, 0], pushed: false }
    }

    /// Gives the script what has come back.
    unsafe fn give(&self, l: *mut State, it: &Given) -> c_int {
        if it.pushed {
            return 1;
        }
        let whole = it.value[0];
        match self.kind {
            Kind::Truth => (whole as u8 != 0).give(l),
            Kind::Real => f32::from_bits(whole as u32).give(l),
            Kind::Signed | Kind::Choice => (whole as i64 as f64).give(l),
            Kind::Whole => (whole as f64).give(l),
            Kind::Text => Text(whole as *const c_char).give(l),
            Kind::Nothing => 0,
            Kind::Object | Kind::There if whole == 0 => Text(null()).give(l),
            Kind::Object | Kind::There | Kind::Copy => {
                let class = class_of(l, self.info);
                if class.is_null() {
                    return Err::<bool, _>("what comes back is of a class that scripts do not know").give(l);
                }
                if self.kind == Kind::Copy {
                    let size = (self.size as usize).min(size_of_val(&it.value));
                    xr_rs_bind_push_value(l, &*class, size).cast::<u8>().copy_from_nonoverlapping(it.value.as_ptr().cast(), size);
                } else {
                    Object::push(l, whole as *mut c_void, &*class, if self.constant { CONSTANT } else { 0 }, None);
                }
                1
            }
            Kind::Function | Kind::Any => 0,
        }
    }
}

/// Where an object lies, as that class. Raises an error where luabind would have taken nil or another value for it.
unsafe fn place(l: *mut State, i: c_int, info: TypeInfo) -> *mut c_void {
    let object = (lua().touserdata)(l, i).cast::<Object>();
    if object.is_null() {
        let lua = lua();
        lua.push(l, b"an object is missing, there is something else in place ");
        (lua.pushnumber)(l, f64::from(i));
        (lua.concat)(l, 2);
        (lua.error)(l);
    }
    xr_rs_bind_cast(&*object, info)
}

impl Deed {
    pub fn name(&self) -> &CStr {
        // SAFETY: C++ gives literals
        unsafe { CStr::from_ptr(self.name) }
    }

    /// With the object, if there is one
    pub fn arity(&self) -> usize {
        self.count as usize + usize::from(!self.owner.is_null())
    }

    fn taken(&self) -> &[Taken] {
        &self.given[..self.count as usize]
    }

    /// The same number for functions that a derived class has with the same arguments, which then replaces the one of its base, as a
    /// function of C++ does. Never 0
    unsafe fn mark(&self) -> usize {
        let mut mark = 0xcbf2_9ce4_8422_2325 ^ u64::from(self.constant);
        for it in self.taken() {
            let info = if it.info.is_null() { null() } else { canonical(it.info) };
            for part in [it.kind as u64, u64::from(it.size), u64::from(it.constant), info as u64] {
                mark = (mark ^ part).wrapping_mul(0x100_0000_01b3).rotate_left(23);
            }
        }
        (mark | 1) as usize
    }

    /// For the lists of `bind`. C++ keeps the table as long as the game runs.
    pub unsafe fn overload(&'static self) -> Overload {
        let data = |mark| [core::ptr::from_ref(self) as usize, 0, 0, mark];
        Overload {
            arity: self.arity() as c_int,
            is_const: u32::from(self.constant),
            fits: Callable { run: Some(fits as OnStack), data: data(self.mark()) },
            call: Callable { run: Some(call as OnStack), data: data(0) },
            call_default: Callable { run: None, data: [0; 4] },
        }
    }
}

unsafe fn deed<'a>(data: *const c_void) -> &'a Deed {
    &**data.cast::<*const Deed>()
}

unsafe extern "C-unwind" fn fits(l: *mut State, data: *const c_void) -> c_int {
    let deed = deed(data);
    let (mut steps, mut at) = (0, 1);
    if !deed.owner.is_null() {
        steps = xr_rs_bind_fits(l, 1, deed.owner, if deed.constant { Constness::RatherConstant } else { Constness::NoConstant });
        at = 2;
    }
    for it in deed.taken() {
        if steps < 0 {
            break;
        }
        let more = it.fits(l, at);
        steps = if more < 0 { -1 } else { steps + more };
        at += 1;
    }
    steps
}

unsafe extern "C-unwind" fn call(l: *mut State, data: *const c_void) -> c_int {
    let deed = deed(data);
    let mut owner = core::ptr::null_mut();
    let mut at = 1;
    if !deed.owner.is_null() {
        owner = place(l, 1, deed.owner);
        (*(lua().touserdata)(l, 1).cast::<Object>()).must_stand(l);
        at = 2;
    }
    let mut given = [const { MaybeUninit::<Given>::uninit() }; MOST];
    for (to, it) in given.iter_mut().zip(deed.taken()) {
        to.write(it.get(l, at));
        at += 1;
    }
    let mut answer = Given { value: [0; 2], pushed: false };
    (deed.run)(deed, owner, l, given.as_ptr().cast(), &mut answer);
    deed.answer.give(l, &answer)
}

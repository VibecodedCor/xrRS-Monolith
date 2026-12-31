//! Functions of a class that are Rust, next to those that luabind's templates describe. What fits and how far it is from
//! fitting is counted as there, so it makes no difference to a script who offers a function.

#[cfg(test)]
use crate::scripts::roll;
use super::call::{define, method, method_default, Callable, Function, OnStack, Overload};
use super::class::{Class, Field};
use super::ffi::{xr_rs_bind_cast, xr_rs_bind_fits, xr_rs_bind_push_value, Constness};
use super::object::{Object, CONSTANT, OWNER};
use super::registry::{self, class_of, TypeInfo};
use crate::scripts::lua::{lua, State, BOOLEAN, FUNCTION, GLOBALS, NIL, NUMBER, STRING, TABLE};
use core::ffi::{c_char, c_int, c_void, CStr};
use core::marker::PhantomData;
use std::ffi::CString;
use core::ptr::{null, null_mut};

/// Something that C++ has registered as a class, and that Rust knows too
pub trait Known: 'static {
    /// What C++ calls it, once it has told
    fn type_info() -> TypeInfo;
}

/// Says for types that Rust knows them.
macro_rules! known {
    ($($t:ty $(= $name:literal)?),+ $(,)?) => {$(
        impl $crate::scripts::bind::offer::Known for $t {
            #[allow(unused_variables)]
            fn type_info() -> $crate::scripts::bind::registry::TypeInfo {
                static TYPE: core::sync::atomic::AtomicPtr<core::ffi::c_void> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());
                let name = concat!(module_path!(), "::", stringify!($t));
                $(let name = $name;)?
                $crate::scripts::bind::registry::named(&TYPE, name)
            }
        }
    )*};
    ($($t:ty)*) => { $crate::scripts::bind::offer::known!($($t),*); };
}
pub(crate) use known;

unsafe fn fits<T: Known>(l: *mut State, i: c_int, constness: Constness) -> c_int {
    xr_rs_bind_fits(l, i, T::type_info(), constness)
}

/// Raises an error where luabind would have taken nil or another value for the object and ended the game.
unsafe fn place<'a>(l: *mut State, i: c_int) -> &'a Object {
    let object = (lua().touserdata)(l, i).cast::<Object>();
    if object.is_null() {
        missing(l, b"an object", i);
    }
    &*object
}

unsafe fn missing(l: *mut State, what: &[u8], i: c_int) {
    let lua = lua();
    lua.push(l, what);
    lua.push(l, b" is missing, there is something else in place ");
    (lua.pushnumber)(l, f64::from(i));
    (lua.concat)(l, 3);
    (lua.error)(l);
}

unsafe fn object<T: Known>(l: *mut State, i: c_int) -> *mut T {
    xr_rs_bind_cast(place(l, i), T::type_info()).cast()
}

/// What a function belongs to
unsafe fn owner<T: Known>(l: *mut State) -> *mut T {
    let object = place(l, 1);
    object.must_stand(l);
    xr_rs_bind_cast(object, T::type_info()).cast()
}

pub trait Argument: Copy {
    /// How far it is from fitting, below zero if it does not
    unsafe fn fits(l: *mut State, i: c_int) -> c_int;
    unsafe fn get(l: *mut State, i: c_int) -> Self;
}

impl Argument for f32 {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        if matches!((lua().kind)(l, i), NIL | NUMBER) {
            0
        } else {
            -1
        }
    }
    unsafe fn get(l: *mut State, i: c_int) -> f32 {
        // nil is 0 here too
        (lua().tonumber)(l, i) as f32
    }
}

impl Argument for f64 {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        f32::fits(l, i)
    }
    unsafe fn get(l: *mut State, i: c_int) -> f64 {
        (lua().tonumber)(l, i)
    }
}

/// Any value, which the function looks at itself (`luabind::object`)
#[derive(Clone, Copy)]
pub struct Any {
    pub l: *mut State,
    pub at: c_int,
}

impl Argument for Any {
    /// Everything fits, but anything else fits better.
    unsafe fn fits(_: *mut State, _: c_int) -> c_int {
        c_int::MAX / 1000
    }
    unsafe fn get(l: *mut State, at: c_int) -> Self {
        Self { l, at }
    }
}

/// A function, or nil (`luabind::functor`). Where there is nothing to choose among it can be anything else too.
#[derive(Clone, Copy)]
pub struct LuaFunction {
    pub l: *mut State,
    pub at: c_int,
}

/// Given back or passed on as it is
impl Answer for Any {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().pushvalue)(l, self.at);
        1
    }
}

impl Argument for LuaFunction {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        if matches!((lua().kind)(l, i), NIL | FUNCTION) {
            0
        } else {
            -1
        }
    }
    unsafe fn get(l: *mut State, at: c_int) -> Self {
        Self { l, at }
    }
}

/// Whole numbers as the C++ makes them of Lua's: cut off, and what does not fit goes round.
macro_rules! whole_numbers {
    ($($t:ty: $cut:ident),*) => {$(
        impl Argument for $t {
            unsafe fn fits(l: *mut State, i: c_int) -> c_int {
                f32::fits(l, i)
            }
            unsafe fn get(l: *mut State, i: c_int) -> Self {
                $cut((lua().tonumber)(l, i)) as $t
            }
        }
    )*};
}
whole_numbers!(u8: cut_32, i8: cut_32, u16: cut_32, i16: cut_32, i32: cut_32, u32: cut_64, i64: cut_64, u64: cut_u64);

/// `cvttsd2si`: what does not fit is the lowest number.
fn cut_32(x: f64) -> i32 {
    if x > -2_147_483_649.0 && x < 2_147_483_648.0 {
        x as i32
    } else {
        i32::MIN
    }
}

fn cut_64(x: f64) -> i64 {
    if (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&x) {
        x as i64
    } else {
        i64::MIN
    }
}

/// A time that scripts give as a fraction
pub(crate) fn cut_u64(x: f64) -> u64 {
    if x >= 9_223_372_036_854_775_808.0 {
        cut_64(x - 9_223_372_036_854_775_808.0) as u64 ^ 1 << 63
    } else {
        cut_64(x) as u64
    }
}

impl Argument for bool {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        if matches!((lua().kind)(l, i), NIL | BOOLEAN) {
            0
        } else {
            -1
        }
    }
    unsafe fn get(l: *mut State, i: c_int) -> bool {
        (lua().toboolean)(l, i) == 1
    }
}

impl<T: Known + Copy> Argument for T {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        fits::<T>(l, i, Constness::RatherConstant)
    }
    unsafe fn get(l: *mut State, i: c_int) -> T {
        *object::<T>(l, i)
    }
}

/// A number that stands for one of some things (an enum of C++). Unlike other numbers it cannot be missing.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Choice(pub i32);

/// Of a text that Lua makes a 0 of: is it one, or no number at all?
fn reads_as_zero(text: &[u8]) -> bool {
    let text = text.trim_ascii();
    let digits = text.strip_prefix(b"-").or(text.strip_prefix(b"+")).unwrap_or(text);
    let digits = digits.strip_prefix(b"0x").or(digits.strip_prefix(b"0X")).unwrap_or(digits);
    digits.first().is_some_and(|c| matches!(c, b'0' | b'.')) && digits.contains(&b'0')
}

impl Argument for Choice {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        // `lua_isnumber`: a text that reads as a number too
        let is_number = match (lua().kind)(l, i) {
            NUMBER => true,
            STRING => (lua().tonumber)(l, i) != 0.0 || lua().text(l, i).is_some_and(reads_as_zero),
            _ => false,
        };
        is_number as c_int - 1
    }
    unsafe fn get(l: *mut State, i: c_int) -> Self {
        Self(i32::get(l, i))
    }
}

/// An object that C++ took as `T` and not as `const T&`: there one of another class does not fit.
#[derive(Clone, Copy)]
pub struct ByValue<T>(pub T);

impl<T: Known + Copy> Argument for ByValue<T> {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        fits::<T>(l, i, Constness::Any)
    }
    unsafe fn get(l: *mut State, i: c_int) -> Self {
        Self(*object::<T>(l, i))
    }
}

/// An argument that may be the object itself, for functions that read it again after they have begun to write
#[derive(Clone, Copy)]
pub struct MaybeSelf<T> {
    value: T,
    is_self: bool,
}

impl<T: Known + Copy> MaybeSelf<T> {
    pub fn now(self, this: &T) -> T {
        if self.is_self {
            *this
        } else {
            self.value
        }
    }
}

impl<T: Known + Copy> Argument for MaybeSelf<T> {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        T::fits(l, i)
    }
    unsafe fn get(l: *mut State, i: c_int) -> Self {
        let at = object::<T>(l, i);
        Self { value: *at, is_self: at == object::<T>(l, 1) }
    }
}

/// Where an argument lies (`const T&`), for functions that read it while they write what it may be a part of
#[derive(Clone, Copy)]
pub struct At<T>(pub *const T);

impl<T: Known + Copy> Argument for At<T> {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        T::fits(l, i)
    }
    unsafe fn get(l: *mut State, i: c_int) -> Self {
        Self(object::<T>(l, i))
    }
}

/// An argument that the function changes (`T&`)
#[repr(transparent)]
pub struct Out<T>(pub *mut T);

impl<T> Clone for Out<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Out<T> {}

impl<T: Known> Argument for Out<T> {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        fits::<T>(l, i, Constness::NoConstant)
    }
    unsafe fn get(l: *mut State, i: c_int) -> Self {
        Self(object::<T>(l, i))
    }
}

/// An object of just this class, which the function only reads where it lies
#[repr(transparent)]
pub struct Read<T>(pub *const T);

impl<T> Clone for Read<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Read<T> {}

impl<T: Known> Argument for Read<T> {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        fits::<T>(l, i, Constness::Any)
    }
    unsafe fn get(l: *mut State, i: c_int) -> Self {
        Self(object::<T>(l, i))
    }
}

/// `P` is a place that cannot be null (`T*` that C++ never asked whether it is). As in C++ nil fits, so that it counts among the
/// overloads, but where C++ ended the game the script gets an error.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct There<P>(pub P);

impl<T: Known> Argument for There<Pointer<T>> {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        Pointer::<T>::fits(l, i)
    }
    unsafe fn get(l: *mut State, i: c_int) -> Self {
        Self(Pointer(object::<T>(l, i)))
    }
}

impl Argument for There<Text> {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        Text::fits(l, i)
    }
    unsafe fn get(l: *mut State, i: c_int) -> Self {
        let text = Text::get(l, i);
        if text.0.is_null() {
            missing(l, b"a text", i);
        }
        Self(text)
    }
}

/// An object that the engine takes over (`adopt`): it keeps what the script has made of it, and Lua does not collect it any more.
#[repr(transparent)]
pub struct Adopted<T>(pub *mut T);

impl<T> Clone for Adopted<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Adopted<T> {}

impl<T: Known> Argument for Adopted<T> {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        let object = registry::of(l).object_at(l, i);
        if object.is_null() || (*object).flags & OWNER == 0 {
            -1
        } else {
            fits::<T>(l, i, Constness::NoConstant)
        }
    }
    unsafe fn get(l: *mut State, i: c_int) -> Self {
        place(l, i).must_stand(l);
        let at = object::<T>(l, i);
        (*(lua().touserdata)(l, i).cast::<Object>()).give_to_engine();
        Self(at)
    }
}

/// An object that the function only reads, or null for nil (`const T&` that nobody may look at)
#[repr(transparent)]
pub struct Maybe<T>(pub *const T);

impl<T> Clone for Maybe<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Maybe<T> {}

impl<T: Known> Argument for Maybe<T> {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        fits::<T>(l, i, Constness::RatherConstant)
    }
    unsafe fn get(l: *mut State, i: c_int) -> Self {
        Self(Pointer::<T>::get(l, i).0)
    }
}

/// Any object, taken for a `T` that is no class at all, such as `float&`
#[derive(Clone, Copy)]
pub struct AnyObject<T>(pub *mut T);

impl<T: Copy> Argument for AnyObject<T> {
    unsafe fn fits(_: *mut State, _: c_int) -> c_int {
        -1
    }
    unsafe fn get(l: *mut State, i: c_int) -> Self {
        Self(place(l, i).at.cast())
    }
}

/// An object of the engine by its place, null for nil (`T*`). It belongs to the engine, and the script does not keep it alive.
#[repr(transparent)]
pub struct Pointer<T>(pub *mut T);

impl<T> Clone for Pointer<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Pointer<T> {}

impl<T: Known> Argument for Pointer<T> {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        if (lua().kind)(l, i) == NIL {
            0
        } else {
            fits::<T>(l, i, Constness::NoConstant)
        }
    }
    unsafe fn get(l: *mut State, i: c_int) -> Self {
        Self(if (lua().kind)(l, i) == NIL { null_mut() } else { object::<T>(l, i) })
    }
}

impl<T: Known> Answer for Pointer<T> {
    unsafe fn give(self, l: *mut State) -> c_int {
        if self.0.is_null() {
            (lua().pushnil)(l);
        } else {
            Object::push(l, self.0.cast(), &*class_of(l, T::type_info()), 0, None);
        }
        1
    }
}

/// A text that goes when Lua has it, or nil
impl Answer for Option<CString> {
    unsafe fn give(self, l: *mut State) -> c_int {
        Text(self.as_ref().map_or(null(), |text| text.as_ptr())).give(l)
    }
}

impl Answer for &CStr {
    unsafe fn give(self, l: *mut State) -> c_int {
        Text(self.as_ptr()).give(l)
    }
}

/// A text of Lua or of the engine, null for nil. As an argument it lives until the function returns.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Text(pub *const c_char);

impl Text {
    /// Null has no letter.
    ///
    /// # Safety
    /// It is null or a text that ends with a zero, for as long as `'a`.
    pub unsafe fn bytes<'a>(self) -> &'a [u8] {
        self.c_str().to_bytes()
    }
    /// # Safety
    /// As for [`Text::bytes`].
    pub unsafe fn c_str<'a>(self) -> &'a CStr {
        if self.0.is_null() { c"" } else { CStr::from_ptr(self.0) }
    }
}

impl Argument for Text {
    unsafe fn fits(l: *mut State, i: c_int) -> c_int {
        if (lua().kind)(l, i) == STRING {
            0
        } else {
            -1
        }
    }
    unsafe fn get(l: *mut State, i: c_int) -> Self {
        // A number becomes a text where there is nothing to choose among
        Self((lua().tolstring)(l, i, null_mut()))
    }
}

/// What a function gives back
pub trait Answer {
    unsafe fn give(self, l: *mut State) -> c_int;
}

/// What a function does that has to ask Lua itself
pub struct With<F>(pub F);

impl<R: Answer, F: FnOnce(*mut State) -> R> Answer for With<F> {
    unsafe fn give(self, l: *mut State) -> c_int {
        self.0(l).give(l)
    }
}

/// It is at the top of the stack already.
pub struct Here;

impl Answer for Here {
    unsafe fn give(self, _: *mut State) -> c_int {
        1
    }
}

/// Nothing comes back
pub struct Nothing;

impl Answer for Nothing {
    unsafe fn give(self, _: *mut State) -> c_int {
        0
    }
}

/// The object itself, so that calls can follow each other
impl Answer for () {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().settop)(l, 1);
        1
    }
}

impl Answer for f32 {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().pushnumber)(l, f64::from(self));
        1
    }
}

impl Answer for f64 {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().pushnumber)(l, self);
        1
    }
}

/// Something went wrong, and the script is told.
impl<T: Answer, E: AsRef<[u8]>> Answer for Result<T, E> {
    unsafe fn give(self, l: *mut State) -> c_int {
        match self {
            Ok(value) => value.give(l),
            Err(why) => {
                lua().push(l, why.as_ref());
                drop(why);
                (lua().error)(l)
            }
        }
    }
}

impl Answer for bool {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().pushboolean)(l, self as c_int);
        1
    }
}

impl Answer for Text {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().pushstring)(l, self.0);
        1
    }
}

impl Answer for &[u8] {
    unsafe fn give(self, l: *mut State) -> c_int {
        lua().push(l, self);
        1
    }
}

impl Answer for Vec<u8> {
    unsafe fn give(self, l: *mut State) -> c_int {
        lua().push(l, &self);
        1
    }
}

impl Answer for String {
    unsafe fn give(self, l: *mut State) -> c_int {
        self.into_bytes().give(l)
    }
}

impl<T: Answer> Answer for Option<T> {
    unsafe fn give(self, l: *mut State) -> c_int {
        match self {
            Some(value) => value.give(l),
            None => Text(null()).give(l),
        }
    }
}

/// One after the other, as with `pure_out_value`
impl<A: Answer, B: Answer> Answer for (A, B) {
    unsafe fn give(self, l: *mut State) -> c_int {
        self.0.give(l) + self.1.give(l)
    }
}

impl<A: Answer, B: Answer, C: Answer> Answer for (A, B, C) {
    unsafe fn give(self, l: *mut State) -> c_int {
        self.0.give(l) + self.1.give(l) + self.2.give(l)
    }
}

/// An object of the engine that scripts may only read (`const T&`)
pub struct Constant<T>(pub *const T);

impl<T: Known> Answer for Constant<T> {
    unsafe fn give(self, l: *mut State) -> c_int {
        Object::push(l, self.0.cast_mut().cast(), &*class_of(l, T::type_info()), CONSTANT, None);
        1
    }
}

/// A new object in Lua's own memory
#[derive(Clone, Copy)]
pub struct New<T>(pub T);

impl<T: Known + Copy> Answer for New<T> {
    unsafe fn give(self, l: *mut State) -> c_int {
        const { assert!(size_of::<T>() <= 96 && align_of::<T>() <= 8) };
        let class = class_of(l, T::type_info());
        xr_rs_bind_push_value(l, &*class, size_of::<T>()).cast::<T>().write(self.0);
        1
    }
}

/// What a field of an object can be: scripts get a copy of it, and what they give replaces it.
pub trait Value: Argument {
    unsafe fn show(self, l: *mut State);
}

macro_rules! numbers {
    ($($t:ty)*) => {$(
        impl Value for $t {
            unsafe fn show(self, l: *mut State) {
                (lua().pushnumber)(l, f64::from(self));
            }
        }
    )*};
}
numbers!(f32 i32 u32 u16);

impl Value for bool {
    unsafe fn show(self, l: *mut State) {
        self.give(l);
    }
}

impl Value for Text {
    unsafe fn show(self, l: *mut State) {
        self.give(l);
    }
}

impl<T: Known> Value for Pointer<T> {
    unsafe fn show(self, l: *mut State) {
        self.give(l);
    }
}

impl<T: Known + Copy> Value for T {
    unsafe fn show(self, l: *mut State) {
        New(self).give(l);
    }
}

/// `BOOL`, which is a number for scripts
pub struct Number(pub bool);

impl Answer for Number {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().pushnumber)(l, f64::from(self.0 as u8));
        1
    }
}

/// Marks functions of objects that Rust only knows the place of: `|at: *mut T, ...|`
pub struct InPlace<A>(PhantomData<A>);

/// The same for functions that do not change the object, so it may be a constant: `|at: *const T, ...|`
pub struct Reads<A>(PhantomData<A>);

/// A function without anything to remember, so that its type is enough to call it. `A` are its arguments.
pub trait Offered<T, A>: Copy + 'static {
    const ARITY: c_int;
    unsafe extern "C-unwind" fn fits(l: *mut State, data: *const c_void) -> c_int;
    unsafe extern "C-unwind" fn call(l: *mut State, data: *const c_void) -> c_int;
}

macro_rules! offered {
    ($($arg:ident $at:literal),*; $arity:literal) => {
        impl<F, T: Known + Copy, R: Answer, $($arg: Argument),*> Offered<T, (R, $($arg,)*)> for F
        where
            F: Fn(&mut T, $($arg),*) -> R + Copy + 'static,
        {
            offered!(@body T, NoConstant, $($arg $at),*; $arity; |this, run| {
                // It is worked on by value: an argument may be the same object
                let mut value = *this;
                let answer = run(&mut value, $($arg),*);
                *this = value;
                answer
            });
        }
        impl<F, T: Known, R: Answer, $($arg: Argument),*> Offered<T, InPlace<(R, $($arg,)*)>> for F
        where
            F: Fn(*mut T, $($arg),*) -> R + Copy + 'static,
        {
            offered!(@body T, NoConstant, $($arg $at),*; $arity; |this, run| { run(this, $($arg),*) });
        }
        impl<F, T: Known, R: Answer, $($arg: Argument),*> Offered<T, Reads<(R, $($arg,)*)>> for F
        where
            F: Fn(*const T, $($arg),*) -> R + Copy + 'static,
        {
            offered!(@body T, Any, $($arg $at),*; $arity; |this, run| { run(this.cast_const(), $($arg),*) });
        }
    };
    (@body $t:ident, $constness:ident, $($arg:ident $at:literal),*; $arity:literal; |$this:ident, $run:ident| $does:block) => {
        const ARITY: c_int = $arity;
        unsafe extern "C-unwind" fn fits(l: *mut State, _: *const c_void) -> c_int {
            let steps = fits::<$t>(l, 1, Constness::$constness);
            if steps < 0 { return -1; }
            $(let more = $arg::fits(l, $at);
            if more < 0 { return -1; }
            let steps = steps + more;)*
            steps
        }
        #[allow(non_snake_case)]
        unsafe extern "C-unwind" fn call(l: *mut State, _: *const c_void) -> c_int {
            const { assert!(size_of::<F>() == 0) };
            let $this = owner::<$t>(l);
            $(let $arg = $arg::get(l, $at);)*
            let $run = core::mem::zeroed::<F>();
            $does.give(l)
        }
    };
}
offered!(; 1);
offered!(A 2; 2);
offered!(A 2, B 3; 3);
offered!(A 2, B 3, C 4; 4);
offered!(A 2, B 3, C 4, D 5; 5);
offered!(A 2, B 3, C 4, D 5, E 6; 6);
offered!(A 2, B 3, C 4, D 5, E 6, G 7; 7);
offered!(A 2, B 3, C 4, D 5, E 6, G 7, H 8; 8);
offered!(A 2, B 3, C 4, D 5, E 6, G 7, H 8, I 9; 9);

pub fn overload<T: Known, A, F: Offered<T, A>>(_: F) -> Overload {
    let callable = |run: OnStack| Callable { run: Some(run), data: [0; 4] };
    Overload {
        arity: F::ARITY,
        is_const: 0,
        fits: callable(F::fits),
        call: callable(F::call),
        // As for everything of C++ that a class of a script cannot replace: "pure virtual function called"
        call_default: Callable { run: None, data: [0; 4] },
    }
}

/// What a class of a script calls that has no function of its own: the same without asking the object once more, which would ask the script.
pub fn or_itself(mut overload: Overload, itself: Overload) -> Overload {
    overload.call_default = itself.call;
    overload
}

/// For functions that only scripts replace: what the engine does itself is all that there is.
pub fn replaceable(overload: Overload) -> Overload {
    or_itself(overload, overload)
}

/// One that a derived class has too, with the same arguments. Both have the same mark, and the derived one takes the place of the other,
/// which it would only stand beside otherwise.
pub fn marked(mark: usize, mut overload: Overload) -> Overload {
    overload.fits.data[3] = mark;
    overload
}

/// A function that belongs to no class. One that gives nothing back says [`Nothing`], as there is no object for `()`.
pub trait Free<A>: Copy + 'static {
    const ARITY: c_int;
    unsafe extern "C-unwind" fn fits(l: *mut State, data: *const c_void) -> c_int;
    unsafe extern "C-unwind" fn call(l: *mut State, data: *const c_void) -> c_int;
}

macro_rules! free {
    ($($arg:ident $at:literal),*; $arity:literal) => {
        impl<F, R: Answer, $($arg: Argument),*> Free<(R, $($arg,)*)> for F
        where
            F: Fn($($arg),*) -> R + Copy + 'static,
        {
            const ARITY: c_int = $arity;
            unsafe extern "C-unwind" fn fits(_l: *mut State, _: *const c_void) -> c_int {
                let steps = 0;
                $(let more = $arg::fits(_l, $at);
                if more < 0 { return -1; }
                let steps = steps + more;)*
                steps
            }
            #[allow(non_snake_case)]
            unsafe extern "C-unwind" fn call(l: *mut State, _: *const c_void) -> c_int {
                const { assert!(size_of::<F>() == 0) };
                $(let $arg = $arg::get(l, $at);)*
                core::mem::zeroed::<F>()($($arg),*).give(l)
            }
        }
    };
}
free!(; 0);
free!(A 1; 1);
free!(A 1, B 2; 2);
free!(A 1, B 2, C 3; 3);
free!(A 1, B 2, C 3, D 4; 4);
free!(A 1, B 2, C 3, D 4, E 5; 5);
free!(A 1, B 2, C 3, D 4, E 5, F6 6; 6);
free!(A 1, B 2, C 3, D 4, E 5, F6 6, G 7; 7);
free!(A 1, B 2, C 3, D 4, E 5, F6 6, G 7, H 8; 8);
free!(A 1, B 2, C 3, D 4, E 5, F6 6, G 7, H 8, I 9, J 10; 10);

pub fn free<A, F: Free<A>>(_: F) -> Overload {
    let callable = |run: OnStack| Callable { run: Some(run), data: [0; 4] };
    Overload {
        arity: F::ARITY,
        is_const: 0,
        fits: callable(F::fits),
        call: callable(F::call),
        call_default: Callable { run: None, data: [0; 4] },
    }
}

/// Adds functions to a module, such as `level`, which is new if C++ has not registered it.
pub unsafe fn offer_in(l: *mut State, module: &CStr, functions: &[(&'static CStr, Overload)]) {
    #[cfg(test)]
    if l.is_null() {
        return roll::functions(module.to_str().unwrap(), functions);
    }
    let lua = lua();
    (lua.pushvalue)(l, GLOBALS);
    if lua.rawget_name(l, module.to_bytes()) != TABLE {
        lua.pop(l, 1);
        lua.push(l, module.to_bytes());
        (lua.createtable)(l, 0, 0);
        (lua.pushvalue)(l, -1);
        (lua.insert)(l, -3);
        (lua.rawset)(l, -4);
    }
    for (name, overload) in functions {
        define(l, name.as_ptr(), overload);
    }
    lua.pop(l, 2);
}

/// Adds functions to what every script sees.
pub unsafe fn offer_to_all(l: *mut State, functions: &[(&'static CStr, Overload)]) {
    #[cfg(test)]
    if l.is_null() {
        return roll::functions("", functions);
    }
    (lua().pushvalue)(l, GLOBALS);
    for (name, overload) in functions {
        define(l, name.as_ptr(), overload);
    }
    lua().pop(l, 1);
}

/// A field that scripts read, and write if it `changes`
pub struct Shown {
    name: &'static CStr,
    get: Field,
    set: Option<Field>,
}

unsafe extern "C-unwind" fn get<V: Value>(l: *mut State, owner: isize, data: *const c_void) -> c_int {
    let object = &*(lua().touserdata)(l, 1).cast::<Object>();
    object.at.byte_offset(owner).byte_add(*data.cast::<usize>()).cast::<V>().read().show(l);
    1
}

unsafe extern "C-unwind" fn set<V: Value>(l: *mut State, owner: isize, data: *const c_void) -> c_int {
    let value = V::get(l, 3);
    let object = &*(lua().touserdata)(l, 1).cast::<Object>();
    object.at.byte_offset(owner).byte_add(*data.cast::<usize>()).cast::<V>().write(value);
    0
}

#[cfg(test)]
impl Shown {
    pub fn name(&self) -> &'static CStr {
        self.name
    }
    pub fn changes(&self) -> bool {
        self.set.is_some()
    }
}

/// See [`fields`]. The last argument only says what the field is.
pub fn shown<T, V: Value>(name: &'static CStr, at: usize, changes: bool, _: fn(&T) -> &V) -> Shown {
    const { assert!(size_of::<V>() <= 64) };
    let data = [at, 0, 0, 0];
    let set = changes.then(|| Field::new(Callable { run: Some(set::<V>), data }));
    Shown { name, get: Field::new(Callable { run: Some(get::<V>), data }), set }
}

/// What reads and writes a [`worked_out`]
type Gets<T, V> = unsafe fn(*mut T) -> V;
type Writes<T, V> = unsafe fn(*mut T, V);

unsafe extern "C-unwind" fn ask<T, V: Value>(l: *mut State, owner: isize, data: *const c_void) -> c_int {
    let object = &*(lua().touserdata)(l, 1).cast::<Object>();
    let get: Gets<T, V> = core::mem::transmute(*data.cast::<usize>());
    get(object.at.byte_offset(owner).cast()).show(l);
    1
}

unsafe extern "C-unwind" fn give<T, V: Value>(l: *mut State, owner: isize, data: *const c_void) -> c_int {
    let value = V::get(l, 3);
    let object = &*(lua().touserdata)(l, 1).cast::<Object>();
    let set: Writes<T, V> = core::mem::transmute(*data.cast::<usize>().add(1));
    set(object.at.byte_offset(owner).cast(), value);
    0
}

/// Something that reads and writes like a field, but is worked out
pub fn worked_out<T: Known, V: Value>(name: &'static CStr, get: Gets<T, V>, set: Writes<T, V>) -> Shown {
    let data = [get as usize, set as usize, 0, 0];
    let field = |run| Field::new(Callable { run: Some(run), data });
    Shown { name, get: field(ask::<T, V>), set: Some(field(give::<T, V>)) }
}

unsafe extern "C-unwind" fn get_by<T, V: Answer, G: Fn(*mut T) -> V>(l: *mut State, owner: isize, _: *const c_void) -> c_int {
    let object = &*(lua().touserdata)(l, 1).cast::<Object>();
    core::mem::zeroed::<G>()(object.at.byte_offset(owner).cast()).give(l)
}

unsafe extern "C-unwind" fn set_by<T, V: Argument, S: Fn(*mut T, V)>(l: *mut State, owner: isize, _: *const c_void) -> c_int {
    let value = V::get(l, 3);
    let object = &*(lua().touserdata)(l, 1).cast::<Object>();
    core::mem::zeroed::<S>()(object.at.byte_offset(owner).cast(), value);
    0
}

/// A field that functions read and write, because it is not in the object itself. They have nothing to remember.
pub fn property<T, V, W, G, S>(name: &'static CStr, _: G, _: S) -> Shown
where
    V: Answer,
    W: Argument,
    G: Fn(*mut T) -> V + Copy + 'static,
    S: Fn(*mut T, W) + Copy + 'static,
{
    const { assert!(size_of::<G>() == 0 && size_of::<S>() == 0) };
    let data = [0; 4];
    Shown {
        name,
        get: Field::new(Callable { run: Some(get_by::<T, V, G>), data }),
        set: Some(Field::new(Callable { run: Some(set_by::<T, W, S>), data })),
    }
}

/// The same for one that scripts only read
pub fn only_read<T, V, G>(name: &'static CStr, _: G) -> Shown
where
    V: Answer,
    G: Fn(*mut T) -> V + Copy + 'static,
{
    const { assert!(size_of::<G>() == 0) };
    Shown { name, get: Field::new(Callable { run: Some(get_by::<T, V, G>), data: [0; 4] }), set: None }
}

/// `fields!(Hit; c"power" => power; c"bullet_id" => bullet)`: what scripts call the fields of a `repr(C)` type. They can only read
/// those behind the second `;`.
macro_rules! fields {
    ($t:ty; $($name:literal => $field:ident),* $(,)? $(; $($name_read:literal => $read:ident),* $(,)?)?) => {
        vec![
            $($crate::scripts::bind::offer::shown::<$t, _>($name, core::mem::offset_of!($t, $field), true, |it| &it.$field),)*
            $($($crate::scripts::bind::offer::shown::<$t, _>($name_read, core::mem::offset_of!($t, $read), false, |it| &it.$read),)*)?
        ]
    };
}
pub(crate) use fields;

/// Fields of a structure that stands so many bytes into the objects of a class
pub fn at_place(place: usize, mut fields: Vec<Shown>) -> Vec<Shown> {
    for field in &mut fields {
        field.get.data_mut()[0] += place;
        if let Some(set) = &mut field.set {
            set.data_mut()[0] += place;
        }
    }
    fields
}

/// Adds fields to a class that C++ has registered, before others are derived from it.
pub unsafe fn offer_fields<T: Known>(l: *mut State, fields: Vec<Shown>) {
    #[cfg(test)]
    if l.is_null() {
        return roll::fields_of::<T>(&fields);
    }
    let class = class_of(l, T::type_info());
    if class.is_null() {
        return;
    }
    for Shown { name, get, set } in fields {
        let name = registry::of(l).name(l, name.as_ptr());
        (*class).getters.set(name, get);
        if let Some(set) = set {
            (*class).setters.set(name, set);
        }
    }
}

/// Adds functions to a class that C++ has registered, behind those of the same name that it has already.
pub unsafe fn offer<T: Known>(l: *mut State, functions: Vec<(&'static CStr, Vec<Overload>)>) {
    #[cfg(test)]
    if l.is_null() {
        return roll::methods_of::<T>(&functions);
    }
    let class = class_of(l, T::type_info());
    if !class.is_null() {
        for (name, overloads) in functions {
            (*class).offer(l, name, overloads);
        }
    }
}

impl Class {
    unsafe fn offer(&mut self, l: *mut State, name: &'static CStr, overloads: Vec<Overload>) {
        let lua = lua();
        if let Some(there) = self.methods.iter_mut().find(|f| CStr::from_ptr(f.name) == name) {
            overloads.iter().for_each(|overload| there.add(overload));
            return;
        }
        let function = Box::new(Function { name: name.as_ptr(), overloads });
        for (table, call) in [(self.members, method as crate::scripts::lua::CFunction), (self.statics, method_default)] {
            lua.kept(l, table);
            (lua.pushstring)(l, name.as_ptr());
            (lua.pushlightuserdata)(l, (&raw const *function).cast_mut().cast());
            (lua.pushcclosure)(l, call, 1);
            (lua.rawset)(l, -3);
            lua.pop(l, 1);
        }
        self.compares(name);
        self.methods.push(function);
    }
}

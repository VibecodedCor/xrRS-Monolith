//! The table of functions: the names and the order of arguments and results are those of the
//! `OP(...)` lines in `ops_*.cpp`.

pub use xr_rs; // keeps the C interface of xr_rs in this library

mod matrix;
mod number;
mod shape;
mod vector;

use xr_rs::math::*;

/// The numbers of one case. Reading a value takes the next ones.
pub struct In(*const u32);

macro_rules! read {
    ($($name:ident: $t:ty;)*) => {$(
        pub fn $name(&mut self) -> $t { self.get() }
    )*};
}
impl In {
    fn get<T: Copy>(&mut self) -> T {
        assert!(size_of::<T>() % 4 == 0 && align_of::<T>() == 4);
        // SAFETY: C++ gives enough numbers for all arguments, and the types here are plain numbers.
        unsafe {
            let t = (self.0 as *const T).read();
            self.0 = self.0.add(size_of::<T>() / 4);
            t
        }
    }
    read! {
        f: f32; int: i32; u: u32; v: Vec3; v2: Vec2; v4: Vec4; iv: IVec2; m: Matrix; m3: Matrix33; q: Quat; b: Box3; b2: Box2;
        p: Plane; p2: Plane2; s: Sphere; o: Obb; y: Cylinder; r: Rect; ir: IRect; c: Color;
    }
}

/// Same layout in C++.
#[repr(C)]
pub struct Out {
    count: u32,
    word: [u32; 512],
    is_float: [bool; 512],
}

impl Out {
    fn word(&mut self, w: u32, is_float: bool) {
        let at = self.count as usize;
        if at < self.word.len() {
            self.word[at] = w;
            self.is_float[at] = is_float;
        }
        self.count += 1;
    }
    pub fn put(&mut self, x: impl Put) {
        x.put(self);
    }
}

pub trait Put {
    fn put(self, o: &mut Out);
}
impl Put for f32 {
    fn put(self, o: &mut Out) {
        o.word(self.to_bits(), true);
    }
}
impl Put for i32 {
    fn put(self, o: &mut Out) {
        o.word(self as u32, false);
    }
}
impl Put for u32 {
    fn put(self, o: &mut Out) {
        o.word(self, false);
    }
}
impl Put for bool {
    fn put(self, o: &mut Out) {
        o.word(self as u32, false);
    }
}
impl Put for Pick {
    fn put(self, o: &mut Out) {
        o.word(self as u32, false);
    }
}
/// Whether there is a result, and the result.
impl<T: Put> Put for Option<T> {
    fn put(self, o: &mut Out) {
        self.is_some().put(o);
        if let Some(x) = self {
            x.put(o);
        }
    }
}
impl<T: Put, const N: usize> Put for [T; N] {
    fn put(self, o: &mut Out) {
        self.into_iter().for_each(|x| x.put(o));
    }
}
macro_rules! fields {
    ($($t:ty: $($f:ident)*;)*) => {$(
        impl Put for $t {
            fn put(self, o: &mut Out) { $(self.$f.put(o);)* }
        }
    )*};
}
fields! {
    Vec2: x y; IVec2: x y; Vec3: x y z; Vec4: x y z w; Quat: x y z w; Matrix33: i j k; Matrix: i iw j jw k kw c cw;
    Box3: min max; Box2: min max; Plane: n d; Plane2: n d; Sphere: p r; Obb: rotate translate halfsize;
    Rect: x1 y1 x2 y2; IRect: x1 y1 x2 y2; Color: r g b a;
}
macro_rules! tuples {
    ($(($($t:ident)*))*) => {$(
        impl<$($t: Put),*> Put for ($($t,)*) {
            #[allow(non_snake_case)]
            fn put(self, o: &mut Out) { let ($($t,)*) = self; $($t.put(o);)* }
        }
    )*};
}
tuples! { (A B) (A B C) (A B C D) (A B C D E) (A B C D E F) (A B C D E F G) (A B C D E F G H) }

pub type Op = (&'static str, fn(&mut In, &mut Out));

fn op(i: u32) -> Option<&'static Op> {
    [number::OPS, vector::OPS, matrix::OPS, shape::OPS].into_iter().flatten().nth(i as usize)
}

#[no_mangle]
pub extern "C" fn rig_count() -> u32 {
    (0..).find(|&i| op(i).is_none()).unwrap()
}
/// # Safety
/// `length` is the address of a number.
#[no_mangle]
pub unsafe extern "C" fn rig_name(i: u32, length: *mut u32) -> *const u8 {
    let name = op(i).unwrap().0;
    *length = name.len() as u32;
    name.as_ptr()
}
/// # Safety
/// `input` has all the numbers the function takes.
#[no_mangle]
pub unsafe extern "C" fn rig_run(i: u32, input: *const u32, out: *mut Out) {
    op(i).unwrap().1(&mut In(input), &mut *out);
}

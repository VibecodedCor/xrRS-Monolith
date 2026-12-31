//! Lines, boxes, balls and cylinders that scripts draw into the world to see what they do (module `debug_render`). Those with a name stay
//! until they are taken away or the level ends, those without are drawn once. All of it is Rust's; the engine gives the lines to the
//! graphics.

use super::bind::offer::{free, known, offer_in, overload, shown, Choice, Nothing, Out, Pointer, Shown, Text};
use super::bind::whole::Whole;
use super::lua::State;
use super::owners::Try;
use super::surroundings::level;
use crate::debug_shapes;
use crate::math::{Color, Matrix, Vec3};
use core::ffi::{c_int, c_void, CStr};
use core::mem::offset_of;
use core::ptr::null_mut;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(i32)]
enum Kind {
    Line,
    Ball,
    Box,
    Cylinder,
}

/// One of them. A kind only uses some of the numbers.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Shape {
    color: Color,
    hud: bool,
    visible: bool,
    kind: Kind,
    matrix: Matrix,
    size: Vec3,
    length: f32,
    radius: f32,
    from: Vec3,
    to: Vec3,
}

macro_rules! kinds {
    ($($name:ident)*) => {
        $(/// What scripts call it by its kind
        #[repr(transparent)]
        pub struct $name(Shape);)*
        known!(Shape $($name)*);
    };
}
kinds!(Ball Block Cylinder Line);

impl Shape {
    fn new(kind: Kind) -> Shape {
        Shape {
            color: Color::new(1.0, 0.0, 0.0, 1.0),
            hud: false,
            visible: true,
            kind,
            matrix: Matrix::IDENTITY,
            size: Vec3::new(1.0, 1.0, 1.0),
            length: 1.0,
            radius: 1.0,
            from: Vec3::ZERO,
            to: Vec3::ZERO,
        }
    }
}

/// Everything there is to draw
struct Markers {
    /// Scripts hold the places of these until they are taken away.
    named: BTreeMap<CString, Box<Shape>>,
    once: Vec<Shape>,
    /// Only scripts use them.
    flags: u32,
}
static ALL: Mutex<Markers> = Mutex::new(Markers { named: BTreeMap::new(), once: Vec::new(), flags: 0 });

fn all() -> MutexGuard<'static, Markers> {
    ALL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// They belong to a level.
fn on_level() -> Try<MutexGuard<'static, Markers>> {
    level().map(|()| all())
}

fn number(id: u32) -> CString {
    CString::new(id.to_string()).expect("digits")
}

unsafe fn name(text: Text) -> CString {
    if text.0.is_null() {
        CString::default()
    } else {
        CStr::from_ptr(text.0).to_owned()
    }
}

/// One with this name is gone then.
unsafe fn add(name: CString, Choice(kind): Choice) -> Try<Pointer<Shape>> {
    let kind = [Kind::Line, Kind::Ball, Kind::Box, Kind::Cylinder].into_iter().find(|it| *it as i32 == kind);
    let mut shape = Box::new(Shape::new(kind.ok_or("Wrong debug object type used!")?));
    let place = &raw mut *shape;
    on_level()?.named.insert(name, shape);
    Ok(Pointer(place))
}

unsafe fn remove(name: CString) -> Try<Nothing> {
    on_level()?.named.remove(&name);
    Ok(Nothing)
}

unsafe fn get(name: CString) -> Try<Pointer<Shape>> {
    Ok(Pointer(on_level()?.named.get_mut(&name).map_or(null_mut(), |shape| &raw mut **shape)))
}

unsafe fn once(kind: Kind, color: Color, hud: bool, set: impl FnOnce(&mut Shape)) -> Try<Nothing> {
    let mut shape = Shape { color, hud, ..Shape::new(kind) };
    set(&mut shape);
    on_level()?.once.push(shape);
    Ok(Nothing)
}

fn draw(shape: &Shape) {
    let (color, hud) = (shape.color.to_u32(), shape.hud);
    match shape.kind {
        Kind::Line => debug_shapes::line(shape.from, shape.to, color, hud),
        Kind::Ball => debug_shapes::ball(&shape.matrix, color, hud),
        Kind::Box => debug_shapes::cube(&shape.matrix, shape.size, color, hud),
        Kind::Cylinder => debug_shapes::cylinder(&shape.matrix, shape.length, shape.radius, color, hud),
    }
}

/// Draws everything. False if there was nothing to see
///
/// Scripts do not run meanwhile, as they change these.
pub fn draw_all() -> bool {
    let mut all = all();
    let once = core::mem::take(&mut all.once);
    let mut seen = 0;
    for shape in all.named.values().map(|shape| &**shape).filter(|shape| shape.visible).chain(&once) {
        draw(shape);
        seen += 1;
    }
    seen != 0
}

/// The level begins or ends.
#[no_mangle]
pub extern "C" fn xr_rs_script_markers_forget() {
    let mut all = all();
    all.named.clear();
    all.once.clear();
}

unsafe extern "C-unwind" fn stays(_: *mut c_void) {}

/// The shape as one of its kind, or nil
fn cast<T>(it: *mut Shape, kind: Kind) -> Pointer<T> {
    Pointer(if unsafe { (*it).kind } == kind { it.cast() } else { null_mut() })
}

/// # Safety
/// Lua is there.
pub(super) unsafe fn offer(l: *mut State) {
    let kinds: [(&CStr, c_int); 4] =
        [(c"line", Kind::Line as i32), (c"sphere", Kind::Ball as i32), (c"box", Kind::Box as i32), (c"cylinder", Kind::Cylinder as i32)];
    Whole::<Shape>::new(c"DBG_ScriptObject")
        .destroyed_by(stays)
        .constants(&kinds)
        .functions(vec![
            (c"cast_dbg_sphere", vec![overload(|it: *mut Shape| cast::<Ball>(it, Kind::Ball))]),
            (c"cast_dbg_box", vec![overload(|it: *mut Shape| cast::<Block>(it, Kind::Box))]),
            (c"cast_dbg_cylinder", vec![overload(|it: *mut Shape| cast::<Cylinder>(it, Kind::Cylinder))]),
            (c"cast_dbg_line", vec![overload(|it: *mut Shape| cast::<Line>(it, Kind::Line))]),
        ])
        .fields(super::bind::offer::fields!(Shape; c"color" => color, c"hud" => hud, c"visible" => visible))
        .register(l, None);
    fn matrix<T>(of: fn(&T) -> &Matrix) -> Shown {
        shown(c"matrix", offset_of!(Shape, matrix), true, of)
    }
    Whole::<Ball>::new(c"DBG_ScriptSphere")
        .derived_from::<Shape>(0)
        .destroyed_by(stays)
        .fields(vec![matrix(|it: &Ball| &it.0.matrix)])
        .register(l, None);
    Whole::<Block>::new(c"DBG_ScriptBox")
        .derived_from::<Shape>(0)
        .destroyed_by(stays)
        .fields(vec![matrix(|it: &Block| &it.0.matrix), shown(c"size", offset_of!(Shape, size), true, |it: &Block| &it.0.size)])
        .register(l, None);
    Whole::<Cylinder>::new(c"DBG_ScriptCylinder")
        .derived_from::<Shape>(0)
        .destroyed_by(stays)
        .fields(vec![
            matrix(|it: &Cylinder| &it.0.matrix),
            shown(c"length", offset_of!(Shape, length), true, |it: &Cylinder| &it.0.length),
            shown(c"radius", offset_of!(Shape, radius), true, |it: &Cylinder| &it.0.radius),
        ])
        .register(l, None);
    Whole::<Line>::new(c"DBG_ScriptLine")
        .derived_from::<Shape>(0)
        .destroyed_by(stays)
        .fields(vec![
            shown(c"point_a", offset_of!(Shape, from), true, |it: &Line| &it.0.from),
            shown(c"point_b", offset_of!(Shape, to), true, |it: &Line| &it.0.to),
        ])
        .register(l, None);
    offer_in(
        l,
        c"debug_render",
        &[
            (c"add_object", free(|id: u32, kind: Choice| unsafe { add(number(id), kind) })),
            (c"add_object", free(|id: Text, kind: Choice| unsafe { add(name(id), kind) })),
            (c"remove_object", free(|id: u32| unsafe { remove(number(id)) })),
            (c"remove_object", free(|id: Text| unsafe { remove(name(id)) })),
            (c"get_object", free(|id: u32| unsafe { get(number(id)) })),
            (c"get_object", free(|id: Text| unsafe { get(name(id)) })),
            (c"get_flags", free(|| f64::from(all().flags))),
            (
                c"set_flags",
                free(|flags: u32| {
                    all().flags = flags;
                    Nothing
                }),
            ),
            (
                c"draw_line",
                free(|from: Out<Vec3>, to: Out<Vec3>, color: Out<Color>, hud: bool| unsafe {
                    once(Kind::Line, *color.0, hud, |shape| (shape.from, shape.to) = (*from.0, *to.0))
                }),
            ),
            (
                c"draw_box",
                free(|at: Out<Matrix>, size: Out<Vec3>, color: Out<Color>, hud: bool| unsafe {
                    once(Kind::Box, *color.0, hud, |shape| (shape.matrix, shape.size) = (*at.0, *size.0))
                }),
            ),
            (
                c"draw_sphere",
                free(|at: Out<Matrix>, color: Out<Color>, hud: bool| unsafe { once(Kind::Ball, *color.0, hud, |shape| shape.matrix = *at.0) }),
            ),
            (
                c"draw_cylinder",
                free(|at: Out<Matrix>, length: f32, radius: f32, color: Out<Color>, hud: bool| unsafe {
                    once(Kind::Cylinder, *color.0, hud, |shape| (shape.matrix, shape.length, shape.radius) = (*at.0, length, radius))
                }),
            ),
        ],
    );
}

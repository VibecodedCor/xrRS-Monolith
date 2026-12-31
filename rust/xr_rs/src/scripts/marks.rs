//! Marks that scripts put on walls and bodies (`ScriptWallmarksManager`), and colors that change with time (`color_animator`). Before:
//! `script_wallmarks_manager.cpp`, `script_wallmarks_script.cpp` and `script_lanim.cpp`.

use super::bind::offer::{free, known, offer_to_all, overload, ByValue, New, Nothing, Pointer, Text};
use super::bind::whole::Whole;
use super::lua::State;
use super::objects::object;
use super::records::GameObject;
use crate::cdb::Tri;
use crate::configs::log as say;
use crate::engine_core::{configs::settings, program::random};
use crate::graphics::kept_shaders::{xr_rs_mark_any, xr_rs_marks_add, xr_rs_marks_free, Marks as Pictures};
use crate::graphics::model::Visual;
use crate::graphics::painter::xr_rs_painter_drop_shader as drop_picture;
use crate::graphics::shaders::Shader;
use crate::graphics::skeleton::body::Body;
use crate::math::Matrix;
use crate::object::Object;
use crate::{area, crash, materials};
use crate::core_code::text::items;
use crate::light_anim::{xr_rs_lanim_color, xr_rs_lanim_length, xr_rs_lanims_find, Animation};
use crate::math::{scalar::i_floor, Color, Vec3};
use core::ffi::CStr;
use std::sync::Mutex;

known!(Marks = "ScriptWallmarksManager@", Colors = "lanim_wrapper@");

/// `flSuppressWallmarks` of a material
const NO_MARKS: u32 = 1 << 11;

struct Ray {
    start: Vec3,
    way: Vec3,
    range: f32,
}

struct Mark {
    size: f32,
    /// Seconds
    life: f32,
    rotation: f32,
}

// ---- marks ----

/// `ScriptWallmarksManager`. All of them share what they have loaded.
pub struct Marks;

/// The pictures of a section of the configs, by its name
struct Loaded(Vec<(Box<CStr>, Pictures)>);
// SAFETY: scripts run one after the other.
unsafe impl Send for Loaded {}
static LOADED: Mutex<Loaded> = Mutex::new(Loaded(Vec::new()));

/// One of those that belong to the section, any of them. It is counted for whoever gets it.
unsafe fn picture_of(section: Text) -> *mut Shader {
    let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    let name = section.bytes();
    let known = loaded.0.iter().position(|(known, _)| known.to_bytes() == name);
    let at = known.unwrap_or_else(|| {
        let Some(list) = settings().section(name).and_then(|section| section.line(b"wallmarks")) else {
            crash::fatal([b"[ScriptWallmarksManager] Can't find 'wallmarks' in section '", name, b"'"].concat());
        };
        let mut pictures = Pictures::default();
        for mut picture in items(list.second.c_str().unwrap_or_default(), b',') {
            picture.push(0);
            xr_rs_marks_add(&mut pictures, picture.as_ptr().cast());
        }
        loaded.0.push((CStr::from_ptr(section.0).into(), pictures));
        loaded.0.len() - 1
    });
    let pictures = &loaded.0[at].1;
    xr_rs_mark_any(pictures.as_ptr(), pictures.len() as u32)
}

unsafe fn is_somebody(who: Pointer<GameObject>) -> Option<Object> {
    let who = object(who.0).ok()?;
    Object::new(who.cast())
}

#[cfg_attr(not(windows), allow(unused_variables))]
unsafe fn shown_on_wall(picture: *mut Shader, at: &Vec3, wall: &Tri, mark: &Mark) {
    #[cfg(windows)]
    crate::graphics::game::level::xr_rs_mark_wall(picture, at, mark.size, wall, mark.life, &mark.rotation);
}

/// `place` is where the body is, which the mark looks at as long as it is there.
#[cfg_attr(not(windows), allow(unused_variables))]
unsafe fn shown_on_body(picture: *mut Shader, place: *const Matrix, body: &Body, ray: &Ray, mark: &Mark) {
    #[cfg(windows)]
    crate::graphics::game::level::xr_rs_mark_model(picture, place, body, &ray.start, &ray.way, mark.size, mark.life);
}

/// On the wall that the ray hits, if that takes marks
unsafe fn put(ray: Ray, ignored: Pointer<GameObject>, section: Text, mark: Mark) -> Nothing {
    let ignored = is_somebody(ignored).map(Object::address);
    let Some(hit) = area::pick(ray.start, ray.way, ray.range, area::target::OBJECT | area::target::STATIC, ignored.as_slice()).filter(|hit| hit.object.is_null()) else { return Nothing };
    let Some(wall) = area::level().and_then(|level| level.tris().get(hit.element as usize)) else { return Nothing };
    if materials::at(wall.material()).is_some_and(|material| material.numbers().flags & NO_MARKS == 0) {
        let at = ray.start.mad(ray.way, hit.range);
        let picture = picture_of(section);
        shown_on_wall(picture, &at, wall, &mark);
        drop_picture(picture);
    }
    Nothing
}

unsafe fn put_on(body: Pointer<GameObject>, section: Text, ray: Ray, mark: Mark) -> Nothing {
    let Some(body) = is_somebody(body) else {
        say(b"[ScriptWallmarksManager] object is null!");
        return Nothing;
    };
    let picture = picture_of(section);
    if let Some(bones) = body.visual().cast::<Visual>().as_ref().and_then(|look| look.body()) {
        shown_on_body(picture, &raw const (*body.form()).place, bones, &ray, &mark);
    }
    drop_picture(picture);
    Nothing
}

/// Before the screen goes: the pictures belong to it.
pub(crate) unsafe fn forget_all() {
    let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    for (_, mut pictures) in loaded.0.drain(..) {
        xr_rs_marks_free(&mut pictures);
    }
}

fn any_turn() -> f32 {
    random().rand_f_range(-20.0, 20.0)
}

type M = *mut Marks;
type V = ByValue<Vec3>;
type G = Pointer<GameObject>;

// ---- colors ----

/// `color_animator`
pub struct Colors(*const Animation);

impl Colors {
    unsafe fn named(name: Text) -> Self {
        let found = xr_rs_lanims_find(name.0);
        if found.is_null() {
            crash::fatal([b"Can't find color anim: '", name.bytes(), b"'"].concat());
        }
        Self(found)
    }

    unsafe fn at(&self, seconds: f32) -> Color {
        Color::from_u32(xr_rs_lanim_color(&*self.0, seconds, 0, &mut 0))
    }

    unsafe fn milliseconds(&self) -> f64 {
        f64::from(i_floor(xr_rs_lanim_length(&*self.0) * 1000.0) as u32)
    }
}

/// # Safety
/// `l` is a state of Lua.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_marks(l: *mut State) {
    Whole::<Marks>::new(c"ScriptWallmarksManager")
        .made_by(|| Marks)
        .functions(vec![
            (c"place", vec![
                overload(|_: M, ByValue(way): V, ByValue(start): V, range: f32, size: f32, section: Text, ignored: G, life: f32| {
                    let rotation = any_turn();
                    put(Ray { start, way, range }, ignored, section, Mark { size, life, rotation })
                }),
                overload(|_: M, ByValue(way): V, ByValue(start): V, range: f32, size: f32, section: Text, ignored: G, life: f32, any: bool| {
                    let rotation = if any { any_turn() } else { 0.0 };
                    put(Ray { start, way, range }, ignored, section, Mark { size, life, rotation })
                }),
                overload(|_: M, ByValue(way): V, ByValue(start): V, range: f32, size: f32, section: Text, ignored: G, life: f32, rotation: f32| {
                    put(Ray { start, way, range }, ignored, section, Mark { size, life, rotation })
                }),
            ]),
            (c"place_skeleton", vec![overload(|_: M, body: G, section: Text, ByValue(start): V, ByValue(way): V, size: f32, life: f32| {
                put_on(body, section, Ray { start, way, range: 0.0 }, Mark { size, life, rotation: 0.0 })
            })]),
        ])
        .register(l, None);
    static ONLY: Marks = Marks;
    offer_to_all(l, &[(c"wallmarks_manager", free(|| Pointer((&raw const ONLY).cast_mut())))]);

    Whole::<Colors>::new(c"color_animator")
        .made_by(|name: Text| Colors::named(name))
        .functions(vec![
            (c"load", vec![overload(|colors: *mut Colors, name: Text| {
                *colors = Colors::named(name);
                Nothing
            })]),
            (c"calculate", vec![overload(|colors: *const Colors, seconds: f32| New((*colors).at(seconds)))]),
            (c"length", vec![overload(|colors: *const Colors| (*colors).milliseconds())]),
        ])
        .register(l, None);
}

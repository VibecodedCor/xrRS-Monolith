//! What is drawn of a level, with its lamps, rooms and marks, and the lamps of the game.

use crate::object as known;
use super::face::{self, form};
use super::scenes::of_lamp;
use super::screen::Shared;
use super::{beside, Face};
use crate::loading_screen;
use crate::area::{self, RayCache};
use crate::cdb::{LevelModel, Tri};
use crate::core_code::stream::Reader;
use crate::crash;
use crate::engine_core::streams::GameReader;
use crate::engine_core::{memory, program::random, say::say};
use crate::engine_device::{data, has_level};
use crate::graphics::hom::{self, xr_rs_hom_load_level};
use crate::graphics::lamp::game::{
    xr_rs_lamp_activate, xr_rs_lamp_free, xr_rs_lamp_leave, xr_rs_lamp_move, xr_rs_lamp_new, xr_rs_lamp_range, xr_rs_lamp_shadow,
};
use crate::graphics::lamp::level::xr_rs_lamps_load;
use crate::graphics::lamp::{self, Lamp, Owner as Light};
use crate::graphics::level_load::{self, xr_rs_drawn_level_load, xr_rs_drawn_level_unload, Step};
use crate::graphics::light_track::{self, xr_rs_track_host};
use crate::graphics::model::{ffi::xr_rs_level_model, Visual};
use crate::graphics::renderer::marks;
use crate::graphics::scene::xr_rs_scene_free;
use crate::graphics::sector::{self, xr_rs_rooms_load, xr_rs_sector_at_camera};
use crate::graphics::library::xr_rs_shader_get;
use crate::graphics::kept_shaders::xr_rs_mark_any;
use crate::graphics::painter::xr_rs_painter_drop_shader;
use crate::graphics::shaders::Shader;
use crate::graphics::skeleton::body::Body;
use crate::graphics::skin::{xr_rs_skin_mark, New};
use crate::graphics::wallmark::{xr_rs_wm_add, Shot};
use crate::interface::main_menu::xr_rs_main_menu_is_active;
use crate::level_space::xr_rs_level_solid;
use crate::math::{Box3, Matrix, Vec3};
use crate::stats;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::AtomicU32;
use std::sync::OnceLock;

// ---- lamps ----

unsafe fn new_light() -> *mut Light {
    let map = Box::into_raw(of_lamp());
    let light = memory::new(Light { count: AtomicU32::new(0), own: null_mut(), map });
    (*light).own = xr_rs_lamp_new(light.cast(), map, lamps());
    light
}
/// `light_create` for Rust. Whoever has it ends it with [`xr_rs_lamp_leave`].
pub(crate) unsafe fn new_lamp() -> *mut Lamp {
    let lamp = make();
    (*lamp).shadow = true; // for one with a cone; one that shines everywhere needs `xr_rs_lamp_shadow`
    lamp
}
unsafe extern "C-unwind" fn make() -> *mut Lamp {
    (*new_light()).own
}
unsafe extern "C-unwind" fn free(light: *mut c_void) {
    end(light.cast());
    memory::free(light.cast());
}
unsafe fn end(light: *mut Light) {
    xr_rs_lamp_free((*light).own);
    let map = Box::from_raw((*light).map);
    xr_rs_scene_free(map.own);
}
unsafe extern "C-unwind" fn stands(thing: *mut c_void) -> bool {
    known::Object::new(thing).is_some_and(|object| !object.goes())
}
unsafe extern "C-unwind" fn solid() -> *const LevelModel {
    xr_rs_level_solid()
}
fn lamps() -> &'static lamp::Host {
    static ALL: OnceLock<Shared<lamp::Host>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let (d, places) = (data(), face::the());
        // SAFETY: only addresses
        unsafe {
            Shared(lamp::Host {
                numbers: &raw const (*d).numbers,
                frame: &raw const (*d).frame,
                from_view: places.from_view,
                from_project: places.from_project,
                make,
                free,
                stands,
                level: solid,
            })
        }
    });
    &all.0
}

/// The light at the camera while nobody sees the pictures yet
pub(crate) unsafe fn first_light(on: bool) {
    static IT: super::Stays<*mut Light> = super::Stays::new(null_mut());
    let it = IT.at();
    if on {
        *it = new_light();
        let lamp = (**it).own;
        (*lamp).shadow = true;
        xr_rs_lamp_shadow(lamp, false);
        xr_rs_lamp_move(lamp, &(*data()).numbers.position, 0.001);
        (*lamp).color = Vec3::splat(255.0);
        xr_rs_lamp_range(lamp, 5.0);
        xr_rs_lamp_activate(lamp, true);
    } else if !(*it).is_null() {
        xr_rs_lamp_leave((**it).own);
        *it = null_mut();
    }
}

// ---- how brightly things are lit ----

unsafe extern "C-unwind" fn weather(to: &mut light_track::Weather) {
    let game = face::now();
    if let Some(look) = game.as_ref().and_then(|game| game.weather.as_ref()).and_then(|e| e.look()) {
        let sky = look.hemi_color;
        *to = light_track::Weather { ambient: look.ambient, hemi: Vec3::new(sky.x, sky.y, sky.z), sun: look.sun_color };
    }
}
unsafe extern "C-unwind" fn look(thing: *mut c_void, to: &mut light_track::Object) -> bool {
    let form = &*form(thing);
    let Some(model) = form.visual.cast::<Visual>().as_ref() else { return false };
    let ball = model.sphere();
    *to = light_track::Object {
        position: form.place.transform_tiny(ball.p),
        radius: ball.r,
        shadows: crate::drawn::has_shadows(thing).into(),
        object: face::object(thing).map_or(core::ptr::null(), |object| object.address().cast_const()),
    };
    true
}
unsafe extern "C-unwind" fn ray(from: &Vec3, dir: &Vec3, range: f32, cache: &mut RayCache, ignore: *const c_void) -> i32 {
    /// `collide::rqtBoth`
    const BOTH: u32 = 3;
    area::test(*from, *dir, range, BOTH, Some(cache), ignore.cast_mut())
}
/// With the renderer
pub(super) unsafe fn begin() {
    static ALL: OnceLock<Shared<light_track::Host>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let d = data();
        Shared(light_track::Host { random: random(), frame: &raw const (*d).frame, dt: &raw const (*d).time.delta, weather, level: solid, look, ray })
    });
    xr_rs_track_host(&all.0);
}

// ---- the level ----

const PORTALS: u32 = 4;
const LIGHTS: u32 = 6;
const SECTORS: u32 = 8;

static FILE: super::Stays<(*const u8, usize)> = super::Stays::new((core::ptr::null(), 0));
/// While a level is loaded
unsafe fn file<'a>() -> Reader<'a> {
    let (at, size) = *FILE.at();
    Reader::new(core::slice::from_raw_parts(at, size)).unwrap_or_else(|_| crash::fatal("The file of the level is damaged"))
}
/// A part of the file, which is packed or not
unsafe fn with_part<R>(id: u32, work: impl FnOnce(&[u8]) -> R) -> R {
    match file().open_chunk(id) {
        Ok(Some(part)) => work(part.data()),
        // it is there and empty, as the portals of a level without them
        Ok(None) if file().find_chunk(id).is_some() => work(&[]),
        _ => crash::fatal(format!("Could not load the level. Its file has no part {id}.")),
    }
}
unsafe extern "C-unwind" fn step(what: Step) {
    match what {
        Step::Begin => loading_screen::begin(),
        Step::Title => crate::persistent::show_loading(),
        Step::End => loading_screen::end(),
        Step::Rooms => with_part(PORTALS, |portals| {
            with_part(SECTORS, |sectors| {
                let host = sector::Host { geometry, level: solid, camera: &raw const (*data()).numbers.position, entered };
                let wrong = xr_rs_rooms_load(&host, portals.as_ptr(), portals.len() as u32, sectors.as_ptr(), sectors.len() as u32);
                if !wrong.is_null() {
                    crash::fatal(CStr::from_ptr(wrong).to_bytes());
                }
            })
        }),
        Step::Occluders => xr_rs_hom_load_level(occluders()),
        Step::Lights => with_part(LIGHTS, |all| {
            if !xr_rs_lamps_load(lamps(), all.as_ptr(), all.len() as u32) {
                crash::fatal("Where is sun?");
            }
        }),
    }
}
unsafe extern "C-unwind" fn shader(name: *const c_char, textures: *const c_char) -> *mut Shader {
    xr_rs_shader_get(name, textures)
}
unsafe extern "C-unwind" fn geometry(number: u32, bounds: &mut Box3) -> *const c_void {
    let model = xr_rs_level_model(number);
    if let Some(model) = model.as_ref() {
        *bounds = model.bounds().0;
    }
    model.cast()
}
unsafe extern "C-unwind" fn entered(room: u32) {
    crate::game_around::entered(room);
}
unsafe extern "C-unwind" fn has_menu() -> bool {
    xr_rs_main_menu_is_active()
}
unsafe extern "C-unwind" fn timed(part: unsafe extern "C-unwind" fn(*mut c_void), with: *mut c_void) {
    let timing = stats::begin(|all| &mut all.occlusion);
    part(with);
    timing.end();
}
unsafe extern "C-unwind" fn draw_beside(on: bool) {
    beside::beside(on, hom::xr_rs_hom_draw_frame);
}
unsafe extern "C-unwind" fn tell(text: *const c_char) {
    say(CStr::from_ptr(text).to_bytes());
}
fn occluders() -> &'static hom::Host {
    static ALL: OnceLock<Shared<hom::Host>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let d = data();
        // SAFETY: only addresses
        unsafe {
            Shared(hom::Host { random: random(), numbers: &raw const (*d).numbers, frame: &raw const (*d).frame, menu: has_menu, timed, beside: draw_beside, say: tell })
        }
    });
    &all.0
}

// ---- marks on walls ----

/// How a mark is turned, by chance
fn any_way_round() -> f32 {
    random().rand_f_range(-20.0, 20.0)
}
/// The room that a place is in
unsafe extern "C" fn room_at(p: &Vec3) -> u32 {
    xr_rs_sector_at_camera(p).as_ref().map_or(u32::MAX, |room| room.number())
}
unsafe fn mark_wall(picture: *mut Shader, at: &Vec3, size: f32, on: *const Tri, lasts: f32, angle: f32) {
    let (Some(marks), Some(level)) = (marks::game(), xr_rs_level_solid().as_ref()) else { return };
    if picture.is_null() || (*on).takes_no_marks() {
        return;
    }
    let all = level.tris();
    let triangle = (on as usize).wrapping_sub(all.as_ptr() as usize) / size_of::<Tri>();
    if triangle < all.len() {
        let shot = Shot { first: triangle as u32, contact: *at, size, rotation: angle };
        xr_rs_wm_add(marks, level, &shot, picture, (*data()).time.global, lasts, room_at);
    }
}

/// The marks on an object go with it, also those on models that it had before. `place` is where it stands.
pub(crate) fn forget_marks_at(place: *const Matrix) {
    if let Some(marks) = marks::game() {
        marks.forget(place);
    }
}
/// An object changes its model.
///
/// # Safety
/// Both models are there.
pub(crate) unsafe fn take_marks(new: &Body, old: &Body, place: *const Matrix) {
    if let Some(marks) = marks::game() {
        crate::graphics::skin::take_marks(new, old, place, marks);
    }
}

for_cpp! {


}
pub(crate) unsafe fn unload(me: *mut Face) {
    if has_level() && (*me).has_level != 0 {
        xr_rs_drawn_level_unload((*data()).is_ready != 0);
        (*me).has_level = 0;
    }
}

pub(crate) unsafe fn load(me: *mut Face, from: *mut GameReader) {
    if !has_level() || (*me).has_level != 0 {
        crash::fatal("A level can only be loaded into a game that has none");
    }
    let all = (*from).whole();
    *FILE.at() = (all.as_ptr(), all.len());
    static HOST: level_load::Host = level_load::Host { step, fog: None, shader };
    xr_rs_drawn_level_load(&HOST, all.as_ptr(), all.len() as u32);
    *FILE.at() = (core::ptr::null(), 0);
    (*me).has_level = 1;
}



/// The game leaves its marks through these, as their pictures are chosen in C++: `IRender_interface` in `Render.h`.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_mark_wall(picture: *mut Shader, at: &Vec3, size: f32, on: *const Tri, lasts: f32, angle: *const f32) {
    let angle = angle.as_ref().copied().unwrap_or_else(any_way_round);
    mark_wall(picture, at, size, on, lasts, angle);
}
/// # Safety
/// `place` stays as long as the mark.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_mark_model(picture: *mut Shader, place: *const Matrix, body: &Body, start: &Vec3, dir: &Vec3, size: f32, lasts: f32) {
    if !picture.is_null() {
        let new = New { model: place, start: *start, dir: *dir, size, now: (*data()).time.global, lasts, random: random() };
        xr_rs_skin_mark(body, &new, picture);
    }
}
/// One of these marks by chance, counted for the time of `leave`. Not called without marks
///
/// # Safety
/// All of them are there.
unsafe fn with_any(marks: &[*mut Shader], leave: impl FnOnce(*mut Shader)) {
    let mark = xr_rs_mark_any(marks.as_ptr(), marks.len() as u32);
    if !mark.is_null() {
        leave(mark);
        xr_rs_painter_drop_shader(mark);
    }
}
/// On a triangle of the level, turned by chance
///
/// # Safety
/// The marks are there, and so is the triangle.
pub(crate) unsafe fn mark_level(marks: &[*mut Shader], at: &Vec3, size: f32, triangle: i32) {
    let Some(level) = area::level() else { return };
    with_any(marks, |mark| xr_rs_mark_wall(mark, at, size, &level.tris()[triangle as usize], 0.0, null()));
}
/// On the model of an object, where a ray meets it
///
/// # Safety
/// The marks are there, and the object is in the game.
pub(crate) unsafe fn mark_object(marks: &[*mut Shader], object: crate::object::Object, from: &Vec3, dir: &Vec3, size: f32) {
    let Some(body) = crate::physics::people::model_of(object).as_ref() else { return };
    with_any(marks, |mark| xr_rs_mark_model(mark, object.place_pointer(), body, from, dir, size, 0.0));
}
/// `~IRender_Light`: C++ gives the memory back.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_light_end(light: *mut Light) {
    end(light);
}

//! What scripts can do with something attached: the class `ScriptAttachment`.

use super::bones::{self, bones};
use crate::physics::hands;
use crate::scripts::models::object_of;
use super::host::{self, Bones, Face, Light, Name};
use super::{body, family, owner, place, show, CAMERA, HUD, NO_BONE, T, WORLD};
use crate::text_and_console::settings::say;
use crate::gear::attachments::{angles, Shape, BOX, CYLINDER, SPHERE};
use crate::graphics::hands as models;
use crate::math::{Box3, Cylinder, Matrix, Obb, Sphere, Vec3};
use crate::scripts::added_motions;
use crate::scripts::bind::call::Overload;
use crate::scripts::bind::offer::{known, overload, property, Any, Answer, Argument, ByValue, Constant, Here, LuaFunction, New, Nothing, Pointer, Text, With};
use crate::scripts::bind::whole::Whole;
use crate::scripts::calls::{Function, Kept};
use crate::scripts::lua::{lua, State, NIL, NONE, TABLE, USERDATA};
use crate::scripts::records::GameObject;
use core::ffi::{c_int, CStr};
use core::ptr::null_mut;

/// Only have numbers
struct Numbers;
struct Whose;
known!(Numbers = "script_attachment_types@", Whose = "script_attachment_hud_categories@", Face = "script_attachment@", Light = "AttachmentScriptLight@", Box3 = "?$_box3@M@", Obb = "?$_obb@M@", Sphere = "?$_sphere@M@", Cylinder = "?$_cylinder@M@");

// `STYPE_RENDERABLE` and so on: what the tree of the level finds it as
pub const RENDERABLE: u32 = 1 << 0;
const COLLIDABLE: u32 = 1 << 2;
const SEEN_BY_NPCS: u32 = 1 << 3;
const OBSTACLE: u32 = 1 << 6;

type F = *mut Face;
type V = ByValue<Vec3>;

unsafe fn of(face: F) -> T {
    face
}

fn done(_: ()) -> Nothing {
    Nothing
}

fn number(x: impl Into<f64>) -> f64 {
    x.into()
}

/// How it hangs, or its screen
#[derive(Clone, Copy, PartialEq)]
enum Which {
    Itself,
    Screen,
}

unsafe fn set_hung(t: T, which: Which, set: impl FnOnce(&mut crate::gear::attachment::Hung)) {
    let seen = &mut (*t).whole.seen;
    if which == Which::Itself {
        set(&mut seen.hung);
        place::settle(t);
    } else {
        set(&mut seen.screen);
        (*t).whole.settle_screen();
    }
}

pub unsafe fn set_position(t: T, position: Vec3) {
    set_hung(t, Which::Itself, |hung| hung.position = position);
}

/// Three functions for one of its vectors: two to set it and one that gives it
macro_rules! vector {
    ($which:expr, $part:ident, $of:ident) => {
        (
            vec![
                overload(|f: F, v: V| done(unsafe { set_hung(of(f), $which, |hung| hung.$part = v.0) })),
                overload(|f: F, x: f32, y: f32, z: f32| done(unsafe { set_hung(of(f), $which, |hung| hung.$part = Vec3::new(x, y, z)) })),
            ],
            vec![overload(|f: F| New(unsafe { (*of(f)).whole.seen.$of.$part }))],
        )
    };
}

/// `overload(|t: T, ...| ...)` with what is behind the place of the object
macro_rules! does {
    (|$t:ident $(, $arg:ident: $kind:ty)*| $what:expr) => {
        overload(|face: F $(, $arg: $kind)*| done(unsafe { let $t = of(face); $what }))
    };
}
macro_rules! gives {
    (|$t:ident $(, $arg:ident: $kind:ty)*| $what:expr) => {
        overload(|face: F $(, $arg: $kind)*| unsafe { let $t = of(face); $what })
    };
}

/// The same for a function that takes a bone by its number or by its name
macro_rules! of_bone {
    ($how:ident |$t:ident, $bone:ident $(, $arg:ident: $kind:ty)*| $what:expr) => {
        [
            $how!(|$t, $bone: u16 $(, $arg: $kind)*| $what),
            $how!(|$t, bone: Text $(, $arg: $kind)*| { let $bone = bones::find($t, bone); $what }),
        ]
    };
}

unsafe fn set_in_tree(t: T, kinds: u32, on: bool) {
    let known_as = host::tree_kinds(t);
    *known_as = if on { *known_as | kinds } else { *known_as & !kinds };
}

unsafe fn is_in_tree(t: T, kind: u32) -> bool {
    *host::tree_kinds(t) & kind != 0
}

unsafe fn show_in_tree(t: T, on: bool) {
    (*t).whole.seen.is_visible = on;
    set_in_tree(t, RENDERABLE, on);
}

fn mean(scale: Vec3) -> f32 {
    if scale.x == scale.y && scale.y == scale.z {
        scale.x
    } else {
        (scale.x + scale.y + scale.z) / 3.0
    }
}

unsafe fn face_of(t: Option<T>) -> Pointer<Face> {
    Pointer(t.map_or(null_mut(), |t| t))
}

unsafe fn remove_child(t: T, child: Pointer<Face>) {
    if !child.0.is_null() && (*of(child.0)).parent == t {
        family::remove(t, (*of(child.0)).name, true);
    }
}

unsafe fn play_to_end(t: T, name: Text, mixes: bool, speed: f32, l: *mut State, function: c_int) -> f64 {
    let length = show::play(t, name, mixes, speed);
    if length != 0 {
        if let Some(told) = Function::at(l, function) {
            (*t).on_end = Some(told);
        }
    }
    number(length)
}

unsafe fn put_light(t: T, light: Pointer<Light>) {
    if light.0.is_null() {
        crate::configs::stop(b"attach_light: there is no light");
    }
    (*t).light = light.0;
}

unsafe fn follow_function(t: T, own: u16, f: LuaFunction, overwrites: bool) {
    bones::follow_function(t, own, Function(Kept::of(f.l, f.at)), overwrites);
}

unsafe fn stand_for(t: T, object: *mut GameObject, in_hands: bool) {
    show::stand_for(t, if object.is_null() { null_mut() } else { object_of(object) }, in_hands);
}

unsafe fn stand_for_any(t: T, object: Any, in_hands: bool) {
    let is_one = (lua().kind)(object.l, object.at) == USERDATA;
    stand_for(t, if is_one { Pointer::<GameObject>::get(object.l, object.at).0 } else { null_mut() }, in_hands);
}

/// `function` is one or the name of one.
unsafe fn on_touch(t: T, l: *mut State, function: c_int) {
    if (*t).body.is_null() {
        return;
    }
    (*t).on_touch = Function::at(l, function);
    hands::tell_touch((*t).body, (*t).on_touch.is_some().then_some(body::touched));
}

/// The table that scripts keep with it, a new one if it has none
unsafe fn userdata(t: T, l: *mut State) -> Here {
    let userdata = &mut (*t).userdata;
    let kept = userdata.get_or_insert_with(|| {
        (lua().createtable)(l, 0, 0);
        Kept::top(l)
    });
    kept.give(l);
    Here
}

unsafe fn set_userdata(t: T, value: Any) {
    match (lua().kind)(value.l, value.at) {
        NONE | NIL => (*t).userdata = None,
        TABLE => (*t).userdata = Some(Kept::of(value.l, value.at)),
        _ => say("![Script Attachment]: Trying to set userdata to wrong type! (Allowed types: table, nil)"),
    }
}

// ---- Tables

/// Puts something into the table at the top.
unsafe fn put(l: *mut State, key: &CStr, value: impl Answer) {
    lua().push(l, key.to_bytes());
    value.give(l);
    (lua().rawset)(l, -3);
}

/// What `fill` leaves in a new table
struct Table<F>(F);

impl<F: FnOnce(*mut State)> Answer for Table<F> {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().createtable)(l, 0, 0);
        self.0(l);
        1
    }
}

unsafe fn tell_parent(t: T, l: *mut State) {
    let object = (*t).parent_object;
    put(l, c"object", Pointer(if object.is_null() { null_mut() } else { host::object_script(object) }));
    put(l, c"attachment", face_of((!(*t).parent.is_null()).then_some((*t).parent)));
    put(l, c"level", (*t).whole.seen.on_level);
}

unsafe fn list_bones(t: T, l: *mut State) {
    models::each_name(bones(t), |name, bone| {
        (lua().pushnumber)(l, f64::from(bone));
        (lua().pushstring)(l, name);
        (lua().rawset)(l, -3);
    });
}

unsafe fn has_shapes(b: Bones) -> bool {
    (0..models::bone_count(b)).any(|bone| (*models::shape(b, bone)).kind != 0)
}

unsafe fn tell_shape(t: T, bone: u16, is_local: bool, l: *mut State) {
    let b = bones(t);
    if bone >= models::bone_count(b) {
        return put(l, c"error", Text(c"no bone".as_ptr()));
    }
    let of_bone = &*models::shape(b, bone);
    let mut shape = Shape {
        kind: of_bone.kind.into(),
        scale: family::whole_scale(t),
        bone: *models::bone(b, bone),
        world: *(*t).at,
        is_local: is_local as u32,
        owner: if is_local { place::owner_place(t) } else { Matrix::IDENTITY },
        cube: of_bone.obb,
        ball: of_bone.sphere,
        cylinder: of_bone.cylinder,
        place: Matrix::IDENTITY,
    };
    shape.decide();
    let name = match shape.kind {
        BOX => c"box",
        SPHERE => c"sphere",
        CYLINDER => c"cylinder",
        _ => return put(l, c"error", Text(c"no shape".as_ptr())),
    };
    put(l, c"type", Text(name.as_ptr()));
    put(l, c"xform", New(shape.place));
    match shape.kind {
        BOX => put(l, c"obj", New(shape.cube)),
        SPHERE => put(l, c"obj", New(shape.ball)),
        _ => put(l, c"obj", New(shape.cylinder)),
    }
}

unsafe fn tell_parts(t: T, at_first: bool, l: *mut State) {
    let first = if at_first { 3 } else { 1 };
    let there = show::each_part(t, |part, number| {
        (lua().pushnumber)(l, number.map_or(1.0, f64::from));
        (lua().createtable)(l, 0, 0);
        put(l, c"shader", Text(models::text(part, first)));
        put(l, c"texture", Text(models::text(part, first + 1)));
        (lua().rawset)(l, -3);
        true
    });
    if !there {
        put(l, c"error", true);
    }
}

type Doors = Vec<(&'static CStr, Vec<Overload>)>;

fn pair(set: &'static CStr, get: &'static CStr, (setters, getter): (Vec<Overload>, Vec<Overload>)) -> Doors {
    vec![(set, setters), (get, getter)]
}

fn doors() -> Doors {
    use Which::{Itself, Screen};
    let mut scale = vector!(Itself, scale, hung).1;
    let set_scale = vec![
        does!(|t, v: V| place::set_scale(t, v.0)),
        does!(|t, v: f32| place::set_scale(t, Vec3::splat(v))),
        does!(|t, x: f32, y: f32, z: f32| place::set_scale(t, Vec3::new(x, y, z))),
    ];
    let mut doors: Doors = vec![
        // What it hangs on
        (
            c"set_parent",
            vec![
                does!(|t, parent: Pointer<Face>| family::set_parent(t, if parent.0.is_null() { null_mut() } else { of(parent.0) })),
                does!(|t, object: Pointer<GameObject>| {
                    family::set_parent_object(t, if object.0.is_null() { null_mut() } else { object_of(object.0) })
                }),
            ],
        ),
        (c"set_parent_level", vec![does!(|t| family::set_parent_level(t))]),
        (c"get_parent", vec![gives!(|t| Table(move |l| tell_parent(t, l)))]),
        (
            c"get_toplevel_parent",
            vec![gives!(|t| Pointer(if (*t).top.is_null() { null_mut() } else { host::object_script((*t).top) }))],
        ),
        // What hangs on it
        (c"add_attachment", vec![gives!(|t, name: Text, model: Text| face_of(Some(family::new_child(t, name, model))))]),
        (c"get_attachment", vec![gives!(|t, name: Text| face_of(family::child(t, host::name(name))))]),
        (
            c"remove_attachment",
            vec![
                does!(|t, name: Text| family::remove(t, host::name(name), true)),
                does!(|t, child: Pointer<Face>| remove_child(t, child)),
            ],
        ),
        (c"iterate_attachments", vec![does!(|t, function: LuaFunction| owner::ask(&raw const (*t).children, function))]),
        // Where it is
        (c"set_scale", set_scale),
        (c"get_scale", std::mem::take(&mut scale)),
        (c"get_scale_val", vec![gives!(|t| mean((*t).whole.seen.hung.scale))]),
        (c"get_transform", vec![gives!(|t| New(*(*t).at))]),
        (c"get_center", vec![gives!(|t| New(show::middle(t)))]),
        (c"set_custom_fov", vec![does!(|t, fov: f32| (*t).whole.seen.fov = fov)]),
        (c"get_custom_fov", vec![gives!(|t| (*t).whole.seen.fov)]),
        (c"force_update_xform", vec![does!(|t, with_children: bool| place::force(t, with_children))]),
        // Bones
        (c"bone_id", vec![gives!(|t, name: Text| number(bones::find(t, name)))]),
        (c"bone_name", vec![gives!(|t, bone: u16| bones::name(t, bone))]),
        (c"bone_visible", of_bone!(gives |t, bone| bones::is_visible(t, bone)).into()),
        (c"set_bone_visible", of_bone!(does |t, bone, on: bool, _with_children: bool| bones::show_bone(t, bone, on)).into()),
        (c"bone_position", of_bone!(gives |t, bone| New(bones::world(t, bone, false).c)).into()),
        (c"bone_direction", of_bone!(gives |t, bone| New(angles(&bones::world(t, bone, false), false))).into()),
        (c"bone_parent", of_bone!(gives |t, bone| number(bones::parent(t, bone))).into()),
        (
            c"set_parent_bone",
            vec![
                does!(|t, bone: u16| family::set_bone(t, bone)),
                does!(|t, bone: Text| family::set_bone(t, family::bone_of_parent(t, bone))),
            ],
        ),
        (c"get_parent_bone", vec![gives!(|t| number((*t).whole.seen.bone))]),
        (c"list_bones", vec![gives!(|t| Table(move |l| list_bones(t, l)))]),
        (c"remove_bone_callback", of_bone!(does |t, bone| bones::stop(t, bone)).into()),
        // Itself
        (c"set_type", vec![does!(|t, kind: u16| show::set_kind(t, kind))]),
        (c"get_type", vec![gives!(|t| number((*t).whole.seen.kind))]),
        (c"set_hud_category", vec![does!(|t, whose: u16| (*t).whole.seen.hud_category = if whose < 3 { whose as u8 } else { 0 })]),
        (c"get_hud_category", vec![gives!(|t| number((*t).whole.seen.hud_category))]),
        (c"set_model", vec![does!(|t, model: Text, keeps_follows: bool| show::load(t, model, keeps_follows))]),
        (c"get_model", vec![gives!(|t| Text((*t).model.text))]),
        (c"set_name", vec![does!(|t, name: Text| family::rename(t, host::name(name)))]),
        (c"get_name", vec![gives!(|t| Text((*t).name.text))]),
        (
            c"play_motion",
            vec![
                gives!(|t, name: Text| number(show::play(t, name, true, 1.0))),
                gives!(|t, name: Text, mixes: bool| number(show::play(t, name, mixes, 1.0))),
                gives!(|t, name: Text, mixes: bool, speed: f32| number(show::play(t, name, mixes, speed))),
                gives!(|t, name: Text, mixes: bool, speed: f32, _end: Text| With(move |l| play_to_end(t, name, mixes, speed, l, 5))),
                gives!(|t, name: Text, mixes: bool, speed: f32, end: LuaFunction| play_to_end(t, name, mixes, speed, end.l, end.at)),
            ],
        ),
        // On top of what it plays
        (c"play_motion_add", vec![gives!(|t, name: Text, mixes: bool, speed: f32| show::play_on_top(t, name, mixes, speed))]),
        (c"clear_specific_add_blends", vec![gives!(|t, table: Any| added_motions::stop_attached(show::moves_of(t), table))]),
        (c"clear_add_blends", vec![gives!(|t| added_motions::stop_all_attached(show::moves_of(t)))]),
        (c"get_motion_flags", vec![gives!(|t, name: Text| added_motions::flags(show::some_moves(t), name))]),
        (
            c"set_motion_flags",
            vec![gives!(|t, name: Text, flags: u16, instead: bool| added_motions::set_flags(show::some_moves(t), name, flags, instead))],
        ),
        (c"list_motions", vec![gives!(|t| added_motions::list(show::some_moves(t)))]),
        (c"get_visbox", vec![gives!(|t| Constant(models::range(models::look(bones(t))).cast_const()))]),
        (c"bone_shape", vec![gives!(|t, bone: u16, is_local: bool| Table(move |l| tell_shape(t, bone, is_local, l)))]),
        (c"has_shapes", vec![gives!(|t| has_shapes(bones(t)))]),
        (c"set_use_ph_shapes", vec![does!(|t, on: bool| family::use_solids(t, on))]),
        (c"get_use_ph_shapes", vec![gives!(|t| (*t).whole.seen.has_solids)]),
        (c"ph_freeze", vec![does!(|t, on: bool| body::freeze(t, on))]),
        (c"ph_frozen", vec![gives!(|t| (*t).whole.seen.is_frozen)]),
        (c"get_physics_shell", vec![gives!(|t| Pointer(body::script(t)))]),
        (
            c"set_ph_contact_callback",
            vec![
                gives!(|t, _function: Text| With(move |l| done(on_touch(t, l, 2)))),
                does!(|t, function: LuaFunction| on_touch(t, function.l, function.at)),
            ],
        ),
        (c"set_collidable", vec![does!(|t, on: bool| set_in_tree(t, COLLIDABLE, on))]),
        (c"get_collidable", vec![gives!(|t| is_in_tree(t, COLLIDABLE))]),
        (c"set_obstacle", vec![does!(|t, on: bool| set_in_tree(t, OBSTACLE | SEEN_BY_NPCS, on))]),
        (c"get_obstacle", vec![gives!(|t| is_in_tree(t, OBSTACLE))]),
        (c"set_visible", vec![does!(|t, on: bool| show_in_tree(t, on))]),
        (c"get_visible", vec![gives!(|t| is_in_tree(t, RENDERABLE))]),
        (c"set_cam_collide", vec![does!(|t, on: bool| (*t).whole.seen.stops_camera = on)]),
        (c"get_cam_collide", vec![gives!(|t| (*t).whole.seen.stops_camera)]),
        (c"set_instance_multirender", vec![does!(|t, on: bool| show::draw_owner_often(t, on))]),
        (c"get_instance_multirender", vec![gives!(|t| (*t).whole.seen.draws_often)]),
        (
            c"model_instance",
            vec![
                does!(|t, object: Pointer<GameObject>| stand_for(t, object.0, false)),
                does!(|t, object: Any| stand_for_any(t, object, false)),
                does!(|t, object: Pointer<GameObject>, in_hands: bool| stand_for(t, object.0, in_hands)),
                does!(|t, object: Any, in_hands: bool| stand_for_any(t, object, in_hands)),
            ],
        ),
        // Its screen
        (c"set_ui", vec![does!(|t, function: Text| show::set_screen(t, function))]),
        (c"get_ui", vec![gives!(|t| Text((*t).screen.text))]),
        (c"set_ui_bone", of_bone!(does |t, bone| (*t).whole.seen.screen_bone = bone).into()),
        (c"get_ui_bone", vec![gives!(|t| number((*t).whole.seen.screen_bone))]),
        // Its lamp
        (c"attach_light", vec![does!(|t, light: Pointer<Light>| put_light(t, light))]),
        (c"detach_light", vec![gives!(|t| Pointer(core::mem::replace(&mut (*t).light, null_mut())))]),
        (c"get_light", vec![gives!(|t| Pointer((*t).light))]),
        (c"set_light_bone", of_bone!(does |t, bone| (*t).whole.seen.light_bone = bone).into()),
        (c"get_light_bone", vec![gives!(|t| number((*t).whole.seen.light_bone))]),
        // Shaders
        (c"get_shaders", vec![gives!(|t| Table(move |l| tell_parts(t, false, l)))]),
        (c"get_default_shaders", vec![gives!(|t| Table(move |l| tell_parts(t, true, l)))]),
        (
            c"set_shader",
            vec![does!(|t, id: i32, shader: Text, texture: Text| {
                show::change_parts(t, id, &mut |part| models::set_shader(part, shader.0, texture.0))
            })],
        ),
        (c"reset_shader", vec![does!(|t, id: i32| show::change_parts(t, id, &mut |part| models::reset_shader(part)))]),
    ];
    doors.extend(pair(c"set_position", c"get_position", vector!(Itself, position, hung)));
    doors.extend(pair(c"set_rotation", c"get_rotation", vector!(Itself, rotation, hung)));
    doors.extend(pair(c"set_origin", c"get_origin", vector!(Itself, origin, hung)));
    doors.extend(pair(c"set_ui_position", c"get_ui_position", vector!(Screen, position, screen)));
    doors.extend(pair(c"set_ui_rotation", c"get_ui_rotation", vector!(Screen, rotation, screen)));
    doors.extend(pair(c"set_ui_scale", c"get_ui_scale", vector!(Screen, scale, screen)));
    doors.extend(pair(c"set_ui_origin", c"get_ui_origin", vector!(Screen, origin, screen)));
    doors.push((c"bone_transform", bone_transform()));
    doors.push((c"bone_callback", bone_callback()));
    doors
}

fn bone_transform() -> Vec<Overload> {
    let [now, now_named] = of_bone!(gives |t, bone| New(bones::world(t, bone, false)));
    let [then, then_named] = of_bone!(gives |t, bone, before: bool| New(bones::world(t, bone, before)));
    vec![now, then, now_named, then_named]
}

fn bone_callback() -> Vec<Overload> {
    let [a, b] = of_bone!(does |t, own, bone: u16| bones::follow_bone(t, own, bone, false));
    let [c, d] = of_bone!(does |t, own, bone: Text| bones::follow_named(t, own, bone, false));
    let [e, f] = of_bone!(does |t, own, function: LuaFunction| follow_function(t, own, function, false));
    let [g, h] = of_bone!(does |t, own, bone: u16, overwrites: bool| bones::follow_bone(t, own, bone, overwrites));
    let [i, j] = of_bone!(does |t, own, bone: Text, overwrites: bool| bones::follow_named(t, own, bone, overwrites));
    let [k, m] = of_bone!(does |t, own, function: LuaFunction, overwrites: bool| follow_function(t, own, function, overwrites));
    vec![a, d, c, b, e, f, g, j, i, h, k, m]
}

/// # Safety
/// The types are those of the classes that they are named after.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_attached_offer(l: *mut State) {
    Whole::<Numbers>::new(c"script_attachment_type")
        .constants(&[(c"Hud", c_int::from(HUD)), (c"World", c_int::from(WORLD)), (c"CamAttached", c_int::from(CAMERA))])
        .register(l, None);
    Whole::<Whose>::new(c"script_attachment_hud_category")
        .constants(&[(c"Parent", 0), (c"Actor", 1), (c"Item", 2)])
        .register(l, None);
    Whole::<Face>::new(c"ScriptAttachment")
        .functions(doors())
        .fields(vec![property(c"userdata", |f: F| With(move |l| unsafe { userdata(of(f), l) }), |f: F, value: Any| unsafe { set_userdata(of(f), value) })])
        .register(l, None);
}

const _: () = assert!(NO_BONE == u16::MAX && size_of::<Name>() == 16);

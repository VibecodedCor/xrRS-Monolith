//! What scripts do with maps: `level.map_...`, `CMapManager`, `CMapLocation`, and the minimap that they put on screens of their own,
//! `CUIMiniMapWidget`. The marks are in [`crate::interface::map_marks`], the minimap in [`crate::interface::map_widget`].

use super::bind::offer::{free, known, offer_in, overload, Answer, Constant, New, Nothing, Pointer, Text, With};
use super::bind::whole::Whole;
use super::lists::{Here, List, Named};
use super::lua::{lua, State};
use super::windows::{Picture, Plain};
use crate::interface::map_marks::{self, Mark};
use crate::interface::map_spot::Spot;
use crate::interface::map_widget::{self, Widget};
use crate::interface::map_window;
use crate::interface::page::{joined, said, Control, Kind, Owned};
use crate::interface::shared::Rc;
use crate::text_and_console::settings;
use crate::interface::window_tree::Face;
use crate::interface::xml::Node;
use crate::math::{Rect, Vec2, Vec3};
use core::ffi::{c_int, c_void, CStr};
use core::ptr::{null, null_mut};

/// `CMapManager`. There is one for the level, so an object of it says nothing.
#[derive(Clone, Copy)]
pub struct Manager(#[allow(dead_code)] u8);
/// `CMapLocation`, which is a [`Mark`]
pub struct Location([u8; 0]);
/// `CUIMiniMapWidget`
pub struct Minimap([u8; 0]);
known!(Manager = "CMapManager@", Location = "CMapLocation@", Minimap = "CUIMiniMapWidget@");

fn done(_: ()) -> Nothing {
    Nothing
}

/// `level.map_get_spot_declaration`: the texture of a spot on the minimap and how large it is, or an empty table
struct Declaration(Text);

impl Answer for Declaration {
    unsafe fn give(self, l: *mut State) -> c_int {
        let kind = said(self.0 .0);
        if kind.is_empty() {
            settings::say("!map_get_spot_declaration: empty spot type");
        } else {
            let file = map_marks::looks();
            if let Some((spot, _)) = map_marks::minimap_look(&file, kind) {
                let texture = file.element(&joined(&[spot.to_bytes(), b":texture"], 512));
                if !texture.is_none() {
                    let look = file.element(&spot);
                    let size = |name| f64::from(look.float(name, 0.0));
                    (lua().createtable)(l, 0, 0);
                    Named(&[(&b"texture"[..], Text(file.words_of(texture).unwrap_or_default().as_ptr()))]).fill(l);
                    Named(&[(&b"width"[..], size(c"width")), (b"height", size(c"height"))]).fill(l);
                    return 1;
                }
            }
        }
        (lua().createtable)(l, 0, 0);
        1
    }
}

unsafe fn add(object: u16, kind: Text, hint: Text) -> Rc<Mark> {
    let mark = map_marks::add(said(kind.0), object);
    let hint = said(hint.0);
    if !hint.is_empty() {
        mark.set_hint(hint);
    }
    mark
}

/// Without a level there are none.
unsafe fn spots(object: Option<u16>) -> impl Iterator<Item = Rc<Mark>> {
    let marks = if map_marks::are_there() { map_marks::all() } else { Vec::new() };
    marks.into_iter().filter(move |mark| object.is_none_or(|object| mark.object == object))
}

unsafe fn spots_of(l: *mut State, object: u16) -> Here {
    let mut list = List::new(l);
    for mark in spots(Some(object)) {
        list.add(Named(&[(b"spot_type", Text(mark.kind.as_ptr())), (b"text", Text(mark.hint()))]));
    }
    Here
}

unsafe fn all_spots(l: *mut State) -> Here {
    let mut list = List::new(l);
    for mark in spots(None) {
        list.add(With(|l| {
            let text = |text: &'static CStr| Text(text.as_ptr());
            let names = [(&b"spot_type"[..], text(mark.kind)), (b"current_spot_type", text(mark.looks_like()))];
            // It is not known before the first look at where the mark is.
            let level = Some(mark.level()).filter(|level| !level.is_empty()).map_or(Text(null()), text);
            let at = mark.in_world();
            (lua().createtable)(l, 0, 0);
            Named(&[(&b"id"[..], f64::from(mark.object))]).fill(l);
            Named(&names).fill(l);
            Named(&[(&b"hint"[..], Text(mark.hint())), (b"level_name", level)]).fill(l);
            Named(&[(&b"x"[..], at.x), (b"y", at.y), (b"z", at.z)]).fill(l);
            Here
        }));
    }
    Here
}

/// One of the windows of a mark, or nil
unsafe fn window_of(object: u16, kind: Text, which: impl FnOnce(&Mark) -> Option<Rc<Spot>>) -> Pointer<Picture> {
    let spot = map_marks::find(said(kind.0), object).and_then(|mark| which(&mark));
    Pointer(spot.map_or(null_mut(), |spot| spot.control().face().as_ptr().cast()))
}

unsafe fn of<'a>(mark: *const Location) -> &'a Mark {
    map_marks::of(mark.cast())
}

static MANAGER: Manager = Manager(0);

/// # Safety
/// `l` is open.
pub(super) unsafe fn offer(l: *mut State) {
    Whole::<Manager>::new(c"CMapManager")
        .made_by(|| Manager(0))
        .functions(vec![
            (c"RemoveMapLocationByObjectID", vec![overload(|_: *mut Manager, object: u16| done(map_marks::remove_all_of(object)))]),
            (c"RemoveMapLocation", vec![overload(|_: *mut Manager, mark: Pointer<Location>| done(map_marks::remove_mark(mark.0.cast())))]),
            (c"DisableAllPointers", vec![overload(|_: *mut Manager| done(map_marks::point_to_none()))]),
        ])
        .register(l, None);
    type L = *mut Location;
    Whole::<Location>::new(c"CMapLocation")
        .destroyed_by(never)
        .functions(vec![
            (c"HintEnabled", vec![overload(|p: L| of(p).has_hint())]),
            (c"GetHint", vec![overload(|p: L| Text(of(p).hint()))]),
            (c"SetHint", vec![overload(|p: L, hint: Text| done(of(p).set_hint(said(hint.0))))]),
            (c"PointerEnabled", vec![overload(|p: L| of(p).points())]),
            (c"EnablePointer", vec![overload(|p: L| done(of(p).point(true)))]),
            (c"DisablePointer", vec![overload(|p: L| done(of(p).point(false)))]),
            (c"Collidable", vec![overload(|p: *const Location| of(p).collides())]),
            (c"SpotEnabled", vec![overload(|p: L| of(p).is_shown())]),
            (c"EnableSpot", vec![overload(|p: L| done(of(p).show(true)))]),
            (c"DisableSpot", vec![overload(|p: L| done(of(p).show(false)))]),
            (c"GetLevelName", vec![overload(|p: L| Text(of(p).level().as_ptr()))]),
            (c"GetPosition", vec![overload(|p: L| Constant(of(p).place_there()))]),
            (c"ObjectID", vec![overload(|p: L| f64::from(of(p).object))]),
            (c"GetLastPosition", vec![overload(|p: L| New(of(p).in_world()))]),
        ])
        .register(l, None);

    offer_in(
        l,
        c"level",
        &[
            (c"map_add_object_spot_ser", free(|object: u16, kind: Text, hint: Text| done(add(object, kind, hint).save_it()))),
            (c"map_add_object_spot", free(|object: u16, kind: Text, hint: Text| done(drop(add(object, kind, hint))))),
            (c"map_remove_object_spot", free(|object: u16, kind: Text| done(map_marks::remove(said(kind.0), object)))),
            (c"map_has_object_spot", free(|object: u16, kind: Text| f64::from(map_marks::find(said(kind.0), object).is_some()))),
            (
                c"map_change_spot_hint",
                free(|object: u16, kind: Text, hint: Text| {
                    if let Some(mark) = map_marks::find(said(kind.0), object) {
                        mark.set_hint(said(hint.0));
                    }
                    Nothing
                }),
            ),
            (c"map_manager", free(|| Pointer((&raw const MANAGER).cast_mut()))),
            (c"map_remove_all_object_spots", free(|object: u16| done(map_marks::remove_all_of(object)))),
            (c"map_get_object_spot_static", free(|object: u16, kind: Text| window_of(object, kind, Mark::level_spot))),
            (c"map_get_object_minimap_spot_static", free(|object: u16, kind: Text| window_of(object, kind, Mark::minimap_spot))),
            (c"map_get_object_spots_by_id", free(|object: u16| With(move |l| unsafe { spots_of(l, object) }))),
            (c"map_get_all_object_spots", free(|| With(|l| unsafe { all_spots(l) }))),
            (c"map_get_spot_declaration", free(|kind: Text| Declaration(kind))),
            (c"map_pan_to", free(|level: Text, x: f32, z: f32, closer: bool| done(map_window::go_to(said(level.0), Some(Vec2::new(x, z)), closer)))),
            (c"map_pan_to_level", free(|level: Text, closer: bool| done(map_window::go_to(said(level.0), None, closer)))),
        ],
    );
}

/// Marks belong to their list.
unsafe extern "C-unwind" fn never(_: *mut c_void) {}

type W = *mut Minimap;

unsafe fn face(widget: W) -> Face {
    Face::at(widget.cast())
}
unsafe fn own(widget: W) -> Rc<Widget> {
    Widget::of(face(widget))
}
unsafe extern "C-unwind" fn destroy(widget: *mut c_void) {
    drop(Owned(Control::of(Kind::Window, face(widget.cast()))));
}
fn part(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::new(x, y, x + width, y + height)
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_map_widget(l: *mut State) {
    Whole::<Minimap>::new(c"CUIMiniMapWidget")
        .derived_from::<Plain>(0)
        .made_there_by(|| Widget::build().as_ptr().cast::<Minimap>())
        .destroyed_by(destroy)
        .functions(vec![
            (
                c"init",
                vec![
                    overload(|p: W, level: Text| own(p).init(said(level.0), None)),
                    overload(|p: W, level: Text, shader: Text| own(p).init(said(level.0), Some(said(shader.0)))),
                ],
            ),
            (c"map_texture", vec![overload(|p: W| Some(own(p).map_texture()))]),
            (c"set_map_texture", vec![overload(|p: W, texture: Text| done(own(p).set_map_texture(said(texture.0))))]),
            (c"has_map", vec![overload(|p: *const Minimap| own(p.cast_mut()).has_map())]),
            (c"set_zoom_span", vec![overload(|p: W, metres: f32| done(own(p).set_zoom_span(metres)))]),
            (c"set_active_point", vec![overload(|p: W, at: Vec3| own(p).center_on(at))]),
            (c"set_heading", vec![overload(|p: W, heading: f32| done(own(p).set_heading(heading)))]),
            (c"set_rotate", vec![overload(|p: W, on: bool| done(own(p).set_rotates(on)))]),
            (c"set_texture_color", vec![overload(|p: W, color: u32| done(own(p).set_texture_color(color)))]),
            (c"set_spot_scale", vec![overload(|p: W, scale: f32| done(own(p).scale_spots(scale)))]),
            (c"set_pointer_scale", vec![overload(|p: W, scale: f32| done(own(p).scale_arrows(scale)))]),
            (c"set_spot_type_visible", vec![overload(|p: W, kind: Text, on: bool| done(own(p).show_kind(said(kind.0), on)))]),
            (c"clear_spot_type_filter", vec![overload(|p: W| done(own(p).show_all_kinds()))]),
            (c"set_pointers_visible", vec![overload(|p: W, on: bool| done(own(p).show_arrows(on)))]),
            (c"set_pointer_type", vec![overload(|p: W, kind: Text, points: bool| done(own(p).point_to_kind(said(kind.0), points)))]),
            (c"clear_pointer_types", vec![overload(|p: W| done(own(p).point_to_no_kind()))]),
            (c"set_pointer_target", vec![overload(|p: W, object: u16| done(own(p).follow(object)))]),
            (c"clear_pointer_target", vec![overload(|p: W| done(own(p).follow(map_widget::NOBODY)))]),
            (c"pointer_count", vec![overload(|p: *const Minimap| f64::from(own(p.cast_mut()).pointer_count()))]),
            (
                c"set_pointer_texture",
                vec![
                    overload(|p: W, texture: Text, x: f32, y: f32, width: f32, height: f32| {
                        done(own(p).set_arrow_texture(None, said(texture.0), part(x, y, width, height)))
                    }),
                    overload(|p: W, kind: Text, texture: Text, x: f32, y: f32, width: f32, height: f32| {
                        done(own(p).set_arrow_texture(Some(said(kind.0)), said(texture.0), part(x, y, width, height)))
                    }),
                ],
            ),
            (c"clear_pointer_texture", vec![overload(|p: W| done(own(p).forget_arrow_textures()))]),
            (c"spot_at", vec![overload(|p: W, x: f32, y: f32| f64::from(own(p).spot_at(Vec2::new(x, y))))]),
            (c"set_spot_color", vec![overload(|p: W, object: u16, color: u32| done(own(p).set_color(object, color)))]),
            (c"set_update_interval", vec![overload(|p: W, interval: u32| done(own(p).set_interval(interval)))]),
            (c"local_of", vec![overload(|p: W, at: Vec3| New(own(p).local_of(at)))]),
            (c"spot_count", vec![overload(|p: *const Minimap| f64::from(own(p.cast_mut()).spot_count()))]),
            (c"set_global_visible", vec![overload(|p: W, on: bool| done(own(p).show_global(on)))]),
            (c"set_global_texture", vec![overload(|p: W, texture: Text| done(own(p).set_global_texture(said(texture.0))))]),
            (c"set_spot_shader", vec![overload(|p: W, shader: Text| done(own(p).set_spot_shader(said(shader.0))))]),
            (
                c"set_spot_texture",
                vec![overload(|p: W, kind: Text, texture: Text, width: f32, height: f32| {
                    done(own(p).set_spot_texture(said(kind.0), said(texture.0), Vec2::new(width, height)))
                })],
            ),
            (
                c"set_spot_height_textures",
                vec![overload(|p: W, kind: Text, above: Text, below: Text| {
                    done(own(p).set_spot_heights(said(kind.0), said(above.0), said(below.0)))
                })],
            ),
            (c"clear_spot_textures", vec![overload(|p: W| done(own(p).forget_spot_textures()))]),
        ])
        .register(l, None);
}

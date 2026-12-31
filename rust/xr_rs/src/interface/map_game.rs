//! What the map in the PDA ([`super::map_window`]) asks of the rest: the player, bars and menus, and scripts, which say what a right click
//! offers.

#![allow(clippy::missing_safety_doc)]

use super::map_doors::game_ini;
use crate::level_space;
use crate::math::boxes::Box3;
use super::map_doors;
use super::map_window::{Click, Moment, Name};
use super::page::{clock, cursor, said, Control, Kind};
use super::pop_up::PopUp;
use super::scroll::{xr_rs_bar_init, xr_rs_bar_numbers, xr_rs_bar_set_page, xr_rs_bar_set_pos, xr_rs_bar_set_range, xr_rs_bar_set_step};
use super::window_tree::Face;
use super::{native, screen};
use crate::area::{self, target};
use crate::game_settings::{mouseWheelInvertZoom, pda_map_zoom_in_to_mouse, pda_map_zoom_out_to_mouse};
use crate::input::owner::button_held;
use crate::math::{Rect, Vec2, Vec3};
use crate::navigation::here;
use crate::scripts::controls::Menu;
use crate::scripts::lists::{Here, Named};
use crate::scripts::lua::lua;
use crate::scripts::windows::window;
use std::ffi::CString;
use crate::scripts::{ask, bind::offer::{New, Text, With}};

/// No vertex, or none that is known
const NONE: u32 = u32::MAX;

// ---- the game ----

pub(super) unsafe fn moment() -> Moment {
    let device = &*crate::engine_device::data();
    Moment {
        player: map_doors::entity().map_or(Vec2::ZERO, |who| Vec2::new(who.at.x, who.at.z)),
        cursor: cursor(),
        moved: screen::cursor_moved(),
        time: device.time.global,
        frame: device.time.delta,
        now: clock().now,
        is_held: button_held(0),
        zooms_in_to_cursor: pda_map_zoom_in_to_mouse.get() != 0,
        zooms_out_to_cursor: pda_map_zoom_out_to_mouse.get() != 0,
        wheel_is_inverted: mouseWheelInvertZoom.get() != 0,
    }
}

/// Finds the cell and the vertex of a place on a level, and its height. On other levels than the player's that comes from the nearest vertex.
unsafe fn find_place(click: &Click) -> (Vec3, u32, u32) {
    let name = said(click.level).to_bytes();
    let mut at = Vec3::new(click.place.x, 0.0, click.place.y);
    let mut cell = NONE;
    if map_doors::level().to_bytes() == name {
        let Box3 { min: Vec3 { y: low, .. }, max: Vec3 { y: high, .. } } = level_space::bounds();
        let down = Vec3::new(0.0, -1.0, 0.0);
        if let Some(found) = area::pick(Vec3::new(at.x, high, at.z), down, high - low, target::STATIC, &[]) {
            at.y = high + down.y * found.range;
            cell = here::level(|level, _| level.vertex_id(at)).unwrap_or(NONE);
        }
    }
    let is_cell_known = cell != NONE;
    let mut nearest = NONE;
    if let Some(map) = here::map() {
        let mut distance = f32::MAX;
        for (i, vertex) in map.game().graph().vertices().iter().enumerate() {
            let point = vertex.level_point;
            if !map.level_of_id(vertex.level_id().into()).is_some_and(|level| level.name.to_bytes() == name) {
                continue;
            }
            let (x, z) = (at.x - point.x, at.z - point.z);
            let d = x * x + z * z;
            if d < distance {
                (distance, nearest) = (d, i as u32);
                if !is_cell_known {
                    (cell, at.y) = (vertex.level_vertex_id(), point.y);
                }
            }
        }
    }
    (at, cell, nearest)
}

/// The names of all levels with a map
pub(super) unsafe fn levels() -> Vec<CString> {
    let all = game_ini().section(b"level_maps_single").map_or(&[][..], |section| section.lines());
    all.iter().map(|line| CString::new(line.first.text().to_ascii_lowercase()).expect("it was a text")).collect()
}

// ---- bars beside the map ----

pub(super) unsafe fn bar(at: &Vec2, lies: bool, step: i32, page: i32) -> Face {
    let bar = native::make(Kind::FixedBar);
    bar.set_owned(true);
    let own = native::held(bar);
    xr_rs_bar_init(own, at, 0.0, lies, c"pda".as_ptr());
    xr_rs_bar_set_step(own, step);
    xr_rs_bar_set_page(own, page);
    bar
}
pub(super) unsafe fn set_bar(bar: Face, least: i32, most: i32, at: i32) {
    xr_rs_bar_set_range(native::held(bar), least, most);
    xr_rs_bar_set_pos(native::held(bar), at);
}
unsafe fn numbers(bar: Face) -> [i32; 4] {
    let mut to = [0; 4];
    xr_rs_bar_numbers(native::held(bar), &mut to);
    to
}
pub(super) unsafe fn least_of_bar(bar: Face) -> i32 {
    numbers(bar)[0]
}
pub(super) unsafe fn bar_at(bar: Face) -> i32 {
    numbers(bar)[2]
}

// ---- menus ----

pub(super) unsafe fn menu(name: Name) -> Face {
    let menu = Control::of(Kind::PopUp, native::make(Kind::PopUp));
    menu.face().set_owned(true);
    let own = menu.own::<PopUp>();
    own.init(menu, Vec2::ZERO, Vec2::new(300.0, 300.0));
    own.hide(menu);
    menu.set_name(said(name));
    menu.face()
}
pub(super) unsafe fn open_menu(menu: Face, room: &Rect, at: &Vec2) {
    let menu = Control::of(Kind::PopUp, menu);
    let own = menu.own::<PopUp>();
    own.fit(menu);
    own.show(menu, room, *at);
}

// ---- scripts ----

/// The player has clicked a mark.
pub(super) unsafe fn choose(object: u16, level: Name, kind: Name) {
    ask::tell(c"pda.map_spot_selected", (f64::from(object), Text(level), Text(kind)));
}
/// They add what can be done with an object.
pub(super) unsafe fn fill_menu(menu: Face, object: u16, level: Name, hint: Name) {
    ask::tell(c"pda.property_box_add_properties", (window::<Menu>(menu), f64::from(object), Text(level), Text(hint)));
}
/// They add what can be done with a place.
pub(super) unsafe fn fill_menu_of_place(menu: Face, click: &Click) {
    if !ask::exists(c"_G.COnRightClickMap") {
        return;
    }
    let (at, cell, vertex) = find_place(click);
    let about = With(|l| {
        (lua().createtable)(l, 0, 0);
        Named(&[(&b"global_map_pos"[..], New(click.on_global))]).fill(l);
        Named(&[(&b"pos"[..], New(at))]).fill(l);
        Named(&[(&b"level_name"[..], Text(click.level)), (b"hint", Text(click.hint))]).fill(l);
        Named(&[(&b"object_id"[..], f64::from(click.object)), (b"lvid", f64::from(cell)), (b"gvid", f64::from(vertex))]).fill(l);
        Here
    });
    ask::tell(c"_G.COnRightClickMap", (window::<Menu>(menu), about));
}
pub(super) unsafe fn tell_owner(object: u16, level: Name) {
    ask::tell(c"pda.set_map_spot_context", (f64::from(object), Text(level)));
}
pub(super) unsafe fn tell_clicked(menu: Face) {
    ask::tell(c"pda.property_box_clicked", (window::<Menu>(menu),));
}

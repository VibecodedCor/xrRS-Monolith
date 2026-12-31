//! What scripts ask about what is seen and where: places on the screen and in the world (`game.world2ui`, `game.ui2world`), what
//! somebody aims at (`level.get_target_obj` and the like), and what is near (`level.nearest_object`, `level.iterate_nearest`).

use super::bind::offer::{free, offer_in, Answer, Any, Argument, ByValue, Choice, Here, LuaFunction, New, Nothing, Out, Pointer, With};
use super::lua::{lua, State, TABLE};
use super::on_level::own_eyes;
use super::rays::object_for_scripts;
use super::records::GameObject;
use super::screen::{ToScreen, ToWorld, SCREEN};
use super::surroundings::say;
use super::world;
use crate::area::{self, target};
use crate::engine_device::{data, spaces::hands_space};
use crate::environment::Environment;
use crate::frame_numbers::FrameNumbers;
use crate::interface::overlay::xr_rs_overlay_ahead;
use crate::items::hud_item::Pick;
use crate::items::on_screen::Hands;
use crate::math::{Vec2, Vec3};
use crate::object::Object;
use crate::stalkers::level_covers::covers_near;
use crate::the_level;

fn log(line: &str) {
    say(&[line.as_bytes()]);
}

/// The camera of this frame
unsafe fn camera<'a>() -> &'a FrameNumbers {
    &(*data()).numbers
}

// ---- the screen ----

unsafe fn on_screen(at: Vec3, in_hands: bool, anywhere: bool) -> Vec3 {
    let seen = if in_hands { camera().full_hud } else { camera().full };
    let mut question = ToScreen { seen, at, size: (*data()).size, anywhere: anywhere.into(), place: Vec3::ZERO };
    question.decide();
    question.place
}

unsafe fn to_screen(ByValue(at): ByValue<Vec3>, in_hands: bool, anywhere: bool) -> Vec3 {
    on_screen(at, in_hands, anywhere)
}

/// A new list with all places of another, up to the first that is none
unsafe fn many_to_screen(l: *mut State, places: Any, in_hands: bool, anywhere: bool) -> Here {
    let lua = lua();
    (lua.createtable)(l, 0, 0);
    if (lua.kind)(l, places.at) != TABLE {
        log("!world2ui_many: argument is not a table");
        return Here;
    }
    for i in 1.. {
        (lua.pushnumber)(l, f64::from(i));
        (lua.gettable)(l, places.at);
        let there = ByValue::<Vec3>::fits(l, -1) >= 0;
        if !there {
            lua.pop(l, 1);
            break;
        }
        let ByValue(at) = ByValue::<Vec3>::get(l, -1);
        lua.pop(l, 1);
        New(on_screen(at, in_hands, anywhere)).give(l);
        (lua.rawseti)(l, -2, i);
    }
    Here
}

/// No object
const NOBODY: u16 = u16::MAX;

/// What is seen at a place on the screen, and whose it is
unsafe fn to_world(at: Vec2, anywhere: bool) -> (New<Vec3>, f64) {
    if !anywhere && (at.x < 0.0 || at.x > SCREEN.x || at.y < 0.0 || at.y > SCREEN.y) {
        return (New(Vec3::ZERO), NOBODY.into());
    }
    let (view, none) = (camera(), Vec3::ZERO);
    let mut question = ToWorld { seen: view.full, at, eye: view.position, near: view.near, place: none, way: none, start: none };
    question.decide();
    // As far as anything is seen, past the player
    let player = crate::creatures::player().map_or(core::ptr::null_mut(), Object::address);
    let far = Environment::look_now().far_plane;
    let Some(hit) = area::pick(question.start, question.way, far, target::OBJECT | target::STATIC, &[player]) else {
        return (New(question.place), NOBODY.into());
    };
    let whose = Object::new(hit.object).map_or(NOBODY, Object::id);
    (New(question.start.mad(question.way, hit.range)), whose.into())
}

// ---- what somebody aims at ----

/// What a ray has hit that the game sends out in each frame: from the camera, the right hand, the left hand, the player. None if nothing is
/// there that aims
pub(super) unsafe fn target<'a>(Choice(who): Choice) -> Result<Option<&'a mut Pick>, &'static str> {
    let of_hand = |hand| Hands::now().and_then(|hands| hands.pick_of(hand));
    let ahead = || &mut *xr_rs_overlay_ahead();
    Ok(match who {
        0 => Some(ahead()),
        1 => of_hand(0),
        2 => of_hand(1),
        // `CActor::GetPick`
        3 => Some(of_hand(0).or_else(|| of_hand(1)).unwrap_or_else(ahead)),
        _ => return Err("get_target: there are only the targets of trace_targets"),
    })
}

const CAMERA: Choice = Choice(0);

unsafe fn target_object(who: Choice) -> Result<Pointer<GameObject>, &'static str> {
    Ok(object_for_scripts(target(who)?.map_or(core::ptr::null_mut(), |pick| pick.object())))
}

unsafe fn target_distance(who: Choice) -> Result<f32, &'static str> {
    Ok(target(who)?.map_or(0.0, |pick| pick.hit))
}

/// The number of the bone or of the triangle
unsafe fn target_element(who: Choice) -> Result<f64, &'static str> {
    Ok(f64::from(target(who)?.map_or(0, |pick| pick.found().element as u32)))
}

unsafe fn target_place(who: Choice) -> Result<New<Vec3>, &'static str> {
    Ok(New(target(who)?.map_or(Vec3::ZERO, |pick| {
        let mut from = pick.barrel;
        if own_eyes() {
            // Places in the hands are others than in the world.
            hands_space(false).matrix(&mut from);
        }
        from.c.mad(from.k, pick.hit)
    })))
}

// ---- what is near ----

/// All objects around a place, not in order
fn near(from: Vec3, radius: f32) -> Vec<Object> {
    area::touching(from, radius)
}

/// Asks a function about each object, the nearest first, until it says to stop.
unsafe fn ask_near(from: Vec3, radius: f32, function: LuaFunction) {
    if !the_level::is_there() {
        return;
    }
    let mut all = near(from, radius);
    all.sort_by(|a, b| a.position().distance_to_sqr(from).total_cmp(&b.position().distance_to_sqr(from)));
    for it in all {
        if function.ask((it.for_scripts(),)) {
            break;
        }
    }
}

/// `class`: the number of the class that is wanted, below 0 for any
unsafe fn nearest(from: Vec3, radius: f32, class: i32) -> (Pointer<GameObject>, f32) {
    let nothing = (Pointer(core::ptr::null_mut()), 0.0);
    if !the_level::is_there() {
        return nothing;
    }
    if radius <= 0.0 {
        log(&format!("!nearest_object: bad radius {radius:.6}"));
        return nothing;
    }
    let mut all = near(from, radius);
    all.retain(|it| class < 0 || (*it.life()).script_class == class);
    let places: Vec<Vec3> = all.iter().map(|it| it.position()).collect();
    world::nearest(&places, from).map_or(nothing, |(i, distance)| (all[i].for_scripts(), distance))
}

/// The places as keys
unsafe fn covers(l: *mut State, from: Vec3, radius: f32) -> Here {
    let all = covers_near(from, radius);
    (lua().createtable)(l, 0, 0);
    for place in all {
        (lua().pushnumber)(l, f64::from(place));
        (lua().pushboolean)(l, 1);
        (lua().rawset)(l, -3);
    }
    Here
}

/// # Safety
/// Lua is there.
pub(super) unsafe fn offer(l: *mut State) {
    let flat = |at: Vec3| Vec2::new(at.x, at.y);
    offer_in(l, c"game", &[
        (c"world2ui", free(|at: ByValue<Vec3>, in_hands: bool, anywhere: bool| {
            let at = unsafe { to_screen(at, in_hands, anywhere) };
            New(Vec2::new(at.x, at.y))
        })),
        (c"world2ui_with_depth", free(|at: ByValue<Vec3>, in_hands: bool, anywhere: bool| New(unsafe { to_screen(at, in_hands, anywhere) }))),
        (c"world2ui_many", free(|places: Any, in_hands: bool, anywhere: bool| With(move |l| unsafe { many_to_screen(l, places, in_hands, anywhere) }))),
        (c"ui2world", free(|at: ByValue<Vec2>| unsafe { to_world(at.0, false) })),
        (c"ui2world", free(move |at: Out<Vec3>| unsafe { to_world(flat(*at.0), false) })),
        (c"ui2world_offscreen", free(|at: ByValue<Vec2>| unsafe { to_world(at.0, true) })),
        (c"ui2world_offscreen", free(move |at: Out<Vec3>| unsafe { to_world(flat(*at.0), true) })),
    ]);
    offer_in(l, c"level", &[
        (c"get_target_obj", free(|| unsafe { target_object(CAMERA) })),
        (c"get_target_obj", free(|who: Choice| unsafe { target_object(who) })),
        (c"get_target_dist", free(|| unsafe { target_distance(CAMERA) })),
        (c"get_target_dist", free(|who: Choice| unsafe { target_distance(who) })),
        (c"get_target_element", free(|| unsafe { target_element(CAMERA) })),
        (c"get_target_element", free(|who: Choice| unsafe { target_element(who) })),
        (c"get_target_pos", free(|| unsafe { target_place(CAMERA) })),
        (c"get_target_pos", free(|who: Choice| unsafe { target_place(who) })),
        (c"iterate_nearest", free(|from: Vec3, radius: f32, function: LuaFunction| unsafe {
            ask_near(from, radius, function);
            Nothing
        })),
        (c"nearest_object", free(|from: Vec3, radius: f32| unsafe { nearest(from, radius, -1) })),
        (c"nearest_object", free(|from: Vec3, radius: f32, class: i32| unsafe { nearest(from, radius, class) })),
        (c"get_nearby_covers", free(|from: Vec3, radius: f32| With(move |l| unsafe { covers(l, from, radius) }))),
    ]);
}

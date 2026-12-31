//! What scripts do with the player's hands on the screen: `game.play_hud_anm`, `game.set_hud_offset` and the like, and the
//! tool that finds places for things in the hands (`hud_adjust`).
//!
//! The hands are [`WholeHands`].

use super::bind::offer::{free, known, offer_in, offer_to_all, overload, Answer, Any, New, Nothing, Pointer, Text, With};
use super::bind::whole::Whole;
use super::added_motions;
use super::lua::{lua, State, BOOLEAN, STRING, TABLE};
use super::records::GameObject;
use super::surroundings::say;
use crate::items::both_hands::{NewLayer, WholeHands, RIGHT};
use crate::file_system::game::files;
use crate::graphics::hands::{self as models, Marks};
use crate::graphics::motion_file::Interval;
use crate::items::hand_calls::Hand;
use crate::items::hands_game::let_layers;
use crate::items::hand_models::{Model, NO_MOTION};
use crate::items::on_screen::Hands;
use crate::math::{Matrix, Vec3};
use core::ffi::{c_int, CStr};
use core::ptr::{null, null_mut};
use std::ffi::CString;

// Scripts get them, and only the engine makes them.
known!(WholeHands = "player_hud@");

fn log(line: &[&[u8]]) {
    say(line);
}

unsafe fn hands<'a>() -> Option<&'a mut WholeHands> {
    screen().and_then(|hands| hands.0.as_mut())
}

/// The same for what asks the game
fn screen() -> Option<Hands> {
    Hands::now()
}

fn cstr<'a>(text: Text) -> &'a CStr {
    if text.0.is_null() { c"" } else { unsafe { CStr::from_ptr(text.0) } }
}

/// Does something with a hand: 0 is the right one, 1 the left one, 2 both. For another number, and without hands, nothing
/// happens.
unsafe fn with(function: &str, part: u8, act: impl FnOnce(&mut WholeHands, u32)) -> Nothing {
    if let Some(hands) = hands() {
        if part > 2 {
            log(&[format!("!{function} called with part {part}, must be 0, 1 or 2").as_bytes()]);
        } else {
            act(hands, part.into());
        }
    }
    Nothing
}

unsafe fn each(act: impl FnOnce(&mut WholeHands)) -> Nothing {
    hands().map(act);
    Nothing
}

fn finite(x: f32) -> bool {
    x.is_finite()
}

// ---- layers and places ----

unsafe fn play(name: Text, part: u8, speed: f32, power: f32, loops: bool, goes_on: bool, pivot: Text) -> Nothing {
    each(|h| h.play_layer(&NewLayer { name: name.0, pivot: pivot.0, part: part.into(), speed, power, loops, goes_on }))
}

unsafe fn state(name: Text) -> (bool, bool, f32) {
    match hands().and_then(|h| h.layer_state(cstr(name))) {
        Some((on, amount)) => (true, on, amount),
        None => (false, false, 0.0),
    }
}

unsafe fn weigh_sway(part: u8, of_hands: f32, of_item: f32, own: f32) -> Nothing {
    let Some(hands) = hands() else { return Nothing };
    if part > 2 || of_hands < 0.0 || of_item < 0.0 || own < 0.0 || !finite(of_hands + of_item + own) {
        log(&[format!(
            "!set_hud_sway called with part {part} and weights {of_hands:.3} {of_item:.3} {own:.3}, part must be 0, 1 or 2 and weights finite and not negative"
        ).as_bytes()]);
    } else {
        hands.weigh_sway(part.into(), Vec3::new(of_hands, of_item, own));
    }
    Nothing
}

unsafe fn sway_as(part: u8, section: Text) -> Nothing {
    with("set_hud_sway_section", part, |hands, part| {
        let name = cstr(section);
        if name.is_empty() || !hands.game.has_section(name) {
            log(&[b"!set_hud_sway_section called with missing section [", name.to_bytes(), b"]"]);
            return;
        }
        hands.sway_as(part, name);
    })
}

/// `clampr`, which leaves what is no number
fn part_of_one(x: f32) -> f32 {
    if x < 0.0 { 0.0 } else if x > 1.0 { 1.0 } else { x }
}

unsafe fn held(place: u16) -> Pointer<GameObject> {
    let nothing = Pointer(core::ptr::null_mut());
    let Some(hands) = hands() else { return nothing };
    if place > 2 {
        log(&[format!("!hud_attached_item called with slot {place}, must be 0, 1 or 2").as_bytes()]);
        return nothing;
    }
    hands.seen.items[usize::from(place)].as_ref().map_or(nothing, |item| Hand::new(item.owner).it().object.map_or(Pointer(core::ptr::null_mut()), |object| object.for_scripts()))
}

unsafe fn needs_layers(hand: u8) -> bool {
    let Some(hands) = screen() else { return false };
    if hand > 1 {
        log(&[format!("!hud_needs_blend called with part {hand}, must be 0 or 1").as_bytes()]);
        return false;
    }
    hands.needs_layers(hand.into())
}

unsafe fn has_file(name: Text) -> bool {
    if cstr(name).is_empty() {
        log(&[b"!hud_anm_exists called with an empty name"]);
        return false;
    }
    let name = cstr(name).to_bytes();
    files().exists(Some(c"$level$"), name) || files().exists(Some(c"$game_anims$"), name)
}

/// Anything but yes or no: as the console says
unsafe fn let_move(how: Any) -> Nothing {
    let how = match (lua().kind)(how.l, how.at) {
        BOOLEAN => (lua().toboolean)(how.l, how.at),
        _ => -1,
    };
    let_layers(how);
    if let Some(hands) = screen() {
        hands.look_how_it_moves();
    }
    Nothing
}

unsafe fn set_bare(section: Any) -> bool {
    let is_text = (lua().kind)(section.l, section.at) == STRING;
    let section = if is_text { Text((lua().tolstring)(section.l, section.at, core::ptr::null_mut())) } else { Text(null()) };
    screen().is_some_and(|hands| hands.set_bare(cstr(section)))
}

// ---- motions ----

unsafe fn has_motion(section: Text, name: Text) -> bool {
    let Some(hands) = screen() else { return false };
    let model = (*hands.0).seen.models[RIGHT];
    if model.is_null() {
        return false;
    }
    if cstr(section).is_empty() || cstr(name).is_empty() {
        log(&[b"!hud_motion_exists called with an empty section or motion name"]);
        return false;
    }
    if !(*hands.0).game.has_section(cstr(section)) {
        log(&[b"!hud_motion_exists section [", cstr(section).to_bytes(), b"] does not exist"]);
        return false;
    }
    let motion = hands.motions(cstr(section)).find(cstr(name));
    motion.is_some_and(|m| !m.variants().is_empty() && ((*hands.0).models.find)(model, m.base()) != NO_MOTION)
}

/// `what` as `key` of the table at the top
unsafe fn set(l: *mut State, key: &[u8], what: impl Answer) {
    lua().push(l, key);
    what.give(l);
    (lua().rawset)(l, -3);
}

/// Leaves a new table with what `fill` puts into it, which must not have anything to drop while it asks Lua for something that
/// can fail.
unsafe fn table(l: *mut State, fill: impl FnOnce()) -> Here {
    (lua().createtable)(l, 0, 0);
    fill();
    Here
}

/// It is on the stack already.
struct Here;

impl Answer for Here {
    unsafe fn give(self, _: *mut State) -> c_int {
        1
    }
}

unsafe fn list_motions(l: *mut State, section: Text) -> Here {
    table(l, || {
        let Some(hands) = screen() else { return };
        let model = (*hands.0).seen.models[RIGHT];
        for motion in hands.motions(cstr(section)).list() {
            (lua().pushstring)(l, motion.alias());
            table(l, || {
                set(l, b"base", Text(motion.base()));
                set(l, b"item", Text(motion.of_item()));
                set(l, b"speed", motion.speed);
                if let Some(first) = motion.variants().first().filter(|_| !model.is_null()) {
                    set(l, b"base_speed", hands.info(first.id).speed);
                }
            });
            (lua().rawset)(l, -3);
        }
    })
}

/// The motion of the hands that has this name
unsafe fn named(function: &str, name: Text) -> Option<(Model, u32)> {
    let hands = hands()?;
    let model = hands.seen.models[RIGHT];
    if model.is_null() {
        return None;
    }
    let motion = (hands.models.find)(model, cstr(name).as_ptr());
    if motion == NO_MOTION {
        log(&[b"[", function.as_bytes(), b"] animation ", cstr(name).to_bytes(), b" does not exist!"]);
        return None;
    }
    Some((model, motion))
}

unsafe fn right_model() -> Option<models::Moves> {
    hands().map(|hands| hands.seen.models[RIGHT].cast()).filter(|model: &models::Moves| !model.is_null())
}

/// A name for one more motion of the hands and of an item with this section
unsafe fn load_motion(section: Text, alias: Text, of_hands: Text, of_item: Text) -> bool {
    let Some(hands) = hands() else { return false };
    if !hands.game.has_section(cstr(section)) {
        log(&[b"!load_motion section [", cstr(section).to_bytes(), b"] does not exist"]);
        return false;
    }
    added_motions::load_for(cstr(section), alias, of_hands, of_item)
}

unsafe fn marks(l: *mut State, name: Text) -> Here {
    table(l, || {
        let Some((model, motion)) = named("get_hand_motion_marks", name) else { return };
        for mark in models::all_marks(model.cast(), motion) {
            if mark.times().is_empty() {
                continue;
            }
            (lua().pushstring)(l, mark.name());
            table(l, || {
                for (k, time) in mark.times().iter().enumerate() {
                    table(l, || {
                        set(l, b"begin", time[0]);
                        set(l, b"end", time[1]);
                    });
                    (lua().rawseti)(l, -2, k as c_int + 1);
                }
            });
            (lua().rawset)(l, -3);
        }
    })
}

/// The marks in a table: by name, each a list of times with `begin` and `end`. What is no table in there does not count, and
/// neither does a mark without times. Leaves Lua's stack as it was.
unsafe fn read_marks(l: *mut State, at: c_int) -> Result<Vec<(CString, Vec<Interval>)>, &'static str> {
    let lua = lua();
    let mut marks = Vec::new();
    (lua.pushnil)(l);
    while (lua.next)(l, at) != 0 {
        if (lua.kind)(l, -1) == TABLE {
            // A copy, since a number becomes a text there, and the loop needs it as it was
            (lua.pushvalue)(l, -2);
            let Some(name) = lua.text(l, -1).map(<[u8]>::to_owned) else {
                return Err("set_hand_motion_marks: the name of a mark is no text");
            };
            lua.pop(l, 1);
            let mut times = Vec::new();
            (lua.pushnil)(l);
            while (lua.next)(l, -2) != 0 {
                if (lua.kind)(l, -1) == TABLE {
                    let mut time = [0.0; 2];
                    for (key, to) in [&b"begin"[..], b"end"].into_iter().zip(&mut time) {
                        lua.push(l, key);
                        (lua.gettable)(l, -2);
                        *to = (lua.tonumber)(l, -1) as f32;
                        lua.pop(l, 1);
                    }
                    times.push(time);
                }
                lua.pop(l, 1);
            }
            if !times.is_empty() {
                marks.push((CString::new(name).unwrap_or_default(), times));
            }
        }
        lua.pop(l, 1);
    }
    Ok(marks)
}

unsafe fn set_marks(name: Text, table: Any) -> Result<Nothing, &'static str> {
    if (lua().kind)(table.l, table.at) != TABLE {
        return Ok(Nothing);
    }
    let Some((model, motion)) = named("set_hand_motion_marks", name) else { return Ok(Nothing) };
    let kept = read_marks(table.l, table.at)?;
    let marks: Vec<Marks> = kept.iter().map(|(name, times)| Marks::new(name, times)).collect();
    models::set_marks(model.cast(), motion, &marks);
    Ok(Nothing)
}

// ---- the tool ----

/// `hud_adjust.set_vector`. `which`: 0 to 9 how the hands are held, 10 where shots leave (place and direction), 11 where the
/// cases do, 12 the item, 20 a screen on it. `part`: 0 the place, 1 the turn
unsafe fn set_vector(part: i32, which: i32, x: f32, y: f32, z: f32) -> Nothing {
    each(|hands| {
        let tool = &mut hands.seen.tool;
        let (Ok(part), Ok(which)) = (usize::try_from(part), usize::try_from(which)) else { return };
        let mut to = Vec3::new(x, y, z);
        let at = match which {
            20 => {
                if part == 1 {
                    to = Vec3::new(x * DEGREE, y * DEGREE, z * DEGREE);
                }
                tool.screen.get_mut(part)
            }
            10 | 11 => tool.points.get_mut(part).map(|p| &mut p[which - 10]),
            12 => tool.item.get_mut(part),
            _ => tool.offsets.get_mut(part).and_then(|o| o.get_mut(which)),
        };
        if let Some(at) = at {
            *at = to;
        }
    })
}
const DEGREE: f32 = core::f32::consts::PI / 180.0;

unsafe fn set_value(name: Text, value: f32) -> Nothing {
    each(|hands| {
        let tool = &mut hands.seen.tool;
        match cstr(name).to_bytes() {
            b"scope_zoom_factor" => tool.zoom[0] = value,
            b"gl_zoom_factor" => tool.zoom[1] = value,
            b"scope_zoom_factor_alt" => tool.zoom[2] = value,
            b"attach_scale" => tool.scale = value,
            _ => {}
        }
    })
}

unsafe fn set_held_offset(part: i32, which: i32, to: Vec3) -> Nothing {
    if let Some(item) = hands().and_then(|hands| hands.seen.items[RIGHT].as_mut()) {
        let at = usize::try_from(part).ok().and_then(|part| item.measures.hands_offset.get_mut(part));
        if let Some(at) = at.and_then(|o| o.get_mut(usize::try_from(which).ok()?)) {
            *at = to;
        }
    }
    Nothing
}

/// The bone that is the hand itself, of the right arm or the left one
fn hand_bone(hand: u8) -> Option<usize> {
    [7, 3].get(usize::from(hand)).copied()
}

unsafe fn set_target(hand: u8, to: Matrix) -> Nothing {
    each(|hands| {
        if let Some(bone) = hand_bone(hand) {
            let reached = &mut hands.seen.reached[bone];
            (reached.place, reached.on) = (to, true);
        }
    })
}

unsafe fn let_reach(hand: u8, on: bool) -> Nothing {
    each(|hands| {
        let changed = hands.let_reach(hand.into(), on);
        let arms = (0..2).filter(|arm| changed & 1 << arm != 0).map(|arm| hands.seen.models[1 - arm]);
        arms.filter(|model| !model.is_null()).for_each(|model| (hands.models.changed)(model));
    })
}

/// # Safety
/// Lua is there.
pub(super) unsafe fn offer(l: *mut State) {
    type H = *mut WholeHands;
    Whole::<WholeHands>::new(c"player_hud")
        .functions(vec![
            (c"set_hands", vec![overload(|h: H, section: Text| {
                Hands(h).load_by_script(cstr(section));
                Nothing
            })]),
            (c"reset_hands", vec![overload(|h: H| {
                Hands(h).load_again();
                Nothing
            })]),
            (c"section_name", vec![overload(|h: H| Text(Hands(h).section().as_ptr()))]),
            (c"set_hands_visuals", vec![overload(|h: H, right: Text, left: Text| Hands(h).wear_models(cstr(right), cstr(left)))]),
        ])
        .register(l, None);
    offer_to_all(l, &[(c"get_player_hud", free(|| Pointer(screen().map_or(null_mut(), |hands| hands.0))))]);
    offer_in(l, c"game", &[
        (c"play_hud_anm", free(|name: Text, part: u8, speed: f32, power: f32, loops: bool, goes_on: bool, pivot: Text| unsafe {
            play(name, part, speed, power, loops, goes_on, pivot)
        })),
        (c"stop_hud_anm", free(|name: Text, at_once: bool| unsafe { each(|h| h.stop_layer(cstr(name), at_once, 0.0)) })),
        (c"stop_hud_anm_fade", free(|name: Text, at_once: bool, fade: f32| unsafe {
            each(|h| h.stop_layer(cstr(name), at_once, fade / 1000.0))
        })),
        (c"stop_all_hud_anms", free(|at_once: bool| unsafe { each(|h| h.stop_layers(at_once)) })),
        (c"set_hud_anm_time", free(|name: Text, time: f32| unsafe { hands().map_or(0.0, |h| h.hurry_layer(cstr(name), time)) })),
        (c"hud_anm_state", free(|name: Text| unsafe { state(name) })),
        (c"hud_anm_exists", free(|name: Text| unsafe { has_file(name) })),
        // The place in metres and the turn in degrees, which take some milliseconds
        (c"set_hud_offset", free(|part: u8, x: f32, y: f32, z: f32, pitch: f32, yaw: f32, roll: f32, fade: f32| unsafe {
            with("set_hud_offset", part, |h, part| h.move_hand(part, Vec3::new(x, y, z), Vec3::new(yaw, pitch, roll), fade / 1000.0))
        })),
        (c"clear_hud_offset", free(|part: u8, fade: f32| unsafe { with("clear_hud_offset", part, |h, part| h.move_back(part, fade / 1000.0)) })),
        (c"set_hud_motion_freelook", free(|part: u8, keeps: bool| unsafe {
            with("set_hud_motion_freelook", part, |h, part| h.keep_look(part, keeps))
        })),
        (c"set_hud_sway", free(|part: u8, of_hands: f32, of_item: f32, own: f32| unsafe { weigh_sway(part, of_hands, of_item, own) })),
        (c"set_hud_sway_section", free(|part: u8, section: Text| unsafe { sway_as(part, section) })),
        (c"clear_hud_sway", free(|part: u8| unsafe { with("clear_hud_sway", part, |h, part| h.usual_sway(part)) })),
        (c"set_hud_motion_lock", free(|target: f32, time: f32| unsafe {
            each(|h| (h.seen.script_lock_target, h.seen.script_lock_time) = (part_of_one(target), time))
        })),
        (c"hud_motion_part", free(|| unsafe { hands().map(|h| h.seen.script_part).filter(|part| *part < 3).map(f32::from) })),
        (c"hud_motion_exists", free(|section: Text, name: Text| unsafe { has_motion(section, name) })),
        (c"hud_needs_blend", free(|hand: u8| unsafe { needs_layers(hand) })),
        (c"hud_attached_item", free(|place: u16| unsafe { held(place) })),
        (c"set_blend_move_anims_override", free(|how: Any| unsafe { let_move(how) })),
        (c"set_bare_hands", free(|section: Any| unsafe { set_bare(section) })),
        (c"get_bare_hands", free(|| unsafe { screen().and_then(Hands::bare_section).map(|name| Text(name.as_ptr())) })),
        (c"list_hand_motions", free(|section: Text| With(move |l| unsafe { list_motions(l, section) }))),
        (c"get_hand_motion_marks", free(|name: Text| With(move |l| unsafe { marks(l, name) }))),
        (c"set_hand_motion_marks", free(|name: Text, table: Any| unsafe { set_marks(name, table) })),
        (c"list_hand_motions_total", free(|| unsafe { added_motions::list(right_model()) })),
        (c"get_hand_motion_flags", free(|name: Text| unsafe {
            named("get_hand_motion_flags", name);
            added_motions::flags(right_model(), name)
        })),
        (c"set_hand_motion_flags", free(|name: Text, flags: u16, instead: bool| unsafe {
            named("set_hand_motion_flags", name).is_some() && added_motions::set_flags(right_model(), name, flags, instead)
        })),
        (c"load_motion", free(|section: Text, alias: Text, of_hands: Text, of_item: Text| unsafe { load_motion(section, alias, of_hands, of_item) })),
    ]);
    offer_in(l, c"hud_adjust", &[
        (c"enabled", free(|on: bool| unsafe { each(|h| h.seen.tool.on = on) })),
        (c"set_vector", free(|part: i32, which: i32, x: f32, y: f32, z: f32| unsafe { set_vector(part, which, x, y, z) })),
        (c"set_value", free(|name: Text, value: f32| unsafe { set_value(name, value) })),
        (c"set_hud_offset", free(|part: i32, which: i32, x: f32, y: f32, z: f32| unsafe { set_held_offset(part, which, Vec3::new(x, y, z)) })),
        (c"set_hud_offset", free(|part: i32, which: i32, to: Vec3| unsafe { set_held_offset(part, which, to) })),
        (c"get_hud_transform", free(|| New(unsafe { hands().map_or(Matrix::IDENTITY, |h| h.seen.place[1]) }))),
        (c"set_hand_target_transform", free(|hand: u8, to: Matrix| unsafe { set_target(hand, to) })),
        (c"set_hand_target_enabled", free(|hand: u8, on: bool| unsafe {
            each(|h| hand_bone(hand).into_iter().for_each(|bone| h.seen.reached[bone].on = on))
        })),
        (c"get_hand_target_enabled", free(|hand: u8| unsafe { hands().is_some_and(|h| hand_bone(hand).is_some_and(|bone| h.seen.reached[bone].on)) })),
        (c"set_arm_ik_enabled", free(|hand: u8, on: bool| unsafe { let_reach(hand, on) })),
        (c"get_arm_ik_enabled", free(|hand: u8| unsafe { hands().is_some_and(|h| hand < 2 && h.seen.arms[1 - usize::from(hand)].enabled) })),
    ]);
}

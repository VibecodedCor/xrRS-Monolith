//! The rest of what scripts do on a level (module `level`): objects and who the player looks through, calls that wait for a condition,
//! what the screen shows, keys, effects of the camera, things attached to the level, sounds and ways. And what the game counts for the
//! player (`actor_stats`). What only the player and the windows can do is C++ still.

use crate::file_system::game::files;
use super::calls::Callback;
use super::bind::offer::{free, known, offer_in, Any, Argument, Choice, LuaFunction, New, Nothing, Out, Pointer, Text, There, With};
use super::bind::whole::Whole;
use super::lua::{lua, State, FUNCTION, NIL};
use super::owners::Try;
use super::player::Attachment;
use super::records::GameObject;
use super::rays::object_for_scripts;
use super::objects::there;
use super::engine::engine;
use super::surroundings::{level, say, told};
use super::times::Time;
use super::windows::Dialog;
use super::world;
use crate::alife::known;
use crate::attached::{self, family, life, owner};
use crate::camera_lists::{self, ffi::*, CameraWork, Cameras, PictureWork};
use crate::game_settings::{flags::{AF_GODMODE_RT, HUD_CROSSHAIR_RT, HUD_WEAPON_RT2}, psActorFlags, psHUD_Flags};
use crate::input::owner::xr_rs_input_let_all_go;
use crate::input::devices;
use crate::interface::window_tree::Face;
use crate::key_bindings::FIRST_BUTTON;
use crate::interface::game_windows;
use crate::level_input::{g_bDisableAllInput, xr_rs_level_input, Input};
use crate::graphics::picture_list::xr_rs_pictures_size_of;
use crate::game_server::xr_rs_server_message;
use crate::object::Object;
use crate::player::Player;
use crate::text_and_console::settings::Setting;
use crate::things::{xr_rs_level_looks_through, xr_rs_players};
use crate::view_effects::{ffi::StrengthOf, parts::Picture};
use crate::{the_game, the_level};
use crate::leftovers::calls::{self, Asked};
use crate::leftovers::spawn_waits;
use crate::ltx::{get_item, get_item_count};
use crate::math::{Vec2, Vec3};
use crate::navigation::paths_ffi::{self, paths};
use crate::net_packet::NetPacket;
use core::ffi::{c_int, CStr};
use core::ptr::null_mut;
use core::sync::atomic::Ordering::Relaxed;
use std::ffi::CString;

/// `CPatrolPath`. Scripts have no class for it, so that all they can give is nil.
pub struct Way([u8; 0]);
/// How a screenshot is packed, `IRender_interface::DxEncoding`
pub struct PictureKinds;
known!(Way = "CPatrolPath@", PictureKinds);

pub(super) const NO_PLAYER: &str = "there is no player now";

/// Through whose eyes the game is seen, if that is the player
unsafe fn seen() -> Option<Player> {
    Object::new(xr_rs_players[1].load(Relaxed)).and_then(Player::of)
}

/// What scripts know the object with this number as, or null
pub(crate) unsafe fn object(id: u16) -> Pointer<GameObject> {
    crate::whole::game().find_any(id).map_or(Pointer(null_mut()), |object| object.for_scripts())
}

/// When the story began
pub(crate) unsafe fn start_time() -> u64 {
    the_game::time(the_game::Time::Start).unwrap_or_default()
}

/// Does the player see through their own eyes?
pub(super) unsafe fn own_eyes() -> bool {
    Player::current().is_some_and(|player| player.looks_out())
}

/// The camera of the player goes where a script says.
pub(super) unsafe fn follow(at: Vec3, turn: Vec3, smoothing: u32, shows_hands: bool, moves_hands: bool) -> Try<Nothing> {
    player()?.placed_camera().follow(at, turn, smoothing, shows_hands, moves_hands);
    DONE
}

fn player() -> Try<Player> {
    Player::current().ok_or(NO_PLAYER)
}
/// The camera of the player, and what changes its picture
unsafe fn cameras() -> Try<&'static Cameras> {
    camera_lists::of_player().ok_or(NO_PLAYER)
}

const MOUSE_1: i32 = FIRST_BUTTON;
const MOUSE_2: i32 = FIRST_BUTTON + 1;

/// A key as if the player pressed it. The buttons of a mouse for the left hand are the other way round.
unsafe fn key(what: Input, key: i32) -> Try<Nothing> {
    level()?;
    let key = match key {
        MOUSE_1 if devices::swapped() => MOUSE_2,
        MOUSE_2 if devices::swapped() => MOUSE_1,
        key => key,
    };
    xr_rs_level_input(what, key, 0);
    DONE
}

/// `cefDemo`
const DEMO: i32 = 0;

const DONE: Try<Nothing> = Ok(Nothing);

// ---- objects ----

/// `level.object_by_id` without a number
unsafe fn no_number() -> Pointer<GameObject> {
    say(&[b"!WARNING : level.object_by_id(nil) called!"]);
    engine().print_stack();
    Pointer(core::ptr::null_mut())
}

unsafe fn object_by(value: Any) -> Try<Pointer<GameObject>> {
    if (lua().kind)(value.l, value.at) == NIL {
        return Ok(no_number());
    }
    // "11" is a number too, and what is none is 0
    level()?;
    Ok(object(u16::get(value.l, value.at)))
}

// ---- calls that wait ----

/// The names stand for functions of the object as they are now.
unsafe fn add_call_by_name(l: *mut State, object: Any, condition: Text, action: Text) -> Try<Nothing> {
    level()?;
    for name in [condition, action] {
        (lua().pushstring)(l, name.0);
        (lua().gettable)(l, object.at);
        if !matches!((lua().kind)(l, -1), NIL | FUNCTION) {
            return Err("level.add_call: the object has something else than a function by this name");
        }
    }
    let top = (lua().gettop)(l);
    Asked { object: object.at, condition: top - 1, action: top }.add(l, true);
    DONE
}

// ---- what the screen shows ----

fn set_flag(flags: &Setting<u32>, flag: u32, on: bool) {
    flags.set(if on { flags.get() | flag } else { flags.get() & !flag });
}

unsafe fn hide_indicators(dialogs_too: bool) -> Nothing {
    if let Some(windows) = game_windows::now() {
        if dialogs_too {
            windows.hide_dialogs();
        }
        windows.show_display(false);
        set_flag(&psHUD_Flags, HUD_CROSSHAIR_RT, false);
        if !dialogs_too {
            windows.dialogs().display_hidden();
        }
    }
    set_flag(&psActorFlags, AF_GODMODE_RT, true);
    Nothing
}

/// The keys of the player, for scripts and for the engine
///
/// # Safety
/// The level is offered.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_script_input(on: bool) {
    if !on {
        xr_rs_input_let_all_go();
    }
    g_bDisableAllInput.store(!on, Relaxed);
}

/// The same for what the screen shows
///
/// # Safety
/// The level is offered.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_script_indicators(on: bool) {
    if on {
        show_indicators();
    } else {
        hide_indicators(true);
    }
}

unsafe fn show_indicators() -> Nothing {
    if let Some(windows) = game_windows::now() {
        windows.show_display(true);
        set_flag(&psHUD_Flags, HUD_CROSSHAIR_RT, true);
    }
    set_flag(&psActorFlags, AF_GODMODE_RT, false);
    Nothing
}

unsafe fn texture_size(name: Text) -> New<Vec2> {
    New(told(Vec2::new(0.0, 0.0), |size| {
        if name.0.is_null() || *name.0 == 0 {
            say(&[b"!get_texture_size: empty texture name"]);
        } else {
            xr_rs_pictures_size_of(name.0, size);
        }
    }))
}

unsafe fn screenshot(path: Text, size: Vec2, format: i32) {
    #[cfg(windows)]
    crate::graphics::game::screenshot_for_script(path.c_str(), [size.x, size.y], format);
    #[cfg(not(windows))]
    let _ = (path, size, format);
}

// ---- sounds ----

/// Names of files that are longer do not exist.
const PATH: usize = 520;

/// Tells the script each sound that there is: for `a,b` first `a.ogg` and `b.ogg`, as `a,b`, and then `a0.ogg` and so on by their names.
unsafe fn each_sound(names: Text, most: u32, l: *mut State, function: c_int, object: c_int) -> Nothing {
    let each = Callback::at(l, function, object);
    let tell = |name: &CStr| Callback::call(&raw const each, (Text(name.as_ptr()),));
    let prefix = CStr::from_ptr(names.0);
    let all = prefix.to_bytes();
    let there = |name: &[u8]| CString::new(name).ok().filter(|name| name.as_bytes().len() < PATH && files().exists(Some(c"$game_sounds$"), &[name.as_bytes(), b".ogg"].concat()));
    for i in 0..get_item_count(all, b',') {
        let Some(name) = get_item(all, i, b',', PATH) else { continue };
        if there(name).is_some() {
            tell(prefix);
        }
        for number in 0..most {
            if let Some(name) = there(&[name, (number as i32).to_string().as_bytes()].concat()) {
                tell(&name);
            }
        }
    }
    Nothing
}

// ---- effects ----

/// Asks an effect of the camera that a script has made something, or answers `otherwise` if there is none.
unsafe fn cam<T>(number: i32, otherwise: T, ask: impl FnOnce(*mut CameraWork, &mut f32) -> T) -> Try<T> {
    let it = xr_rs_cameras_find(cameras()?, number);
    let power = if it.is_null() { null_mut() } else { CameraWork::power(it) };
    Ok(if power.is_null() { otherwise } else { ask(it, &mut *power) })
}

/// The same for one of the picture that comes from a file
unsafe fn picture<T>(number: i32, otherwise: T, ask: impl FnOnce(*mut PictureWork, &mut Picture) -> T) -> Try<T> {
    let it = xr_rs_cameras_picture_find(cameras()?, number);
    let numbers = if it.is_null() { null_mut() } else { PictureWork::numbers(it) };
    Ok(if numbers.is_null() { otherwise } else { ask(it, &mut *numbers) })
}

/// For scripts looking about freely goes 0 off, 1 it begins, 2 on, 3 it ends.
fn free_look(state: u32) -> f64 {
    [0.0, 2.0, 1.0, 3.0].get(state as usize).copied().unwrap_or(0.0)
}

unsafe fn turned() -> f32 {
    Player::current().map_or(0.0, |player| {
        let (body, eyes) = player.turned();
        world::turned_from_body(body, eyes)
    })
}

fn whole(number: u32) -> f64 {
    number.into()
}

/// # Safety
/// Lua is there.
unsafe fn offer(l: *mut State) {
    Whole::<PictureKinds>::new(c"DxEncoding")
        .constants(&[(c"A8R8G8B8", 0), (c"DXT1", 1), (c"DXT5", 2), (c"BC7", 3)])
        .register(l, None);
    offer_in(
        l,
        c"level",
        &[
            (
                c"send",
                // The server reads it at once, however it is sent.
                free(|packet: Out<NetPacket>, _reliable: bool, _in_order: bool, _soon: bool, _now: bool| unsafe {
                    level()?;
                    xr_rs_server_message(&mut *packet.0);
                    DONE
                }),
            ),
            (
                c"take_screenshot",
                free(|path: Text, size: Vec2, format: Choice| {
                    unsafe { screenshot(path, size, format.0) };
                    Nothing
                }),
            ),
            (
                c"spawn_item",
                free(|section: Text, at: Vec3, place: u32, parent: u16, comes_back: bool| unsafe {
                    level()?;
                    the_level::spawn_item(section.0, at, place, parent, comes_back);
                    DONE
                }),
            ),
            (
                c"spawn_phantom",
                free(|at: Vec3| unsafe {
                    level()?;
                    the_level::spawn_item(c"m_phantom".as_ptr(), at, u32::MAX, u16::MAX, false);
                    DONE
                }),
            ),
            (c"get_active_cam", free(|| unsafe { level().map(|()| f64::from(seen().map_or(u8::MAX, |player| player.which_camera() as u8))) })),
            (
                c"set_active_cam",
                free(|which: u8| unsafe {
                    level()?;
                    if let Some(player) = seen() {
                        player.may_take_camera(which.into());
                    }
                    DONE
                }),
            ),
            (c"get_start_time", free(|| unsafe { level().map(|()| New(Time(start_time()))) })),
            (c"get_view_entity", free(|| unsafe { level().map(|()| object_for_scripts(xr_rs_players[1].load(Relaxed))) })),
            (
                c"set_view_entity",
                free(|who: There<Pointer<GameObject>>| unsafe {
                    level()?;
                    xr_rs_level_looks_through(there(who.0 .0).and_then(|who| Object::new(who.cast())));
                    DONE
                }),
            ),
            (c"object_by_id", free(|id: u16| unsafe { level().map(|()| object(id)) })),
            (c"object_by_id", free(|| unsafe { no_number() })),
            (c"object_by_id", free(|id: Any| unsafe { object_by(id) })),
            (c"patrol_path_exists", free(|name: Text| unsafe { !paths_ffi::find(name.bytes()).is_null() })),
            (
                c"patrol_path_add",
                // Scripts have no way to give, only nil, which takes away the one of that name.
                free(|name: Text, _: Pointer<Way>| {
                    unsafe { paths().remove(name.bytes()) };
                    Nothing
                }),
            ),
            (
                c"patrol_path_remove",
                free(|name: Text| {
                    unsafe { paths().remove(name.bytes()) };
                    Nothing
                }),
            ),
            (c"name", free(|| unsafe { level().map(|()| Text(the_level::name())) })),
            (
                c"prefetch_sound",
                free(|name: Text| unsafe {
                    level()?;
                    the_level::prefetch(name.0);
                    DONE
                }),
            ),
            (c"client_spawn_manager", free(|| unsafe { level().map(|()| spawn_waits::manager()) })),
            (c"physics_world", free(|| Pointer(unsafe { super::solid_bodies::world() }))),
            (
                c"get_bounding_volume",
                free(|| unsafe {
                    level()?;
                    Try::Ok(New(crate::level_space::bounds()))
                }),
            ),
            (c"present", free(the_level::is_there)),
            (
                c"scheduler_flush",
                free(|on: bool| unsafe {
                    level()?;
                    crate::scheduler::xr_rs_scheduler_flush(on);
                    DONE
                }),
            ),
            (c"game_id", free(|| unsafe { level().map(|()| whole(u32::from(the_game::has_begun()))) })),
            (
                c"add_dialog_to_render",
                free(|it: Pointer<Dialog>| {
                    unsafe { game_windows::now().map(|w| w.dialogs().add(Face::at(it.0.cast()))) };
                    Nothing
                }),
            ),
            (
                c"remove_dialog_to_render",
                free(|it: Pointer<Dialog>| {
                    unsafe { game_windows::now().map(|w| w.dialogs().remove(Face::at(it.0.cast()))) };
                    Nothing
                }),
            ),
            (c"hide_indicators", free(|| unsafe { hide_indicators(true) })),
            (c"hide_indicators_safe", free(|| unsafe { hide_indicators(false) })),
            (c"show_indicators", free(|| unsafe { show_indicators() })),
            (
                c"show_weapon",
                free(|on: bool| {
                    set_flag(&psHUD_Flags, HUD_WEAPON_RT2, on);
                    Nothing
                }),
            ),
            (c"get_env_rads", free(|| unsafe { game_windows::now().map_or(0.0, |w| w.radiation()) })),
            (c"get_texture_size", free(|name: Text| unsafe { texture_size(name) })),
            (
                c"disable_input",
                free(|| {
                    unsafe { xr_rs_script_input(false) };
                    Nothing
                }),
            ),
            (
                c"enable_input",
                free(|| {
                    unsafe { xr_rs_script_input(true) };
                    Nothing
                }),
            ),
            (c"is_input_captured", free(|| unsafe { g_bDisableAllInput.load(Relaxed) || game_windows::now().is_some_and(|w| w.has_dialog()) })),
            (
                c"press_action",
                free(|n: i32| unsafe { key(Input::Press, n) }),
            ),
            (
                c"release_action",
                free(|n: i32| unsafe { key(Input::Release, n) }),
            ),
            (
                c"hold_action",
                free(|n: i32| unsafe { key(Input::Hold, n) }),
            ),
            (
                c"add_call",
                free(|condition: LuaFunction, action: LuaFunction| unsafe {
                    level()?;
                    Asked { object: 0, condition: condition.at, action: action.at }.add(condition.l, false);
                    DONE
                }),
            ),
            (
                c"add_call",
                free(|object: Any, condition: LuaFunction, action: LuaFunction| unsafe {
                    level()?;
                    Asked { object: object.at, condition: condition.at, action: action.at }.add(object.l, false);
                    DONE
                }),
            ),
            (
                c"add_call",
                free(|object: Any, condition: Text, action: Text| With(move |l| unsafe { add_call_by_name(l, object, condition, action) })),
            ),
            (
                c"remove_call",
                free(|condition: LuaFunction, action: LuaFunction| unsafe {
                    level()?;
                    Asked { object: 0, condition: condition.at, action: action.at }.remove(condition.l);
                    DONE
                }),
            ),
            (
                c"remove_call",
                free(|object: Any, condition: LuaFunction, action: LuaFunction| unsafe {
                    level()?;
                    Asked { object: object.at, condition: condition.at, action: action.at }.remove(object.l);
                    DONE
                }),
            ),
            (
                c"remove_call",
                // It never found those that `add_call` by name put there, and scripts live with that.
                free(|_: Any, _: Text, _: Text| unsafe { level().map(|_| Nothing) }),
            ),
            (
                c"remove_calls_for_object",
                free(|object: Any| unsafe {
                    level()?;
                    calls::remove_of(object.l, object.at);
                    DONE
                }),
            ),
            (c"iterate_sounds", free(|names: There<Text>, most: u32, each: LuaFunction| unsafe { each_sound(names.0, most, each.l, each.at, 0) })),
            (
                c"iterate_sounds",
                free(|names: There<Text>, most: u32, object: Any, each: LuaFunction| unsafe {
                    each_sound(names.0, most, each.l, each.at, object.at)
                }),
            ),
            // Loudness of the final mix after EBU R128: local ok, momentary, short_term, peak = level.get_output_loudness()
            (
                c"get_output_loudness",
                free(|| {
                    let measured = crate::sound::engine::game::loudness();
                    let loud = measured.unwrap_or([-70.0; 3]);
                    (measured.is_some(), (loud[0], loud[1], loud[2]))
                }),
            ),
            (
                c"remove_hud_motion_cam_effectors",
                free(|| {
                    unsafe { cameras().map(|all| xr_rs_cameras_remove_hands(all)).ok() };
                    Nothing
                }),
            ),
            (
                c"remove_cam_custom_position_direction",
                free(|| unsafe {
                    player()?.follows_death_no_longer();
                    DONE
                }),
            ),
            (
                c"remove_cam_effector",
                free(|number: i32| unsafe {
                    cameras()?.remove_camera(number);
                    DONE
                }),
            ),
            (
                c"set_cam_effector_factor",
                free(|number: i32, power: f32| unsafe {
                    cam(number, (), |_, now| *now = power)?;
                    DONE
                }),
            ),
            (c"get_cam_effector_factor", free(|number: i32| unsafe { cam(number, 0.0, |_, now| *now) })),
            (c"get_cam_effector_length", free(|number: i32| unsafe { cam(number, 0.0, |it, _| (*it).life) })),
            (c"check_cam_effector", free(|number: i32| unsafe { cam(number, false, |it, _| xr_rs_camera_work_is_there(it)) })),
            (c"is_demo_record", free(|| unsafe { level().map(|()| camera_lists::of_level().is_some_and(|all| all.has_camera(DEMO))) })),
            (
                c"add_pp_effector",
                free(|file: Text, number: i32, cyclic: bool| unsafe {
                    cameras()?.add_picture(xr_rs_picture_work_of_file(number, file.0, cyclic, &StrengthOf::WHOLE));
                    DONE
                }),
            ),
            (
                c"remove_pp_effector",
                free(|number: i32| unsafe {
                    picture(number, (), |it, _| xr_rs_picture_work_stop(&mut *it, 1.0))?;
                    DONE
                }),
            ),
            (
                c"set_pp_effector_factor",
                free(|number: i32, power: f32, speed: f32| unsafe {
                    picture(number, (), |_, now| (now.target, now.speed) = (power, speed))?;
                    DONE
                }),
            ),
            (
                c"set_pp_effector_factor",
                free(|number: i32, power: f32| unsafe {
                    picture(number, (), |_, now| (now.factor, now.target) = (power, power))?;
                    DONE
                }),
            ),
            (c"get_pp_effector_factor", free(|number: i32| unsafe { picture(number, 0.0, |_, now| now.factor) })),
            (c"get_pp_effector_length", free(|number: i32| unsafe { picture(number, 0.0, |_, now| now.length) })),
            (c"check_pp_effector", free(|number: i32| unsafe { picture(number, false, |it, _| xr_rs_picture_work_is_there(&*it)) })),
            (
                c"add_complex_effector",
                free(|section: Text, number: i32| unsafe {
                    xr_rs_cameras_add_named(cameras()?, number, section.0, &StrengthOf::WHOLE);
                    DONE
                }),
            ),
            (
                c"remove_complex_effector",
                free(|number: i32| unsafe {
                    let cameras = cameras()?;
                    cameras.remove_camera(number);
                    xr_rs_cameras_picture_remove(cameras, number);
                    DONE
                }),
            ),
            (c"actor_moving_state", free(|| unsafe { Try::Ok(whole(player()?.movement().walk.real)) })),
            (c"actor_freelook_state", free(|| free_look(unsafe { Player::current().map_or(0, |player| player.free_look().into()) }))),
            (c"actor_freelook_yaw_split", free(|| unsafe { turned() })),
            (c"add_attachment", free(|name: Text, model: Text| unsafe { level().map(|()| {
                let it = life::new(name, model);
                family::set_parent_level(it);
                Pointer(it.cast::<Attachment>())
            }) })),
            (c"get_attachment", free(|name: Text| unsafe { level().map(|()| Pointer(owner::named(attached::owner::of(null_mut()), name).cast::<Attachment>())) })),
            (
                c"remove_attachment",
                free(|name: Text| unsafe {
                    level()?;
                    owner::remove_named(null_mut(), name);
                    DONE
                }),
            ),
            (
                c"remove_attachment",
                free(|it: Pointer<Attachment>| unsafe {
                    level()?;
                    owner::remove_this(null_mut(), it.0.cast());
                    DONE
                }),
            ),
            (
                c"iterate_attachments",
                free(|each: LuaFunction| unsafe {
                    level()?;
                    owner::ask_script(attached::owner::of(null_mut()), each.l, each.at);
                    DONE
                }),
            ),
        ],
    );
    offer_in(
        l,
        c"actor_stats",
        &[
            (
                c"add_points",
                free(|section: Text, key: Text, count: i32, points: i32| unsafe {
                    player()?;
                    known::add_points(section.bytes(), key.bytes(), count, points);
                    DONE
                }),
            ),
            (
                c"add_points_str",
                free(|section: Text, key: Text, value: Text| unsafe {
                    player()?;
                    known::set_points_text(section.bytes(), key.bytes(), value.bytes());
                    DONE
                }),
            ),
            (
                c"get_points",
                free(|section: Text| unsafe {
                    player()?;
                    Try::Ok(f64::from(known::points_of(section.bytes())))
                }),
            ),
        ],
    );
}

/// All that scripts can do with a level
///
/// # Safety
/// Lua is there.
pub(crate) unsafe fn offer_level(l: *mut State) {
    use super::{hands, level, lists, maps, markers, rays, sight, surroundings, times};
    surroundings::offer(l);
    markers::offer(l);
    offer(l);
    rays::offer(l);
    level::offer(l);
    times::offer(l);
    hands::offer(l);
    sight::offer(l);
    lists::offer(l);
    maps::offer(l);
}

#[cfg(test)]
mod tests {
    use super::free_look;

    #[test]
    fn looking_about_has_other_numbers_for_scripts() {
        assert_eq!([0, 1, 2, 3, 4].map(free_look), [0.0, 2.0, 1.0, 3.0, 0.0]);
    }
}

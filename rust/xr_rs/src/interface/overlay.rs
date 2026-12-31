//! What is drawn over the game, and in which order: the pages of the HUD, the player's hands, marks, crosshairs, and the word that the
//! game is paused. Also when all of it is made anew, and what is in front of the camera. `CHUDManager` and `CHUDTarget`.
//! `src/xrEngine/CustomHUD.h` has what it can do for others.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)]

use super::game_windows::{self as pages, now as windows};
use super::hit_marks::HitMarks;
use super::page::Settings;
use super::screen::{self, table, Told, NORMAL};
use super::{map_marks, page};
use crate::attached::{host::Object as Attached, owner, show};
use crate::area::{self, Found, RayDefs};
use crate::crosshair::shown::{Crosshairs, Hand, Sight, View};
use crate::engine_device::spaces::Space;
use crate::engine_device::{self as device, data, List};
use crate::engine_settings::g_crosshair_color;
use crate::game_settings::flags::*;
use crate::game_settings::*;
use crate::items::gun::Arm;
use crate::items::hud_item::Pick;
use crate::items::on_screen::Hands;
use crate::math::Vec3;
use crate::object::{Kind, Object};
use crate::player::{self, Player};
use crate::scripts::ask;
use crate::{creatures, loading_screen, quests, whole};
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

/// `IDSGraphManager`, which things are drawn into
type Graph = *mut c_void;

/// What is in a hand
#[derive(Clone, Copy)]
struct Held {
    /// Null if there is nothing
    pick: *const Pick,
    is_weapon: bool,
}

/// Whose eyes the player sees through
const SOMEBODY: u32 = 1;
const PLAYER: u32 = 2;
const OWN_EYES: u32 = 4;
const ALIVE: u32 = 8;
const CAR: u32 = 16;

const WEAPON: u32 = 1;
/// It says where shots come from, and where it is aimed from.
const FIRES_FROM: u32 = 2;
const AIMS_FROM: u32 = 4;

struct Overlay {
    marks: UnsafeCell<HitMarks>,
    crosshairs: Crosshairs,
}

static THE: AtomicPtr<Overlay> = AtomicPtr::new(null_mut());
/// The player is on a level.
static IS_ONLINE: AtomicBool = AtomicBool::new(false);
/// The pages are not drawn while they are updated beside the frame.
static PAGES: Mutex<()> = Mutex::new(());

/// What is in front of the camera. C++ reads it wherever it likes, as it did.
struct Shared(UnsafeCell<Pick>);
unsafe impl Sync for Shared {}
static AHEAD: Shared = Shared(UnsafeCell::new(Pick::new(Pick::CULLS)));

/// `CPoltergeist`: it is there although nobody sees it.
unsafe extern "C-unwind" fn is_ghost(who: Object) -> bool {
    who.whole_kind() == Some(whole::Kind::Poltergeist)
}
fn far_plane() -> f32 {
    crate::environment::seen_from_afar().map_or(0.0, |(far, ..)| far)
}
/// What `hud_to_world` works with
unsafe fn space_of_hands() -> Space {
    Space::of(&(*data()).numbers, &(*device::device::device()).back)
}
/// What is in the right hand and in the left one. The second: the player sees with their own eyes.
unsafe fn in_hands(player: Player) -> ([Held; 2], bool) {
    let own_eyes = player.looks_out();
    let held = |hand: usize| {
        let item = Hands::now().filter(|_| hand == 0 || own_eyes).map_or(null_mut(), |hands| hands.seen().items[hand]);
        match item.as_ref().filter(|item| !item.owner.is_null()) {
            None => Held { pick: null(), is_weapon: false },
            Some(item) => {
                let item = crate::items::hand_calls::Hand::new(item.owner).it();
                Held { pick: &raw const item.pick, is_weapon: hand == 0 && item.object.is_some_and(|it| it.is(Kind::Weapon)) }
            }
        }
    };
    ([held(0), held(1)], own_eyes)
}
/// [`WEAPON`] and which places to aim from it has, and how far it is raised to the eye
unsafe fn aims() -> (u32, f32) {
    match creatures::player().and_then(|player| Arm::in_hands_of(player)) {
        None => (0, 0.0),
        Some(arm) => {
            let has = |is: bool, what: u32| if is { what } else { 0 };
            (WEAPON | has(arm.known().uses_fire_point, FIRES_FROM) | has(arm.known().uses_aim_point, AIMS_FROM), arm.zoom().raised)
        }
    }
}
unsafe fn the<'a>() -> &'a Overlay {
    THE.load(Relaxed).as_ref().expect("there is an overlay")
}
/// Only the main thread has them, and what they ask does not come back to them.
unsafe fn marks<'a>() -> &'a mut HitMarks {
    &mut *the().marks.get()
}
fn now() -> f32 {
    // SAFETY: the device stays
    unsafe { (*data()).time.global }
}
fn shows(what: u32) -> bool {
    psHUD_Flags.get() & what == what
}

/// Whom the camera looks out of, [`SOMEBODY`] and the others
unsafe fn eyes() -> u32 {
    let Some(who) = crate::things::viewer() else { return 0 };
    let mut view = SOMEBODY;
    if who.is(Kind::Actor) {
        view |= PLAYER;
        if Player::of(who).is_some_and(Player::looks_out) {
            view |= OWN_EYES;
        }
        if creatures::health(who) > 0.0 {
            view |= ALIVE;
        }
    }
    if who.is(Kind::Car) {
        view |= CAR;
    }
    view
}
/// Whether hands and weapon are drawn
fn draws_hands(eyes: u32) -> bool {
    let is = |f: u32| eyes & f != 0;
    is(SOMEBODY) && (!is(PLAYER) || is(OWN_EYES) && is(ALIVE)) && !is(CAR)
}
unsafe fn are_hands_seen() -> bool {
    shows(HUD_WEAPON | HUD_WEAPON_RT | HUD_WEAPON_RT2 | HUD_DRAW_RT2) && draws_hands(eyes())
}

/// Whether the player aims from the place that a weapon has for it. A setting counts for its state of zooming.
fn aims_from_weapon(has: u32, place: u32, raised: f32, wanted: bool, wanted_in_zoom: bool) -> bool {
    if has & WEAPON == 0 {
        return wanted;
    }
    has & place != 0 && (wanted && raised < 1.0 || wanted_in_zoom && raised >= 1.0)
}
unsafe fn aims_as_set(place: u32, wanted: u32, wanted_in_zoom: u32) -> bool {
    let (has, raised) = aims();
    let is = |flag: u32| psActorFlags.get() & flag != 0;
    aims_from_weapon(has, place, raised, is(wanted), is(wanted_in_zoom))
}

/// Whether the player sees through a triangle and what is before it. `clear`: how much of the view is left
fn sees_through(clear: &mut f32, transparency: f32) -> bool {
    *clear *= transparency;
    *clear > 0.34
}

/// `DoPick`: what the ray hits first. True if there is anything at all in its way, even glass
unsafe fn shoot(pick: &mut Pick) -> bool {
    let ray: RayDefs = pick.ray();
    *pick.found() = Found { object: null_mut(), range: ray.range, element: -1 };
    let (mut clear, mut pass) = (1.0, 0);
    let mut nearest = *pick.found();
    area::each_hit(&ray, crate::things::owner().map_or(null_mut(), Object::address), |hit| {
        pass += 1;
        if hit.object.is_null() && sees_through(&mut clear, crate::physics::hands::lets_see(area::wall_material(hit.element))) {
            return true;
        }
        nearest = *hit;
        false
    });
    *pick.found() = nearest;
    pick.end(clear, pass);
    pass > 0
}
/// Whether something is in the way from the eye
pub unsafe fn is_hidden(eye: &Vec3, dir: &Vec3, range: f32) -> bool {
    let mut pick = Pick::new(Pick::CULLS | Pick::ONLY_FIRST);
    (pick.start, pick.dir, pick.range) = (*eye, *dir, range);
    shoot(&mut pick)
}

/// What the barrel or the camera points at
unsafe fn sight_of(pick: &Pick, space: Option<&Space>) -> Sight {
    let mut seen = pick.barrel;
    let mut behind = pick.barrel.c.sub(pick.barrel.k.mul(0.05));
    if let Some(space) = space {
        space.matrix(&mut seen);
        behind = space.point(behind);
    }
    Sight {
        start: pick.start,
        dir: pick.dir,
        range: pick.range,
        found: pick.hit,
        object: pick.object(),
        barrel: pick.barrel,
        barrel_seen: seen,
        behind,
        is_blocked: pick.barrel_blocked,
    }
}

/// `CHUDTarget::Render`
unsafe fn draw_crosshairs(crosshairs: &Crosshairs) {
    let Some(player) = Player::current().filter(|_| creatures::player().is_some()) else { return };
    if !crosshairs.is_shown() || loading_screen::is_shown() {
        return;
    }
    let (held, own_eyes) = in_hands(player);
    let space = space_of_hands();
    let aims = aims_as_set(AIMS_FROM, AF_AIMPOS, AF_AIMPOS_ZOOM);
    let d = &*data();
    let n = &d.numbers;
    let view = View {
        view: n.view,
        camera: space.camera(),
        whole: n.full,
        project: n.project,
        eye: n.position,
        dt: d.time.delta,
        far_plane: far_plane(),
        fov: n.fov,
        size: { let [w, h] = crate::graphics::renderer::size(); crate::math::Vec2::new(w as f32, h as f32) },
        color: g_crosshair_color.get(),
        speeds: crate::crosshair::Speeds { show: recon_show_speed.get(), hide: recon_hide_speed.get() },
        draws: shows(HUD_CROSSHAIR | HUD_CROSSHAIR_RT | HUD_CROSSHAIR_RT2),
        names: shows(HUD_INFO),
        distance: shows(HUD_CROSSHAIR_DIST),
        tilts: aims,
        names_follow: aims || xr_rs_overlay_fires_from_barrel(),
        all: psCrosshair_Flags.get() & CROSSHAIR_INDEPENDENT != 0,
    };
    let of_hands = own_eyes.then_some(&space);
    let sights = held.map(|held| held.pick.as_ref().map(|pick| sight_of(pick, of_hands)));
    let hands = [0, 1].map(|i| Hand { sight: sights[i].as_ref(), is_weapon: held[i].is_weapon });
    let settings = [
        [&*g_crosshair_camera_near.as_ptr(), &*g_crosshair_camera_far.as_ptr()],
        [&*g_crosshair_weapon_near.as_ptr(), &*g_crosshair_weapon_far.as_ptr()],
        [&*g_crosshair_device_near.as_ptr(), &*g_crosshair_device_far.as_ptr()],
    ];
    crosshairs.render(&settings, &view, hands, &sight_of(&*AHEAD.0.get(), of_hands), is_ghost);
}

/// The size of the picture is another one, or the language: all is made anew.
unsafe extern "C-unwind" fn change_screen(_: *mut Told) {
    if let Some(w) = windows() {
        pages::xr_rs_game_windows_hide_dialogs(w);
    }
    page::xr_rs_layout_forget(c"scopes.xml".as_ptr());
    map_marks::xr_rs_map_marks_close_file();
    if let Some(w) = windows() {
        pages::xr_rs_game_windows_unload(w);
    }
    map_marks::xr_rs_map_marks_reload();
    if let Some(w) = windows() {
        pages::xr_rs_game_windows_load(w);
        pages::xr_rs_game_windows_connected(w);
    }
    ask::tell(c"_G.CHUDManager_OnScreenResolutionChanged", ());
}
static NEW_SCREEN: Told = Told::new(table!(change_screen));

/// Into a level twice is once, but twice out of it is told twice.
unsafe fn connect(on: bool) {
    if on && IS_ONLINE.load(Relaxed) {
        return;
    }
    IS_ONLINE.store(on, Relaxed);
    if let (true, Some(w)) = (hud_frequent_updates.get() != 0, windows()) {
        pages::follow_frames(w, on);
    }
}

// ---- for C++: src/xrEngine/CustomHUD.h, and src/xrGame/HUDManager.h for what the game alone uses ----

#[no_mangle]
pub(crate) extern "C" fn xr_rs_overlay_is_there() -> bool {
    !THE.load(Relaxed).is_null()
}
/// With a level, unless it is there
pub(crate) unsafe fn make() {
    if xr_rs_overlay_is_there() {
        return;
    }
    device::tell_too(List::NewSize, core::ptr::from_ref(&NEW_SCREEN).cast(), NORMAL);
    let radii = Settings(c"hud_cursor");
    let crosshairs = Crosshairs::new([radii.number(c"min_radius"), radii.number(c"max_radius")]);
    *AHEAD.0.get() = Pick::new(Pick::CULLS);
    THE.store(Box::into_raw(Box::new(Overlay { marks: UnsafeCell::new(HitMarks::new()), crosshairs })), Relaxed);
}
pub(crate) unsafe fn free() {
    if !xr_rs_overlay_is_there() {
        return;
    }
    connect(false);
    pages::close();
    drop(Box::from_raw(THE.swap(null_mut(), Relaxed)));
    device::tell_no_more(List::NewSize, core::ptr::from_ref(&NEW_SCREEN).cast());
}
/// The windows are made, and the player is on the level.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_overlay_begin() {
    pages::open();
    connect(true);
}
/// As for another size of the screen
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_overlay_make_anew() {
    change_screen(null_mut());
}

/// `show_overlay`
pub(crate) fn show(on: bool) {
    let others = psHUD_Flags.get() & !HUD_DRAW_RT2;
    psHUD_Flags.set(if on { others | HUD_DRAW_RT2 } else { others });
}
/// `OnFrame`
pub(crate) unsafe fn frame() {
    if !shows(HUD_DRAW_RT2) || !IS_ONLINE.load(Relaxed) {
        return;
    }
    if let (true, Some(w)) = (mt_ui.get() == 0, windows()) {
        pages::xr_rs_game_windows_update(w);
    }
    let n = &(*data()).numbers;
    let ahead = &mut *AHEAD.0.get();
    ahead.along(n.position, n.direction, far_plane(), space_of_hands().camera());
    if let Some(hands) = Hands::now() {
        hands.frame();
    }
    shoot(&mut *AHEAD.0.get());
}
/// `OnFrameMT`: at the same time as the rest of the frame
pub(crate) unsafe fn beside_frame() {
    if !IS_ONLINE.load(Relaxed) {
        return;
    }
    if mt_TaskManager.get() != 0 && (*data()).hidden_left == 0 {
        quests::update();
    }
    if shows(HUD_DRAW_RT2) && mt_ui.get() != 0 {
        let _only = PAGES.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(w) = windows() {
            pages::xr_rs_game_windows_update(w);
        }
    }
}
/// `Render_Last`: hands, and what is on the camera
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_overlay_draw_hands(graph: Graph) {
    if windows().is_none() {
        return;
    }
    if creatures::player().is_some() {
        if let Some(player) = Player::current() {
            player.draws_on_camera(graph);
        }
    }
    if are_hands_seen() {
        if let Some(who) = crate::things::viewer() {
            player::draws_hands(who, graph);
        }
    }
}
/// What scripts have fastened to the camera of the player
unsafe fn each_on_camera(mut what: impl FnMut(crate::attached::T)) {
    if let Some(player) = creatures::player() {
        owner::each_of(player.address().cast::<Attached>(), |t| {
            if (*t).whole.seen.kind == crate::attached::CAMERA {
                what(t);
            }
        });
    }
}
/// Whether things in the hands draw something on themselves, and those on the camera
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_overlay_hands_have_screen() -> bool {
    xr_rs_overlay_is_there() && are_hands_seen() && Hands::now().is_some_and(Hands::has_screen)
}
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_overlay_camera_has_screen() -> bool {
    let mut has = false;
    if xr_rs_overlay_is_there() {
        each_on_camera(|_| has = true);
    }
    has
}
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_overlay_draw_screen_of_hands() {
    if shows(HUD_DRAW_RT2) {
        if let Some(hands) = Hands::now() {
            hands.draw_screens();
        }
    }
}
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_overlay_draw_screen_of_camera() {
    each_on_camera(|t| show::draw_screens(t));
}
/// `RenderUI`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_overlay_draw() {
    if !shows(HUD_DRAW_RT2) || !IS_ONLINE.load(Relaxed) {
        return;
    }
    crate::gear::icon_windows::xr_rs_icons_draw_all();
    marks().draw((*data()).numbers.direction, now());
    if let Some(w) = windows() {
        let _only = PAGES.lock().unwrap_or_else(PoisonError::into_inner);
        pages::xr_rs_game_windows_draw(w);
    }
    screen::xr_rs_screen_draw_texts();
    draw_crosshairs(&the().crosshairs);
    if device::is_paused() && device::shows_pause_text() {
        screen::draw_pause();
    }
}

/// The object leaves the game.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_overlay_forget(object: *mut c_void) {
    if !xr_rs_overlay_is_there() {
        return;
    }
    let ahead = (*AHEAD.0.get()).found();
    if ahead.object == object.cast() {
        ahead.object = null_mut();
    }
    if let Some(object) = Object::new(object.cast()) {
        marks().lose(object.id());
    }
    if let Some(hands) = Hands::now() {
        hands.forget(object);
    }
}

/// How far away what is in front of the camera is
pub fn range_ahead() -> f32 {
    // SAFETY: only the main thread changes it.
    unsafe { (*AHEAD.0.get()).hit }
}
#[no_mangle]
pub(crate) extern "C" fn xr_rs_overlay_ahead() -> *mut Pick {
    AHEAD.0.get()
}
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_overlay_shoot(pick: &mut Pick) -> bool {
    shoot(pick)
}
/// `FireposActive` and `AimposActive`: shots come from the barrel, and go where it points
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_overlay_fires_from_barrel() -> bool {
    aims_as_set(FIRES_FROM, AF_FIREPOS, AF_FIREPOS_ZOOM)
}
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_overlay_aims_along_barrel() -> bool {
    aims_as_set(AIMS_FROM, AF_AIMPOS, AF_AIMPOS_ZOOM)
}
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_overlay_show_crosshair(shows: bool) {
    the().crosshairs.show(shows);
}
/// The player was hit. `dir`: which way it flew
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_overlay_hit(dir: &Vec3) {
    marks().hit(*dir, now());
}
/// The player feels a grenade near by. Nothing changes if it has a mark.
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_overlay_mark(id: u16) {
    marks().add(id, now());
}
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_overlay_see_grenades(player: &Vec3) {
    marks().see(*player, now(), |id| {
        let grenade = whole::game().find_any(id).filter(|&it| !crate::items::missile::is_exploding(it))?;
        grenade.center()
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whose_hands_are_drawn() {
        assert!(draws_hands(SOMEBODY) && draws_hands(SOMEBODY | PLAYER | OWN_EYES | ALIVE));
        assert!(!draws_hands(0) && !draws_hands(SOMEBODY | PLAYER | ALIVE) && !draws_hands(SOMEBODY | CAR));
    }

    #[test]
    fn where_shots_come_from() {
        assert!(aims_from_weapon(0, AIMS_FROM, 1.0, true, false));
        assert!(!aims_from_weapon(WEAPON | AIMS_FROM, AIMS_FROM, 1.0, true, false) && aims_from_weapon(WEAPON | AIMS_FROM, AIMS_FROM, 1.0, false, true));
        assert!(!aims_from_weapon(WEAPON | FIRES_FROM, AIMS_FROM, 0.0, true, true));
    }

    #[test]
    fn how_the_pad_shakes() {
    }
}

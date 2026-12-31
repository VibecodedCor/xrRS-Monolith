//! What the player does with keys, the mouse and what is in front of them: looks, uses, talks, drives, eats and takes things. What events do
//! to them. Port of `src/xrGame/ActorInput.cpp`, `Actor_Events.cpp`, `Actor_Weapon.cpp`, `Actor_Feel.cpp`, `actor_communication.cpp` and
//! of the vehicles of `Actor.cpp`.

use crate::gear::wearer::Wearer;
use crate::actor_movement::{ANY_MOVE, L_STRAFE, R_STRAFE};
use crate::player::AllowAccelDuringLookOut;
use crate::items::lamps::TorchCamera;
use crate::math::Vec2;
use super::day::clock;
use crate::senses;
use super::doors::{bone, bones_of, in_hands_of, moves_of};
use crate::scripts::listeners::xr_rs_object_is_used;
use crate::vehicles::seats::{Key, Ride};
use super::whole::{FIRST_EYE, FREE_LOOK, LOOK_AT};
use super::{may_be_dragged, yes, Answer, Asking, Player, DONE, FLASH, GETS_IN, OUTFIT, REJECTED};
use crate::actor_condition::Effort;
use crate::anomalies::artefact::{self, Artefact};
use crate::area;
use crate::engine_cpp::say;
use crate::engine_settings::{g_AimLookFactor, psMouseInvert, psMouseSens, psMouseSensVerticalK};
use crate::game_settings::{
    self, g_allow_outfit_control_inertion_factor, g_allow_weapon_control_inertion_factor, g_apply_pdm_to_ads, g_fix_avelocity_spread, g_fov,
    g_quick_use_slots, g_smooth_ads_transition, psActorFlags,
};
use crate::graphics::hands as models;
use crate::interface::{game_windows, overlay};
use crate::items::bag::Carried;
use crate::items::chest::Kept;
use crate::items::device::{HandDevice, Wanted};
use crate::items::gun::sights::MOUSE;
use crate::items::gun::Arm;
use crate::items::hand_calls::Hand;
use crate::items::hands_game;
use crate::items::hud_item::Pick;
use crate::items::missile::Missile;
use crate::items::on_screen::Hands;
use crate::items::owner::Owner;
use crate::items::small::Dress;
use crate::items::stand::Stand;
use crate::math::{Matrix, Sphere, Vec3};
use crate::object::{Kind, Object};
use crate::physics::{making, mover, walker};
use crate::player_cameras as cams;
use crate::player_events::{self, says};
use crate::player_input::{self, action, Input};
use crate::player_update::{self, Sees};
use crate::scripts::calls::Function;
use crate::scripts::listeners::{xr_rs_listeners_tip, xr_rs_listeners_work_by_themselves};
use crate::weapon::{actor_spread, ActorSpread};
use crate::whole::{everybody, game, Deed};
use core::ffi::CStr;
use std::ffi::CString;

const DETECTOR: u16 = 9;
const GRENADES: u16 = 4;
const PDA: u16 = 8;
/// `xr_rs_extras::Crouches`
const CROUCHES: u32 = 2;
const SPRINTS: u32 = 8;
/// `INV_STATE_BLOCK_ALL`
const ALL_SLOTS: u16 = u16::MAX;
/// `GEG_PLAYER_*`
const GETS_OUT: u16 = crate::game_server::events::ev::DETACH_HOLDER;
const HIDES_WEAPONS: u16 = crate::game_server::events::ev::WEAPON_HIDE_STATE;
const FORBIDS_SPRINT: u16 = crate::game_server::events::ev::DISABLE_SPRINT;

/// What the middle of the picture shows, however far it is
pub(crate) fn ahead<'a>() -> &'a Pick {
    // SAFETY: it is always there, and only the main thread changes it.
    unsafe { &*overlay::xr_rs_overlay_ahead() }
}
fn aimed_at() -> Option<Object> {
    ahead().thing()
}

/// `nonscript_usable`
pub(crate) fn works_by_itself(thing: Object) -> bool {
    xr_rs_listeners_work_by_themselves(thing.listeners())
}
/// For a second nobody comes to touch it.
pub(crate) unsafe fn deny(thing: Object) {
    crate::the_level::xr_rs_level_deny(thing.address(), 1000);
}

/// `SetZoomRndSeed`: 0 stands for the time of the server.
unsafe fn seed(n: u32) -> i32 {
    (if n != 0 { n } else { everybody().server_time() }) as i32
}

impl Player {
    /// They stand at a gun: they play these motions unless they do it already. An empty name changes nothing.
    pub(crate) unsafe fn stands_with(self, body: &CStr, legs: &CStr) {
        let me = self.me();
        for (name, of_legs) in [(body, false), (legs, true)] {
            if name.is_empty() {
                continue;
            }
            let motion = models::needed_motion(moves_of(me), name.as_ptr());
            if motion as u16 == *self.all().pose.plays(of_legs) as u16 {
                continue;
            }
            models::play_known(moves_of(me), motion);
            *self.all().pose.plays(of_legs) = motion;
            crate::reactions::walking::xr_rs_walker_plays(self.walker(), u32::MAX, core::ptr::null_mut());
        }
    }

    /// What their hands on the screen ask
    pub(crate) unsafe fn for_hands(self) -> hands_game::Player {
        let moving = self.movement().state();
        let moves = crate::world_extras::xr_rs_extras_moves(moving);
        let (yaw_speed, pitch_speed) = self.view().turn_speeds();
        hands_game::Player {
            look_share: self.view().free_look_share(),
            yaw_speed,
            pitch_speed,
            torso_yaw: self.view().free_look_from().0,
            camera_yaw: self.all().cameras[FIRST_EYE].numbers().yaw,
            place: self.me().position(),
            walks: if moving & L_STRAFE != 0 { 1 } else if moving & R_STRAFE != 0 { 2 } else { 0 },
            free_look: self.view().free_look(),
            safe: self.update().is_lowered(),
            moves: moving & ANY_MOVE != 0,
            crouches: moves & CROUCHES != 0,
            sprints: moves & SPRINTS != 0,
            runs: crate::actor_movement::accelerated(moving, false, AllowAccelDuringLookOut.get() != 0),
            is_seen_through: self.is_focused(),
            aims: self.update().is_aiming(),
            first_person: self.looks_out(),
        }
    }

    /// `g_fireParams`: from where and which way what they hold shoots or is thrown
    pub(crate) unsafe fn aims(self) -> (Vec3, Vec3) {
        let held = Hands::now().and_then(|hands| hands.seen().items[..2].iter().find_map(|item| item.as_ref()).map(|item| Hand::new(item.owner)));
        let pick = held.map_or(&raw const *ahead(), Hand::aims);
        ((*pick).start, (*pick).dir)
    }

    // ---- keys and the mouse ----

    pub(crate) unsafe fn gets_input(self, what: Input, key: i32, y: i32) {
        let asking = Asking { input: (key, y), ..Asking::new(self) };
        let answer = |what, n, m| asking.input(what, n, m).unwrap_or(0);
        let all = self.0;
        player_input::gets(crate::rules::Game(&answer), &raw mut (*all).movement, &raw mut (*all).view, &raw mut (*all).update, what, key);
    }

    unsafe fn looks_with_mouse(self, dx: i32, dy: i32) {
        let camera = self.camera();
        let mouse = cams::Mouse {
            fov: camera.numbers().fov,
            usual_fov: g_fov.get(),
            sens: psMouseSens.get(),
            sens_multiple: MOUSE.get(),
            sens_scale: 1.0,
            look_factor: self.look_factor(),
            vertical: psMouseSensVerticalK.get(),
            inverted: psMouseInvert.get() & 1 != 0,
        };
        let (mut right, mut up) = (0.0, 0.0);
        cams::xr_rs_cams_mouse(&mouse, dx, dy, &mut right, &mut up);
        if dx != 0 {
            camera.moves(if right < 0.0 { action::LEFT } else { action::RIGHT }, right.abs(), 1.0, clock().delta);
        }
        if dy != 0 {
            camera.moves(if up > 0.0 { action::UP } else { action::DOWN }, up.abs(), 1.0, clock().delta);
        }
    }

    /// Where the camera in use looks
    pub(crate) fn view_dir(self) -> Vec3 {
        self.all().cameras[self.all().camera as usize].numbers().dir
    }

    /// Free look has begun or is not over yet.
    pub(crate) fn looks_freely(self) -> bool {
        self.view().free_look() != 0
    }
    /// From where they see, or where their head is if they are seen from outside
    pub(crate) unsafe fn is_seen_from(self) -> Vec3 {
        let mut head = Matrix::IDENTITY;
        models::alone(bones_of(self.me()), self.update().head_bone(), u8::MAX, false, &mut head);
        if self.looks_out() { self.eye().numbers().at } else { self.me().place().transform_tiny(head.c) }
    }
    /// `HUDview`: they see their hands.
    pub(crate) fn looks_out(self) -> bool {
        let sees_from_vehicle = || self.vehicle().and_then(Ride::of).is_some_and(|ride| ride.lets_shoot() && ride.is_seen_from_inside());
        self.is_focused()
            && self.has_first_eye()
            && (!self.rides() || sees_from_vehicle())
            && (game_settings::firstPersonDeath.get() == 0 || self.is_alive())
    }

    /// `GetLookFactor`
    pub(crate) unsafe fn look_factor(self) -> f32 {
        if self.update().is_held {
            return f32::MAX;
        }
        let inertia = |thing: Carried| thing.is_there().then(|| thing.thing().inertia);
        let item = if g_allow_weapon_control_inertion_factor.get() != 0 { inertia(self.bag().in_hands()) } else { None };
        let outfit = if g_allow_outfit_control_inertion_factor.get() != 0 { inertia(self.outfit()) } else { None };
        let looks_around = self.view().free_look() != cams::DISABLED;
        player_update::xr_rs_player_look_factor(self.update(), g_AimLookFactor.get(), item.as_ref(), outfit.as_ref(), looks_around)
    }
    /// A mutant takes the keys, or gives them back.
    pub(crate) unsafe fn is_taken(self, on: bool) {
        if on {
            self.movement().wants_nothing();
            self.gets_input(Input::Release, action::FIRE as i32, 0);
        }
        self.update().is_held = on;
    }

    pub(super) fn outfit(self) -> Carried {
        let worn = self.bag().in_slot(OUTFIT);
        if worn.is_there() && worn.is_a(Kind::Outfit) { worn } else { Carried::NONE }
    }

    unsafe fn uses_quickly(self, which: usize) {
        let slots = g_quick_use_slots.get();
        let Ok(name) = CStr::from_bytes_until_nul(&slots[which]) else { return };
        if name.is_empty() {
            return;
        }
        let item = self.bag().useful(name);
        if !item.is_there() || !self.eats(item.object(), item) {
            return;
        }
        let name = (*crate::items::item::Item::of(item.object()).expect("it was eaten as an item")).name;
        let Some(windows) = game_windows::now() else { return };
        let used = crate::text_and_console::string_table::translated(c"st_item_used");
        let text = [used.to_bytes(), b": ", name.text()].concat();
        if let Some(caption) = windows.caption(c"item_used", true).as_ref() {
            crate::interface::native::table::say_in(caption.window(), CString::new(text).unwrap_or_default().as_ptr());
        }
    }

    /// `g_PerformDrop`
    pub(crate) unsafe fn drops_what_is_held(self) {
        self.update().draws_back_no_more();
        let item = self.bag().in_hands();
        if item.is_there() && !item.is(crate::items::carried::IS_FOR_A_QUEST) && !self.bag().is_persistent(self.bag().active()) {
            item.mark(true);
        }
    }

    unsafe fn tells_of_vehicle(self, event: u16, id: u16) {
        self.me().send_event(event, |packet| packet.w_u16(id).expect("room for a number"));
    }

    unsafe fn searches_person(self) {
        let Some(person) = self.looks_at() else { return };
        let (Some(windows), Some(owner)) = (game_windows::now(), Owner::of(person)) else { return };
        let died = crate::crews::being(person).level_death;
        if !(*owner).is_closed && died != 0 && died.wrapping_add(3000) < clock().global_ms {
            windows.start_with(game_windows::Mode::Search, Owner::face(self.owner()), Owner::face(owner), core::ptr::null_mut());
        }
    }

    // ---- what is in front of them ----

    /// `LookAhead`
    pub(super) unsafe fn looks_ahead(self) {
        let ahead = ahead();
        let sees = |thing: &Object| !self.update().is_held && thing.is_visible() && ahead.hit < 2.0;
        self.all().looks_at = ahead.thing().filter(sees);
        let Some(thing) = self.looks_at() else {
            return player_update::xr_rs_player_sees(self.update(), None, core::ptr::null());
        };
        let mut sees = Sees::default();
        let mut text: *const core::ffi::c_char;
        text = xr_rs_listeners_tip(thing.listeners());
        sees.tip = !text.is_null();
        if !sees.tip {
            let owner = Owner::of(thing).map(|owner| &*owner);
            sees.creature = thing.is(Kind::EntityAlive);
            sees.alive = sees.creature && crate::crews::is_alive(thing);
            sees.talks = sees.alive && owner.is_some_and(|owner| owner.may_talk);
            if sees.creature && !sees.alive {
                sees.closed = owner.is_some_and(|owner| owner.is_closed);
                sees.drags = !sees.closed && may_be_dragged(thing);
                sees.pockets = owner.is_some();
            }
            sees.vehicle = thing.is(Kind::Holder);
            if sees.vehicle {
                text = Ride::of(thing).map_or(core::ptr::null(), Ride::hint);
            }
            sees.takes = thing.is(Kind::InventoryItem) && self.item(thing).can_be_taken();
        }
        player_update::xr_rs_player_sees(self.update(), Some(&sees), text);
    }

    pub(crate) unsafe fn feels_around(self, at: Vec3, radius: f32) {
        senses::feel(&*self.0, at, radius);
    }
    /// Something is within reach from now on, or no longer.
    pub(super) unsafe fn counts(self, thing: Object, more: u32) {
        if !crate::ragdoll::support::of(thing).is_null() {
            self.update().counts_character(more);
        }
    }
    /// `feel_touch_on_contact`
    pub(crate) unsafe fn lets_touch(self, by: Object) -> bool {
        let ball = Sphere { p: self.center(), r: 0.1 };
        !by.is(Kind::CustomZone) || crate::zones::restrictor::holds(by, &ball)
    }
    /// `feel_touch_contact`
    pub(super) unsafe fn would_touch(self, thing: Object) -> bool {
        let is_loose = thing.is(Kind::InventoryItem) && self.item(thing).is_useful() && thing.parent().is_none();
        is_loose || thing.is(Kind::InventoryOwner) && thing != self.me()
    }
    /// `Feel_Grenade_Update`
    pub(super) unsafe fn feels_grenades(self) {
        let at = self.center();
        let (radius, time) = self.update().feels_grenades_in();
        for thing in area::touching(at, radius).into_iter().filter(|thing| !thing.goes()) {
            let Some(grenade) = crate::items::missile::grenade(thing) else { continue };
            if Missile::initiator(grenade) == self.me().id() || self.item(thing).is_useful() {
                continue;
            }
            if crate::items::missile::xr_rs_missile_flies_for(grenade) as f32 >= time {
                overlay::xr_rs_overlay_mark(thing.id());
            }
        }
        overlay::xr_rs_overlay_see_grenades(&at);
    }

    // ---- talk ----

    pub(crate) unsafe fn talks_to(self, person: Object) {
        let Some(them) = Owner::of(person) else { return };
        let me = self.owner();
        if !Owner::is_talked_to(them, Owner::face(me)) {
            return;
        }
        self.starts_to_talk(them);
        if let Some(windows) = game_windows::now() {
            windows.close_top();
            windows.start_talk((*them).holds_in_talk);
        }
    }
    /// `StartTalk`
    pub(crate) unsafe fn starts_to_talk(self, them: *mut Owner) {
        Owner::talks_with(self.owner(), Owner::face(them));
        if self.view().looks_around() {
            self.view().look_around(false);
        }
    }

    /// For a torch: how they look with their own eyes or from behind them, and the heading and the pitch of the camera
    pub(crate) fn torch_eyes(self) -> (TorchCamera, Vec2) {
        let is_behind = self.looks_from_behind();
        let active = self.camera().numbers();
        let looks = Vec2::new(active.yaw, active.pitch);
        let eye = self.eye().numbers();
        let seen = if is_behind { looks } else { Vec2::new(eye.yaw, eye.pitch) };
        let frame = Matrix { i: eye.up.cross(eye.dir), j: eye.up, k: eye.dir, c: eye.at, ..Matrix::IDENTITY };
        (TorchCamera { time: clock().delta, yaw: seen.x, pitch: seen.y, eye: frame, first_person: self.looks_out() }, looks)
    }

    // ---- vehicles and guns that stand ----

    pub(crate) fn gun_that_stands(self) -> Option<*mut Stand> {
        self.vehicle()?.whole()
    }
    /// `use_HolderEx`
    pub(crate) unsafe fn boards(self, vehicle: Object, by_force: bool) -> bool {
        let Some(ride) = Ride::of(vehicle) else { return false };
        if !by_force && (ride.lets_nobody_in() || !ride.lets_use(self.center())) {
            return false;
        }
        let me = self.me();
        if !ride.takes(me) {
            return false;
        }
        let bag = self.bag();
        bag.set_before(bag.active());
        bag.use_slot(0);
        self.hides_weapons(ALL_SLOTS, true);
        mover::Mover::vanish(self.mover());
        self.all().vehicle = Some(vehicle);
        self.update().set_holder(vehicle.id());
        if !self.all().bobbing.is_null() {
            self.effects().remove_camera(super::kinds::BOBBING);
            self.all().bobbing = core::ptr::null_mut();
        }
        making::drop_camera(None);
        let bones = bones_of(me);
        for name in [c"bip01_spine", c"bip01_spine1", c"bip01_spine2"] {
            models::untie(bones, bone(bones, name));
        }
        if ride.is_driven() {
            let idle = crate::player_animation::xr_rs_pose_drive(&self.all().pose, ride.driver_pose(), 0.0);
            if idle != crate::player_animation::NONE {
                models::play_whole(moves_of(me), idle, false, None, core::ptr::null_mut());
            }
            crate::reactions::walking::xr_rs_walker_plays(self.walker(), u32::MAX, core::ptr::null_mut());
        }
        ride.poses();
        const TOLD: u32 = 51;
        me.call_back(TOLD, Some(vehicle));
        true
    }
    /// `on_requested_spawn`
    pub(super) unsafe fn boards_if_it_can(self, vehicle: Object) {
        if vehicle.is(Kind::Holder) {
            self.boards(vehicle, true);
        }
    }
    /// `detach_Vehicle`
    pub(crate) unsafe fn gets_out(self, by_force: bool) {
        let Some(vehicle) = self.vehicle() else { return };
        let Some(ride) = Ride::of(vehicle) else { return };
        if !by_force && ride.lets_nobody_out() {
            return;
        }
        let me = self.me();
        let mover = self.mover();
        if vehicle.is(Kind::PhysicsShellHolder) {
            ride.may_split(false);
            let fits = mover::xr_rs_mover_change_box_if_it_fits(mover, 0, 9, 5, 0.01);
            ride.may_split(true);
            if !fits {
                return;
            }
        }
        let bag = self.bag();
        self.hides_weapons(ALL_SLOTS, false);
        bag.use_slot(bag.before());
        bag.set_before(0);
        walker::xr_rs_mover_appear(mover);
        if ride.is_driven() || self.gun_that_stands().is_some() {
            let (at, speed) = ride.way_out();
            walker::xr_rs_mover_put(mover, &at);
            walker::xr_rs_mover_push_on(mover, &speed);
            // `Direction()` gives a copy, so the camera does not turn.
        }
        ride.lets_go();
        self.all().vehicle = None;
        self.update().set_holder(u16::MAX);
        self.ties_bones();
        let (mut legs, mut torso) = (crate::player_animation::NONE, crate::player_animation::NONE);
        crate::player_animation::xr_rs_pose_stand(&self.all().pose, &mut legs, &mut torso);
        for motion in [legs, torso] {
            models::play_known(moves_of(me), motion);
        }
        const TOLD: u32 = 52;
        me.call_back(TOLD, Some(vehicle));
    }
    /// `use_Holder`
    unsafe fn uses_vehicle(self, vehicle: Option<Object>) {
        let gets_in = !self.rides();
        match vehicle {
            Some(vehicle) if gets_in => {
                if self.boards(vehicle, false) {
                    Wearer::light_goes_out(self.me());
                }
            }
            _ => self.gets_out(false),
        }
        let item = self.bag().in_hands();
        if let Some(hand) = item.is_there().then(|| Hand::of(item.object())).flatten() {
            hand.motion_over(hand.state().state);
        }
    }
    /// `steer_Vehicle`
    pub(crate) unsafe fn steers(self, angle: f32) {
        let Some(car) = self.vehicle().filter(|it| it.is(Kind::Car)).and_then(Ride::of) else { return };
        let motion = crate::player_animation::xr_rs_pose_drive(&self.all().pose, car.driver_pose(), angle);
        if motion != crate::player_animation::NONE {
            models::play_known(moves_of(self.me()), motion);
        }
    }

    // ---- weapons ----

    /// `HideAllWeapons`
    pub(crate) unsafe fn hides_all_weapons(self, on: bool) {
        self.hides_weapons(ALL_SLOTS, on);
    }
    /// `SetWeaponHideState`
    pub(crate) unsafe fn hides_weapons(self, slots: u16, on: bool) {
        if self.is_alive() && self.is_controlled() {
            self.me().send_event(HIDES_WEAPONS, |packet| {
                packet.w_u16(slots).expect("room for a number");
                packet.w_u8(on.into()).expect("room for a number");
            });
        }
    }
    /// `SetCantRunState`
    pub(crate) unsafe fn cannot_run(self, on: bool) {
        if self.is_alive() && self.is_controlled() {
            self.me().send_event(FORBIDS_SPRINT, |packet| packet.w_u8(if on { 1 } else { u8::MAX }).expect("room for a number"));
        }
    }
    /// `is_safemode`
    pub(crate) fn is_lowered(self) -> bool {
        self.update().is_lowered()
    }
    /// `GetAlcohol`
    pub(crate) unsafe fn alcohol(self) -> f32 {
        crate::actor_condition::who(&mut *self.all().condition.cast(), 0).alcohol()
    }
    /// `set_safemode`
    pub(crate) unsafe fn lowers(self, on: bool) {
        if !self.update().lowers(on) {
            return;
        }
        if let Some(hands) = Hands::now() {
            hands.player_moves(crate::actor_movement::ANY_MOVE);
            hands.look_how_it_moves();
        }
        const LOWERED: u32 = 55;
        const RAISED: u32 = 56;
        let gun = Arm::in_hands_of(self.me()).map(|arm| arm.object());
        self.me().call_back(if on { LOWERED } else { RAISED }, gun);
    }
    /// `GetWeaponAccuracy`
    pub(crate) unsafe fn spread(self) -> f32 {
        let arm = Arm::in_hands_of(self.me());
        let state = self.movement().state();
        let crouches = crate::world_extras::xr_rs_extras_moves(state) & CROUCHES != 0;
        let (aims, turned) = (self.update().is_aiming(), self.view().turn_speed());
        let [base, aiming, by_speed, by_running, by_crouching, by_lying] = self.update().spread();
        // Both ways to measure how fast they turn give the same.
        let _ = g_fix_avelocity_spread.get();
        actor_spread(&ActorSpread {
            weapon: arm.map(Arm::known),
            base,
            aiming,
            by_speed,
            by_running,
            by_crouching,
            by_lying,
            turning: turned,
            speed: (*self.mover()).speed_now(),
            smooth: (g_smooth_ads_transition.get() != 0).into(),
            aiming_counts_all: (g_apply_pdm_to_ads.get() != 0).into(),
            aims: aims.into(),
            sights_move: arm.is_some_and(Arm::is_turning).into(),
            runs: self.is_fast().into(),
            crouches: crouches.into(),
            pellets: arm.is_some_and(Arm::has_pellets).into(),
        })
    }
    pub(crate) fn spread_at_stand(self) -> f32 {
        let zooms = self.gun_that_stands().is_some_and(|gun| unsafe { Stand::is_zoomed(gun) });
        let [base, aiming, ..] = self.update().spread();
        if zooms { aiming } else { base }
    }

    /// `OnItemDrop`, after what everybody does
    pub(crate) unsafe fn loses(self, thing: Object, goes: bool) {
        let item = self.item(thing);
        let was_in_slot = item.is_in_slot();
        if was_in_slot && thing.is(Kind::Outfit) {
            if let Some(outfit) = thing.whole::<Dress>() {
                Dress::show(outfit, self.me(), false, false);
            }
        }
        if let Some(arm) = Arm::of(thing).filter(|_| was_in_slot) {
            arm.zoom_out();
            arm.sees_as_before();
        }
        let bag = self.bag();
        if !goes && item.own_slot() == GRENADES && !bag.in_slot(GRENADES).is_there() {
            let grenade = bag.for_slot(GRENADES, item);
            if grenade.is_there() {
                bag.to_slot(GRENADES, grenade, false, true);
            }
        }
    }
    pub(crate) unsafe fn seeds(self, aiming: bool, with: u32) {
        let seed = seed(with);
        if aiming {
            self.update().set_zoom_seed(seed);
        } else {
            self.update().set_shot_seed(seed);
        }
    }
    /// `throw_force`
    pub(crate) unsafe fn throw_force(self, missile: Object, force: f32) -> f32 {
        if self.is_alive() { super::xr_rs_player_throws(missile, force) } else { 0.0 }
    }
    /// `PowerHit`
    pub(crate) unsafe fn tires(self, power: f32, worn: bool) {
        self.does_effort(Effort::Hit { power, worn });
    }

    // ---- what events do ----

    pub(super) unsafe fn hears(self, deed: Deed) {
        let asking = Asking { deed: Some(deed), ..Asking::new(self) };
        let answer = |what, n, m| asking.event(what, n, m).unwrap_or(0);
        player_events::happen(crate::rules::Game(&answer), deed.packet(), deed.which as u16, &raw mut (*self.0).movement);
    }
    /// `MoveActor`
    pub(crate) unsafe fn is_put(self, place: Vec3, turn: Vec3) {
        let to = Matrix { c: place, ..Matrix::IDENTITY };
        let (yaw, pitch, camera) = player_events::turned(turn.x, turn.y);
        self.movement().looks(yaw);
        self.update().look_at(yaw, pitch);
        self.camera().turns_to(camera, self.update().looks_angles()[1], self.update().looks_angles()[2]);
        self.is_put_as(&to);
    }
    /// `ForceTransform`
    pub(crate) unsafe fn is_put_as(self, to: &Matrix) {
        crate::ragdoll::body::xr_rs_body_put(self.support().cast(), to);
    }
}

impl Asking {
    unsafe fn input(&self, what: player_input::Ask, n: u32, m: u32) -> Answer {
        use player_input::Ask;
        let p = self.player;
        let looks_at = |kind| p.looks_at().is_some_and(|o| o.is(kind));
        let ride = || p.vehicle().and_then(Ride::of);
        match what {
            Ask::IsTalking => return yes((*p.owner()).talks),
            Ask::IsAllowed => return yes(!p.update().is_held || n == action::WEAPON_1 || n == action::FIRE && p.bag().active() == 0),
            Ask::ScriptLetsFire => {
                crate::graphics::upscaler::latency_mark(FLASH);
                // Tronex: export to allow/prevent weapon fire if returned false
                return yes(Function::find_for::<bool>(b"_G.CActor_Fire").is_none_or(|f| f.ask::<bool>(())));
            }
            Ask::IsAlive => return yes(p.is_alive()),
            Ask::Rides => return yes(p.rides()),
            Ask::RideTakesKey => {
                let how = if n == Input::Press as u32 { Key::Press } else if n == Input::Release as u32 { Key::Release } else { Key::Hold };
                if let Some(ride) = ride() {
                    ride.key(m, how);
                }
            }
            Ask::RideTakesMouse => {
                if let Some(ride) = ride() {
                    ride.mouse([self.input.0, self.input.1]);
                }
            }
            Ask::RideHasWeapons => return yes(ride().is_some_and(Ride::lets_shoot)), // a script may have let them out
            Ask::SightTakesWheel => return yes(ride().is_some_and(|ride| ride.wheel(self.input.0))),
            Ask::ItemsTake => return yes(p.bag().action(n, if m != 0 { 1 } else { 2 }, (*p.bag()).in_slot(PDA).is_there())),
            Ask::Options => return Some(psActorFlags.get()),
            Ask::WheelDoes => {
                use game_settings::{mouseWheelChangeWeapon, mouseWheelInvertChangeWeapons, mouseWheelInvertZoom};
                let bit = |setting: i32, bit: u32| if setting != 0 { bit } else { 0 };
                return Some(bit(mouseWheelInvertZoom.get(), 1) | bit(mouseWheelChangeWeapon.get(), 2) | bit(mouseWheelInvertChangeWeapons.get(), 4));
            }
            Ask::CanLookAround => return yes(p.can_look_around()),
            Ask::SetCamera => p.takes_camera([FIRST_EYE, LOOK_AT, FREE_LOOK][n as usize]),
            Ask::CameraTurns => return yes(p.all().camera as usize != FREE_LOOK),
            Ask::MoveCamera => {
                let factor = if m != 0 { p.look_factor() } else { 1.0 };
                p.camera().moves(n, 0.0, factor, clock().delta);
            }
            Ask::HandsAreBusy => {
                let item = p.bag().in_hands();
                if let Some(hands) = if item.is_there() { in_hands_of(item.object()) } else { None } {
                    hands.step_since = clock().global_ms;
                }
            }
            Ask::LookWithMouse => p.looks_with_mouse(self.input.0, self.input.1),
            Ask::ToggleDetector => {
                let device = p.bag().in_slot(DETECTOR);
                if let Some(device) = if device.is_there() { HandDevice::of(device.object()) } else { None } {
                    let has_other = Hands::now().is_some_and(|hands| !hands.seen().items[0].is_null());
                    device.toggle(has_other, Wanted::Other);
                }
            }
            Ask::QuickUse => p.uses_quickly(n as usize),
            Ask::IsRunning => return yes(crate::the_game::xr_rs_game_runs()),
            Ask::Drop => p.drops_what_is_held(),
            Ask::ActiveSlot => return Some(p.bag().active().into()),
            Ask::SlotBefore => return Some(p.bag().before().into()),
            Ask::HasItemIn => return yes(self.slot(n).is_there()),
            Ask::IsUsable => return yes(p.looks_at().is_some_and(|it| !it.is(Kind::InventoryItem))),
            Ask::Use => {
                if let Some(thing) = p.looks_at() {
                    xr_rs_object_is_used(thing, p.me());
                }
            }
            Ask::UsesAsUsual => return yes(p.looks_at().is_none_or(|thing| works_by_itself(thing))),
            Ask::HasBox => return yes(p.looks_at().is_some_and(|thing| thing.is(Kind::InventoryBox) && works_by_itself(thing))),
            Ask::OpenBox => {
                let thing = p.looks_at()?;
                if let (Some(windows), Some(chest)) = (game_windows::now(), thing.part(Kind::InventoryBox)) {
                    let is_open = thing.whole::<Kept>().is_some_and(|it| !(*Kept::chest(it)).closed);
                    if is_open {
                        windows.start_with(game_windows::Mode::Search, Owner::face(p.owner()), core::ptr::null_mut(), chest.as_ptr());
                    }
                }
            }
            Ask::DragsSomething => return yes(p.drags()),
            Ask::LetGo => walker::xr_rs_mover_let_go(p.mover()),
            Ask::HasBody => return yes(aimed_at().is_some_and(|o| o.is(Kind::PhysicsShellHolder))),
            Ask::IsDragKeyDown => {
                const LEFT_SHIFT: i32 = 0x2a;
                return yes(crate::typing::is_down(LEFT_SHIFT));
            }
            Ask::MayDrag => {
                let body = aimed_at()?;
                let may = may_be_dragged(body);
                return yes(Function::find_for::<bool>(b"_G.CActor__OnBeforePHCapture").map_or(may, |f| f.ask::<bool>((body.for_scripts(), may))));
            }
            Ask::Drag => {
                let body = aimed_at().filter(|o| o.is(Kind::PhysicsShellHolder))?;
                walker::xr_rs_mover_carry_bone(p.mover(), Some(body), ahead().element() as u16);
            }
            Ask::IsVehicle => return yes(aimed_at().is_some_and(|o| o.is(Kind::Holder))),
            Ask::GetIn => p.tells_of_vehicle(GETS_IN, aimed_at()?.id()),
            Ask::GetOut => p.tells_of_vehicle(GETS_OUT, p.vehicle()?.id()),
            Ask::HasPerson => return yes(looks_at(Kind::InventoryOwner)),
            Ask::IsPersonAlive => return yes(p.looks_at().is_some_and(|who| crate::crews::is_alive(who))),
            Ask::Talk => {
                if !(*p.owner()).talks {
                    p.talks_to(p.looks_at()?);
                }
            }
            Ask::SearchPerson => p.searches_person(),
        }
        DONE
    }

    unsafe fn event(&self, what: player_events::Ask, n: u32, m: u32) -> Answer {
        use player_events::Ask;
        let p = self.player;
        let bag = p.bag();
        match what {
            Ask::Find => {
                self.object.set(game().find_any(n as u16));
                return yes(self.object.get().is_some());
            }
            Ask::PressKey => return self.is_done(p.gets_input(Input::Press, n as i32, 0)),
            Ask::ReleaseKey => return self.is_done(p.gets_input(Input::Release, n as i32, 0)),
            Ask::ZoomSeed => return self.is_done(p.update().set_zoom_seed(seed(n))),
            Ask::ShotSeed => return self.is_done(p.update().set_shot_seed(seed(n))),
            Ask::TakeSlot => return self.is_done(bag.activate(n as u16, false)),
            Ask::BlockSlots => return self.is_done(bag.set_blocked(n as u16, m != 0)),
            Ask::Move => {
                let packet = self.deed?.packet();
                let mut vector = || packet.r_vec3().expect("an event does not end within its packet");
                let (place, turn) = (vector(), vector());
                return self.is_done(p.is_put(Vec3::from(place), Vec3::from(turn)));
            }
            Ask::GetOut => {
                if p.rides() {
                    p.uses_vehicle(None);
                }
                return DONE;
            }
            Ask::Rest => {
                let c = p.condition();
                c.body.power = c.body.power_max;
                c.clear_wounds();
                return DONE;
            }
            Ask::Heal => {
                let c = p.condition();
                c.health = c.max_health;
                return DONE;
            }
            Ask::Say if n == says::NO_SUCH_TO_TAKE => {
                return self.is_done(say(format!("! GE_OWNERSHIP_TAKE: Object not found. object_id = [{m}]")));
            }
            Ask::Say if n == says::NO_SUCH_TO_DROP => {
                return self.is_done(say(format!("! GE_OWNERSHIP_REJECT: Object not found, id = {m}")));
            }
            Ask::Say if n == says::NO_ARTEFACT => {
                return self.is_done(say(format!("! GEG_PLAYER_ACTIVATEARTEFACT: Artefact not found. artefact_id = [{m}]")));
            }
            Ask::Say if n == says::NO_HOLDER => return self.is_done(say(format!("! Error: No object to attach holder [{m}]"))),
            _ => {}
        }
        let thing = self.object.get()?;
        let item = || p.item(thing);
        match what {
            Ask::IsGoing => return yes(thing.goes()),
            Ask::CanTake => return yes(bag.can_take(item())),
            Ask::Take => {
                crate::things::change_parent(thing, Some(p.me()), false);
                bag.comes(item(), false, true);
            }
            Ask::Refuse => p.me().send_event(REJECTED, |packet| packet.w_u16(thing.id()).expect("room for a number")),
            Ask::SetGoes => {
                thing.set_bit(crate::things::bits::GOES_SOON, n != 0);
            }
            Ask::Owner => return Some(thing.parent().map_or(0, |owner| if owner.id() == p.me().id() { 1 } else { 2 })),
            Ask::Drop => {
                bag.goes(item(), n != 0, m != 0);
                deny(thing);
                return yes(true);
            }
            Ask::PutThere => {
                let place = self.deed?.packet().r_vec3().expect("an event does not end within its packet");
                if let Some(artefact) = thing.whole::<Artefact>() {
                    artefact::Artefact::put(artefact, Vec3::from(place));
                }
            }
            Ask::Activate => {
                let artefact = thing.whole::<Artefact>();
                if let Some(artefact) = artefact {
                    artefact::Artefact::activate(artefact);
                }
                return yes(artefact.is_some());
            }
            Ask::GetIn => {
                if !Ride::of(thing).is_some_and(Ride::is_taken) {
                    p.uses_vehicle(Some(thing));
                }
            }
            Ask::ToSlot => {
                bag.to_slot(n as u16, item(), m == 0, false);
            }
            Ask::ToBelt => {
                bag.to_belt(item(), false);
            }
            Ask::ToBag => {
                bag.to_bag(item(), false);
            }
            Ask::Eat => {
                p.eats(thing, item());
            }
            Ask::Say => {
                let named = |o: Object, name: crate::configs::SharedStr| format!("[{}][{}]", o.id(), String::from_utf8_lossy(name.text()));
                let (me, it) = (named(p.me(), p.me().name()), named(thing, thing.section()));
                say(match thing.parent() {
                    None => format!("! ERROR: Actor {me} tries to reject item {it} that has no parent"),
                    Some(owner) => format!("! ERROR: Actor {me} tries to drop not own item {it}, his parent is {}", named(owner, owner.name())),
                });
            }
            _ => {}
        }
        DONE
    }
    fn is_done<T>(&self, _: T) -> Answer {
        DONE
    }
}

//! How the player moves, turns and is moved: the body, the cameras, the motions of the model and the legs that they see themselves. Port of
//! `src/xrGame/Actor_Movement.cpp`, `ActorCameras.cpp`, `ActorAnimation.cpp`, `player_hud_legs.cpp`, and of `CActor::g_Physics`.

use crate::gear::wearer::Wearer;
use crate::attached::{owner, place, show};
use crate::items::hand_calls::Hand;
use super::day::clock;
use super::doors::{bone, bones_of, in_hands_of, moves_of};
use super::whole::{Played, FIRST_EYE, FREE_LOOK};
use super::{Moving, Player};
use crate::actor_movement::{self as walk};
use crate::camera_lists::{self, CameraWork};
use crate::engine_device::data;
use crate::engine_settings::{g_ironsights_factor, psHUD_FOV};
use crate::graphics::settings::ps_actor_shadow_flags;
use crate::game_settings::{
    disableActorBodyRotationDelay, f_Freelook_cam_limit, g_actor_camera_collision_mode, firstPersonDeath, firstPersonDeathHeadScale, flags::*, g_fov, g_freelook_while_reloading,
    legs_in_demo_record, legs_in_low_crouch, legs_render_attachments_shadow, offsetB, offsetH, offsetP, offsetX, offsetY, offsetZ,
    psHUD_FOV_def, psHUD_Flags, r__actor_shadow_in_demo_record, showActorBody, viewportNearOffset, AllowAccelDuringLookOut,
    g_legs_enabled,
};
use crate::graphics::scene::{xr_rs_scene_add, Scene};
use crate::graphics::hands as models;
use crate::graphics::hands::Instance;
use crate::graphics::showing;
use crate::npc_memory::mind::World;
use crate::hit::Blow;
use crate::items::bag::Carried;
use crate::items::gun::Arm;
use crate::items::on_screen::Hands;
use crate::math::{Matrix, Vec2, Vec3};
use crate::object::{Kind, Object};
use crate::physics::made;
use crate::physics::mover::{self, Ground};
use crate::physics::{clear_view, hands, making};
use crate::physics::ladder::State as Ladder;
use crate::physics::walker;
use crate::player_animation as poses;
use crate::player_cameras as cams;
use crate::player_legs::{self as legs, Made, Stage};
use crate::player_update;
use crate::scripts::calls::Function;
use crate::view_effects::ffi::{self as views, CameraMotion, StrengthOf};
use crate::view_effects::ShotRecoil;
use crate::weapon::{CameraRecoil, Recoil};
use crate::whole::{config, send_hit, Deed};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use std::ffi::CString;

/// `cammera_into_collision_shift`
pub(super) const SHIFT: f32 = 0.05;
const LADDER_LIMIT: f32 = 1.0;
const FREE_LIMIT_UP: f32 = 0.75;
const NO_SLOT: u16 = 0;
const DETECTOR: u16 = 9;
const BOLT: u16 = 6;

/// `mcClimb`
const CLIMB: u32 = walk::CLIMB;

impl Player {
    pub(crate) fn is_fast(self) -> bool {
        walk::accelerated(self.movement().state(), self.update().is_aiming(), AllowAccelDuringLookOut.get() != 0)
    }
    pub(super) unsafe fn center(self) -> Vec3 {
        self.me().center().unwrap_or(self.me().position())
    }
    pub(crate) unsafe fn radius(self) -> f32 {
        self.me().radius().unwrap_or(0.0) + Arm::in_hands_of(self.me()).and_then(|arm| arm.object().radius()).unwrap_or(0.0)
    }

    /// `set_actor_box_y_offset`
    pub(crate) unsafe fn moves_box(self, which: u32, up: f32) {
        crate::physics::mover::xr_rs_mover_read_box(&mut *self.mover(), &config(), c"actor".as_ptr(), which, SHIFT / 2.0, Some(&up));
    }

    // ---- where they go ----

    /// `g_cl_CheckControls`: how high they jump
    pub(super) unsafe fn checks_controls(self, keys: u32, dt: f32) -> f32 {
        let mut jump = 0.0;
        let mut accel = self.update().accel();
        let ground = (*self.mover()).ground() as u32;
        self.with_moving(|calls, ctx| {
            walk::xr_rs_walk_controls(&raw mut (*self.0).movement, calls, ctx, keys, ground, dt, &mut accel, &mut jump);
        });
        self.update().set_accel(accel);
        jump
    }
    /// `g_cl_ValidateMState`
    pub(super) unsafe fn has_gone(self, dt: f32, keys: u32) {
        let mover = &*self.mover();
        let (landed, speed, unhurt) = (mover.has_landed(), mover.crash_speed(), crate::math::scalar::is_zero(mover.crash_cost(), 0.000_000_1));
        self.with_moving(|calls, ctx| walk::xr_rs_walk_after_moving(&raw mut (*self.0).movement, calls, ctx, keys, dt, landed, speed, unhurt));
    }
    unsafe fn with_moving(self, act: impl FnOnce(&walk::Calls, *mut c_void)) {
        let mut now = Moving { player: self };
        act(&walk::Calls { ask: super::moves, around }, (&raw mut now).cast());
    }

    /// What moving wants of the body and the camera
    pub(super) unsafe fn answers_moving(self, what: walk::Ask, which: u32, number: f32) -> i32 {
        use walk::Ask;
        match what {
            Ask::Box => {
                crate::physics::mover::Mover::wake(self.mover());
                mover::xr_rs_mover_change_box_if_it_fits(self.mover(), which, 9, 5, 0.01).into()
            }
            Ask::StandUp => mover::xr_rs_mover_change_box_if_it_fits(self.mover(), 0, 9, 5, 0.01).into(),
            Ask::StopMoving => {
                self.stops_moving();
                0
            }
            Ask::Camera => {
                self.camera_moves(which as usize, number);
                0
            }
            Ask::Ladder => {
                if which == 1 { self.enters_ladder() } else { self.leaves_ladder() }
                0
            }
            Ask::Weapons => {
                self.hides_weapons(u16::MAX, which == 1);
                0
            }
            _ => 0,
        }
    }

    /// The animation of the camera for a move that begins
    unsafe fn camera_moves(self, which: usize, strength: f32) {
        const EFFECT: i32 = super::kinds::MOVING;
        const MOVES: [&str; 6] = ["", "sprint", "strafe_left", "strafe_right", "move_fwd", "move_back"];
        if !self.is_controlled() || self.effects().has_camera(EFFECT) {
            return;
        }
        let name = CString::new(format!("camera_effects\\actor_move\\{}.anm", MOVES[which])).expect("a name without zeros");
        if !crate::file_system::game::files().exists(Some(c"$game_anims$"), name.to_bytes()) {
            return;
        }
        let (life, does) = CameraMotion::named(name.as_ptr(), true, &StrengthOf::fixed(strength / 70.0)).open();
        self.effects().add_camera(CameraWork::new(EFFECT, life, does).leaves_hands());
    }

    pub(crate) fn stops_sprint(self) {
        self.movement().wants_no_sprint();
    }
    /// `StopAnyMove`
    pub(crate) unsafe fn stops_moving(self) {
        self.movement().stops_any_move();
        if self.is_viewed() {
            if let Some(hands) = Hands::now() {
                hands.player_moves(0);
            }
        }
    }

    /// `g_Physics`
    pub(super) unsafe fn goes_on(self, mut accel: Vec3, jump: f32, dt: f32) {
        let me = self.me();
        player_update::xr_rs_player_slow_down(self.update(), dt, &mut accel);
        if self.is_alive() {
            let mover = self.mover();
            if self.movement().goes(CLIMB) && !self.eye().numbers().is_turned_to_ladder() {
                accel = Vec3::ZERO;
            }
            let camera = self.camera().numbers().dir;
            mover::xr_rs_mover_walk(mover, &mut accel, &camera, jump);
            let is_outside = (*mover).is_outside();
            if self.update().is_out_of_level() != is_outside && self.is_controlled() {
                const LEAVES: u32 = 6;
                const COMES_BACK: u32 = 7;
                me.call_back(if is_outside { LEAVES } else { COMES_BACK }, Some(me));
                self.update().set_out_of_level(is_outside);
            }
            me.set_position((*mover).where_it_is());
            (*mover).does_not_sleep();
        }
        if me.is_local() && self.is_alive() {
            let mover = self.mover();
            if (*mover).has_landed() {
                let fall = CameraWork::new(super::kinds::FALL, 1.0, *views::xr_rs_view_fall((*mover).crash_power())).leaves_hands();
                self.effects().add_camera(fall);
            }
            let mut blow = Blow::NONE;
            if walker::xr_rs_mover_crash(mover, &mut blow) {
                self.update().is_hit_by(blow.who.map_or(u16::MAX, Object::id), u16::MAX);
                if self.is_controlled() {
                    blow.weapon_id = blow.who_id;
                    send_hit(me.id(), &blow);
                }
            }
        }
    }

    // ---- which way they look ----

    /// `g_Orientate`
    pub(super) unsafe fn turns_body(self, state: u32, dt: f32) {
        if !self.is_alive() || self.movement().goes(CLIMB) && self.turns_to_ladder() {
            return;
        }
        let sideways = if self.has_first_eye() && Hands::now().is_some() && self.all().legs.are_there() { 0.15 } else { 1.0 };
        let (me, mut place) = (self.me(), self.me().place());
        let at = me.position();
        walk::xr_rs_walk_face(self.movement(), state, sideways, dt, self.view().height(), &at, &mut place);
        me.set_place(place);
    }
    /// `g_LadderOrient`. False: it is not steep enough.
    unsafe fn turns_to_ladder(self) -> bool {
        let mut normal = Vec3::ZERO;
        walker::xr_rs_mover_ground(self.mover(), &mut normal);
        let (me, mut place) = (self.me(), self.me().place());
        let at = me.position();
        let turns = walk::xr_rs_walk_face_ladder(&normal, &at, &mut place);
        if turns {
            me.set_place(place);
        }
        turns
    }
    /// `g_cl_Orientate`
    pub(super) unsafe fn turns(self, state: u32, dt: f32) {
        let all = self.all();
        let looks_around = all.view.free_look() != cams::DISABLED;
        let from_outside = all.camera as usize == FREE_LOOK;
        let camera = if from_outside { all.cameras[FIRST_EYE].numbers() } else { all.cameras[all.camera as usize].numbers() };
        let (mut yaw, mut pitch) = (-camera.yaw, camera.pitch);
        if !from_outside && looks_around {
            let (old, share) = all.view.free_look_from();
            walk::xr_rs_walk_look_around(&mut yaw, &mut pitch, old, share);
        }
        all.update.set_torso(yaw, pitch);
        let slot = self.bag().active();
        let gun = if slot == NO_SLOT { None } else { Some(self.bag().in_slot(slot)).filter(|gun| gun.is_there() && crate::items::gun::Arm::is_one_of(gun.object(), crate::items::states::kind::MAGAZINED)) };
        let sways = !self.has_first_eye() && gun.and_then(|gun| Arm::of(gun.object())).is_some_and(|arm| arm.fires_single());
        let recoil = sways.then(|| self.last_recoil());
        player_update::xr_rs_player_look(&mut all.update, recoil.as_ref());
        let at_once = disableActorBodyRotationDelay.get() != 0 || crate::engine_cpp::clock_of(crate::engine_cpp::Which::Game).speed < 1.0;
        walk::xr_rs_walk_turn(&mut all.movement, all.update.torso_angles()[0], state, at_once, dt);
    }

    // ---- the cameras ----

    pub(super) unsafe fn enters_ladder(self) {
        self.turns_to_ladder();
        let ahead = self.me().place().k;
        cams::xr_rs_cams_ladder(self.eye().numbers(), Some(&ahead), LADDER_LIMIT);
    }
    pub(super) fn leaves_ladder(self) {
        cams::xr_rs_cams_ladder(self.eye().numbers(), None, LADDER_LIMIT);
    }

    pub(super) unsafe fn can_look_around(self) -> bool {
        if !self.has_first_eye() || Hands::now().is_some_and(|hands| hands.seen().script_part == 2) {
            return false;
        }
        let ladder = walker::xr_rs_mover_ladder(self.mover());
        if !matches!(ladder, Ladder::NoLadder | Ladder::None) || self.rides() {
            return false;
        }
        let item = self.bag().in_hands();
        let mut held = cams::Held { weapon: false, zoomed: false, state: 0 };
        if item.is_there() {
            if item.is_a(Kind::Missile) {
                held.state = in_hands_of(item.object()).map_or(0, |hands| hands.state);
            } else if let Some(arm) = Arm::of(item.object()) {
                held = cams::Held { weapon: true, zoomed: arm.zoom().on, state: in_hands_of(item.object()).map_or(0, |hands| hands.state) };
            }
        }
        cams::xr_rs_cams_hands_let_look(Some(&held), g_freelook_while_reloading.get() != 0)
    }

    /// `CameraHeight`
    pub(super) unsafe fn eye_height(self) -> f32 {
        let mut size = Vec3::ZERO;
        mover::xr_rs_mover_size(&*self.mover(), &mut size);
        self.update().eye_height() * (size.y - SHIFT)
    }

    /// `HandsFov`
    unsafe fn fov_of_hands(self) -> f32 {
        let usual = psHUD_FOV_def.get();
        if !self.has_first_eye() {
            return usual;
        }
        let fov = |item: Carried| {
            let hand = if item.is_there() { Hand::of(item.object()) } else { None }?;
            Hands::now()?.place_of(hand.item()).map(|_| hand.state().fov)
        };
        let (right, left) = (fov(self.bag().in_hands()), fov(self.bag().in_slot(DETECTOR)));
        cams::xr_rs_cams_hands_fov(right.as_ref(), left.as_ref(), usual)
    }
    /// `currentFOV`
    pub(crate) unsafe fn fov(self) -> f32 {
        let fov = g_fov.get();
        if !draws_weapon(psHUD_Flags.get()) || !self.has_first_eye() {
            return fov;
        }
        match Arm::in_hands_of(self.me()) {
            Some(arm) if arm.zoom().on && (!arm.has_picture() || !arm.is_turning()) => {
                cams::xr_rs_cams_aiming_fov(fov, arm.zoom().now, g_ironsights_factor.get())
            }
            _ => fov,
        }
    }

    /// `cam_Update`
    pub(super) unsafe fn moves_camera(self, dt: f32, fov: f32) {
        if self.rides() {
            return;
        }
        let all = self.all();
        let controlled = self.is_controlled();
        if controlled {
            psHUD_FOV.set(self.fov_of_hands());
        }
        let mover = self.mover();
        let first_person = self.has_first_eye();
        let device = &(*data()).numbers;
        let body = self.me().place();
        let bones = all.update.eye_bones();
        let sees_death = first_person && firstPersonDeath.get() != 0 && !self.is_alive() && !all.death_view.is_null();
        let model = bones_of(self.me());
        let dead = sees_death.then(|| cams::Dead {
            eye: &*models::bone_now(model, bones.1),
            head: &*models::bone_now(model, bones.0),
            offsets: cams::DeathOffsets {
                h: offsetH.get(),
                p: offsetP.get(),
                b: offsetB.get(),
                x: offsetX.get(),
                y: offsetY.get(),
                z: offsetZ.get(),
            },
            near: viewportNearOffset.get(),
        });
        let ladder = match walker::xr_rs_mover_ladder(mover) {
            _ if !mover::Mover::is_there(mover) => cams::NO_LADDER,
            Ladder::ClimbingDown => cams::CLIMBING_DOWN,
            _ => 1,
        };
        let look = cams::Look {
            dt,
            frame_dt: clock().delta,
            near: device.near,
            fov: device.fov,
            aspect: device.aspect,
            height: self.eye_height(),
            ladder_limit: LADDER_LIMIT,
            free_limits: Vec2::new(f_Freelook_cam_limit.get(), FREE_LIMIT_UP),
            body: &body,
            legs: None,
            dead: dead.as_ref(),
            ladder,
            first_person,
            can_turn: all.camera as usize != FREE_LOOK,
            can_lean: controlled,
            on_ground: (*mover).ground() == Ground::Below,
        };
        let mut now = Looking { player: self, dt, fov };
        let near = cams::xr_rs_cams_update(
            &raw mut all.view, self.eye().numbers(), &raw mut all.movement, all.update.torso_pointer(), &look, &LOOKS, (&raw mut now).cast(),
        );
        if self.is_focused() {
            let Some(level) = camera_lists::of_level() else { return };
            level.follows(self.camera().numbers());
            const DEMO: i32 = 0;
            if self.has_first_eye() && !level.has_camera(DEMO) && !crate::engine_device::shows_second_picture() {
                self.effects().shows(near);
            }
        }
    }

    // ---- shots move the camera ----

    fn recoil<'a>(self) -> Option<&'a mut ShotRecoil> {
        // SAFETY: it lives as long as the effect.
        self.effects().camera(super::kinds::SHOT).and_then(|work| unsafe { views::xr_rs_view_recoil_of(work.does()).as_mut() })
    }
    /// `on_weapon_shot_start`
    pub(crate) fn shot_begins(self, weapon: Object, usual: &CameraRecoil, aimed: &CameraRecoil) {
        let numbers = if self.update().is_aiming() { aimed } else { usual };
        let seed = self.update().shot_seed();
        // SAFETY: the main thread
        let frame = unsafe { (*data()).frame };
        let shoots = |shot: &mut ShotRecoil| shot.shoots(weapon, numbers, seed, frame);
        match self.recoil() {
            Some(shot) => shoots(shot),
            None => {
                let recoil = Recoil::new(numbers);
                let mut work = CameraWork::new(super::kinds::SHOT, 100_000.0, *views::xr_rs_view_recoil(&recoil));
                // SAFETY: as above
                unsafe { views::xr_rs_view_recoil_of(work.does()).as_mut() }.map(shoots);
                self.effects().add_camera(work);
            }
        }
    }
    /// `on_weapon_shot_update`
    fn shot_goes_on(self) {
        let Some(shot) = self.recoil() else { return };
        let camera = self.camera().numbers();
        cams::xr_rs_cams_recoil(camera, false);
        let [up, aside] = shot.change();
        camera.pitch -= up;
        camera.yaw -= aside;
        cams::xr_rs_cams_recoil(camera, true);
        if !shot.is_active() {
            self.effects().remove_camera(super::kinds::SHOT);
        }
    }
    /// `on_weapon_shot_stop`
    pub(crate) fn shot_ends(self) {
        if let Some(shot) = self.recoil().filter(|shot| shot.is_active()) {
            shot.stops_shooting();
        }
    }
    pub(crate) fn last_recoil(self) -> Vec3 {
        self.recoil().map_or(Vec3::ZERO, |shot| {
            let [up, aside] = shot.change();
            Vec3::new(-up, -aside, 0.0)
        })
    }

    // ---- the motions of the model ----

    /// `g_SetAnimation`
    pub(crate) unsafe fn animates(self) {
        let all = self.0;
        if !self.is_alive() {
            if poses::xr_rs_pose_die(&raw mut (*all).pose) {
                (*all).movement.has_no_state();
            }
            return;
        }
        let own_legs = Hands::now().is_some() && self.is_focused() && (*all).legs.are_there();
        let seen = self.is_viewed();
        let moves = poses::Moves {
            now: self.movement().state(),
            before: self.movement().state_before(),
            accelerated: self.is_fast(),
            own_legs,
            seen,
            zooms: seen && self.update().is_aiming(),
        };
        poses::xr_rs_pose_play(&raw mut (*all).pose, self.0.cast(), &POSES, &moves, self.movement().state());
    }

    unsafe fn held(self, state: u32) -> poses::Held {
        let update = self.update();
        let mut to = poses::Held {
            safe: update.is_lowered(),
            accelerated: walk::accelerated(state, update.is_aiming(), AllowAccelDuringLookOut.get() != 0),
            ..poses::Held::NOTHING
        };
        let item = self.bag().in_hands();
        let Some(hands) = (if item.is_there() { in_hands_of(item.object()) } else { None }) else { return to };
        let thing = item.object();
        (to.kind, to.slot, to.state, to.drops) = (poses::OTHER, hands.animation_slot, hands.state, update.has_drawn_back());
        if let Some(arm) = Arm::of(thing) {
            to.kind = if crate::items::gun::Arm::is_one_of(thing, crate::items::states::kind::KNIFE) { poses::KNIFE } else { poses::WEAPON };
            to.zoomed = arm.zoom().on;
            if let Some(step) = arm.reload_step() {
                to.reload = step;
            }
        } else if thing.is(Kind::Missile) {
            to.kind = poses::MISSILE;
        } else if thing.is(Kind::Artefact) {
            to.kind = poses::ARTEFACT;
        } else if thing.is(Kind::Pda) {
            to.kind = poses::PDA;
            to.zoomed = crate::items::pda::is_zoomed(thing);
        }
        to
    }

    unsafe fn plays(self, part: u32, motion: u32, from: f32) {
        let all = self.all();
        let moves = moves_of(self.me());
        match part {
            poses::part::LEGS => {
                all.legs_blend = models::play_part(moves, motion, legs_ended, self.0.cast());
                if let Some(blend) = all.legs_blend.as_mut() {
                    blend.time_current = blend.time_total * from;
                }
                crate::reactions::walking::xr_rs_walker_plays(self.walker(), motion, all.legs_blend.cast());
            }
            poses::part::TORSO => all.torso_blend = models::play_whole(moves, motion, true, None, null_mut()),
            poses::part::BUSY_TORSO => all.torso_blend = models::play_whole(moves, motion, true, Some(torso_ended), self.0.cast()),
            _ => models::play_known(moves, motion),
        }
    }

    /// Which motion the legs or the torso play for a gun that stands
    pub(crate) fn motion_of(self, legs: bool) -> u32 {
        *self.all().pose.plays(legs)
    }
    /// They play this one now, whoever has begun it, and no steps are heard with it.
    pub(crate) unsafe fn plays_now(self, legs: bool, motion: u32) {
        *self.all().pose.plays(legs) = motion;
        crate::reactions::walking::xr_rs_walker_plays(self.walker(), u16::MAX.into(), core::ptr::null_mut());
    }
    /// `HitSignal`: the body shakes. `dir` as the player sees it
    pub(crate) unsafe fn flinches(self, percent: f32, dir: &Vec3, bone: u16) {
        if !self.is_alive() {
            return;
        }
        let bone = models::param(bones_of(self.me()), bone, 1);
        let mut power = 0.0;
        let which = player_update::xr_rs_player_flinch(&self.me().place(), dir, {
            let (yaw, delta) = self.movement().yaws();
            yaw + delta
        }, bone, percent, &mut power);
        let motion = poses::xr_rs_pose_flinch(&self.all().pose, which);
        if motion != poses::NONE {
            models::play_effect_known(moves_of(self.me()), motion, power);
        }
    }

    // ---- what is drawn of them ----

    fn legs(self) -> &'static Stage {
        &STAGE
    }
    /// The model of their own legs, null while they are not shown
    pub(crate) fn own_legs(self) -> models::Bones {
        self.all().legs.model(false).cast()
    }
    /// The models of the legs go.
    pub(super) fn drop_legs(self) {
        legs::xr_rs_own_legs_drop_models(&self.all().legs, self.legs());
    }
    /// `player_legs_controller::update`
    pub(super) unsafe fn moves_legs(self, for_shadow: bool) {
        let me = self.me();
        let outfit = self.bag().in_slot(super::OUTFIT);
        let section = if outfit.is_there() { outfit.object().section().c_str().map(CStr::to_owned) } else { None };
        let now = legs::Now {
            body: me.place(),
            camera: (*data()).numbers.position,
            outfit: section.as_ref().map_or(core::ptr::null(), |name| name.as_ptr()),
            model: bones_of(me),
            walks: !self.rides(),
            recorded: crate::demo_record::is_recording(),
            for_shadow,
        };
        let all = self.all();
        all.shadow = me.place();
        if legs::xr_rs_own_legs_update(&all.legs, &now, &config(), self.legs()) {
            all.shadow.c = all.legs.place().c; // for the right place of the shadow
        }
    }
    unsafe fn draws_legs(self, graph: *mut Scene, for_shadow: bool) {
        let legs = &self.all().legs;
        let model = legs.model(for_shadow);
        if model.is_null() || self.movement().goes(CLIMB) {
            return;
        }
        // Where it is kept, not a copy: it is read when everything is drawn.
        xr_rs_scene_add(graph, models::look(model), legs.kept_place());
    }

    /// `AllowActorShadow`
    unsafe fn may_throw_shadow(self) -> bool {
        if r__actor_shadow_in_demo_record.get() == 0 && (crate::demo_record::is_recording() || !self.all().death_view.is_null()) {
            return false;
        }
        let light = self.bag().in_slot(DETECTOR);
        ps_actor_shadow_flags.get() & 1 != 0 && !(light.is_there() && crate::items::device::shines(light.object()))
    }

    /// `OnHUDDraw`
    pub(super) unsafe fn draws_hands(self, graph: *mut c_void) {
        let death = self.all().death_view;
        let are_shown = death.is_null() || views::xr_rs_view_follow_of((*death).does()).as_ref().is_none_or(|follow| follow.shows_hands);
        if let Some(hands) = Hands::now().filter(|_| are_shown) {
            hands.draw(graph.cast());
        }
    }
    /// `RenderCamAttached`: what scripts have fastened to the camera
    pub(crate) unsafe fn draws_on_camera(self, graph: *mut c_void) {
        if self.has_first_eye() && !crate::graphics::renderer::draws_shadows() {
            let camera = self.effects().seen_by_eyes();
            crate::attached::life::draw_on_camera(graph.cast(), &camera);
        }
    }

    /// `renderable_Render`
    pub(super) unsafe fn draws(self, deed: Deed) {
        use player_update::drawn;
        let graph = deed.with().cast::<Scene>();
        let is_shadow = crate::graphics::renderer::draws_shadows();
        if is_shadow && self.has_first_eye() && !self.may_throw_shadow() {
            return;
        }
        let drawn = self.shown(if is_shadow { drawn::SHADOW } else { drawn::PICTURE });
        if drawn & drawn::LEGS != 0 {
            self.draws_legs(graph, false);
        }
        if drawn & drawn::BODY != 0 {
            self.all().me.usual(deed);
        }
        if drawn & drawn::ITEMS != 0 {
            // `CInventoryOwner::renderable_Render`
            let item = self.bag().in_hands();
            if item.is_there() {
                crate::graphics::scene::draws_object(item.object(), graph);
            }
            Wearer::draw(self.me(), deed.with());
        }
        if drawn & drawn::SHADOW_OF_LEGS != 0 {
            self.draws_shadow_of_legs(graph);
        }
    }
    /// `CActor::Drawn`: what is drawn of them in this pass
    pub(crate) unsafe fn shown(self, pass: u32) -> u32 {
        let shown = player_update::Shown {
            pass,
            state: self.movement().state(),
            body: showActorBody.get(),
            first_person: self.has_first_eye(),
            legs: g_legs_enabled.get() != 0 && Hands::now().is_some() && !self.rides() && self.all().death_view.is_null(),
            legs_in_low_crouch: legs_in_low_crouch.get() != 0,
            recorded: crate::demo_record::is_recording() && legs_in_demo_record.get() == 0,
            spare: [false; 4],
        };
        player_update::shown(&shown)
    }
    unsafe fn draws_shadow_of_legs(self, graph: *mut Scene) {
        let all = self.all();
        let frame = (*data()).frame;
        let moves = frame != core::mem::replace(&mut all.shadow_frame, frame); // once in a frame
        let way = all.shadow.c.sub(self.me().place().c);
        let far = way.magnitude();
        let way = way.normalize_safe();
        self.moves_legs(true);
        self.draws_legs(graph, true);
        let with_legs = |thing: Object, draws: bool| {
            if moves {
                let mut place = thing.place();
                place.c = place.c.add(way.mul(far));
                thing.set_place(place);
            }
            if draws {
                crate::graphics::scene::draws_object(thing, graph);
            }
        };
        let item = self.bag().in_hands();
        if item.is_there() {
            with_legs(item.object(), true);
        }
        if legs_render_attachments_shadow.get() != 0 {
            for worn in Wearer::all(self.me()) {
                with_legs(worn, true); // the torch
            }
        }
        if self.bag().active() == BOLT {
            let bolt = self.bag().in_slot(BOLT);
            if bolt.is_there() {
                with_legs(bolt.object(), false);
            }
        }
    }
}

// ---- what is called while they move ----

unsafe extern "C" fn around(ctx: *mut c_void, to: *mut walk::Surroundings) {
    let mover = &*(*ctx.cast::<Moving>()).player.mover();
    to.write(walk::Surroundings { velocity: mover.speed_now(), environment: mover.ground() as u32, touched: false, asleep: mover.is_asleep() });
}

/// While the camera is moved
struct Looking {
    player: Player,
    dt: f32,
    fov: f32,
}
impl Looking {
    unsafe fn of<'a>(ctx: *mut c_void) -> &'a Looking {
        &*ctx.cast()
    }
    /// Of the box in which they walk
    unsafe fn sides(&self) -> Vec3 {
        let [least, most] = mover::Mover::bounds(self.player.mover());
        most.sub(least)
    }
    /// For `clear_view`
    unsafe fn picture(&self) -> clear_view::Picture {
        let device = &(*data()).numbers;
        let fov = g_fov.get().max(device.fov);
        clear_view::Picture { near: device.near, fov, aspect: device.aspect, frame: (*data()).frame, dt: self.dt }
    }
}

static LOOKS: cams::Calls = {
    unsafe extern "C-unwind" fn recoil(ctx: *mut c_void) {
        Looking::of(ctx).player.shot_goes_on();
    }
    unsafe extern "C-unwind" fn touches(ctx: *mut c_void, half: &Vec3, at: &Matrix) -> bool {
        making::is_camera_stuck(half, at, Looking::of(ctx).player.me().holder().cast())
    }
    unsafe fn leans(ctx: *mut c_void, from: &cams::LeanFrom) -> Option<f32> {
        let mode = g_actor_camera_collision_mode.get();
        let now = Looking::of(ctx);
        (mode != 0).then(|| {
            clear_view::leans(mode, from.length(), &from.turn(), |share| from.head_at(share), now.sides(), &now.picture(), now.player.me().holder().cast())
        })
    }
    unsafe extern "C-unwind" fn place(ctx: *mut c_void, point: &Vec3, turn: &Vec3, above: &Vec3) {
        let now = Looking::of(ctx);
        let all = now.player.all();
        for which in [all.camera as usize, FIRST_EYE] {
            let eye = &mut all.cameras[which];
            eye.goes_to(*point, *turn, now.dt, (*data()).numbers.near);
            eye.numbers().fov = now.fov;
            if all.camera as usize == FIRST_EYE {
                break;
            }
        }
        let mode = g_actor_camera_collision_mode.get();
        if now.player.is_focused() && mode != 0 {
            let eye = all.cameras[FIRST_EYE].numbers();
            let look = Matrix { i: eye.up.cross(eye.dir), j: eye.up, k: eye.dir, ..Matrix::IDENTITY };
            eye.at = clear_view::place(mode, eye.at, &look, *above, now.sides(), &now.picture(), now.player.me().holder().cast());
        } else if now.player.is_focused() {
            making::move_camera((&raw mut all.cameras[FIRST_EYE]).cast(), (*data()).numbers.near, now.player.me().holder().cast());
        }
    }
    unsafe extern "C-unwind" fn dead(ctx: *mut c_void, hpb: &Vec3, at: &Vec3, first: bool) {
        let p = Looking::of(ctx).player;
        if first {
            if let Some(body) = p.me().body() {
                made::scale_bone(body, c"bip01_head", firstPersonDeathHeadScale.get());
            }
        }
        if let Some(follow) = p.all().death_view.as_mut().and_then(|work| views::xr_rs_view_follow_of(work.does()).as_mut()) {
            follow.goes_to(*at, *hpb);
        }
    }
    unsafe extern "C-unwind" fn show(ctx: *mut c_void) {
        let p = Looking::of(ctx).player;
        p.effects().follows(p.camera().numbers());
    }
    cams::Calls { recoil, touches, leans, place, dead, show }
};

unsafe fn player_of(p: poses::Player) -> Player {
    Player(p.cast())
}
static POSES: poses::Stage = {
    use poses::{Held, Motion, Player as P};
    unsafe extern "C-unwind" fn tell(_: P, command: u32) {
        if let Some(hands) = Hands::now() {
            hands.player_moves(command);
        }
    }
    unsafe extern "C-unwind" fn look(p: P, state: u32, to: &mut Held) {
        *to = player_of(p).held(state);
    }
    unsafe extern "C-unwind" fn no_legs(p: P) -> Motion {
        models::needed_motion(moves_of(player_of(p).me()), c"cr_idle_1".as_ptr())
    }
    unsafe extern "C-unwind" fn play(p: P, part: u32, motion: Motion, from: f32) {
        player_of(p).plays(part, motion, from);
    }
    unsafe extern "C-unwind" fn playing(p: P, part: u32) -> *mut [f32; 2] {
        let all = player_of(p).0;
        let blend = if part == poses::part::LEGS { (*all).legs_blend } else { (*all).torso_blend };
        if blend.is_null() { null_mut() } else { (&raw mut (*blend).time_current).cast() }
    }
    unsafe extern "C-unwind" fn in_step(p: P, motion: Motion) -> bool {
        models::keeps_step(moves_of(player_of(p).me()), motion)
    }
    unsafe extern "C-unwind" fn cannot_drop(p: P) {
        let name = player_of(p).bag().in_hands().object().name();
        crate::engine_cpp::say(format!("! drop animation for {}", String::from_utf8_lossy(name.text())));
    }
    poses::Stage { tell, look, no_legs, play, playing, in_step, cannot_drop }
};

unsafe extern "C-unwind" fn legs_ended(blend: *mut models::Blend) {
    (*(*blend).callback_param.cast::<Played>()).pose.legs_are_free();
}
unsafe extern "C-unwind" fn torso_ended(blend: *mut models::Blend) {
    (*(*blend).callback_param.cast::<Played>()).pose.torso_is_free();
}

/// The bones that turn to where they look
pub(super) const TURNED: [(&CStr, models::Callback); 4] =
    [(c"bip01_spine", turn::<0>), (c"bip01_spine1", turn::<1>), (c"bip01_spine2", turn::<2>), (c"bip01_head", turn::<3>)];

unsafe extern "C-unwind" fn turn<const WHICH: u32>(bone: *mut Instance) {
    const HEAD: u32 = 3;
    const FREE_HEAD: u32 = 4;
    let all = &mut *(*bone).callback_param().cast::<Played>();
    let looks_around = WHICH == HEAD && all.view.free_look() != cams::DISABLED;
    let [yaw, pitch, roll] = all.update.torso_angles();
    let (model, model_delta) = all.movement.yaws();
    let look = poses::Look { yaw: if looks_around { -all.cameras[FIRST_EYE].numbers().yaw } else { yaw }, pitch, roll, model, model_delta };
    poses::xr_rs_pose_bone(&mut *Instance::matrices(bone).0, if looks_around { FREE_HEAD } else { WHICH }, &look);
}

static STAGE: Stage = {
    unsafe extern "C-unwind" fn make(file: *const c_char, made: &mut Made) -> legs::Model {
        let look = showing::icons::model(CStr::from_ptr(file));
        let bones = if look.is_null() { null_mut() } else { models::bones(look) };
        *made = if look.is_null() {
            Made::Nothing
        } else if bones.is_null() {
            showing::icons::drop_model(look);
            Made::Boneless
        } else {
            Made::Whole
        };
        bones.cast()
    }
    unsafe extern "C-unwind" fn delete(model: legs::Model) {
        showing::icons::drop_model(models::look(model.cast()));
    }
    unsafe extern "C-unwind" fn tell(section: *const c_char) {
        if let Some(told) = Function::find(b"_G.player_legs_controller__OnCreateLegs") {
            told.call((CStr::from_ptr(section),));
        }
    }
    Stage { make, delete, tell, pose: legs::xr_rs_own_legs_pose }
};

/// For the camera over the shoulder: how many they know if the key is held, or -1
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_camera_known() -> i32 {
    const TURN_TO_ENEMY: u32 = 94; // `kCAM_AUTOAIM`
    match Player::current() {
        Some(p) if p.is_down(TURN_TO_ENEMY) => p.known().len() as i32,
        _ => -1,
    }
}
/// Which of them, and how far it is; -1 if it is not seen or not alive
#[no_mangle]
pub(crate) unsafe extern "C-unwind" fn xr_rs_camera_creature(which: u32, distance: *mut f32) -> Option<Object> {
    let p = Player::current()?;
    let creature = *p.known().get(which as usize)?;
    let mind = &*p.mind();
    let is_seen = mind.sees(creature.address() as usize, false, World::of(mind));
    let is_enemy = is_seen && creature.is(Kind::EntityAlive) && crate::crews::is_alive(creature);
    *distance = if is_enemy { creature.position().distance_to_xz(p.me().position()) } else { -1.0 };
    Some(creature)
}

/// Whether the player sees the weapon in the hands: the game, its console and scripts each have a switch for that, and all have to be on.
fn draws_weapon(flags: u32) -> bool {
    const ALL: u32 = HUD_WEAPON | HUD_WEAPON_RT | HUD_WEAPON_RT2;
    flags & ALL == ALL
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weapon_that_one_switch_hides_is_not_drawn() {
        let all = HUD_WEAPON | HUD_WEAPON_RT | HUD_WEAPON_RT2;
        assert!(draws_weapon(all) && draws_weapon(u32::MAX));
        for one in [HUD_WEAPON, HUD_WEAPON_RT, HUD_WEAPON_RT2] {
            assert!(!draws_weapon(all & !one) && !draws_weapon(one));
        }
    }
}

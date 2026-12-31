//! The player as one object: what they have, and what the engine asks of them. Port of `CActor` (`src/xrGame/Actor.cpp`,
//! `Actor_Network.cpp`, `Actor_Events.cpp`). C++ has `XrRsPlayed` for the begin of [`Played`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::gear::wearer::Wearer;
use super::doors::{bone, bones_of, moves_of};
use crate::vehicles::seats::{xr_rs_ride_camera, Ride};
use super::{night::NightVision, shock::Shock, Player};
use crate::actor_movement::{self as moving, Movement};
use crate::camera_lists::{CameraWork, Cameras};
use crate::condition::Condition;
use crate::creatures;
use crate::conversations::Talks;
use crate::npc_memory::ffi as minds;
use crate::npc_memory::watcher::{self, Watcher};
use crate::senses::{self, Feels, Touching};
use crate::reactions::walking::{self, Walker};
use crate::engine_device::data;
use crate::entities::fields::{ALifeCreatureAbstractFields, ALifeCreatureActorFields, ALifeTraderAbstractFields};
use crate::game_settings::{difficulty_type_token, flags::*, g_SingleGameDifficulty, psActorFlags, psHUD_Flags};
use crate::graphics::hands as models;
use crate::graphics::light_track::{xr_rs_light_of, xr_rs_track_mode};
use crate::interface::map_marks;
use crate::items::{gun::Arm, owner::Owner, small::Dress};
use crate::items::on_screen::Hands;
use crate::leftovers::spawn_waits;
use crate::math::Matrix;
use crate::object::Object;
use crate::physics::mover::Mover;
use crate::player_animation::{self as poses, Body as Pose};
use crate::player_cameras::{Eye, Eyes, View};
use crate::player_events::{self, Sent};
use crate::player_legs::Legs;
use crate::npc_memory::mind::Mind;
use crate::player_order;
use crate::player_update::{self, Update};
use crate::player_voice::{self, Voice};
use crate::ragdoll::{body, support};
use crate::configs::SharedStr;
use crate::weather_config::Section;
use crate::whole::{config, everybody, is, Deed, Me, What, Whole};
use core::ffi::{c_void, CStr};
use core::mem::MaybeUninit;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use std::ffi::CString;

pub(super) const FIRST_EYE: usize = 0;
pub(super) const LOOK_AT: usize = 1;
pub(super) const FREE_LOOK: usize = 2;
const NOBODY: u16 = u16::MAX;

impl Played {
    pub(crate) fn learns_who_hit(&mut self, who: u16, weapon: u16) {
        self.update.is_hit_by(who, weapon);
    }
}

/// `XrRsPlayed`
#[repr(C)]
pub struct Played {
    // ---- C++ and scripts read these ----
    pub(super) movement: Movement,
    pub(super) view: View,
    pub(super) update: Update,
    pub(super) effects: *mut Cameras,
    pub(super) cameras: [Eye; 4],
    pub(super) camera: u32,
    /// What they sit in
    pub(super) vehicle: Option<Object>,
    pub(super) looks_at: Option<Object>,
    default_look: SharedStr,
    // ---- only for Rust ----
    /// What they see and know of others
    memory: *mut Watcher,
    walker: Box<Walker>,
    talks: Talks,
    touched: Touching,
    pub(super) me: Me,
    pub(super) pose: Pose,
    pub(super) voice: Box<Voice>,
    pub(super) condition: *mut Condition,
    /// What they see and know
    pub(super) sees: *const Watcher,
    pub(super) legs: Box<Legs>,
    /// The body as the legs have it, for its shadow
    pub(super) shadow: Matrix,
    pub(super) shadow_frame: u32,
    /// How they see their own death
    pub(super) death_view: *mut CameraWork,
    pub(super) bobbing: *mut CameraWork,
    pub(super) shock: Option<Shock>,
    pub(super) night: Option<NightVision>,
    pub(super) legs_blend: *mut models::Blend,
    pub(super) torso_blend: *mut models::Blend,
    /// Goes last: the rest may use it to the end.
    body: Option<OwnBody>,
}

/// Their body in the world
struct OwnBody(Object);
impl Drop for OwnBody {
    fn drop(&mut self) {
        // SAFETY: it was made for this object, which is still there.
        unsafe { support::xr_rs_support_delete(support::of(self.0)) }
    }
}

unsafe fn made<T>(make: impl FnOnce(&mut MaybeUninit<T>)) -> T {
    let mut new = MaybeUninit::uninit();
    make(&mut new);
    new.assume_init()
}

impl Drop for Played {
    fn drop(&mut self) {
        senses::listens_no_more(&raw const *self);
        crate::level_heard::forget(self.me.object);
        // SAFETY: nobody has them any more.
        unsafe {
            watcher::xr_rs_watcher_free(self.memory);
            (*crate::engine_cpp::the().discord).in_game = false;
        }
    }
}

impl Feels for Played {
    fn touching(&self) -> &Touching {
        &self.touched
    }
    unsafe fn would_touch(&self, thing: Object) -> bool {
        Player((&raw const *self).cast_mut()).would_touch(thing)
    }
    unsafe fn begins_to_touch(&self, thing: Object) {
        Player((&raw const *self).cast_mut()).counts(thing, 1);
    }
    unsafe fn touches_no_more(&self, thing: Object) {
        Player((&raw const *self).cast_mut()).counts(thing, u32::MAX);
    }
}

/// Their eyes, for what they notice
unsafe extern "C-unwind" fn looks_from(who: Object, to: &mut crate::vehicles::world::View) {
    let Some(player) = Player::of(who) else { return };
    let eye = player.camera().numbers();
    let range = crate::environment::Environment::look_now().far_plane;
    *to = crate::vehicles::world::View { at: eye.at, dir: eye.dir, up: eye.up, fov: eye.fov, aspect: eye.aspect, range };
}

/// The one that is played
static CURRENT: AtomicPtr<Played> = AtomicPtr::new(null_mut());

impl Player {
    /// `Actor()`
    pub(crate) fn current() -> Option<Player> {
        let it = CURRENT.load(Relaxed);
        (!it.is_null()).then_some(Player(it))
    }
    /// The one that is played, wherever they are in C++
    pub(crate) fn of(object: Object) -> Option<Player> {
        object.whole::<Played>().map(Player)
    }
    /// The own legs, null while they are not shown
    pub(crate) fn seen_legs(&self) -> crate::graphics::hands::Bones {
        self.all().legs.model(false).cast()
    }
    // SAFETY of all blocks here: whoever has a player knows that they are there. The parts are only used for a short time.
    pub(super) fn all(&self) -> &mut Played {
        unsafe { &mut *self.0 }
    }
    pub(crate) fn me(&self) -> Object {
        self.all().me.object
    }
    pub(crate) fn movement(&self) -> &mut Movement {
        &mut self.all().movement
    }
    pub(super) fn view(&self) -> &mut View {
        &mut self.all().view
    }
    pub(crate) fn voice(&self) -> &mut Voice {
        &mut self.all().voice
    }
    pub(crate) fn owner(&self) -> *mut Owner {
        unsafe { Owner::of(self.me()) }.expect("the player has things")
    }
    pub(super) fn support(&self) -> *mut support::Support {
        unsafe { support::of(self.me()) }
    }
    pub(crate) fn mover(&self) -> *mut Mover {
        unsafe { (*self.support()).mover }
    }
    pub(crate) fn effects(&self) -> &Cameras {
        unsafe { self.all().effects.as_ref() }.expect("the player is in the world")
    }
    pub(crate) fn has_first_eye(&self) -> bool {
        self.all().camera as usize == FIRST_EYE
    }
    pub(crate) fn looks_from_behind(self) -> bool {
        self.all().camera as usize == LOOK_AT
    }
    pub(crate) fn eye<'a>(self) -> &'a mut Eye {
        // SAFETY: as above
        unsafe { &mut (*self.0).cameras[FIRST_EYE] }
    }
    pub(crate) fn camera(&self) -> &mut Eye {
        let all = self.all();
        &mut all.cameras[all.camera as usize]
    }
    /// Which camera, and whether there is one with this number
    pub(crate) fn which_camera(&self) -> u32 {
        self.all().camera
    }
    pub(crate) fn may_take_camera(&self, which: usize) {
        if which < self.all().cameras.len() {
            self.takes_camera(which);
        }
    }
    /// Where the body turns to, and the eyes if they see through them
    pub(crate) fn turned(&self) -> (f32, f32) {
        (self.all().view.free_look_from().0, self.eye().numbers().yaw)
    }
    /// `EFreelookStates`
    pub(crate) fn free_look(&self) -> u8 {
        self.all().view.free_look()
    }
    /// What follows the place that a script says, made if there is none yet
    pub(crate) unsafe fn placed_camera(&self) -> &mut crate::camera_lists::CameraWork {
        self.follows_death();
        &mut *self.all().death_view
    }
    pub(crate) fn takes_camera(&self, which: usize) {
        let all = self.all();
        let old = *all.cameras[all.camera as usize].numbers();
        all.camera = which as u32;
        all.cameras[which].begins(&old);
    }
    /// What they have besides, once the rest of the object is made
    pub(super) unsafe fn begins(&self) {
        let (all, me) = (self.all(), self.me());
        support::xr_rs_support_new(me, crate::ragdoll::body::Kind::Player);
        all.body = Some(OwnBody(me));
        all.condition = me.as_living().condition;
        crate::actor_condition::xr_rs_actorcond_new(all.condition, (*data()).time.global);
        self.bag().makes_belt_useful();
        (*crate::engine_cpp::the().discord).in_game = true;
        senses::listens(self.0.cast_const());
    }
    /// `On_SetEntity`: their hands are shown.
    pub(crate) unsafe fn is_followed(self) {
        let outfit = self.outfit();
        match outfit.is_there().then(|| outfit.object().whole::<Dress>()).flatten() {
            Some(outfit) => Dress::show(outfit, self.me(), true, true),
            None => Hands::now().expect("the player has hands").load(c"actor_hud_05", true),
        }
    }
    /// `On_B_NotCurrentEntity`: somebody else gets the keys.
    pub(crate) unsafe fn is_left(self) {
        for gun in self.bag().all.iter().filter_map(|thing| Arm::of(thing.object())) {
            gun.looks_anew();
        }
    }
    /// What they can talk about
    pub(crate) fn talks<'a>(&self) -> &'a Talks {
        unsafe { &(*self.0).talks }
    }
    pub(crate) fn touching<'a>(&self) -> &'a Touching {
        unsafe { &(*self.0).touched }
    }
    /// They hear something, and the display shows how loud it is.
    pub(crate) fn is_near_noise(&self, power: f32) {
        let noise = &mut self.update().noise;
        *noise = if *noise > power { *noise } else { power };
    }
    /// What they see and know of others
    pub(crate) fn mind(&self) -> &'static Mind {
        unsafe { &*(*self.all().memory).mind() }
    }
    /// Those that they have seen
    pub(super) fn known(&self) -> Vec<Object> {
        let shared = unsafe { self.mind().shared() };
        shared.map_or(Vec::new(), |all| all.look(|lists| lists.seen.iter().filter_map(|it| Object::new(it.memory.object as _)).collect()))
    }
    /// Their footsteps
    pub(crate) fn walker<'a>(&self) -> &'a Walker {
        unsafe { &(*self.0).walker }
    }
    /// The picture is what their camera sees, or that of what they sit in.
    pub(crate) unsafe fn shows_what_they_see(self) {
        let others = xr_rs_ride_camera(self.vehicle()).cast::<Eyes>();
        let sees = others.as_ref().map_or_else(|| *self.camera().numbers(), |eyes| *eyes.numbers());
        let cameras = &*self.all().effects;
        cameras.follows(&sees);
        cameras.shows((*data()).numbers.near);
    }
    /// What they sit in
    pub(crate) fn vehicle(&self) -> Option<Object> {
        // It lets the player go before it goes.
        self.all().vehicle
    }

    /// They are the one that is played: `Actor()`.
    pub(crate) fn is_current(&self) -> bool {
        Player::current().is_some_and(|player| player.0 == self.0)
    }
    /// They look there: `Orientation`
    pub(crate) fn turns_head(self, yaw: f32, pitch: f32) {
        self.update().set_torso(yaw, pitch);
    }
    /// `DestroyCharacter`: the dead need none that walks.
    pub(crate) unsafe fn stops_walking_if_dead(self) {
        if !self.is_alive() {
            Mover::vanish(self.mover());
        }
    }

    // ---- they come and go ----

    unsafe fn read(self, section: &CStr) {
        let all = self.all();
        let me = self.me();
        self.fits_difficulty();
        me.show_to_ai(true);
        me.set_in_tree(super::REACTS_TO_SOUND, false);
        let mover = self.mover();
        let config = config();
        let from = Section::new(&config, section);
        use crate::physics::figure::Kind as Outline;
        for (kind, line) in [
            (Outline::Stalker, c"stalker_restrictor_radius"),
            (Outline::StalkerSmall, c"stalker_small_restrictor_radius"),
            (Outline::Monster, c"medium_monster_restrictor_radius"),
        ] {
            if from.ask_text(line, false).is_some() {
                crate::physics::walker::xr_rs_mover_set_outline(&mut *mover, kind, from.float(line));
            }
        }
        let name = section.as_ptr();
        crate::physics::walker::xr_rs_mover_load(&mut *mover, &config, name);
        for which in (0..3).rev() {
            crate::physics::mover::xr_rs_mover_read_box(&mut *mover, &config, name, which, super::moving::SHIFT / 2.0, None);
        }
        moving::xr_rs_walk_read(&mut all.movement, &config, name, c"actor_animation".as_ptr());
        player_update::xr_rs_player_read(&mut all.update, &config, name);
        crate::physics::walker::xr_rs_mover_set_jump(&mut *mover, all.movement.jump_speed);
        (*mover).set_air_control(from.float(c"air_control_param"));
        support::xr_rs_support_load(self.support(), crate::whole::game_config(), name);
        player_voice::xr_rs_voice_read(&mut all.voice, &config, name, me.name().c_str().unwrap_or_default().as_ptr());
        self.takes_camera(FIRST_EYE);
        all.default_look = from.ask_text(c"default_outfit", false).map_or(SharedStr::NULL, |text| crate::configs::shared(text.to_bytes()));
        self.drop_legs();
    }

    /// `OnDifficultyChanged`
    pub(crate) unsafe fn fits_difficulty(self) {
        let now = g_SingleGameDifficulty.get();
        let name = difficulty_type_token.iter().find(|choice| choice.id == now as i32 && !choice.name.is_null()).map_or(&[][..], |choice| CStr::from_ptr(choice.name).to_bytes());
        let line = |of: &str| CString::new([of.as_bytes(), name].concat()).expect("a name without zeros");
        let config = config();
        let c = self.all().condition;
        crate::condition::xr_rs_immunities_read(&config, line("actor_immunities_").as_ptr(), 0, &raw mut (*c).immunities);
        let section = self.me().section();
        self.update().set_hit_probability(Section::new(&config, section.c_str().unwrap_or_default()).float(&line("hit_probability_")));
        crate::condition::xr_rs_condition_read(c, &config, line("actor_thd_").as_ptr(), 1);
    }

    unsafe fn comes(self, deed: Deed) -> bool {
        let (all, me) = (self.all(), self.me());
        player_update::xr_rs_player_begin(&mut all.update);
        all.shock = None;
        crate::solids::drop_shell(all.me.solid);
        let record = all.me.record(deed);
        const LOCAL: u16 = 1;
        const AS_PLAYER: u16 = 1 << 3;
        let flags = &raw mut (*record.address()).flags;
        *flags |= LOCAL;
        if *flags & AS_PLAYER != 0 {
            creatures::become_player(me);
            CURRENT.store(self.0, Relaxed);
        }
        assert!(all.effects.is_null(), "the player comes twice");
        all.effects = Box::into_raw(Box::new(Cameras::new(true)));
        crate::camera_lists::set_of_player(all.effects);
        all.pose.forgets();
        all.legs_blend = null_mut();
        if !all.me.usual(deed) {
            return false;
        }
        let owner = self.owner();
        Owner::has_money(owner, record.of::<ALifeTraderAbstractFields>().money, false);
        let light = xr_rs_light_of(me.form().cast());
        if !light.is_null() {
            const ALL_LIGHTS: u32 = 7; // `TRACE_ALL`: lamps, the sun and the sky
            xr_rs_track_mode(light, ALL_LIGHTS);
        }

        let saved = record.of::<ALifeCreatureActorFields>();
        let (state, holder) = (u32::from(saved.mstate) & (moving::CROUCH | moving::ACCEL), saved.holder_id);
        let turn = record.of::<ALifeCreatureAbstractFields>().torso;
        all.movement.begins(state);
        self.changes_box(state);
        support::xr_rs_support_appear(self.support(), deed.with(), record.address());
        let mover = self.mover();
        if holder != NOBODY {
            Mover::vanish(mover);
        }
        if all.update.is_out_of_level() {
            (*mover).begins_outside();
        }
        all.movement.looks(turn[0]);
        all.update.stands_straight();
        all.update.look_at(turn[0], turn[1]);
        self.takes_camera(if psActorFlags.get() & AF_PSP != 0 { LOOK_AT } else { FIRST_EYE });
        self.camera().turns_to(-turn[0], turn[1], 0.0);
        all.movement.no_jump_key();
        me.enable(true);
        all.me.wake_up_always(true);
        self.look_changed();
        all.me.work(true);
        all.default_look = me.visual_name();
        models::calculate(bones_of(me), false);
        self.bag().set_before(0);

        if !self.is_alive() {
            all.movement.stops();
            models::play_needed(moves_of(me), c"death_init".as_ptr());
            player_voice::xr_rs_voice_stops_breathing(&all.voice);
        }
        all.update.set_spawn_holder(holder);
        if holder != NOBODY {
            spawn_waits::xr_rs_spawn_waits_add(holder, me, gets_in);
        }
        for mark in MARKS {
            map_marks::add(mark, me.id());
        }
        me.set_in_tree(super::REACTS_TO_SOUND, true);
        psHUD_Flags.set(psHUD_Flags.get() | HUD_WEAPON_RT | HUD_WEAPON_RT2);
        all.update.night_vision = *(*owner).flags_mut() & super::SEES_AT_NIGHT != 0;
        true
    }

    unsafe fn goes(self, deed: Deed) {
        let (all, me) = (self.all(), self.me());
        let awaited = all.update.spawn_holder();
        if awaited != NOBODY {
            spawn_waits::xr_rs_spawn_waits_remove(awaited, me.id());
        }
        map_marks::xr_rs_map_marks_remove_all_of(me.id());
        all.me.usual(deed);
        self.leaves_ladder();
        Mover::vanish(self.mover());
        crate::solids::drop_shell(all.me.solid);
        body::xr_rs_body_leave(self.support().cast());
        self.shock_ends();
        drop(Box::from_raw(core::mem::replace(&mut all.effects, null_mut())));
        crate::camera_lists::set_of_player(null_mut());
        all.bobbing = null_mut();
        all.death_view = null_mut();
        all.me.work(false);
        all.vehicle = None;
        all.update.set_holder(NOBODY);
        all.default_look = SharedStr::NULL;
        self.drop_legs();
        creatures::is_player_no_more(me);
        CURRENT.store(null_mut(), Relaxed);
        all.me.wake_up_always(false);
        crate::physics::making::drop_camera(Some(me));
        crate::crash::forget_save();
    }

    unsafe fn forgets(self, deed: Deed) {
        let all = self.all();
        let gone = Object::new(deed.with());
        if all.looks_at == gone {
            // "Use" would go to it until the next update.
            all.looks_at = None;
            all.update.set_prompt(None);
        }
        if let Some(vehicle) = gone.filter(|gone| all.vehicle.is_some() && gone.id() == all.update.holder()) {
            if let Some(ride) = Ride::of(vehicle) {
                ride.lets_go();
            }
            all.vehicle = None;
        }
        all.me.usual(deed);
        minds::xr_rs_npc_remove_object(core::ptr::from_ref(self.mind()).cast_mut(), deed.with() as usize, 1);
        crate::interface::overlay::xr_rs_overlay_forget(deed.with());
    }

    // ---- how they look ----

    unsafe fn look_changed(self) {
        let (all, me) = (self.all(), self.me());
        all.me.usual(Deed::of(What::LookChanged, 0, null_mut::<c_void>()));
        let moves = moves_of(me);
        if moves.is_null() {
            return;
        }
        let bones = bones_of(me);
        all.pose.reads(moves);
        walking::xr_rs_walker_read(self.walker(), me.section().c_text());
        me.as_living().reads_again(core::ffi::CStr::from_ptr(me.section().c_text()));
        Wearer::hang_again(me);
        let section = me.section();
        let config = config();
        let from = Section::new(&config, section.c_str().unwrap_or_default());
        let find = |name: &CStr| i32::from(bone(bones, name) as i16);
        let named = |line: &CStr| CString::new(from.text(line)).map_or(-1, |name| find(&name));
        all.update.set_bones(find(c"bip01_head"), find(c"eye_right"), [c"weapon_bone0", c"weapon_bone1", c"weapon_bone2"].map(named));
        support::xr_rs_support_change(self.support());
        self.ties_bones();
        all.pose.forgets_motions();
        all.legs_blend = null_mut();
        all.torso_blend = null_mut();
    }

    /// They have another model, from `ChangeVisual`.
    pub(crate) unsafe fn gets_look(self) {
        self.animates();
        let bones = bones_of(self.me());
        models::forget(bones);
        models::calculate(bones, true);
    }

    /// `ChangeVisual`: they look like that from now on. None: as they came
    pub(crate) unsafe fn changes_look(self, model: Option<&CStr>) {
        let name = model.map_or(self.all().default_look, |model| crate::configs::shared(model.to_bytes()));
        if name.text().is_empty() || self.me().visual_name().text() == name.text() {
            return;
        }
        crate::things::change_model(self.me(), name);
        self.gets_look();
    }

    /// The model that they came with, `GetDefaultVisualOutfit`
    pub(crate) fn usual_look(self) -> *const core::ffi::c_char {
        self.all().default_look.c_str().map_or(core::ptr::null(), CStr::as_ptr)
    }

    pub(super) unsafe fn ties_bones(self) {
        let bones = bones_of(self.me());
        for (name, call) in super::moving::TURNED {
            models::tie(bones, bone(bones, name), models::CUSTOM, call, self.0.cast(), false);
        }
    }

    /// The box around them fits how they stand.
    unsafe fn changes_box(self, state: u32) {
        let which = match state & moving::CROUCH != 0 {
            true if self.is_fast() => 1,
            true => 2,
            false => 0,
        };
        crate::physics::mover::xr_rs_mover_change_box(self.mover(), which, true);
    }

    // ---- what is sent and saved ----

    unsafe fn exports(self, deed: Deed) {
        let (me, u) = (self.me(), self.update());
        let being = crate::crews::being(me);
        let [yaw, pitch, roll] = u.looks_angles();
        let sent = Sent {
            health: self.condition().health,
            time: everybody().server_time(),
            at: me.position(),
            angles: [self.movement().yaw(), yaw, pitch, roll],
            acceleration: u.accel(),
            velocity: (*self.mover()).velocity(),
            radiation: self.condition().body.radiation,
            state: self.movement().state(),
            team: being.team as u8,
            squad: being.squad as u8,
            group: being.group as u8,
            slot: self.bag().active() as u8,
        };
        let packet = deed.packet();
        player_events::send(packet, &sent).expect(FULL);
        packet.w_u16(0).expect(FULL); // states of its physics: the player has none to send
    }

    unsafe fn saves(self, deed: Deed) {
        self.all().me.usual(deed);
        let mut flags = [u8::from(self.update().is_out_of_level()); 5];
        if let Some(tasks) = tasks() {
            for (flag, filter) in flags[1..].iter_mut().zip(FILTERS) {
                *flag = crate::interface::task_page::xr_rs_task_page_shows(tasks, filter).into();
            }
        }
        player_events::save(deed.packet(), &flags, &crate::game_settings::g_quick_use_slots.get()).expect(FULL);
    }

    unsafe fn loads(self, deed: Deed) {
        let me = self.all().me;
        me.usual(deed);
        self.update().set_out_of_level(me.byte(deed) != 0);
        for filter in FILTERS {
            let shows = me.byte(deed) != 0;
            if let Some(tasks) = tasks() {
                crate::interface::task_page::xr_rs_task_page_set_shows(tasks, filter, shows);
            }
        }
        let mut slots = [[0u8; 32]; 4];
        for slot in &mut slots {
            let text = std::iter::from_fn(|| Some(me.byte(deed)).filter(|&b| b != 0));
            for (i, byte) in text.enumerate() {
                slot[i.min(31)] = if i < 31 { byte } else { 0 };
            }
        }
        crate::game_settings::g_quick_use_slots.set(slots);
    }

    unsafe fn saves_state(self, deed: Deed) {
        self.all().me.usual(deed);
        deed.packet().w_u16(self.update().holder()).expect(FULL);
    }
}

unsafe fn tasks<'a>() -> Option<&'a crate::interface::task_page::Page> {
    crate::interface::game_windows::now().and_then(|windows| crate::interface::pda_window::tasks_of(windows.pda()))
}

const FULL: &str = "the packet of the player is full";
const MARKS: [&CStr; 2] = [c"actor_location", c"actor_location_p"];
/// What the page of tasks shows, in the order in which it is saved: treasures, people, small tasks, the tasks of the story
const FILTERS: [u32; 4] = [0, 3, 2, 1];

unsafe extern "C-unwind" fn gets_in(who: Object, holder: Object) {
    if let Some(player) = Player::of(who) {
        player.boards_if_it_can(holder);
    }
}

impl Whole for Played {
    const IS: u32 = is::LIVELY | is::SAVED | is::THOUGHTLESS;
    const WANTS: u32 = What::Reads.bit()
        | What::BeginsAgain.bit()
        | What::Forgets.bit()
        | What::LookChanged.bit()
        | What::Drawn.bit()
        | What::Dies.bit()
        | What::ReadsAgain.bit();

    unsafe fn new(me: Me) -> Self {
        let who = me.object;
        Played {
            movement: made(|new| moving::xr_rs_walk_begin(new)),
            view: made(|new| crate::player_cameras::xr_rs_cams_view_begin(new)),
            update: Update::default(),
            effects: null_mut(),
            cameras: [
                Eye::new(who, Eye::FIRST, c"actor_firsteye_cam"),
                Eye::new(who, Eye::OVER_SHOULDER, c"actor_look_cam_psp"),
                Eye::new(who, Eye::BEHIND, c"actor_free_cam"),
                Eye::new(who, Eye::FIXED, c"actor_look_cam"),
            ],
            camera: FIRST_EYE as u32,
            vehicle: None,
            looks_at: None,
            default_look: SharedStr::NULL,
            memory: watcher::xr_rs_watcher_new(who, null(), Some(looks_from)),
            walker: Walker::of_player(who),
            talks: Talks::new(who, true),
            touched: Touching::default(),
            me,
            pose: made(|new| poses::xr_rs_pose_new(new)),
            voice: player_voice::xr_rs_voice_new(),
            condition: null_mut(),
            sees: core::ptr::null(),
            legs: crate::player_legs::xr_rs_own_legs_new(),
            shadow: Matrix::IDENTITY,
            shadow_frame: 0,
            death_view: null_mut(),
            bobbing: null_mut(),
            shock: None,
            night: None,
            legs_blend: null_mut(),
            torso_blend: null_mut(),
            body: None,
        }
    }

    unsafe fn does(it: *mut Self, deed: Deed) -> bool {
        let p = Player(it);
        let usual = || (*it).me.usual(deed);
        match deed.what {
            What::Comes => return p.comes(deed),
            What::Goes => p.goes(deed),
            What::Frame => p.does(deed, player_order::Moment::Frame, (*crate::engine_device::data()).time.delta),
            What::Think => {
                let object = p.me();
                object.set_bit(crate::things::bits::FROM_SERVER, true);
                p.does(deed, player_order::Moment::Update, deed.which.min(100) as f32 / 1000.0)
            }
            What::Dies => p.does(deed, player_order::Moment::Death, 0.0),
            What::Hit => p.is_struck(deed),
            What::Save => p.saves(deed),
            What::Load => p.loads(deed),
            What::SaveState => p.saves_state(deed),
            What::Event => {
                usual();
                p.hears(deed);
            }
            What::Exports => p.exports(deed),
            What::Reads => {
                usual();
                p.read(deed.text());
            }
            What::BeginsAgain => {
                usual();
                minds::xr_rs_npc_reinit(core::ptr::from_ref(p.mind()).cast_mut());
                p.is_taken(false);
                p.movement().may_accelerate();
            }
            What::Forgets => p.forgets(deed),
            What::LookChanged => p.look_changed(),
            What::Drawn => p.draws(deed),
            What::ReadsAgain => {
                usual();
                walking::xr_rs_walker_read(p.walker(), deed.text().as_ptr());
                watcher::xr_rs_watcher_reload(&*p.all().memory, deed.text().as_ptr());
            }
            What::Struck => {}
            _ => return usual(),
        }
        true
    }
}

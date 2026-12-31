//! What a weapon does when its states say so ([`Deed`]), and what is done to it: reading, upgrades, addons. From `WeaponDeeds.cpp`,
//! `WeaponUpgrade.cpp` and the `Load` of every kind of weapon.

use crate::game_around::{focus_at, focus_follows};
use crate::graphics::hands as models;
use crate::graphics::model::xr_rs_model_mark;
use crate::graphics::skeleton::body::{xr_rs_bones_find, xr_rs_bones_part};
use crate::interface::game_windows;
use crate::math::Vec3;
use crate::scripts::listeners::Event;
use crate::things;
use crate::items::both_hands::{NewLayer, LEFT, RIGHT};
use core::ptr::null;
use super::{copy, named, Arm};
use crate::engine_settings::{scope_2dtexactive, scope_radius};
use crate::game_settings::{
    g_aimmode_remember, g_auto_reload, g_shotgun_finish_shell_on_cancel, interruptFireOnAimToggle, psActorFlags, useSeparateUBGLKeybind,
};
use crate::gunplay::belt;
use crate::items::addons::{Fits, LAUNCHER, SCOPE, SILENCER};
use crate::file_system::game::files;
use crate::items::aiming::TakenOff;
use crate::items::boxes;
use crate::items::carried::WEARS;
use crate::items::flash::burns_on;
use crate::items::magazine::NONE;
use crate::items::motions::{kind as holds, sounds, Holding, Noise as Heard};
use crate::items::numbers::{self, read_one_by_one, upgrade_grenades, Keeper, OneByOne, Source, Upgrade, ATTACHABLE, PERMANENT};
use crate::items::states::{kind, mark, option, state, Deed};
use crate::configs::SharedStr;
use crate::scripts::ask;
use crate::mutants::settings::needed;
use crate::object::{Kind as Part, Object};
use crate::weather_config::Section;
use crate::whole::{self, everybody, What};
use core::ffi::CStr;

const AF_AIM_TOGGLE: u32 = crate::game_settings::flags::AF_AIM_TOGGLE;

impl Arm {
    /// Options of the player, and where the game is: this is always the server.
    pub(in crate::items) fn may(self, what: u32) -> bool {
        match what {
            option::IS_SERVER => true,
            option::FINISHES_SHELLS => g_shotgun_finish_shell_on_cancel.get() != 0,
            option::RELOADS_ALONE => g_auto_reload.get() != 0,
            option::ZOOM_TOGGLES => psActorFlags.get() & AF_AIM_TOGGLE != 0,
            option::ZOOM_INTERRUPTS => interruptFireOnAimToggle.get() != 0,
            option::LAUNCHER_HAS_KEY => useSeparateUBGLKeybind.get() != 0,
            option::ADJUSTS_HANDS => self.adjusts(),
            option::REMEMBERS_AIM => g_aimmode_remember.get() != 0,
            _ => false,
        }
    }

    /// `Do`
    pub(in crate::items) fn perform(self, deed: Deed, a: i32, b: i32) -> i32 {
        let on = a != 0;
        let magazined = self.is(kind::MAGAZINED);
        match deed {
            Deed::HudSwitched => self.usual_of_hands(What::StateComes, a as u32, b as u32).into(),
            Deed::HudMotionEnded => self.usual_of_hands(What::MotionEnds, a as u32, 0).into(),
            Deed::BaseKey => self.usual_of_hands(What::Key, a as u32, b as u32).into(),

            Deed::IsActor => self.player().is_some().into(),
            Deed::IsLowered => self.is_lowered().into(),
            Deed::SetLowered => self.done(|it| it.set_lowered(on)),
            Deed::IsActive => self.is_active().into(),
            Deed::OwnerHears => self.owner().and_then(|owner| unsafe { crate::items::holder::is_heard(owner) }).map_or(-1, i32::from),
            Deed::IsStalker => self.owner().is_some_and(|owner| owner.is(Part::Stalker)).into(),
            Deed::FireKeyHeld => self.fire_key_is_held().into(),
            Deed::PressFire => self.done(|it| it.presses_fire()),

            Deed::ZoomIn => self.done(|it| it.zoom_in()),
            Deed::ZoomOut => self.done(|it| it.zoom_out()),
            Deed::ZoomBy => self.done(|it| it.zoom_by(on)),
            Deed::Sights => self.done(|it| it.look_through(on)),
            Deed::Focus => self.done(|it| {
                if on {
                    let [near, sharp, far] = it.numbers().zoom.focus;
                    focus_at(Some(Vec3::new(near, sharp, far)));
                }
                if it.is_in_view() {
                    focus_follows(true);
                }
            }),
            Deed::NoFocus => self.done(|it| {
                focus_at(None);
                if it.is_in_view() {
                    focus_follows(false);
                }
                it.state().step_since = unsafe { it.held().time() };
            }),
            Deed::ScopeEffects => self.done(|it| it.scope_effects(on)),
            Deed::HandsMove => self.done(|it| it.hands().look_how_it_moves()),
            Deed::NoLens => {
                scope_radius.set(0.0);
                scope_2dtexactive.set(0);
                super::sights::MOUSE.set(1.0);
                0
            }
            Deed::TellZoom if magazined => self.done(|it| it.tell_owner(if on { Event::ZoomIn } else { Event::ZoomOut })),
            Deed::Sway if magazined => self.done(|it| it.sways(on)),
            Deed::TellSights => self.done(|it| {
                let sights = it.addons().now.sights;
                unsafe { ask::tell(c"_G.CWeapon_OnSwitchZoomType", (it.object().for_scripts(), f64::from(a), f64::from(sights))) };
            }),
            Deed::SightsWindow => self.done(|it| it.choose_picture()),
            Deed::Lower => self.done(|it| it.lowers()),
            Deed::HasItem => {
                let name = self.kinds(false).get(a as u8 as usize).and_then(SharedStr::c_str);
                self.bag().zip(name).is_some_and(|(bag, name)| bag.useful(name).is_there()).into()
            }

            Deed::StopSprint => self.done(|it| it.stops_sprint()),
            Deed::StopShotEffector => self.done(|it| it.owner_shoots(false)),
            Deed::StopFlame => self.done(|it| {
                if burns_on(&it.gun().flash) {
                    it.flame_goes();
                }
            }),
            Deed::MotionHolds => (self.hand().plays() && self.numbers().whole_shot_motion).into(),
            Deed::EmptyClick => self.done(|it| {
                if magazined {
                    sounds(it.hand(), Heard::Click);
                    let n = it.numbers();
                    it.play_layer(n.empty_click, n.empty_click_speed, n.empty_click_power, true);
                }
            }),
            Deed::Jams => {
                // The number is drawn even if the weapon cannot jam.
                let luck = everybody().random().rand_f_range(0.0, 1.0);
                (luck < self.jam_chance()).into()
            }
            Deed::TellNoAmmo => {
                if self.player().is_some() {
                    self.tell_player(Event::NoAmmo, self.all_ammo(false));
                }
                0
            }
            Deed::TellEmpty if magazined => self.done(|it| it.tell_empty()),
            Deed::ShowBullets => self.done(|it| it.show_belt(false)),
            Deed::ShowAddons => self.done(|it| it.show_addons()),
            Deed::TellReload => self.done(|it| unsafe { it.tell_reload(on) }),
            Deed::ReloadDof => {
                let zoom = &self.numbers().zoom;
                let focus = if on { zoom.empty_reload_focus } else { zoom.reload_focus };
                let is_seen = self.owner().is_some() && self.owner() == things::owner();
                if self.player().is_some() && is_seen && !similar(focus[3], -1.0) {
                    self.focus_for(focus);
                }
                0
            }

            // ---- of those with a magazine ----
            Deed::MayFire if magazined => self.may_fire().into(),
            Deed::Aim if magazined => self.takes_aim(),
            Deed::AimAgain if magazined => self.done(|it| {
                if let Some(owner) = it.owner().filter(|owner| owner.is(Part::Entity)) {
                    it.owner_is_armed();
                    it.gun().aim = it.aim_of(owner);
                }
            }),
            Deed::KeepsFiring if magazined => 1,
            Deed::KeepStart if magazined => self.done(|it| it.gun().start = it.gun().aim),
            Deed::Shot if magazined => self.done(|it| it.shot_is_seen()),
            Deed::Bullet if magazined => self.done(|it| {
                let (from, dir) = if on { it.gun().start } else { it.gun().aim };
                it.fire(from, dir);
                it.show_rocket();
            }),
            Deed::Rockets => self.gun().launcher.as_ref().map_or(0, |launcher| launcher.launcher.count as i32),
            Deed::SpawnRockets if magazined => self.done(|it| it.spawn_rockets(it.ammo().head.kind, a.max(0) as u32)),
            Deed::ShowRocket if self.is(kind::LAUNCHER) => self.done(|it| it.show_grenade(on)),
            Deed::ShowRocket => self.done(|it| it.show_rocket()),
            Deed::LaunchGrenade if magazined => self.done(|it| it.launch_grenade()),
            Deed::RocketReady if magazined => self.next_rocket() as i32,
            Deed::LaunchRocket if magazined => self.done(|it| it.launch_next_rocket()),
            Deed::SyncRockets if magazined => self.done(|it| it.sync_rockets()),
            Deed::TellJammed if magazined => self.done(|it| it.tell_owner(Event::Jammed)),
            Deed::ShowJammed if magazined => self.done(|it| {
                it.tell_owner(Event::Jammed);
                if it.player().is_some_and(|player| Some(player) == things::viewer()) {
                    if let Some(windows) = game_windows::now() {
                        unsafe { windows.caption(c"gun_jammed", true) };
                    }
                }
            }),
            Deed::UpdateSounds if magazined => self.done(|it| it.move_sounds()),
            Deed::ScopeWindow if magazined => self.done(|it| it.scope_window(on)),
            Deed::Silenced if magazined => self.done(|it| it.silenced(on)),
            Deed::HandsScope if magazined => self.done(|it| {
                if on {
                    it.read_scope_factors();
                }
                it.drop_scope();
                if on {
                    it.hold_scope();
                }
            }),
            Deed::AlreadyOff if magazined => {
                let what = match a as u8 {
                    SCOPE => "scope",
                    SILENCER => "silencer",
                    _ => "grenade launcher",
                };
                crate::configs::log(format!("ERROR: {what} addon already detached.").as_bytes());
                0
            }
            Deed::ShowBelt if magazined => self.done(|it| {
                let (kind, mut rounds) = it.next_ammo();
                if kind == it.ammo().head.kind {
                    rounds += it.ammo().head.loaded;
                }
                it.gun().belt_hidden = belt(rounds, it.gun().belt.len() as i32, false);
                it.show_belt(false);
            }),
            Deed::Hidden if magazined => self.done(|it| {
                it.hand().stop();
                it.is_hidden();
                it.kicks_no_more();
            }),

            // ---- of those with a launcher ----
            Deed::HasLauncher if self.is(kind::LAUNCHER) => self.has_launcher().into(),
            Deed::SwapAmmo if self.is(kind::LAUNCHER) => self.done(|it| it.swap_kinds()),
            Deed::LauncherFlame if self.is(kind::LAUNCHER) => self.done(|it| it.launcher_flares()),
            Deed::Unload if self.is(kind::LAUNCHER) => self.done(|it| it.unload(true)),
            Deed::ReadLauncher if self.is(kind::LAUNCHER) => self.done(|it| {
                let name = it.addons().name(LAUNCHER).map(CStr::to_owned).unwrap_or_default();
                it.numbers().read_launch_speed(&Section::new(&it.config(), &name), &mut Reads(it));
            }),
            _ => 0,
        }
    }

    /// `MarkAsGlowing`
    fn silencer_glows(self) {
        let bones = unsafe { models::bones(self.object().visual().cast()) };
        if bones.is_null() {
            return;
        }
        unsafe {
            let part = xr_rs_bones_part(&*bones, xr_rs_bones_find(&*bones, c"wpn_silencer".as_ptr()));
            if let Some(part) = part.as_ref() {
                xr_rs_model_mark(part, true, true);
            }
        }
    }

    fn done(self, work: impl FnOnce(Arm)) -> i32 {
        work(self);
        0
    }

    /// What `CHudItem` does
    fn usual_of_hands(self, what: What, which: u32, mut with: u32) -> bool {
        unsafe { self.me().usual(whole::Deed::of(what, which, &raw mut with)) }
    }

    /// `PlayBlendAnm`
    fn play_layer(self, name: *const core::ffi::c_char, speed: f32, power: f32, stops_old: bool) {
        if !name.is_null() {
            let part = if self.numbers().zoom.on || self.hands().model_of(LEFT).is_null() { 2 } else { RIGHT as u32 };
            let layer = NewLayer { name, pivot: null(), part, speed, power, loops: false, goes_on: false };
            let hands = self.hands().all();
            if stops_old {
                hands.stop_layer(unsafe { CStr::from_ptr(name) }, true, 0.0);
            }
            unsafe { hands.play_layer(&layer) };
        }
    }

    /// The player lowers it, or raises it again.
    fn lowers(self) {
        if self.player().is_none() || !self.numbers().can_be_lowered {
            return;
        }
        let lowers = !self.is_lowered();
        self.set_lowered(lowers);
        self.state().set_pending(true);
        let [down, up] = self.numbers().safe_motions;
        let motion = if !lowers && !up.name.is_null() { up } else { down };
        self.play_layer(motion.name, motion.speed, motion.power, false);
    }

    /// `TellMagazineEmpty`
    pub(super) fn tell_empty(self) {
        if self.player().is_some() {
            self.tell_player(Event::MagazineEmpty, self.all_ammo(false));
        }
    }

    /// Scripts hear when a stalker begins and ends to reload. The end is only told while the stalker has the weapon.
    unsafe fn tell_reload(self, begins: bool) {
        use crate::scripts::calls::Function;
        let name: &[u8] = if begins { b"_G.CAI_Stalker__OnWeaponReloadStart" } else { b"_G.CAI_Stalker__OnWeaponReloadStop" };
        if let Some(stalker) = self.owner().filter(|owner| owner.is(Part::Stalker)) {
            if let Some(function) = Function::find(name) {
                function.call((stalker.for_scripts(), self.object().for_scripts()));
            }
        }
    }

    // ---- who shoots ----

    pub(super) fn active(self, owner: Object) -> Option<Object> {
        let used = unsafe { boxes::bag_of(owner) }?.in_hands();
        used.is_there().then(|| used.object())
    }

    /// `OwnerIsArmed`: whether the owner has something in the hands
    pub(super) fn owner_is_armed(self) -> bool {
        let owner = self.owner().expect("somebody shoots");
        if self.active(owner).is_some() {
            return true;
        }
        let state = self.state();
        let log = |what: &str, value: &[u8]| crate::configs::log(&[what.as_bytes(), b" ", value].concat());
        log("current_state", state.state.to_string().as_bytes());
        log("next_state", state.next_state.to_string().as_bytes());
        log("item_sect", self.section().to_bytes());
        log("H_Parent", owner.section().text());
        false
    }

    fn may_fire(self) -> bool {
        let Some(owner) = self.owner().filter(|owner| owner.is(Part::InventoryOwner)) else { return false };
        let active = self.active(owner);
        if active == Some(self.object()) {
            return true;
        }
        let name = active.map(Object::name);
        let active = name.as_ref().map_or(&b"no_active_item"[..], |name| name.text());
        let (own, whose) = (self.object().name(), owner.name());
        crate::configs::log(&[b"WARNING: Not an active item, item ", own.text(), b", owner ", whose.text(), b", active item ", active].concat());
        false
    }

    fn takes_aim(self) -> i32 {
        const NOBODY: i32 = 0;
        const UNARMED: i32 = 1;
        const READY: i32 = 2;
        self.gun().aim = (self.points().muzzle, self.points().dir);
        let Some(owner) = self.owner() else { return NOBODY };
        if !owner.is(Part::InventoryOwner) || !owner.is(Part::Entity) {
            // A stash cannot fire.
            let (name, whose) = (self.object().name(), owner.name());
            crate::configs::log(&[b"! [", name.text(), b"]: in the firing state, but its parent [", whose.text(), b"] can't fire, stopping"].concat());
            return UNARMED;
        }
        if !self.owner_is_armed() {
            return UNARMED;
        }
        // An SSRS aims again before each shot.
        if !self.is(kind::SSRS) {
            self.gun().aim = self.aim_of(owner);
        }
        READY
    }

    // ---- what is on it ----

    /// With another silencer, or without one: `Deed::Silenced`
    fn silenced(self, on: bool) {
        let n = self.numbers();
        let name = |own, silenced| {
            let silenced: numbers::Text = silenced;
            if !on {
                copy(own)
            } else if silenced.is_null() {
                Default::default()
            } else {
                unsafe { CStr::from_ptr(silenced) }.to_owned()
            }
        };
        let names = &self.gun().names;
        let (flame, smoke) = (name(&names.flame, n.silencer_flame), name(&names.smoke, n.silencer_smoke));
        let names = &mut self.gun().names;
        (names.flame_now, names.smoke_now) = (named(&flame), named(&smoke));
        self.gun().shot_sound = shot_sound(on).to_owned();
        n.read_light(&Section::new(&self.config(), self.section()), on);
    }

    /// `CanAttach`. `is`: what the class of the item is
    pub(super) fn can_put(self, item: &CStr, is: u8) -> Fits {
        self.addons().can_put(&self.fit(), &self.config(), item, is)
    }

    /// `CanDetach`
    pub(super) fn can_take(self, item: &CStr) -> Fits {
        self.addons().can_take(&self.fit(), &self.config(), item, self.is(kind::LAUNCHER))
    }

    /// `Attach`. False if it does not go on this weapon. `uses_up`: the item goes away.
    pub(super) unsafe fn put_on(self, item: Object, is: u8, uses_up: bool) -> bool {
        let name = item.section().c_str().unwrap_or_default().to_owned();
        self.does().put_on(&name, is, |is_launcher| {
            if is_launcher {
                let speed = needed(&Section::new(&self.config(), &name), c"grenade_vel");
                self.rockets().launcher.speed = speed;
            }
            if uses_up {
                crate::game_object::wants_to_go(item);
            }
        })
    }

    /// `Detach`. False if there is nothing more to do for it
    pub(super) fn take_off(self, item: &CStr) -> bool {
        self.does().take_off(item) == TakenOff::Usual
    }

    /// `SetSilencerName`
    pub(super) fn rename_silencer(self, name: &CStr) -> bool {
        let renamed = self.addons().rename_silencer(&self.fit(), &self.config(), name, self.gun().is_coming);
        if renamed && self.is(kind::MAGAZINED) {
            self.read_silencer_factors();
        }
        renamed
    }

    /// `SetSilencerBoneHidden`
    pub(super) fn hide_silencer(self, hidden: bool) {
        if core::mem::replace(&mut self.addons().now.hides_silencer, hidden) != hidden {
            self.show_addons();
        }
    }

    fn addon_sections(self) -> Vec<std::ffi::CString> {
        self.addons().items(&self.fit(), &self.config()).map(CStr::to_owned).collect()
    }

    /// `Weight`, with what is in it
    pub(super) fn weight(self, own: f32) -> f32 {
        let (config, addons) = (self.config(), self.addon_sections());
        let addons: Vec<Section> = addons.iter().map(|addon| Section::new(&config, addon)).collect();
        let mut weight = numbers::weight(own, &addons) + self.with_loader(|loader| loader.weight(false));
        if self.is(kind::LAUNCHER) {
            weight += self.with_loader(|loader| loader.weight(true));
        }
        weight
    }

    /// `Cost`
    pub(super) fn price(self, own: u32) -> u32 {
        let (config, addons) = (self.config(), self.addon_sections());
        let addons: Vec<Section> = addons.iter().map(|addon| Section::new(&config, addon)).collect();
        let ammo = &self.ammo().head;
        let name = self.kind_name(false, ammo.kind);
        let loaded = (ammo.loaded != 0 && !name.is_null()).then(|| Section::new(&config, unsafe { CStr::from_ptr(name) }));
        numbers::price(own, &addons, loaded.as_ref().map(|kind| (kind, ammo.loaded)))
    }

    // ---- what its section says ----

    /// `Load`
    pub(super) unsafe fn read(self, deed: whole::Deed) {
        self.me().usual(deed);
        let (config, name) = (self.config(), deed.text());
        let from = Section::new(&config, name);
        let hands = self.hands_section();
        let source = Source { weapon: from, name, hands: Section::new(&config, &hands) };
        let (n, to) = (self.numbers(), &mut Reads(self));
        n.read_shot_recoil(&from);
        n.read_shots(&from);
        if self.is(kind::KNIFE) {
            self.read_knife_shots(&from);
        }
        n.read_shooting(&from, to);
        let names = &mut self.gun().names;
        (names.flame_now, names.smoke_now) = (names.flame.clone(), names.smoke.clone());

        n.read_weapon(&from, &mut self.ammo().head, to);
        if n.scope_status == PERMANENT {
            let own = Section::new(&config, self.section());
            self.show_named_picture(own.ask_text(c"scope_texture", false).map(CStr::to_owned));
        }
        self.does().count_addons();
        let wears = n.read_weapon_rest(&source, to);
        (*self.item()).thing.set(WEARS, wears);
        self.choose_picture();
        if n.silencer_status == ATTACHABLE {
            self.silencer_glows();
        }
        if self.is(kind::MAGAZINED) {
            self.read_magazined(&source);
        }
        if self.is(kind::BINOCULARS) {
            to.sound(name, c"snd_zoomin", c"sndZoomIn", false, sound::USING);
            to.sound(name, c"snd_zoomout", c"sndZoomOut", false, sound::USING);
            self.gun().has_far_vision = needed(&from, c"vision_present");
        }
        if self.is(kind::FIRES_WHILE_WORKING) {
            to.sound(name, c"snd_close", c"sndClose", false, sound::RECHARGING);
        }
        if self.is(kind::DOUBLE_BARREL) {
            to.sound(name, c"snd_reload_1", c"sndReload1", true, sound::SHOOTING | self.gun().parts.sound);
        }
        if self.is(kind::KNIFE) {
            self.read_knife(&from);
        }
    }

    fn read_magazined(self, source: &Source) {
        let (n, to, from) = (self.numbers(), &mut Reads(self), &source.weapon);
        self.gun().shot_sound = shot_sound(n.engine_addons && self.has(SILENCER)).to_owned();
        n.read_magazined(source, self.states(), to);
        self.read_silencer_factors();
        self.read_scope_factors();
        if let Some(launcher) = &mut self.gun().launcher {
            launcher.read(from);
        }
        if self.is(kind::RPG7) {
            n.read_rocket(from, to);
        } else if self.is(kind::SHOTGUN | kind::AUTO_SHOTGUN | kind::SSRS) {
            let weapon = if self.is(kind::SHOTGUN) {
                OneByOne::Shotgun
            } else if self.is(kind::AUTO_SHOTGUN) {
                OneByOne::AutoShotgun
            } else {
                n.read_npc_rate(from);
                OneByOne::Rockets
            };
            let states = self.states();
            read_one_by_one(source, weapon, &mut states.one_by_one, &mut states.closes_after_first, to);
        }
        if self.is(kind::LAUNCHER) {
            n.read_grenades(source, &mut self.ammo().head, to);
            if n.launcher_status == ATTACHABLE {
                let name = self.addons().name(LAUNCHER).map(CStr::to_owned).unwrap_or_default();
                n.read_launcher_factors(&Section::new(&self.config(), &name));
            }
        }
    }

    /// The section of the hands that hold it
    pub(super) fn hands_section(self) -> std::ffi::CString {
        self.hand().section()
    }

    /// `LoadSilencerKoeffs`
    pub(super) fn read_silencer_factors(self) {
        if self.numbers().silencer_status == ATTACHABLE {
            let name = self.addons().name(SILENCER).map(CStr::to_owned).unwrap_or_default();
            self.numbers().read_silencer_factors(&Section::new(&self.config(), &name));
        }
    }

    /// `LoadScopeKoeffs`
    pub(super) fn read_scope_factors(self) {
        let n = self.numbers();
        if n.scope_status != ATTACHABLE || n.modular && self.addons().now.on & SCOPE == 0 {
            return;
        }
        let addons = self.addons();
        let Some(scope) = self.scope_item() else {
            panic!("no scope for [{:?}], check scope_name: {} scopes, number {}", self.section(), addons.scope_count(), addons.now.scope)
        };
        n.read_scope_factors(&Section::new(&self.config(), &scope));
    }

    // ---- upgrades ----

    /// `install_upgrade_impl`
    pub(super) unsafe fn upgrade(self, deed: whole::Deed) -> bool {
        let mut any = self.me().usual(deed);
        let (config, name, test) = (self.config(), deed.text(), deed.which != 0);
        let hands = self.hands_section();
        let hands = Section::new(&config, &hands);
        let own = Source { weapon: Section::new(&config, self.section()), name: self.section(), hands };
        let to = &mut Reads(self);
        let in_use = || self.states().launcher;
        let mut part = |work: &mut dyn FnMut(&mut Upgrade, &mut Reads)| {
            let mut by = Upgrade { from: Section::new(&config, name), name, test, any: false, addons: false };
            work(&mut by, to);
            any |= by.any;
            by.addons
        };
        let n = || self.numbers();
        let launcher = || self.is(kind::LAUNCHER).then(in_use);
        if part(&mut |by, to| n().upgrade_weapon(by, launcher(), &mut self.ammo().head, to)) {
            self.does().count_addons();
        }
        if part(&mut |by, to| n().upgrade_silencer(by, to)) {
            self.does().count_addons();
        }
        if part(&mut |by, to| n().upgrade_launcher(by, to)) {
            self.does().count_addons();
        }
        if self.is(kind::MAGAZINED) {
            part(&mut |by, to| n().upgrade_magazined(by, &own, self.states(), to));
            self.choose_picture();
            part(&mut |by, to| n().upgrade_points(by, to));
        }
        if self.is(kind::LAUNCHER) {
            part(&mut |by, to| upgrade_grenades(by, in_use(), &mut self.ammo().head, to));
        }
        any
    }

    // ---- how it is held ----

    /// Of a double-barreled shotgun
    pub(super) fn looks_double(self, now: &mut Holding) {
        let head = &self.ammo().head;
        (now.kind, now.rounds) = (holds::DOUBLE_BARREL, self.ammo().rounds.len() as i32);
        now.same_ammo = head.next == NONE || head.kind == head.next;
        now.has_two = self.state().state == state::RELOAD && self.with_loader(|loader| loader.has(2));
    }

    /// `OnMotionMark` of a weapon with a magazine
    pub(super) fn marked(self, state: u32, name: &CStr) {
        if state != state::RELOAD && state != state::IDLE {
            return;
        }
        let config = self.config();
        let own = Section::new(&config, self.section());
        let wanted = own.ask_text(c"motion_mark_reload", false).filter(|wanted| !wanted.is_empty());
        let n = self.numbers();
        let names = [
            (mark::WANTED, wanted.is_none_or(|wanted| wanted == name)),
            (mark::CLEAR_JAM, name == c"clear_jam"),
            (mark::RELOAD, name == c"reload"),
            (mark::BELT, name == c"lmg_reload"),
            (mark::STRICT, n.strict_marks),
            (mark::HAS_BELT, n.has_belt),
        ];
        let names = names.iter().filter(|(_, is)| *is).fold(0, |all, (mark, _)| all | mark);
        self.does().marked(state, names);
    }
}

fn similar(a: f32, b: f32) -> bool {
    (a - b).abs() < crate::math::EPS_S
}

fn shot_sound(silenced: bool) -> &'static CStr {
    if silenced { c"sndSilencerShot" } else { c"sndShot" }
}

/// `ESoundTypes`
pub(super) mod sound {
    const WEAPON: u32 = 0x8000_0000;
    const ITEM: u32 = 0x4000_0000;
    pub const HIDING: u32 = ITEM | 0x0100_0000;
    pub const TAKING: u32 = ITEM | 0x0080_0000;
    pub const USING: u32 = ITEM | 0x0040_0000;
    pub const SHOOTING: u32 = WEAPON | 0x0020_0000;
    pub const CLICKING: u32 = WEAPON | 0x0010_0000;
    pub const RECHARGING: u32 = WEAPON | 0x0004_0000;
}

/// Where a weapon puts the names, lists, sounds and points of its section
pub(super) struct Reads(pub Arm);

impl Reads {
    pub(super) fn sound(&mut self, section: &CStr, line: &CStr, name: &CStr, alone: bool, heard: u32) {
        use crate::game_sound::ffi::xr_rs_hand_sounds_load;
        unsafe {
            let sounds = &mut *self.0.hand().it().sounds;
            xr_rs_hand_sounds_load(sounds, core::mem::zeroed(), section.as_ptr(), line.as_ptr(), name.as_ptr(), alone, heard as i32);
        }
    }
}

impl Keeper for Reads {
    fn keep(&mut self, name: numbers::Name, text: Option<&CStr>) {
        use crate::items::addons::Name as On;
        use numbers::Name;
        let text = text.filter(|text| !text.is_empty());
        let names = &mut self.0.gun().names;
        let to = match name {
            Name::ShellParticles => &mut names.shells,
            Name::Flame => &mut names.flame,
            Name::Smoke => &mut names.smoke,
            Name::ShotParticles => &mut names.shot,
            Name::LauncherFlame => &mut names.launcher_flame,
            Name::ZoomEffect => &mut names.zoom_effect,
            Name::AliveDetector => &mut names.alive_detector,
            Name::Rocket => &mut names.rocket,
            Name::Silencer => return self.0.addons().set_name(On::Silencer, text),
            Name::Launcher => return self.0.addons().set_name(On::Launcher, text),
            Name::ScopeTexture => return self.0.addons().set_name(On::Texture, text),
            Name::SecondScopeTexture => return self.0.addons().set_name(On::OtherTexture, text),
        };
        *to = text.map(CStr::to_owned);
    }

    fn begin(&mut self, list: numbers::List) {
        use numbers::List;
        match list {
            List::Ammo | List::OtherAmmo => self.0.kinds_to_change(list as usize).clear(),
            List::BulletBones => self.0.gun().belt.clear(),
            List::Scopes => self.0.addons().clear_scopes(),
        }
    }

    fn add(&mut self, list: numbers::List, text: &CStr) {
        use numbers::List;
        match list {
            List::Ammo | List::OtherAmmo => self.0.kinds_to_change(list as usize).push(crate::configs::shared(text.to_bytes())),
            List::BulletBones => self.0.gun().belt.push(text.to_owned()),
            List::Scopes => self.0.addons().add_scope(text),
        }
    }

    fn fire_modes(&mut self, text: &CStr) -> usize {
        const MOST: usize = 60;
        let modes = crate::gunplay::fire_modes(text.to_bytes(), MOST);
        self.0.gun().modes = modes;
        self.0.gun().modes.len()
    }

    fn number(&mut self, place: numbers::Place) -> Option<&mut f32> {
        use numbers::Place;
        if place == Place::LaunchSpeed {
            return self.0.gun().launcher.as_mut().map(|launcher| &mut launcher.launcher.speed);
        }
        let speeds = unsafe { &mut self.0.on_screen().as_mut()?.measures.inertion };
        Some(if place == Place::Inertion { &mut speeds.speed } else { &mut speeds.speed_aim })
    }

    fn put_point(&mut self, place: numbers::Place, point: [f32; 3]) {
        use numbers::Place;
        if let Some(item) = unsafe { self.0.on_screen().as_mut() } {
            let to = match place {
                Place::SecondFirePoint => &mut item.measures.fire_point_2,
                Place::SilencerFirePoint => &mut item.measures.fire_point_silencer,
                _ => &mut item.measures.fire_point,
            };
            *to = point.into();
        }
    }

    fn load(&mut self, section: &CStr, sound: &numbers::Sound) {
        use numbers::Noise;
        // To those who hear it. For the first ones it also counts what weapon it is.
        let kind = match sound.kind {
            Noise::Show => self::sound::TAKING,
            Noise::Hide => self::sound::HIDING,
            Noise::Shot => self::sound::SHOOTING,
            Noise::EmptyClick => self::sound::CLICKING,
            Noise::Reload | Noise::EmptyReload | Noise::JamReload => self::sound::RECHARGING,
            Noise::Open | Noise::AddCartridge | Noise::Close => return self.sound(section, sound.line, sound.name, sound.alone, self::sound::SHOOTING),
        };
        self.sound(section, sound.line, sound.name, sound.alone, kind | self.0.gun().parts.sound);
    }

    fn forget(&mut self, sound: &numbers::Sound) {
        use crate::game_sound::ffi::xr_rs_hand_sounds_unload;
        unsafe { xr_rs_hand_sounds_unload(&mut *self.0.hand().it().sounds, sound.name.as_ptr()) }
    }

    fn has(&mut self, sound: &numbers::Sound) -> bool {
        use crate::game_sound::ffi::xr_rs_hand_sounds_has;
        unsafe { xr_rs_hand_sounds_has(&*self.0.hand().it().sounds, sound.name.as_ptr()) }
    }

    fn exists(&mut self, section: &CStr, sound: &numbers::Sound) -> bool {
        // An upgrade sound has to point at a section with layers or at a file, otherwise the weapon keeps its own.
        let config = self.0.config();
        let line = Section::new(&config, section).ask_text(sound.line, true).unwrap_or_default();
        let name = crate::game_sound::item(line.to_bytes(), 0, 520);
        if std::ffi::CString::new(name).is_ok_and(|name| unsafe { whole::game().has_section(&name) }) || {
            let mut file = name.to_ascii_lowercase();
            if let Some(dot) = file.iter().rposition(|&c| c == b'.') {
                file.truncate(dot);
            }
            file.extend(b".ogg");
            files().exists(Some(c"$game_sounds$"), &file)
        } {
            return true;
        }
        let [section, line] = [section, sound.line].map(CStr::to_string_lossy);
        crate::configs::log(format!("! upgrade [{section}] {line} points to a missing sound, the weapon keeps its own").as_bytes());
        false
    }

    fn tell(&mut self, deed: numbers::Deed, line: &CStr, number: i32) {
        use numbers::Deed;
        let text: Vec<u8> = match deed {
            Deed::WrongPoint => [
                b"! CWeaponMagazined::install_upgrade_impl ERROR: Invalid ",
                line.to_bytes(),
                format!(" count in upgrade of [{}], expected 3, got {number}", self.0.section().to_string_lossy()).as_bytes(),
            ]
            .concat(),
            Deed::NoShellMotions => [
                &b"! CWeaponSSRS ["[..],
                self.0.section().to_bytes(),
                b"] its hud lacks anm_open, anm_add_cartridge or anm_close, tri_state_reload ignored",
            ]
            .concat(),
        };
        crate::configs::log(&text);
    }
}

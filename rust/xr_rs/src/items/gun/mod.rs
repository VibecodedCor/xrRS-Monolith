//! A weapon, Rust as a whole ([`crate::whole`]): it comes, is taken and let go, saved and loaded, raised, aimed and fired, jams, wears out
//! and is reloaded. From `CWeapon`, `CWeaponMagazined`, `CWeaponMagazinedWGrenade`, `CWeaponBinoculars`, `CWeaponKnife` and all kinds of
//! them. What its states do is in [`super::states`] and [`super::aiming`], its numbers are in [`super::numbers`], its ammunition is in
//! [`super::magazine`], what is on it in [`super::addons`]. Here is what is done for these: shots in [`fire`], sights in [`sights`],
//! deeds in [`acts`], cartridges in [`supply`], a knife in [`blade`]. C++ has the face in `src/xrGame/Weapon.h`, and what scripts ask is in [`scripts`]; [`doors`] has what a
//! weapon asks of the game.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on things of C++.

mod acts;
pub mod asked;
mod blade;
pub mod doors;
pub(crate) mod face;
mod fire;
pub(crate) mod for_npcs;
mod holder;
pub mod scripts;
pub(crate) mod sights;

mod supply;
pub(super) mod ways;

pub(crate) use supply::tell;
pub use sights::{add_lens, at_the_eye};
pub(crate) use sights::scroll_power_changed;
pub use supply::Pouch;

use crate::items::holdable;
use super::bag::BagKept;
use super::addons::{Fit, Kept, SCOPE, SILENCER};
use super::flash::Flash;
use super::held_item::{HeldItem, Points};
use super::holdable::Held;
use super::in_hands::InHands;
use super::item::Item;
use super::knife::Knife;
use super::launcher::LauncherKept;
use super::magazine::{Ammo, Cartridge, NONE};
use super::motions::{kind as holds, Holding};
use super::numbers::{Numbers, ATTACHABLE};
use super::on_screen::Hands;
use super::states::{self, kind, state, States, Works};
use crate::engine_device::data;
use crate::entities::fields::{Fields, ALifeInventoryItemFields, ALifeItemWeaponFields, ALifeItemWeaponShotGunFields};
use crate::game_server::events::ev;
use crate::game_settings::flags;
use crate::graphics::settings::psDeviceFlags2;
use crate::graphics::hands as models;
use crate::gunplay;
use crate::interface::window_tree::Face;
use crate::math::{Matrix, Vec3};
use crate::configs::SharedStr;
use crate::object::{Kind as Part, Object};
use crate::weather_config::{Config, Section};
use crate::things;
use crate::whole::{Deed, Me, What, Whole};
use core::ffi::{c_char, CStr};
use std::ffi::CString;

/// `GE_ADDON_CHANGE`
const ADDON_CHANGE: u16 = 22;

/// What several of its parts work with at the same time. Each lies for itself, so that they may.
#[derive(Clone, Copy)]
struct Parts {
    numbers: *mut Numbers,
    states: *mut states::Head,
    ammo: *mut Ammo,
    addons: *mut Kept,
    /// What those hear who hear it, `ESoundTypes`
    sound: u32,
}

impl Gun {
    /// How hot its silencer is
    pub(crate) fn heat(&self) -> f32 {
        self.head.heat
    }
}

impl Parts {
    fn new() -> Parts {
        fn put<T>(it: T) -> *mut T {
            Box::into_raw(Box::new(it))
        }
        let mut numbers = Numbers::default();
        numbers.zoom.now = crate::game_settings::g_fov.get();
        // Tracers that ricochet, before anything is loaded
        let mut ammo = Ammo::new(Cartridge { flags: 3, ..Cartridge::NONE });
        (ammo.head.loaded, ammo.head.size, ammo.head.kind, ammo.head.next) = (-1, -1, 0, NONE);
        Parts { numbers: put(numbers), states: put(states::Head::default()), ammo: put(ammo), addons: put(Kept::default()), sound: 0 }
    }
}

/// What changes from moment to moment
pub struct Head {
    /// Of the silencer
    heat: f32,
    /// The time to the next shot
    counter: f32,
    /// The frame in which the text about the weapon was made
    text_frame: u32,
    /// Of the last cartridge
    pellets: i32,
    /// The trigger is pulled
    working: bool,
    /// It hangs on the back of its owner.
    is_strapped: bool,
    /// A script says where it is in the hands.
    own_offset: bool,
    /// The player's night vision was on before the scope had its own.
    remembers_night: bool,
}

pub struct Gun {
    head: Head,
    me: Me,
    held: Held,
    parts: Parts,
    /// Names of what it shoots: with the barrel in use, and with the other one
    kinds: [Vec<SharedStr>; 2],
    flash: Flash,
    /// Of those that shoot rockets or may have a launcher
    launcher: Option<LauncherKept>,
    knife: Option<Box<Knife>>,
    names: Names,
    /// Bones of the belt, and the last one that is hidden
    belt: Vec<CString>,
    belt_hidden: i32,
    /// `m_sSndShotCurrent`
    shot_sound: CString,
    modes: Vec<i8>,
    /// Cartridges that the owner has, as counted in `text_frame`
    carried: i32,
    cartridge_spread: f32,
    points: Points,
    points_frame: u32,
    placed_in: u32,
    sound_frame: u32,
    /// From where to where: the first shots, and those of this frame
    start: (Vec3, Vec3),
    aim: (Vec3, Vec3),
    /// Where the last bullet began
    shot_from: Vec3,
    /// How it flies when it is thrown away
    pub(crate) throw_speed: Option<Vec3>,
    /// The picture of the scope, and its name
    window: Face,
    scope_texture: CString,
    /// What marks the living in the scope, and in binoculars
    vision: Face,
    /// Its scope sees at night.
    night: bool,
    /// The scope in the hands. Null if it is no item of its own
    scope: super::hand_calls::Item,
    far_vision: Face,
    has_far_vision: bool,
    /// While a script hears that it has come
    is_coming: bool,
}

impl Drop for Gun {
    fn drop(&mut self) {
        Arm(self).goes();
        for window in [&mut self.window, &mut self.vision, &mut self.far_vision] {
            // SAFETY: they are its own.
            unsafe { sights::drop_window(window) };
        }
        let Parts { numbers, states, ammo, addons, .. } = self.parts;
        // SAFETY: they are from `Parts::new`, and nothing of the weapon works any more.
        unsafe {
            drop(Box::from_raw(numbers));
            drop(Box::from_raw(states));
            drop(Box::from_raw(ammo));
            drop(Box::from_raw(addons));
        }
    }
}

/// Names of particles and the like. None is no such thing.
#[derive(Default)]
struct Names {
    shells: Option<CString>,
    flame: Option<CString>,
    smoke: Option<CString>,
    shot: Option<CString>,
    launcher_flame: Option<CString>,
    zoom_effect: Option<CString>,
    alive_detector: Option<CString>,
    rocket: Option<CString>,
    /// With a silencer, or without
    flame_now: Option<CString>,
    smoke_now: Option<CString>,
}

/// One that all of this works on. Scripts may change it whenever the game is asked something, so nothing of it is borrowed meanwhile.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Arm(pub(crate) *mut Gun);

/// A copy of a name that the game may change
fn copy(name: &Option<CString>) -> CString {
    name.clone().unwrap_or_default()
}

fn named(text: &CStr) -> Option<CString> {
    (!text.is_empty()).then(|| text.to_owned())
}

pub fn now() -> u32 {
    unsafe { (*data()).frame }
}

// SAFETY of all of these: the object is there, and only the main thread works on it.
impl Arm {
    /// An object that is a weapon
    pub(crate) fn of(object: Object) -> Option<Arm> {
        object.whole::<Gun>().map(Arm)
    }
    /// Whether it is a weapon of one of these kinds, [`kind`]
    pub(crate) fn is_one_of(object: Object, kinds: u32) -> bool {
        Arm::of(object).is_some_and(|arm| arm.is(kinds))
    }
    /// `hit_probability`: how likely its bullets are to hit the player
    pub(crate) fn hit_chance(self) -> f32 {
        self.numbers().hit_probability[0]
    }
    /// Whether it has a silencer, and whether its tracers are seen all the same
    pub(crate) fn silences(self) -> (bool, bool) {
        let has = self.has(crate::items::addons::SILENCER);
        (has, has && self.numbers().silenced_tracers)
    }
    /// What the player has in the hands, if it is a weapon
    pub(crate) unsafe fn in_hands_of(who: Object) -> Option<Arm> {
        let owner = crate::items::owner::Owner::of(who)?;
        let held = crate::items::owner::Owner::bag(owner).in_hands();
        if held.is_there() { Arm::of(held.object()) } else { None }
    }
    /// Is it `eReload`, now?
    pub(crate) fn is_reloading(self) -> bool {
        self.state().state == crate::items::gun::state::RELOAD
    }
    /// `SetActivationSpeedOverride`: as fast as that when it leaves the hands
    pub(crate) fn flies_off(self, speed: Vec3) {
        self.gun().throw_speed = Some(speed);
    }
    pub(crate) fn gun<'a>(self) -> &'a mut Gun {
        unsafe { &mut *self.0 }
    }
    fn me(self) -> Me {
        self.gun().me
    }
    pub(crate) fn object(self) -> Object {
        self.gun().me.object
    }
    fn held(self) -> Held {
        self.gun().held
    }
    pub(super) fn hand(self) -> super::hand_calls::Hand {
        self.gun().held.hand
    }
    fn state<'a>(self) -> &'a mut InHands {
        unsafe { &mut *self.gun().held.state }
    }
    fn item(self) -> *mut Item {
        self.gun().held.item
    }
    /// `m_pInventory`: null if nobody has it
    fn bag<'a>(self) -> Option<&'a BagKept> {
        unsafe { (*self.item()).bag.as_ref() }
    }
    pub(crate) fn numbers<'a>(self) -> &'a mut Numbers {
        unsafe { &mut *self.gun().parts.numbers }
    }
    fn states<'a>(self) -> &'a mut states::Head {
        unsafe { &mut *self.gun().parts.states }
    }
    fn ammo<'a>(self) -> &'a mut Ammo {
        unsafe { &mut *self.gun().parts.ammo }
    }
    /// Never to be kept while the game is asked
    pub(super) fn addons<'a>(self) -> &'a mut Kept {
        unsafe { &mut *self.gun().parts.addons }
    }
    pub(crate) fn is(self, kind: u32) -> bool {
        self.states().kind & kind != 0
    }
    /// `IsZoomed`
    pub(crate) fn is_zoomed(self) -> bool {
        self.numbers().zoom.on
    }
    pub(super) fn works(self) -> Works {
        let Gun { held, parts, head, modes, .. } = self.gun();
        Works {
            head: parts.states,
            hands: held.state,
            numbers: parts.numbers,
            ammo: parts.ammo,
            counter: &mut head.counter,
            working: &mut head.working,
            text_frame: &mut head.text_frame,
            modes,
        }
    }
    pub(crate) fn does(self) -> States {
        unsafe { States::new(self) }
    }

    // ---- configs ----

    pub(super) fn config(self) -> Config {
        unsafe { crate::whole::config() }
    }
    /// The name of its section. The game keeps it for good.
    pub(super) fn section(self) -> &'static CStr {
        unsafe { CStr::from_ptr(self.object().section().c_text()) }
    }

    // ---- who has it ----

    fn owner(self) -> Option<Object> {
        self.object().parent()
    }
    fn player(self) -> Option<Object> {
        self.owner().filter(|owner| owner.is(Part::Actor))
    }
    fn hands(self) -> Hands {
        Hands::now().expect("the player has hands")
    }
    /// `HudItemData`, null while there are no hands at all
    fn on_screen(self) -> *mut HeldItem {
        self.hand().on_screen()
    }
    /// `GetHUDmode`: the player sees it in the hands.
    fn is_in_view(self) -> bool {
        self.hand().is_in_view()
    }
    fn adjusts(self) -> bool {
        self.hands().seen().tool.on
    }

    // ---- what the player needs of it ----

    pub(crate) fn zoom<'a>(self) -> &'a super::numbers::Zoom {
        &self.numbers().zoom
    }
    /// How it shakes: for spread that comes from the player
    pub(crate) fn known<'a>(self) -> &'a Numbers {
        self.numbers()
    }
    pub(crate) fn has_picture(self) -> bool {
        !self.picture().is_none()
    }
    /// The first sights are in use.
    pub(crate) fn uses_first_sights(self) -> bool {
        self.addons().now.sights == 0
    }
    /// The player holds it.
    pub(crate) fn is_in_use(self) -> bool {
        // SAFETY: a bag stays longer than what is in it.
        self.player().is_some() && unsafe { (*self.item()).bag.as_ref() }.is_some_and(|bag| bag.active() != 0 && bag.in_hands().object() == self.object())
    }
    pub(crate) fn is_silent(self) -> bool {
        self.has(super::addons::SILENCER)
    }
    /// Every pull is one shot.
    pub(crate) fn fires_single(self) -> bool {
        self.fire_mode() == 1
    }
    /// Of one that is reloaded one by one
    pub(crate) fn reload_step(self) -> Option<i32> {
        self.states().one_by_one.then(|| self.states().step.into())
    }
    pub(crate) fn has_pellets(self) -> bool {
        self.gun().head.pellets > 1
    }
    /// The night vision that its scope has switched off goes on again.
    pub(crate) fn sees_as_before(self) {
        if self.gun().head.remembers_night {
            self.night_vision_goes_on();
        }
    }

    // ---- what is on it ----
    // ---- what is on it ----

    fn fit(self) -> Fit {
        Fit::of(self.numbers())
    }
    fn has(self, addon: u8) -> bool {
        self.addons().has(&self.fit(), addon)
    }
    /// The item of the scope that is on it
    fn scope_item(self) -> Option<CString> {
        self.addons().scope_item(&self.fit(), &self.config()).map(CStr::to_owned)
    }

    /// `UpdateHUDAddonsVisibility`
    fn show_addons_in_view(self) {
        const NAMES: [&CStr; 5] = [c"wpn_scope", c"wpn_silencer", c"wpn_launcher", c"wpn_scoped_hide", c"wpn_scoped_unhide"];
        if !self.numbers().engine_addons || !self.is_in_view() {
            return;
        }
        let item = unsafe { &*self.on_screen() };
        for bone in self.addons().hands_bones(&self.fit()) {
            item.show(self.hands(), NAMES[usize::from(bone.name)], bone.is_shown, bone.is_quiet);
        }
    }

    /// `UpdateAddonsVisibility`
    pub(crate) fn show_addons(self) {
        use super::addons::Bone;
        if !self.numbers().engine_addons {
            return;
        }
        self.show_addons_in_view();
        unsafe {
            let model = self.me().model();
            assert!(!model.is_null(), "a weapon has a model");
            models::forget(model);
            for (name, wanted) in [c"wpn_scope", c"wpn_silencer", c"wpn_launcher"].into_iter().zip(self.addons().bones(&self.fit())) {
                let bone = models::find(model, name.as_ptr());
                if wanted == Bone::Stays || bone == u16::MAX {
                    assert!(wanted == Bone::Stays || wanted == Bone::HiddenIfThere, "no bone {name:?} for what is on [{:?}]", self.section());
                    continue;
                }
                let shown = wanted == Bone::Shown;
                if models::is_seen(model, bone) != shown {
                    models::show(model, bone, shown, true);
                }
            }
            models::forget(model);
            models::calculate(model, true);
        }
    }

    // ---- where it is ----

    /// `UpdateXForm`: in the hands of who has it
    fn follow_hands(self) {
        let frame = now();
        if core::mem::replace(&mut self.gun().placed_in, frame) == frame {
            return;
        }
        let Some((holder, bones)) = (unsafe { Item::holder(self.item()) }) else { return };
        const ONE_HAND: u32 = 1;
        let one_hand = self.numbers().hands == ONE_HAND || self.state().state == state::RELOAD || !unsafe { self.held().is_alive(holder) };
        let mut held = Matrix::IDENTITY;
        unsafe {
            let body = models::bones(holder.visual().cast());
            models::forget(body);
            let hand = |bone: i32| &*models::bone(body, bone as u16);
            gunplay::held(hand(bones[if one_hand { 2 } else { 0 }]), hand(bones[1]), &holder.place(), &mut held);
        }
        let n = self.numbers();
        self.object().set_place(held.mul_43(if self.gun().head.is_strapped { &n.back_offset } else { &n.offset }));
    }

    /// `UpdateFireDependencies`: where shots begin in this frame
    fn points<'a>(self) -> &'a mut Points {
        let frame = now();
        if core::mem::replace(&mut self.gun().points_frame, frame) != frame {
            self.follow_hands();
            if self.is_in_view() {
                unsafe { HeldItem::points_now(self.on_screen(), self.hands(), &mut self.gun().points) };
            } else {
                let (n, place, to) = (self.numbers(), self.object().place(), &mut self.gun().points);
                let mut points = [n.fire_point, n.second_fire_point, n.shell_point, n.silencer_fire_point].map(Vec3::from);
                points = points.map(|point| unsafe { crate::solids::scaled_point(self.object(), point) });
                gunplay::points(&place, &mut points, &mut to.dir);
                [to.muzzle, to.muzzle_2, to.shells, to.silencer] = points;
                to.particles = place;
            }
        }
        &mut self.gun().points
    }

    /// `get_CurrentFirePoint`
    fn muzzle(self) -> Vec3 {
        let silenced = self.fit().takes(SILENCER) && self.has(SILENCER);
        let points = self.points();
        if silenced { points.silencer } else { points.muzzle }
    }

    // ---- its state ----

    /// `SwitchState`
    fn switch_to(self, state: u32) {
        self.state().next_state = state;
        let object = self.object();
        if object.is_local() && !object.goes() && self.bag().is_some() {
            self.send_state(state);
        }
    }

    /// `SendState`: it is in this state when the message comes back.
    fn send_state(self, state: u32) {
        let (step, ammo) = (self.states().step, &self.ammo().head);
        let bytes = [state as u8, step, ammo.kind, ammo.loaded as u8, ammo.next];
        unsafe { self.object().send_event(ev::WPN_STATE_CHANGE, |p| bytes.iter().for_each(|&b| p.w_u8(b).expect("room for a state"))) };
    }

    /// `OnStateSwitch`
    fn enters(self, to: u32, from: u32) {
        self.does().switched(to, from);
        if self.is(kind::KNIFE) {
            self.knife_enters(to, from);
        }
    }

    /// `signal_HideComplete`
    fn is_hidden(self) {
        self.is_not_kicked();
        if self.owner().is_some() {
            self.object().show(false);
        }
        self.state().set_pending(false);
    }

    fn is_not_kicked(self) {
        let state = self.state();
        (state.shot_side, state.shot_up, state.shot_back) = (0.0, 0.0, 0.0);
    }

    /// `net_Spawn`
    unsafe fn comes(self, deed: Deed) -> bool {
        let me = self.me();
        if self.is(kind::BINOCULARS) {
            sights::BINOCULARS_ZOOM.set(self.numbers().zoom.scope);
        }
        if self.is(kind::LAUNCHER) {
            // `C++` leaves them to this weapon, which needs what they change before it comes.
            self.item_takes_upgrades(deed);
        }
        self.start_zoom();
        let done = me.usual(deed);
        let record = me.record(deed);
        let saved = record.of::<ALifeItemWeaponFields>();
        self.ammo().head.loaded = saved.ammo_elapsed.into();
        self.addons().now.on = saved.addon_flags;
        if let Some(gone) = self.addons().lose_scope(&self.fit()) {
            let (name, count) = (self.object().name(), self.addons().scope_count());
            let text = format!("]: its attached scope ({gone}) isn't among its {count} scopes any more, removing it");
            crate::configs::log(&[b"! [", name.text(), text.as_bytes()].concat());
        }
        if self.addons().choose_scope(&self.fit(), crate::whole::everybody().random()) && self.is(kind::MAGAZINED) {
            self.read_scope_factors();
            self.make_scope();
        }
        self.held().stay_in(saved.state.into());
        let kinds = self.kinds(false);
        let mut kind = saved.ammo_type;
        if kinds.get(usize::from(kind)).is_none_or(|kind| kind.c_str().is_none()) {
            let name = self.object().name();
            crate::configs::log(&[b"![", name.text(), b"] ERROR: CWeapon::net_Spawn: m_ammoTypes[m_ammoType] is invalid"].concat());
            kind = 0;
        }
        self.ammo().head.kind = kind;
        let usual = self.make_cartridge(false, kind, self.numbers().armor_piercing);
        self.ammo().usual = usual;
        if self.ammo().head.loaded != 0 {
            self.gun().cartridge_spread = usual.numbers.spread;
            self.ammo().fill();
        }
        self.gun().is_coming = true;
        self.object().tell_scripts(c"_G.CWeapon_NetSpawn");
        self.gun().is_coming = false;
        self.show_addons();
        self.does().count_addons();
        if self.is(kind::MAGAZINED) {
            // A shotgun may have different cartridges in it.
            if self.is(kind::SHOTGUN | kind::AUTO_SHOTGUN) {
                if record.is(<ALifeItemWeaponShotGunFields as Fields>::KIND) {
                    let ids = record.of::<ALifeItemWeaponShotGunFields>().ammo_ids.all().to_vec();
                    if ids.len() == self.ammo().rounds.len() {
                        ids.iter().enumerate().for_each(|(place, &kind)| self.with_loader(|loader| loader.set_kind(place, kind)));
                    }
                }
            }
            self.make_rockets();
        }
        if self.is(kind::LAUNCHER) {
            self.launcher_comes(saved.elapsed_grenades);
        }
        done
    }

    /// What `CWeaponMagazinedWGrenade` adds. `grenades`: how many, with their kind above
    unsafe fn launcher_comes(self, grenades: u8) {
        self.show_grenade(self.ammo().head.loaded != 0);
        self.state().set_pending(false);
        let other_kind = grenades >> 6;
        (self.ammo().head.other_loaded, self.ammo().head.other_kind) = (grenades & 0x3f, other_kind);
        let usual = self.make_cartridge(true, other_kind, 1.0);
        self.ammo().other_usual = usual;
        if self.rockets().launcher.count == 0 {
            let ammo = self.ammo();
            let round = if self.states().launcher { ammo.rounds.last() } else { ammo.other_rounds.last() };
            if let Some(round) = round {
                self.make_rockets_for(CStr::from_ptr(round.section), 1);
            }
        }
    }

    /// `CMD_START`ed keys, by their numbers in `EGameActions`
    fn key(self, command: u32, flags: u32) -> bool {
        let mut key = doors::key(command);
        let down = flags as i32 & states::KEY_DOWN != 0;
        if self.is(kind::KNIFE) {
            let attack = match key {
                states::Key::Fire => state::FIRE,
                states::Key::Zoom => blade::FIRE2,
                _ => return self.does().key(key, down, command as i32, flags as i32),
            };
            if down && !self.state().is_pending() {
                self.switch_to(attack);
            }
            return true;
        }
        let mut command = command;
        if self.is(kind::BINOCULARS) && key == states::Key::Fire {
            (key, command) = (states::Key::Zoom, doors::ZOOM);
        }
        self.does().key(key, down, command as i32, flags as i32)
    }

    // ---- what the deeds of [`Whole`] do ----

    unsafe fn event(self, deed: Deed) {
        let me = self.me();
        match deed.which as u16 {
            ADDON_CHANGE => {
                self.addons().now.on = deed.packet().r_u8().unwrap_or_default();
                self.does().count_addons();
                self.show_addons();
            }
            ev::WPN_STATE_CHANGE => {
                let byte = || deed.packet().r_u8().unwrap_or_default();
                let [state, step, _, _, next] = [byte(), byte(), byte(), byte(), byte()];
                self.states().step = step;
                self.ammo().head.next = next;
                self.enters(state.into(), self.state().state);
            }
            event => {
                me.usual(deed);
                if self.gun().launcher.is_some() && matches!(event, ev::TAKE | ev::REJECT | ev::LAUNCH_ROCKET) {
                    let id = deed.packet().r_u16().unwrap_or(u16::MAX);
                    self.rocket_event(event, id);
                }
            }
        }
    }

    /// `net_Export`
    unsafe fn tells(self, deed: Deed) {
        if self.is(kind::LAUNCHER) {
            deed.packet().w_u8(self.states().launcher.into()).expect(ROOM);
        }
        self.me().usual(deed);
        let packet = deed.packet();
        packet.w_float_q8((*self.item()).thing.condition, 0.0, 1.0).expect(ROOM);
        packet.w_u8(self.is_updating().into()).expect(ROOM);
        let ammo = &self.ammo().head;
        packet.w_u16(ammo.loaded as u16).expect(ROOM);
        for byte in [self.addons().now.on, ammo.kind, self.state().state as u8, self.numbers().zoom.on.into()] {
            packet.w_u8(byte).expect(ROOM);
        }
        if self.is(kind::MAGAZINED) {
            packet.w_u8(self.states().mode as u8).expect(ROOM);
            if self.is(kind::SHOTGUN | kind::AUTO_SHOTGUN) {
                packet.w_u8(self.ammo().rounds.len() as u8).expect(ROOM);
                self.ammo().rounds.iter().for_each(|round| packet.w_u8(round.kind).expect(ROOM));
            }
        }
    }

    /// Its owner uses it now.
    fn is_active(self) -> bool {
        self.bag().map(|bag| bag.in_hands()).is_some_and(|it| it.is_there() && it.object() == self.object())
    }

    /// `IsUpdating`
    fn is_updating(self) -> bool {
        self.is_active() || self.gun().head.working
    }

    unsafe fn save(self, deed: Deed) {
        self.me().usual(deed);
        let (packet, ammo, addons, states) = (deed.packet(), &self.ammo().head, self.addons().now, self.states());
        packet.w_s32(ammo.loaded).expect(ROOM);
        for byte in [addons.scope, addons.on, ammo.kind, self.numbers().zoom.on.into(), self.gun().head.remembers_night.into()] {
            packet.w_u8(byte).expect(ROOM);
        }
        if self.is(kind::MAGAZINED) {
            [states.queue, states.shots, states.mode].into_iter().for_each(|number| packet.w_s32(number).expect(ROOM));
        }
        if self.is(kind::LAUNCHER) {
            packet.w_u8(states.launcher.into()).expect(ROOM);
            packet.w_u32(self.ammo().other_rounds.len() as u32).expect(ROOM);
        }
        if self.is(kind::BINOCULARS) {
            packet.w_float(self.numbers().zoom_kept).expect(ROOM);
        }
    }

    unsafe fn load(self, deed: Deed) {
        let me = self.me();
        me.usual(deed);
        let byte = || me.byte(deed);
        let number = || i32::from_le_bytes([byte(), byte(), byte(), byte()]);
        self.ammo().head.loaded = number();
        self.addons().now.scope = byte();
        self.addons().now.on = byte();
        self.show_addons();
        self.ammo().head.kind = byte();
        let aims = byte() != 0;
        self.numbers().zoom.on = aims;
        if aims { self.zoom_in() } else { self.zoom_out() }
        self.gun().head.remembers_night = byte() != 0;
        if self.is(kind::MAGAZINED) {
            self.states().queue = number();
            self.states().shots = number();
            self.states().mode = crate::weapon::there_is_mode(number(), self.gun().modes.len());
        }
        if self.is(kind::LAUNCHER) {
            let launcher = byte() != 0;
            if launcher != self.states().launcher {
                self.does().switch_launcher(true);
            }
            if launcher && !self.states().launcher {
                let name = self.object().name();
                crate::configs::log(&[b"![", name.text(), b"] ERROR: CWeaponMagazinedWGrenade::load: failed to switch to grenade mode"].concat());
                return;
            }
            let mut count = number() as u32;
            if count > 0xffff {
                let name = self.object().name();
                let text = format!("] ERROR: CWeaponMagazinedWGrenade::load: current magazine size {count} for underbarrel is too big, truncate to 1");
                crate::configs::log(&[b"![", name.text(), text.as_bytes()].concat());
                count = 1;
            }
            self.with_loader(|loader| loader.fill_other(count as usize, true));
        }
        if self.is(kind::BINOCULARS) {
            self.numbers().zoom_kept = f32::from_bits(number() as u32);
        }
    }

    /// `UpdateCL`
    unsafe fn frame(self, deed: Deed) {
        self.me().usual(deed);
        self.show_addons_in_view();
        self.lights_and_flames();
        let (state, owner) = (self.state(), self.owner());
        let rests = state.next_state == state.state && owner.is_some() && owner == things::owner() && !self.numbers().zoom.on;
        if rests && self.hands().seen().items[1].is_null() {
            self.hand().gets_bored(self.ammo().head.loaded != 0 || !self.is(kind::RPG7));
        }
        if owner.is_some() && owner == things::owner() {
            self.scroll_power_counts();
        }
        self.sees_in_the_dark();
        self.update_vision(self.gun().vision);
        let dt = (*data()).time.delta;
        if self.is(kind::MAGAZINED) {
            self.does().frame(dt);
            self.move_sounds();
            // Rounds that are added, removed or changed outside of a reload get their rockets here.
            if self.is(kind::SSRS) && self.rockets().is_due(self.ammo()) {
                self.sync_rockets();
            }
        }
        if self.is(kind::BINOCULARS) && self.owner().is_some() && self.numbers().zoom.on && !self.is_turning() {
            self.update_vision(self.gun().far_vision);
        }
        if self.is(kind::KNIFE) {
            self.move_sounds();
        }
    }

    /// Those that its record in the game says, as the thing that it is
    unsafe fn item_takes_upgrades(self, deed: Deed) {
        let record = self.me().record(deed);
        Item::take_upgrades(self.item(), record.of::<ALifeInventoryItemFields>().upgrades.all());
    }

    unsafe fn before_let_go(self, deed: Deed) {
        self.kicks_no_more();
        self.me().usual(deed);
        self.does().release();
        self.state().set_pending(false);
        self.switch_to(state::HIDDEN);
        self.gun().head.is_strapped = false;
        self.numbers().zoom.on = false;
        self.follow_hands();
        if self.player().is_some() {
            self.set_lowered(false);
        }
        if self.is(kind::LAUNCHER) && self.states().launcher {
            self.held().set_state(state::IDLE);
        }
    }

    unsafe fn looks(self, deed: Deed) {
        self.me().usual(deed);
        let now = &mut *deed.answer::<Holding>();
        let (states, ammo) = (self.states(), self.ammo());
        (now.kind, now.rounds, now.aims, now.jammed) = (holds::WEAPON, ammo.head.loaded, self.numbers().zoom.on, states.jammed);
        now.sways = psDeviceFlags2.get() & flags::rsAimSway != 0;
        now.blends = super::hands_game::has_layers();
        now.was_empty = states.was_empty;
        now.clears_jam = &mut states.only_unjams;
        now.steady = self.is(kind::KNIFE | kind::BINOCULARS);
        if self.is(kind::MAGAZINED) {
            now.kind = if self.is(kind::RPG7) { holds::ROCKET } else { holds::MAGAZINED };
            now.scope = self.gun().scope;
        }
        if self.is(kind::LAUNCHER) {
            (now.has_launcher, now.uses_launcher) = (self.has(super::addons::LAUNCHER), states.launcher);
        }
        if self.is(kind::DOUBLE_BARREL) {
            self.looks_double(now);
        }
    }

    unsafe fn read_again(self, deed: Deed) {
        self.me().usual(deed);
        self.gun().head.is_strapped = false;
        let status = self.numbers().scope_status;
        let scope = if status == ATTACHABLE && self.addons().scope_count() != 0 { self.scope_item() } else { None };
        let config = self.config();
        let scope = scope.as_deref().map(|scope| Section::new(&config, scope));
        let n = self.numbers();
        let thing = &(*self.item()).thing;
        (n.sight_range, n.sight_fov) = (thing.sight_range, thing.sight_fov);
        n.read_places(&Section::new(&config, deed.text()), scope.as_ref());
    }
}

const ROOM: &str = "a weapon fits into its packet";

/// The bits of a gun, [`states::kind`]. None while it is being made
pub(crate) unsafe fn kind_of(object: Object) -> u32 {
    object.whole::<Gun>().map_or(0, |gun| (*(*gun).parts.states).kind)
}

impl Whole for Gun {
    const IS: u32 = 0;
    const WANTS: u32 = What::Reads.bit()
        | What::ReadsAgain.bit()
        | What::BeginsAgain.bit()
        | What::AfterTaken.bit()
        | What::Forgets.bit()
        | holdable::WANTS;

    unsafe fn new(me: Me) -> Gun {
        let held = Held::new(me, ());
        held.stay_in(state::HIDDEN);
        (*held.state).set_pending(false);
        const FAR: u32 = u32::MAX;
        let nowhere = (Vec3::ZERO, Vec3::ZERO);
        let points = Points {
            particles: Matrix::IDENTITY,
            muzzle: Vec3::ZERO,
            muzzle_2: Vec3::ZERO,
            dir: Vec3::ZERO,
            shells: Vec3::ZERO,
            silencer: Vec3::ZERO,
        };
        Gun {
            head: Head {
                heat: 0.0,
                counter: 0.0,
                text_frame: 0,
                pellets: 1,
                working: false,
                is_strapped: false,
                own_offset: false,
                remembers_night: false,
            },
            me,
            held,
            parts: Parts::new(),
            kinds: [Vec::new(), Vec::new()],
            flash: Flash::new(),
            launcher: None,
            knife: None,
            names: Names::default(),
            belt: Vec::new(),
            belt_hidden: 0,
            shot_sound: CString::default(),
            modes: Vec::new(),
            carried: 0,
            cartridge_spread: 1.0,
            points,
            points_frame: FAR,
            placed_in: FAR,
            sound_frame: 0,
            start: nowhere,
            aim: nowhere,
            shot_from: Vec3::ZERO,
            throw_speed: None,
            window: Face::NONE,
            scope_texture: CString::default(),
            vision: Face::NONE,
            night: false,
            scope: core::ptr::null_mut(),
            far_vision: Face::NONE,
            has_far_vision: false,
            is_coming: false,
        }
    }

    unsafe fn held(it: *mut Gun) -> Option<Held> {
        Some((*it).held)
    }

    unsafe fn does(it: *mut Gun, deed: Deed) -> bool {
        let it = Arm(it);
        let me = it.me();
        match deed.what {
            What::Reads => it.read(deed),
            What::ReadsAgain => it.read_again(deed),
            What::BeginsAgain => {
                it.gun().flash.flame_goes(super::flash::MUZZLE);
                me.usual(deed);
            }
            What::Comes => return it.comes(deed),
            What::Goes => {
                me.usual(deed);
                it.goes_out();
                it.ammo().rounds.clear();
                sights::drop_window(&mut it.gun().far_vision);
            }
            What::Event => it.event(deed),
            What::Tells => it.tells(deed),
            What::Save => it.save(deed),
            What::Load => it.load(deed),
            What::Frame => it.frame(deed),
            What::Think => {
                me.usual(deed);
                let heat = &mut it.gun().head.heat;
                *heat = (*heat - deed.which as f32 / 1000.0 * crate::graphics::settings::sil_glow_cool_temp_rate.get()).max(0.0);
            }
            What::Drawn => {
                // The hands are not drawn behind a scope that fills the screen.
                it.state().set_shown(!it.looks_through_picture());
                me.usual(deed);
                it.show_light();
            }

            What::BeforeTaken => {
                me.usual(deed);
                it.zoom_out();
                it.ammo().head.next = NONE;
            }
            What::AfterTaken => {
                if it.is(kind::MAGAZINED) && it.states().has_modes {
                    it.states().queue = if it.player().is_some() { it.fire_mode() } else { -1 };
                }
                me.usual(deed);
                it.show_addons();
            }
            What::BeforeLetGo => it.before_let_go(deed),
            What::AfterLetGo => {
                it.is_not_kicked();
                me.usual(deed);
                it.gun().flash.drop_light();
                it.show_addons();
            }
            What::Raised => {
                it.show_addons();
                it.gun().head.text_frame = 0;
                it.switch_to(state::SHOWING);
                me.usual(deed);
            }
            // Nothing else of it knows others.
            What::Forgets => it.hand().forget(deed.with()),
            What::Key => return it.key(deed.which, *deed.answer::<u32>()),
            What::StateComes => it.enters(deed.which, *deed.answer::<u32>()),
            What::MotionEnds => {
                if !it.is(kind::KNIFE) || !it.knife_motion_ended(deed.which) {
                    it.does().motion_ended(deed.which);
                }
            }
            What::Looks => it.looks(deed),
            What::FollowsHands => it.follow_hands(),

            What::Weighs => {
                let weight = deed.answer::<f32>();
                *weight = it.weight(*weight);
            }
            What::Costs => {
                let price = deed.answer::<u32>();
                *price = it.price(*price);
            }
            What::Upgraded => return it.upgrade(deed),
            _ => return me.usual(deed),
        }
        true
    }
}

const _: () = assert!(SCOPE == 1 && size_of::<*const c_char>() == 8 && size_of::<Cartridge>() == 72);

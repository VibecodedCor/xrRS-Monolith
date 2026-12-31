//! The states of a weapon: raising, lowering, shooting, jams, reloading at once or one by one, aiming, and what the keys do.
//! From `Weapon.cpp`, `WeaponMagazined.cpp`, `WeaponMagazinedWGrenade.cpp`, the shotguns, `WeaponSSRS.cpp`, `WeaponRG6.cpp`,
//! `WeaponRPG7.cpp`, `WeaponSVD.cpp`, the pistols and `WeaponMagazineExtended.cpp`.
//!
//! [`States`] says one [`Deed`] after the other, and the game does it before the next one: fires a bullet, shows a rocket,
//! tells a script. Motions and sounds go through the [`Hand`]. A deed may end in a script that changes the same weapon or calls back into this code, so
//! nothing is borrowed or remembered over one.
//!
//! A state changes through a message that comes back later: [`Hand::switch_to`] sends it, and [`States::switched`] is what
//! happens when it is there.

use super::in_hands::InHands;
use super::gun::{Arm, Pouch};
use super::hand_calls::{At, Hand};
use super::magazine::{Ammo, Boxes, Loader, Supplies, NONE};
use super::motions::{self, Act, Noise};
use super::numbers::Numbers;
use crate::math::scalar::clamp;
use crate::weapon::{find_reload, next_ammo_type, next_fire_mode, next_shot, shell_step, After, Ended, RateOfFire, Reload, ShellReload, Stock};
use core::ffi::CStr;
use core::ptr;

/// `CHUDState::EHudStates` and `CWeapon::EWeaponStates`
pub mod state {
    pub const IDLE: u32 = 0;
    pub const SHOWING: u32 = 1;
    pub const HIDING: u32 = 2;
    pub const HIDDEN: u32 = 3;
    pub const FIRE: u32 = 5;
    pub const FIRE_2: u32 = 6;
    pub const RELOAD: u32 = 7;
    /// To the launcher or back
    pub const SWITCH: u32 = 9;
    pub const SWITCH_MODE: u32 = 10;
    pub const AIM_START: u32 = 11;
    pub const AIM_END: u32 = 12;
}
use state::*;

/// `EWeaponSubStates`: the steps of a reload one by one, and the one that only repairs a jam
pub const OPEN: u8 = 0;
pub const LOAD: u8 = 1;
pub const CLOSE: u8 = 2;
pub const UNJAM: u8 = 4;

/// What kind of weapon it is: `xr_rs_gear::WeaponKind`. None of them: a knife, which has only the states of its own.
pub mod kind {
    pub const MAGAZINED: u32 = 1;
    /// May have a launcher under the barrel
    pub const LAUNCHER: u32 = 2;
    pub const SHOTGUN: u32 = 4;
    pub const AUTO_SHOTGUN: u32 = 8;
    /// A launcher whose magazine holds rockets
    pub const SSRS: u32 = 16;
    pub const RG6: u32 = 32;
    pub const RPG7: u32 = 64;
    /// Shoots once for each pull of the trigger
    pub const PISTOL: u32 = 128;
    pub const SVD: u32 = 256;
    pub const AUTO_PISTOL: u32 = 512;
    /// Each pull of the trigger is a shot, even if it was not let go.
    pub const FIRES_WHILE_WORKING: u32 = 1024;
    pub const DOUBLE_BARREL: u32 = 2048;
    pub const KNIFE: u32 = 4096;
    pub const BINOCULARS: u32 = 8192;
}

/// The motion that repairs a jam and loads nothing
const UNJAMS: &CStr = c"anm_reload_misfire";

/// The keys of a weapon, `xr_rs_gear::WeaponKey`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Other,
    Fire,
    NextAmmo,
    Zoom,
    Closer,
    Wider,
    ZoomType,
    Lower,
    Launcher,
    Reload,
    ModeBefore,
    ModeAfter,
}

impl Key {
    pub fn from(n: u32) -> Key {
        use Key::*;
        [Other, Fire, NextAmmo, Zoom, Closer, Wider, ZoomType, Lower, Launcher, Reload, ModeBefore, ModeAfter].get(n as usize).copied().unwrap_or(Other)
    }
}

/// `CMD_START`: the key goes down
pub const KEY_DOWN: i32 = 1;

/// What the game does or answers: [`Arm::perform`], where the numbers that go with each are explained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    // The state that all things in the hands have
    HudSwitched,
    HudMotionEnded,
    BaseKey,
    // The owner and the options of the player
    IsActor,
    IsLowered,
    SetLowered,
    IsActive,
    OwnerHears,
    IsStalker,
    FireKeyHeld,
    PressFire,
    // Aiming
    ZoomIn,
    ZoomOut,
    ZoomBy,
    Sights,
    Focus,
    NoFocus,
    ScopeEffects,
    HandsMove,
    NoLens,
    TellZoom,
    Sway,
    TellSights,
    SightsWindow,
    // Keys that do something else
    Lower,
    HasItem,
    // Shooting
    StopSprint,
    StopShotEffector,
    StopFlame,
    MotionHolds,
    MayFire,
    Aim,
    AimAgain,
    KeepsFiring,
    KeepStart,
    RocketReady,
    LaunchRocket,
    Shot,
    Bullet,
    TellJammed,
    ShowJammed,
    EmptyClick,
    TellEmpty,
    TellNoAmmo,
    UpdateSounds,
    Jams,
    // Rockets
    Rockets,
    SpawnRockets,
    SyncRockets,
    ShowRocket,
    LaunchGrenade,
    // What is seen and heard
    ShowBullets,
    ShowBelt,
    TellReload,
    ReloadDof,
    Hidden,
    // Fire modes and the launcher under the barrel
    HasLauncher,
    SwapAmmo,
    LauncherFlame,
    Unload,
    // Addons
    ScopeWindow,
    Silenced,
    ReadLauncher,
    ShowAddons,
    HandsScope,
    AlreadyOff,
}

/// Options of the player, and where the game is: [`Arm::may`]
pub mod option {
    pub const IS_SERVER: u32 = 1;
    pub const IS_CLIENT: u32 = 2;
    /// A reload that is broken off finishes the cartridge in hand.
    pub const FINISHES_SHELLS: u32 = 4;
    pub const RELOADS_ALONE: u32 = 8;
    pub const ZOOM_TOGGLES: u32 = 16;
    /// The motion of a shot
    pub const ZOOM_INTERRUPTS: u32 = 32;
    pub const LAUNCHER_HAS_KEY: u32 = 64;
    /// The player moves the hands about with a tool.
    pub const ADJUSTS_HANDS: u32 = 128;
    /// The sights are the same after the launcher as before.
    pub const REMEMBERS_AIM: u32 = 256;
}

/// `xr_rs_gear::StatesHead`: what C++ reads and writes directly. The flags are 0 or 1 there, too.
#[repr(C)]
#[derive(Default)]
pub struct Head {
    pub kind: u32,
    /// Since the trigger was pulled
    pub shots: i32,
    /// The most there may be, below 0 for no limit
    pub queue: i32,
    pub mode: i32,
    pub step: u8,
    /// Reloads one by one
    pub one_by_one: bool,
    /// The first one into an empty weapon closes it, and the rest comes after that.
    pub closes_after_first: bool,
    pub jammed: bool,
    pub only_unjams: bool,
    /// The cartridges go in when the motion is over, or at a mark in it.
    pub needs_reload: bool,
    pub shoots_after_reload: bool,
    /// Which way the next fire mode is
    pub mode_after: bool,
    pub stopped_after_queue: bool,
    /// The trigger was pulled only for a moment, but one shot must come.
    pub owes_shot: bool,
    pub has_sounds: bool,
    /// When the reload began
    pub was_empty: bool,
    pub cancelled: bool,
    pub marked: bool,
    /// The launcher is in use.
    pub launcher: bool,
    pub has_modes: bool,
}

/// Where everything of a weapon is that this works on
#[derive(Clone, Copy)]
pub struct Works {
    pub head: *mut Head,
    pub hands: *mut InHands,
    pub numbers: *mut Numbers,
    pub ammo: *mut Ammo,
    /// The time to the next shot
    pub counter: *mut f32,
    /// The trigger is pulled.
    pub working: *mut bool,
    /// The frame in which the text about the weapon was made
    pub text_frame: *mut u32,
    /// How many shots each fire mode has. None without any
    pub modes: *const Vec<i8>,
}

/// Names that a mark in a motion has, `xr_rs_gear::MarkNames`
pub mod mark {
    /// The one that the weapon waits for, or it waits for any
    pub const WANTED: u32 = 1;
    pub const CLEAR_JAM: u32 = 2;
    pub const RELOAD: u32 = 4;
    pub const BELT: u32 = 8;
    /// Not a name: only marks with the right one count.
    pub const STRICT: u32 = 16;
    /// Nor this: the weapon has a belt whose bullets are hidden.
    pub const HAS_BELT: u32 = 32;
}

/// Works on a weapon that scripts may change at every deed.
pub struct States {
    on: Works,
    hand: Hand,
    pub(super) game: Arm,
}

impl States {
    /// # Safety
    /// All must stay where they are until this is gone, and nobody else may hold references to them.
    pub unsafe fn new(game: Arm) -> States {
        States { on: game.works(), hand: game.hand(), game }
    }

    /// Never to be kept over a deed
    pub(super) fn head(&mut self) -> &mut Head {
        // SAFETY: see `new`. The borrow of `self` ends before anything is done.
        unsafe { &mut *self.on.head }
    }

    /// The same
    pub(super) fn ammo(&mut self) -> &mut Ammo {
        // SAFETY: as above
        unsafe { &mut *self.on.ammo }
    }

    /// The same
    fn hands(&mut self) -> &mut InHands {
        // SAFETY: as above
        unsafe { &mut *self.on.hands }
    }

    /// The same
    pub(super) fn numbers(&mut self) -> &mut Numbers {
        // SAFETY: as above
        unsafe { &mut *self.on.numbers }
    }

    /// The same
    fn modes(&self) -> &[i8] {
        // SAFETY: as above
        unsafe { &*self.on.modes }
    }

    pub(super) fn may(&self, option: u32) -> bool {
        self.game.may(option)
    }

    /// The text about the weapon is made again.
    pub(super) fn changed(&mut self) {
        // SAFETY: as above
        unsafe { *self.on.text_frame = 0 };
    }

    fn loaded(&mut self) -> i32 {
        self.ammo().head.loaded
    }

    fn counter(&mut self) -> &mut f32 {
        // SAFETY: as above
        unsafe { &mut *self.on.counter }
    }

    fn working(&mut self) -> &mut bool {
        // SAFETY: as above
        unsafe { &mut *self.on.working }
    }

    /// With the ammunition
    fn loader<R>(&mut self, work: impl FnOnce(&mut Loader<Pouch>) -> R) -> R {
        // SAFETY: see `new`; `self` is borrowed for as long as the loader is there.
        work(&mut unsafe { Loader::new(self.on.ammo, &mut self.game.pouch()) })
    }

    pub(super) fn is(&mut self, kind: u32) -> bool {
        self.head().kind & kind != 0
    }

    pub(super) fn act(&mut self, deed: Deed) {
        self.game.perform(deed, 0, 0);
    }

    pub(super) fn act_with(&mut self, deed: Deed, a: impl Into<i32>) {
        self.game.perform(deed, a.into(), 0);
    }

    pub(super) fn ask(&mut self, question: Deed) -> bool {
        self.game.perform(question, 0, 0) != 0
    }

    pub(super) fn state(&mut self) -> u32 {
        self.hands().state
    }

    fn pending(&mut self, pending: bool) {
        self.hands().set_pending(pending);
    }

    fn is_pending(&mut self) -> bool {
        self.hands().is_pending()
    }

    pub(super) fn wants(&mut self, state: u32) {
        self.hand.switch_to(state);
    }

    /// If there is a motion for it
    pub(super) fn play(&mut self, act: Act) {
        motions::play(self.hand, act);
    }

    fn noise(&mut self, noise: Noise) {
        motions::sounds(self.hand, noise);
    }

    /// The player's weapon is no longer lowered. False if it was not.
    fn raises(&mut self) -> bool {
        let lowered = self.ask(Deed::IsLowered);
        if lowered {
            self.act_with(Deed::SetLowered, false);
        }
        lowered
    }

    // ---- the trigger ----

    /// `FireStart`
    pub fn pull(&mut self) {
        if !self.is(kind::RG6) {
            return self.pull_magazined();
        }
        if self.state() == IDLE && self.ask(Deed::Rockets) && self.loaded() != 0 {
            self.pull_magazined();
            self.act(Deed::LaunchGrenade);
        }
    }

    fn starts(&mut self) {
        self.act(Deed::StopSprint);
        *self.working() = true;
    }

    fn pull_magazined(&mut self) {
        if !self.is(kind::MAGAZINED) {
            return self.starts();
        }
        let state = self.state();
        if self.head().jammed {
            self.act(Deed::ShowJammed);
            self.act(Deed::EmptyClick);
        } else if self.loaded() == 0 {
            if state != RELOAD {
                self.empty();
            }
        } else if state != RELOAD && state != SHOWING && state != HIDING && (!*self.working() || self.is(kind::FIRES_WHILE_WORKING)) {
            self.starts();
            if self.loaded() == 0 {
                self.empty();
            } else {
                self.wants(FIRE);
            }
        }
    }

    /// `FireEnd`
    pub fn release(&mut self) {
        if self.is(kind::PISTOL) {
            if *self.counter() <= 0.0 {
                self.pending(false);
                self.release_magazined();
            }
        } else {
            self.release_magazined();
        }
    }

    fn release_magazined(&mut self) {
        self.stops();
        if !self.is(kind::MAGAZINED) || (self.is(kind::LAUNCHER) && self.head().launcher) || !self.may(option::RELOADS_ALONE) {
            return;
        }
        if self.loaded() == 0 && self.game.pouch().has_inventory() && self.ask(Deed::IsActor) && self.state() != RELOAD {
            self.reload();
        }
    }

    /// `CWeapon::FireEnd`: what all weapons do
    fn stops(&mut self) {
        *self.working() = false;
        self.act(Deed::StopShotEffector);
    }

    /// `StopShooting`
    pub fn stop_shooting(&mut self) {
        self.act(Deed::StopFlame);
        if !self.ask(Deed::MotionHolds) {
            self.wants(IDLE);
        }
        self.release();
    }

    /// `OnMagazineEmpty`
    fn empty(&mut self) {
        if !self.is(kind::LAUNCHER) {
            self.act(Deed::TellEmpty);
        }
        if self.state() == IDLE {
            self.act(Deed::EmptyClick);
        }
    }

    // ---- a frame ----

    /// `UpdateCL`
    pub fn frame(&mut self, dt: f32) {
        let state = self.state();
        if self.hands().next_state != state {
            return;
        }
        match state {
            SHOWING | HIDING | RELOAD | IDLE => {
                let c = self.counter();
                *c = clamp(*c - dt, 0.0, f32::MAX);
            }
            FIRE if !(self.is(kind::LAUNCHER) && self.head().launcher) => self.shoots(dt),
            _ => {}
        }
    }

    /// `state_Fire`
    fn shoots(&mut self, dt: f32) {
        if self.loaded() > 0 && !self.shoots_loaded() {
            return;
        }
        if *self.counter() < 0.0 {
            if self.loaded() == 0 {
                self.empty();
            }
            self.stop_shooting();
        } else {
            *self.counter() -= dt;
        }
    }

    /// False if the frame is over with that
    fn shoots_loaded(&mut self) -> bool {
        match self.game.perform(Deed::Aim, 0, 0) {
            0 => return false,
            1 => {
                self.stop_shooting();
                return false;
            }
            _ => {}
        }
        if !self.ask(Deed::KeepsFiring) {
            self.stop_shooting();
        }
        if self.head().shots == 0 {
            self.act(Deed::KeepStart);
        }
        let ssrs = self.is(kind::SSRS);
        let mut time = self.shot_time();
        loop {
            let mut rocket = false;
            if ssrs {
                if self.ammo().rounds.is_empty() {
                    break;
                }
                match self.game.perform(Deed::RocketReady, 0, 0) {
                    0 => {}
                    1 => rocket = true,
                    _ => break,
                }
            }
            if !self.next_shot(time) {
                break;
            }
            if ssrs {
                self.act(Deed::AimAgain);
            }
            if rocket {
                self.act(Deed::LaunchRocket);
            }
            self.may_jam();
            self.act(Deed::Shot);
            // The first ones of some weapons all go the same way.
            let steady = self.head().shots <= self.numbers().steady_shots;
            self.act_with(Deed::Bullet, steady);
            if self.head().jammed {
                self.act(Deed::TellJammed);
                self.stop_shooting();
                return false;
            }
            if !ssrs {
                time = self.shot_time(); // a script may have changed it
            }
        }
        if self.head().shots == self.head().queue {
            self.head().stopped_after_queue = true;
        }
        self.act(Deed::UpdateSounds);
        true
    }

    /// A launcher with a magazine is slower in the hands of a stalker.
    fn shot_time(&mut self) -> f32 {
        let slower = self.numbers().npc_rate;
        if self.is(kind::SSRS) && slower > 0.0 && self.ask(Deed::IsStalker) {
            60.0 / slower
        } else {
            self.numbers().shot_time
        }
    }

    fn next_shot(&mut self, one_shot_time: f32) -> bool {
        let n = self.numbers();
        let (mode_shot_time, cycles_down) = (n.mode_shot_time, n.cycles_down);
        let (counter, working, loaded) = (*self.counter(), *self.working(), !self.ammo().rounds.is_empty());
        let modes = self.modes().to_vec();
        let h = self.head();
        let mut rate = RateOfFire {
            counter,
            one_shot_time,
            mode_shot_time,
            shots: h.shots,
            queue: h.queue,
            mode: shots_of(h, &modes),
            loaded,
            working,
            owes_shot: h.owes_shot,
            cycles_down,
        };
        if !next_shot(&mut rate, &modes) {
            return false;
        }
        *self.counter() = rate.counter;
        let h = self.head();
        h.owes_shot = rate.owes_shot;
        h.shots = rate.shots;
        true
    }

    /// `CheckForMisfire`
    fn may_jam(&mut self) {
        if self.may(option::IS_CLIENT) {
            return;
        }
        if self.ask(Deed::Jams) {
            self.stop_shooting();
            self.head().jammed = true;
        }
    }

    // ---- reloading ----

    fn has_shells(&mut self) -> bool {
        self.head().one_by_one && self.is(kind::SHOTGUN | kind::AUTO_SHOTGUN | kind::SSRS)
    }

    /// `Reload`
    pub fn reload(&mut self) {
        if !self.is(kind::MAGAZINED) {
            return self.act(Deed::ZoomOut);
        }
        if !self.has_shells() {
            self.act(Deed::ZoomOut);
            self.try_reload();
            return;
        }
        let ssrs = self.is(kind::SSRS);
        if (!ssrs && self.unjams()) || self.is_full() || !self.loader(|l| l.has(1)) {
            return;
        }
        self.act(Deed::ZoomOut);
        if ssrs {
            self.head().needs_reload = false;
        }
        if self.is(kind::SHOTGUN) {
            self.head().cancelled = false;
        }
        self.head().step = OPEN;
        self.wants(RELOAD);
    }

    fn is_full(&mut self) -> bool {
        let a = self.ammo();
        a.rounds.len() as u32 == a.head.size as u32
    }

    /// `TryStartShotgunUnjam`: some shotguns have a motion for that.
    fn unjams(&mut self) -> bool {
        let unjams = self.head().jammed && self.hand.has_motion(UNJAMS);
        if unjams {
            self.act(Deed::ZoomOut);
            self.head().step = UNJAM;
            self.wants(RELOAD);
        }
        unjams
    }

    /// `TryReload`
    fn try_reload(&mut self) {
        if self.game.pouch().has_inventory() {
            self.act_with(Deed::TellNoAmmo, true);
            let unlimited = self.game.pouch().unlimited();
            let jammed = self.head().jammed;
            let h = &self.ammo().head;
            let mut r = Reload { kind: h.kind.into(), next: h.next.into(), loaded: h.loaded, jammed, unlimited };
            let mut boxes = Boxes { supplies: &mut self.game.pouch(), found: ptr::null_mut() };
            let something = find_reload(&mut boxes, &mut r);
            let found = boxes.found;
            let h = &mut self.ammo().head;
            (h.kind, h.next, h.found) = (r.kind as u8, r.next as u8, found);
            if something {
                self.pending(true);
                return self.wants(RELOAD);
            }
        }
        if self.state() != IDLE {
            self.wants(IDLE);
        }
    }

    /// `ReloadMagazine`
    pub fn load(&mut self) {
        self.head().needs_reload = false;
        self.changed();
        let mut only_unjams = false;
        if self.head().jammed {
            let h = self.head();
            h.jammed = false;
            only_unjams = core::mem::take(&mut h.only_unjams);
        }
        let loaded = !only_unjams && self.loader(|l| l.reload());
        if self.is(kind::SSRS) {
            if loaded {
                self.act(Deed::SyncRockets);
            }
            return;
        }
        let one_rocket = self.is(kind::RPG7) || (self.is(kind::LAUNCHER) && self.head().launcher);
        if one_rocket && self.loaded() != 0 && !self.ask(Deed::Rockets) {
            self.act_with(Deed::SpawnRockets, 1);
        }
    }

    /// `AddCartridge` of weapons that take them one by one: how many did not fit
    pub fn add(&mut self, count: u8) -> u8 {
        self.head().jammed = false;
        let done = self.loader(|l| l.add(count));
        let left = done.unwrap_or(0);
        if self.is(kind::RG6) {
            self.act_with(Deed::SpawnRockets, count.wrapping_sub(left));
        } else if self.is(kind::SSRS) && done.is_some() {
            self.act(Deed::SyncRockets);
        }
        left
    }

    fn shells(&mut self) -> ShellReload {
        let (ssrs, automatic) = (self.is(kind::SSRS), self.is(kind::AUTO_SHOTGUN));
        let finishes = !ssrs && self.may(option::FINISHES_SHELLS);
        let h = self.head();
        ShellReload {
            step: h.step.into(),
            was_empty: h.was_empty,
            closes_after_first: !ssrs && h.closes_after_first,
            cancelled: !ssrs && h.cancelled,
            marked: automatic && h.marked,
            automatic,
            finishes,
        }
    }

    fn set_shells(&mut self, s: ShellReload) {
        let h = self.head();
        h.step = s.step as u8;
        (h.was_empty, h.cancelled, h.marked) = (s.was_empty, s.cancelled, s.marked);
    }

    /// The motion of a step is over.
    fn shell_ended(&mut self) {
        let mut s = self.shells();
        let ended = s.step_ended();
        let next = if ended == Ended::ClosesNow {
            After::Go
        } else {
            let nothing_loaded = ended == Ended::OneShell && self.add(1) != 0;
            s.next_step(nothing_loaded)
        };
        self.set_shells(s);
        match next {
            After::DoNothing => {}
            After::Go => self.wants(RELOAD),
            After::Idle => self.wants(IDLE),
        }
    }

    /// A step begins.
    fn shell_begins(&mut self) {
        let ends = self.is_full() || !self.loader(|l| l.has(1));
        let step = shell_step(self.head().step.into(), ends) as u8;
        let automatic = self.is(kind::AUTO_SHOTGUN);
        match step {
            OPEN => {
                self.head().was_empty = self.ammo().rounds.is_empty();
                self.hand.sound(c"sndOpen", At::Barrel);
                if automatic {
                    self.head().cancelled = false;
                    if self.may(option::FINISHES_SHELLS) {
                        self.head().marked = false;
                    }
                }
                self.play(Act::Opens);
                self.pending(true);
            }
            LOAD => {
                self.act_with(Deed::TellNoAmmo, false);
                self.hand.sound(c"sndAddCartridge", At::Barrel);
                self.play(Act::AddsShell);
                self.pending(true);
            }
            CLOSE => {
                self.pending(false);
                self.noise(Noise::Close);
                if automatic {
                    self.head().cancelled = false;
                }
                self.play(Act::Closes);
            }
            _ => {}
        }
        if ends {
            self.head().step = CLOSE;
        }
    }

    // ---- the message about a state is there ----

    /// `OnStateSwitch`
    pub fn switched(&mut self, new: u32, old: u32) {
        if !self.is(kind::MAGAZINED) {
            return self.switched_all(new, old);
        }
        if self.is(kind::LAUNCHER) && new == SWITCH && !self.switch_launcher(false) {
            return self.wants(IDLE);
        }
        if new == RELOAD && self.has_shells() && (self.is(kind::SSRS) || self.head().step != UNJAM) {
            self.switched_all(new, old);
            self.shell_begins();
        } else {
            self.switched_magazined(new, old);
        }
        if self.is(kind::LAUNCHER) {
            let shows = self.loaded() != 0 || new == RELOAD;
            self.act_with(Deed::ShowRocket, shows);
        } else if self.is(kind::RPG7) {
            self.act(Deed::ShowRocket);
        }
    }

    /// What all weapons do
    fn switched_all(&mut self, new: u32, old: u32) {
        self.game.perform(Deed::HudSwitched, new as i32, old as i32);
        self.changed();
        if new != old && (new == RELOAD || old == RELOAD) {
            self.act_with(Deed::TellReload, new == RELOAD);
        }
        if self.state() == RELOAD {
            let empty = self.loaded() == 0;
            self.act_with(Deed::ReloadDof, empty);
        }
        if self.state() != IDLE && self.ask(Deed::IsActor) && self.ask(Deed::IsActive) {
            self.act_with(Deed::SetLowered, false);
        }
    }

    fn switched_magazined(&mut self, new: u32, old: u32) {
        if new != RELOAD && self.head().step == UNJAM {
            self.head().step = OPEN;
        }
        self.act(Deed::ShowBullets);
        self.switched_all(new, old);
        match new {
            IDLE => self.idles(),
            FIRE => self.fires(),
            AIM_START => self.play(Act::AimBegins),
            AIM_END => self.play(Act::AimEnds),
            RELOAD => {
                self.hears();
                self.reloads();
            }
            SHOWING => {
                self.hears();
                self.hand.take();
                if self.head().has_sounds {
                    self.noise(Noise::Show);
                }
                self.pending(true);
                if !self.is(kind::DOUBLE_BARREL) && !(self.is(kind::LAUNCHER) && self.head().launcher && self.ask(Deed::HasLauncher)) {
                    self.act(Deed::ShowBullets);
                }
                self.play(Act::Show);
            }
            HIDING => {
                self.hears();
                if old != HIDING {
                    self.act(Deed::ZoomOut);
                    self.stops();
                    if self.head().has_sounds {
                        self.noise(Noise::Hide);
                    }
                    self.play(Act::Hide);
                    self.pending(true);
                }
            }
            HIDDEN => {
                self.stops();
                self.act(Deed::Hidden);
            }
            _ => {}
        }
    }

    /// Not all owners are heard while they raise, lower and reload.
    fn hears(&mut self) {
        let hears = self.game.perform(Deed::OwnerHears, 0, 0);
        if hears >= 0 {
            self.head().has_sounds = hears != 0;
        }
    }

    fn idles(&mut self) {
        self.head().shots = 0;
        self.pending(false);
        self.play(Act::Idle);
        if core::mem::take(&mut self.head().shoots_after_reload) {
            self.act(Deed::PressFire);
        }
    }

    fn fires(&mut self) {
        let simple = self.is(kind::PISTOL | kind::AUTO_PISTOL);
        if !simple && !self.ask(Deed::MayFire) {
            return;
        }
        let rpg7 = self.is(kind::RPG7);
        let h = self.head();
        h.owes_shot = true;
        h.shots = 0;
        if !rpg7 {
            h.stopped_after_queue = false;
        }
        if self.is(kind::PISTOL) {
            *self.working() = false;
        }
        if self.is(kind::SVD) {
            self.pending(true);
        }
        if rpg7 && self.state() == FIRE && self.ask(Deed::Rockets) {
            self.act(Deed::LaunchGrenade);
        }
        if !simple && self.may(option::IS_CLIENT) && !*self.working() {
            self.pull();
        }
    }

    fn reload_sound(&mut self) {
        if self.head().has_sounds || self.is(kind::DOUBLE_BARREL) {
            self.noise(Noise::Reload);
        }
    }

    fn reloads(&mut self) {
        if self.is(kind::LAUNCHER) && self.head().launcher {
            self.head().needs_reload = true;
            self.hand.sound(c"sndReloadG", At::Launcher);
            self.hand.play(c"anm_reload_g");
            return self.pending(true);
        }
        self.stops();
        if self.head().step == UNJAM {
            self.head().needs_reload = false;
            self.pending(true);
            self.reload_sound();
            return self.hand.play_so(UNJAMS, RELOAD, 1.0, true, false);
        }
        self.head().needs_reload = true;
        self.reload_sound();
        self.play(Act::Reload);
        self.pending(true);
    }

    // ---- motions ----

    /// `OnAnimationEnd`
    pub fn motion_ended(&mut self, state: u32) {
        if self.is(kind::MAGAZINED) {
            if state == RELOAD && self.has_shells() && (self.is(kind::SSRS) || self.head().step != UNJAM) {
                return self.shell_ended();
            }
            if self.is(kind::LAUNCHER) {
                if state == SWITCH {
                    self.pending(false);
                    self.wants(IDLE);
                } else if state == FIRE && self.head().launcher {
                    self.reload();
                }
            }
            if state == FIRE && self.is(kind::SVD) {
                self.pending(false);
            }
            self.motion_ended_magazined(state);
        }
        self.act_with(Deed::HudMotionEnded, state as i32);
    }

    fn motion_ended_magazined(&mut self, state: u32) {
        match state {
            RELOAD if self.head().step == UNJAM => {
                self.head().jammed = false;
                self.head().step = OPEN;
                self.wants(IDLE);
            }
            RELOAD => {
                if self.head().needs_reload {
                    self.load();
                }
                if self.ask(Deed::FireKeyHeld) {
                    self.head().shoots_after_reload = true;
                }
                self.wants(IDLE);
            }
            HIDING => self.wants(HIDDEN),
            IDLE => self.idles(),
            FIRE => {
                if !*self.working() || self.loaded() == 0 {
                    self.wants(IDLE);
                }
            }
            SHOWING | AIM_START | AIM_END => self.wants(IDLE),
            SWITCH_MODE => {
                self.next_mode();
                self.wants(IDLE);
            }
            _ => {}
        }
    }

    /// `OnMotionMark`: `names` are those of [`mark`].
    pub fn marked(&mut self, state: u32, names: u32) {
        if state == RELOAD {
            self.marked_reload(names);
        }
        if !self.is(kind::AUTO_SHOTGUN) {
            return;
        }
        if state == IDLE {
            let h = self.head();
            h.jammed = false;
            h.only_unjams = false;
            h.step = CLOSE; // or a mark in the motion of a jam would load again
        } else if state == RELOAD && matches!(self.head().step, OPEN | LOAD) && names & mark::WANTED != 0 {
            self.add(1);
            self.head().step = OPEN;
            self.head().marked = true;
        }
    }

    fn marked_reload(&mut self, names: u32) {
        let has = |name: u32| names & name != 0;
        let is = |name: u32| !has(mark::STRICT) || has(name);
        if self.head().step == UNJAM {
            if has(mark::CLEAR_JAM) {
                self.head().jammed = false;
            }
        } else if !has(mark::WANTED) {
        } else if self.head().only_unjams && is(mark::CLEAR_JAM) {
            let h = self.head();
            h.jammed = false;
            h.only_unjams = false;
            h.needs_reload = false; // or a mark in the motion of a jam would load again
        } else {
            let only_belt = has(mark::HAS_BELT) && has(mark::BELT);
            if !only_belt && self.head().needs_reload && is(mark::RELOAD) {
                self.load();
            }
            self.act(Deed::ShowBelt);
        }
    }

    // ---- keys ----

    /// `Action`: true if nobody else should get the key. `code` and `flags` are what the game calls it.
    pub fn key(&mut self, key: Key, down: bool, code: i32, flags: i32) -> bool {
        if self.is(kind::LAUNCHER) && self.head().launcher && key == Key::Fire {
            return self.launcher_key(down);
        }
        if !self.is(kind::SHOTGUN | kind::AUTO_SHOTGUN | kind::SSRS) {
            return self.key_magazined(key, down, code, flags);
        }
        let automatic = self.is(kind::AUTO_SHOTGUN);
        let fire = down && key == Key::Fire;
        let mut s = self.shells();
        if s.finishes && self.has_shells() && self.state() == RELOAD {
            let done = s.key(down && key == Key::Reload, fire);
            self.set_shells(s);
            return done || (automatic && fire && *self.counter() > 0.0) || self.key_magazined(key, down, code, flags);
        }
        if automatic && fire {
            if self.state() == RELOAD {
                self.head().cancelled = true;
            }
            if *self.counter() > 0.0 {
                return true;
            }
        }
        if self.key_magazined(key, down, code, flags) {
            return true;
        }
        let reloading = self.has_shells() && self.state() == RELOAD;
        if !self.shells().stops(reloading, fire) {
            return false;
        }
        self.add(1);
        self.head().step = CLOSE;
        if automatic && self.head().closes_after_first {
            self.wants(RELOAD);
        }
        true
    }

    fn launcher_key(&mut self, down: bool) -> bool {
        if self.is_pending() {
            return false;
        }
        if self.raises() && self.loaded() != 0 {
            return false;
        }
        if down {
            if self.loaded() != 0 {
                self.act(Deed::LaunchGrenade);
            } else {
                self.reload();
            }
            if self.state() == IDLE {
                self.act(Deed::EmptyClick);
            }
        }
        true
    }

    fn key_magazined(&mut self, key: Key, down: bool, code: i32, flags: i32) -> bool {
        if self.key_all(key, down, code, flags) {
            return true;
        }
        if !self.is(kind::MAGAZINED) || self.is_pending() {
            return false;
        }
        match key {
            Key::Reload => {
                if down {
                    self.raises();
                    if self.loaded() < self.ammo().head.size || self.head().jammed {
                        self.reload();
                    }
                }
                true
            }
            Key::ModeBefore | Key::ModeAfter if down => {
                self.head().mode_after = key == Key::ModeAfter;
                self.change_mode();
                true
            }
            _ => false,
        }
    }

    /// What all weapons do
    fn key_all(&mut self, key: Key, down: bool, code: i32, flags: i32) -> bool {
        if self.game.perform(Deed::BaseKey, code, flags) != 0 {
            return true;
        }
        match key {
            Key::Fire => {
                if self.is_pending() {
                    return false;
                }
                if !down {
                    self.release();
                } else if !self.raises() {
                    if self.head().jammed {
                        self.act(Deed::EmptyClick);
                        if !self.ask(Deed::MotionHolds) {
                            self.wants(IDLE);
                        }
                    }
                    self.pull();
                }
                true
            }
            // Only scripts change the ammunition.
            Key::NextAmmo => true,
            Key::Zoom => {
                if !self.numbers().zoom.can {
                    return false;
                }
                if self.numbers().zoom.on {
                    if down == self.may(option::ZOOM_TOGGLES) {
                        self.stop_zoom();
                    }
                } else if down && !self.is_pending() {
                    self.raises();
                    if self.state() != AIM_START && self.hand.has_motion(c"anm_idle_aim_start") {
                        self.wants(AIM_START);
                    } else if self.may(option::ZOOM_INTERRUPTS) && self.state() != IDLE {
                        self.wants(IDLE);
                    }
                    self.act(Deed::ZoomIn);
                }
                true
            }
            Key::Closer | Key::Wider => {
                let zooms = self.numbers().zoom.can && self.numbers().zoom.on && down;
                if zooms {
                    self.act_with(Deed::ZoomBy, key == Key::Closer);
                }
                zooms
            }
            Key::ZoomType => {
                if down && !self.is_pending() {
                    self.raises();
                    self.next_sights();
                }
                true
            }
            Key::Lower => {
                if down && !self.is_pending() {
                    self.act(Deed::Lower);
                }
                true
            }
            Key::Launcher => {
                if down && self.may(option::LAUNCHER_HAS_KEY) && !self.is_pending() {
                    self.raises();
                    self.launcher_wanted();
                }
                true
            }
            _ => false,
        }
    }

    /// `StopZoom`
    pub fn stop_zoom(&mut self) -> bool {
        if !self.numbers().zoom.on {
            return false;
        }
        if self.state() != AIM_END && self.hand.has_motion(c"anm_idle_aim_end") {
            self.wants(AIM_END);
        }
        self.act(Deed::ZoomOut);
        true
    }

    /// `SwitchAmmoType`: reloads with the next kind that the owner has.
    pub fn change_ammo(&mut self, down: bool) -> bool {
        if self.is_pending() || self.may(option::IS_CLIENT) || !down {
            return false;
        }
        let unlimited = self.game.pouch().unlimited();
        let now = self.ammo().head.kind;
        let types = self.game.pouch().types();
        let next = next_ammo_type(&mut Items { game: self.game, types }, now.into(), unlimited) as u8;
        if next != self.ammo().head.kind {
            self.ammo().head.next = next;
            if self.may(option::IS_SERVER) {
                self.reload();
            }
        }
        true
    }

    // ---- fire modes, and the launcher under the barrel ----

    /// `GetCurrentFireMode`: how many shots it has
    fn shots_of_mode(&mut self) -> i32 {
        // SAFETY: see `new`
        shots_of(unsafe { &*self.on.head }, self.modes())
    }

    /// `UpdateFireMode`
    fn next_mode(&mut self) {
        let modes = self.modes().len() as u32;
        let h = self.head();
        h.mode = next_fire_mode(h.mode, h.mode_after, modes);
        self.head().queue = self.shots_of_mode();
    }

    /// `PlayAnimFireModeSwitch`
    fn change_mode(&mut self) {
        let attached = self.is(kind::LAUNCHER) && self.ask(Deed::HasLauncher);
        if (attached && self.head().launcher) || !self.head().has_modes || self.modes().len() <= 1 || self.state() != IDLE {
            return;
        }
        let motion = motions::find_mode(self.hand, attached);
        if motion != 0 {
            self.pending(true);
            motions::play_mode(self.hand, motion);
        } else {
            self.next_mode();
        }
        if self.hand.has_sound(c"sndSwitchMode") {
            self.hand.sound(c"sndSwitchMode", At::Barrel);
        }
    }

    /// `SwitchMode`: false if it can not be now, unless it is forced.
    pub fn switch_launcher(&mut self, force: bool) -> bool {
        if !force && !(self.state() == IDLE && !self.is_pending()) {
            return false;
        }
        if !self.ask(Deed::HasLauncher) {
            return false;
        }
        self.pending(true);
        self.change_barrel();
        self.hand.sound(c"sndSwitch", At::Barrel);
        if !motions::play(self.hand, Act::Switch) {
            self.wants(SWITCH);
        }
        // Once more: scripts that hear of it may have asked for the ammunition
        self.changed();
        true
    }
}

/// How many shots the fire mode of now has
fn shots_of(h: &Head, modes: &[i8]) -> i32 {
    if h.has_modes && h.kind & kind::PISTOL == 0 {
        modes.get(h.mode as usize).copied().unwrap_or(1).into()
    } else {
        1
    }
}

/// What the owner has of each kind of ammunition, counted as things and not as cartridges
struct Items {
    game: Arm,
    types: u32,
}

impl Stock for Items {
    fn types(&self) -> u32 {
        self.types
    }
    fn count(&mut self, kind: u32) -> u32 {
        self.game.perform(Deed::HasItem, kind as i32, 0) as u32
    }
}

const _: () = assert!(size_of::<Head>() == 32 && NONE == u8::MAX);

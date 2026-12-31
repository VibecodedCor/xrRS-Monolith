//! The PDA (`CPda`), Rust as a whole ([`crate::whole`]): its window and the screen in the hands of the player, the battery, the thumb on the
//! stick, what keys do, and whom it notices. From `PDA.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::interface::hud_page::xr_rs_hud_blink;
use crate::interface::map_marks::xr_rs_map_marks_add_person;
use crate::items::hand_calls::Ways;
use crate::items::hud_item::Kind as Sort;
use crate::items::holdable;
use super::bag::BagKept;
use super::carried::{Text, WEARS};
use super::device;
use super::devices::{DeviceSway, Frames, Raised};
use super::hand_calls::{At, Hand};
use super::hand_models::{BoneCall, NO_BONE};
use super::holdable::{Held, PRESSED, RELEASED};
use super::in_hands::InHands;
use super::on_screen::Hands;
use crate::area;
use crate::engine_device::data;
use crate::entities::fields::ALifeItemPDAFields;
use crate::game_settings::flags::{AF_3D_PDA, AF_SIMPLE_PDA};
use crate::game_settings::psActorFlags;
use crate::gear::hands::{pda_after, state, Joystick, Screen, NONE};
use crate::graphics::animation::walk::Instance;
use crate::interface::map_marks::xr_rs_map_marks_remove_person;
use crate::interface::page::{Control, Kind};
use crate::interface::{game_windows, main_menu, pda_window};
use crate::math::{scalar, Matrix, Vec3};
use crate::mutants::settings::{if_there, needed};
use crate::object::{Kind as Part, Object};
use crate::player_hud::NO_PART;
use crate::scripts::ask;
use crate::senses::{Touch, Touching};
use crate::weather_config::Section;
use crate::whole::{Deed, Me, What, Whole};
use core::ffi::{c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use std::ffi::CString;

/// `NO_ACTIVE_SLOT` and `PDA_SLOT`
const NO_SLOT: u16 = 0;
pub const PDA_SLOT: u16 = 8;

/// `CPda::eDeferredEnableState`
const DEFAULT: u32 = 0;
/// As it is taken into sight again
const ENABLE: u32 = 2;
const ENABLE_ZOOMED: u32 = 3;

/// The part of `XrRsPda` that C++ uses, too
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pda {
    pub raised: Raised,
    /// How far it knows of others
    pub radius: f32,
    /// How bright the screen is with a low charge
    pub dim: f32,
    /// What a low charge is
    pub low_charge: f32,
    /// Seconds from taking it out or putting it away until the screen goes on or off
    pub on_delay: f32,
    pub off_delay: f32,
    /// When it does
    pub switches_at: f32,
    /// Of the thumb, by scripts
    pub thumb: [f32; 2],
    /// How far a wall pushes it back at the eyes
    pub near_wall: f32,
    /// By scripts
    pub interference: f32,
    pub brightness: f32,
    /// `eDeferredEnableState`: what to do with the window as soon as the head looks at it again
    pub later: u32,
    /// How many people are near
    pub contacts: u32,
    pub owner: u16,
    /// The bone of the stick under the thumb, `BI_NONE` before it is known
    pub stick: u16,
    pub is_off: bool,
    pub noticed_empty: bool,
    pub saves: bool,
    /// By scripts
    pub enabled: bool,
    /// The brightness is the one that a script has set.
    pub is_fixed: bool,
}

/// How it is held and what its window has of it
pub struct PdaKept {
    pub seen: Pda,
    frames: Frames,
    stick_frames: Frames,
}

/// `XrRsPdaTexts`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PdaTexts {
    /// What it plays
    pub function: Text,
    pub stick: Text,
}

/// Sound and motion as a state begins
struct PdaMove {
    sound: &'static CStr,
    motion: &'static CStr,
}

/// `EGameActions`
mod key {
    pub const FIRE: u32 = 30;
    pub const ZOOM: u32 = 31;
    pub const RELOAD: u32 = 34;
    pub const FUNC: u32 = 35;
    pub const QUIT: u32 = 45;
    pub const INVENTORY: u32 = 47;
    pub const JOBS: u32 = 51;
}

/// The PDA as a whole: [`Kind::Pda`](crate::whole::Kind)
pub struct Phone {
    me: Me,
    held: Held,
    kept: PdaKept,
    /// Whom it notices, monsters and the dead too
    near: Touching,
    /// What it plays: a function of a script, or nothing
    function: CString,
    /// The bone of the stick under the thumb
    stick: Option<CString>,
}

/// The one that the player had in hand last. [`in_hand`] looks whether it still is.
static LAST: AtomicPtr<Phone> = AtomicPtr::new(null_mut());

/// The one that the player has in hand now, for its window
pub fn in_hand() -> Option<HeldPda> {
    // SAFETY: it takes itself out of there when it goes.
    let it = LAST.load(Relaxed);
    (!it.is_null()).then(|| unsafe { HeldPda::of(it) }).filter(HeldPda::is_active)
}

/// The PDA for one call. All that the game is asked to do can come back here for the same one, so what it holds is only borrowed between
/// the calls.
#[derive(Clone, Copy)]
pub struct HeldPda {
    it: *mut Phone,
    me: Me,
    held: Held,
}

// The safety of all of these: the PDA is there until the call is over, and only the main thread works on it.
/// They look at it closely.
pub(crate) unsafe fn is_zoomed(object: Object) -> bool {
    object.whole::<Phone>().is_some_and(|it| HeldPda::of(it).pda().raised.zoomed)
}
/// Any PDA for others. None for all other things
pub fn of_thing(thing: Object) -> Option<HeldPda> {
    // SAFETY: it is there, and only the main thread works on it.
    thing.part(Part::Pda).map(|it| unsafe { HeldPda::of(it.as_ptr().cast()) })
}

impl HeldPda {
    /// To whom it belonged at first
    pub fn first_owner(&self) -> u16 {
        self.pda().owner
    }

    /// How many people it notices
    pub fn people(&self) -> u32 {
        self.pda().contacts
    }

    /// What it notices, monsters and the dead too
    pub fn near(&self) -> Vec<Object> {
        // SAFETY: as above
        unsafe { (*self.it).near.all() }.into_iter().filter_map(Object::new).collect()
    }

    unsafe fn of(it: *mut Phone) -> HeldPda {
        HeldPda { it, me: (*it).me, held: (*it).held }
    }

    fn hand(&self) -> Hand {
        self.held.hand
    }

    fn kept(&self) -> *mut PdaKept {
        // SAFETY: as above
        unsafe { &raw mut (*self.it).kept }
    }

    fn pda(&self) -> Pda {
        unsafe { (*self.kept()).seen }
    }

    fn change<R>(&self, change: impl FnOnce(&mut Pda) -> R) -> R {
        change(unsafe { &mut (*self.kept()).seen })
    }

    /// Its charge and the least that it works with. `None` if it needs none
    fn battery(&self) -> Option<(f32, f32)> {
        let thing = unsafe { &(*self.held.item).thing };
        thing.is(WEARS).then_some((thing.condition, thing.least_charge))
    }

    /// `hasEnoughBatteryPower`
    fn is_powered(&self) -> bool {
        self.battery().is_none_or(|(charge, least)| self.pda().enabled && charge > least)
    }

    fn state(&self) -> u32 {
        unsafe { (*self.held.state).state }
    }

    pub fn is_pending(&self) -> bool {
        self.hand().is_pending()
    }

    /// How much its model turns the thumb
    pub fn thumb(&self) -> [f32; 2] {
        self.pda().thumb
    }

    /// The inventory that it is in
    fn bag(&self) -> Option<&'static BagKept> {
        unsafe { (*self.held.item).bag.as_ref() }
    }

    /// The item that the player has in hand
    fn is_active(&self) -> bool {
        let object = self.me.object;
        self.hand().is_players() && self.bag().map(BagKept::in_hands).is_some_and(|thing| thing.is_there() && thing.object() == object)
    }

    /// The player has nothing in hand from now on.
    fn put_away(&self) {
        if let Some(bag) = self.bag() {
            bag.activate(NO_SLOT, false);
        }
    }

    /// The player does not look around, and no script moves the hands.
    fn is_free(&self) -> bool {
        device::free_look().is_none() && Hands::now().is_some_and(|hands| u32::from(hands.seen().script_part) == NO_PART)
    }

    /// Its window, while there is one
    fn window(&self) -> Option<Control> {
        game_windows::now().map(|windows| Control::of(Kind::Window, windows.pda()))
    }

    fn is_shown(&self) -> bool {
        self.window().is_some_and(|window| unsafe { window.is_shown() })
    }

    fn is_enabled(&self) -> bool {
        self.window().is_some_and(|window| unsafe { window.face().is_enabled() })
    }

    fn enable(&self, on: bool) {
        if let Some(window) = self.window() {
            unsafe { window.enable(on) };
        }
    }

    fn open(&self) {
        if let Some(window) = self.window() {
            unsafe { window.open_dialog(false) }; // what else is shown stays
        }
    }

    fn hide(&self) {
        if let Some(window) = self.window() {
            unsafe { window.close_dialog() };
        }
    }

    fn close(&self) {
        if self.is_shown() {
            self.hide();
        }
    }

    /// How much of the screen is to be seen, the interference and how bright it is
    fn screen(&self) -> &'static mut [f32; 3] {
        crate::persistent::pda_screen()
    }

    /// The thumb goes back.
    fn reset_thumb(&self, at_once: bool) {
        rest_thumb(at_once);
        if let Some(window) = self.window() {
            unsafe { pda_window::xr_rs_pda_window_release_stick(window.face(), at_once) };
        }
    }

    /// The bone of the stick, once the model for the hands is there
    fn call_stick(&self, call: Option<BoneCall>) {
        if call.is_none() && self.pda().stick == NO_BONE {
            return;
        }
        let item = self.hand().on_screen();
        let Some(hands) = Hands::now().filter(|_| !item.is_null()) else { return };
        let (model, models) = (unsafe { (*item).model }, hands.models());
        if let (true, Some(_), Some(name)) = (self.pda().stick == NO_BONE, call, unsafe { &(*self.it).stick }) {
            let bone = unsafe { (models.bone)(model, name.as_ptr()) };
            self.change(|pda| pda.stick = bone);
        }
        let bone = self.pda().stick;
        if bone != NO_BONE {
            unsafe { (models.call)(model, bone, call, if call.is_some() { self.it.cast() } else { null_mut() }) };
        }
    }

    /// `PlayScriptFunction`. False if there is none
    pub fn play_script(&self, plays: bool) -> bool {
        let function = unsafe { (*self.it).function.clone() };
        if plays && !function.is_empty() {
            assert!(unsafe { ask::tell(&function, ()) }, "there is no function {function:?}");
        }
        !function.is_empty()
    }

    /// `OnStateSwitch` of the one that the player has
    fn enters(&self, to: u32, from: u32) {
        use state::*;
        let hand = self.hand();
        let powered = self.is_powered();
        let now = seconds();
        let step = self.change(|pda| pda.enter(to, from, powered, now));
        match (to, step) {
            (SHOWING, Some(step)) => {
                hand.take();
                self.screen()[0] = 0.0;
                hand.sound(step.sound, At::Item);
                hand.play_first(step.motion);
                hand.pending(true);
            }
            (HIDING, Some(step)) => {
                hand.sound(step.sound, At::Item);
                hand.play(step.motion);
                hand.pending(true);
                self.enable(false);
                self.reset_thumb(false);
                self.call_stick(None);
            }
            (HIDDEN, _) => {
                if from != HIDDEN {
                    if self.is_shown() {
                        if is_flat() {
                            self.enable(true);
                        } else {
                            self.hide();
                        }
                    }
                    self.reset_thumb(true);
                }
                hand.pending(false);
            }
            (IDLE, _) => {
                hand.play_idle();
                self.call_stick(Some(stick_bone));
            }
            (EMPTY_BATTERY, Some(step)) => {
                hand.pending(true);
                hand.sound(step.sound, At::Item);
                hand.play(step.motion);
            }
            _ => {}
        }
    }

    /// `OnAnimationEnd`
    fn motion_ended(&self, state: u32) {
        let hand = self.hand();
        let powered = state == state::SHOWING && self.is_powered();
        let next = pda_after(state, powered, self.pda().noticed_empty);
        if next == NONE {
            return;
        }
        if next != state::EMPTY_BATTERY {
            hand.pending(false);
        }
        hand.switch_to(next);
        if next == state::HIDDEN {
            hand.let_go();
        }
    }

    /// `UpdateCL`
    fn frame(&self) {
        let hand = self.hand();
        if !self.is_active() {
            return;
        }
        LAST.store(self.it, Relaxed);
        let charge = unsafe { (*self.held.item).thing.condition };
        if let Some(window) = self.window() {
            unsafe { (*pda_window::xr_rs_pda_window_hand(window.face())).power = charge };
        }
        let state = self.state();
        if is_flat() {
            if state != state::HIDDEN {
                self.put_away();
            }
            return;
        }
        let powered = self.is_powered();
        if !self.is_shown() {
            if !main_menu::is_active() && state != state::HIDING && state != state::HIDDEN && powered {
                self.open();
                self.change(|pda| pda.noticed_empty = false);
                if self.pda().later == ENABLE {
                    self.change(|pda| pda.later = DEFAULT); // it was enabled before the main menu came
                } else {
                    self.enable(false);
                }
            }
        } else if !powered || state == state::HIDDEN {
            self.hide();
            self.change(|pda| pda.raised.zoomed = false);
            if state == state::IDLE {
                hand.switch_to(state::EMPTY_BATTERY);
            }
        } else {
            if !self.is_enabled() {
                if let Some(window) = self.window() {
                    unsafe { window.update() };
                }
                if matches!(self.pda().later, ENABLE | ENABLE_ZOOMED) && self.is_free() {
                    self.enable(true);
                    self.change(Pda::look_again);
                }
            }
            let saves = self.battery().is_some() && charge < self.pda().low_charge;
            if saves && !self.pda().saves {
                unsafe { ask::tell(c"pda.on_low_battery", ()) };
            }
            self.change(|pda| pda.saves = saves);
        }

        if self.state() != state::HIDDEN {
            let time = unsafe { (*data()).time.delta };
            let [visible, interference, brightness] = self.screen();
            self.pda().light_up(time, seconds(), !powered || state == state::HIDING, brightness, visible);
            *interference = self.pda().interference;
        }
    }

    /// What it does with a key: false if the key is for something else
    fn key(&self, key: u32, down: bool) -> bool {
        use key::*;
        if !matches!(key, FIRE | ZOOM | RELOAD | FUNC | QUIT | INVENTORY | JOBS) || !down {
            return false;
        }
        let zoom = |on| self.change(|pda| pda.raised.zoomed = on);
        // looked at or not from now on
        let look = |on| {
            self.enable(on);
            if on {
                device::stop_sprint();
            }
        };
        if matches!(key, QUIT | INVENTORY | JOBS) {
            let is_out = !matches!(self.state(), state::HIDDEN | state::HIDING);
            let taken = match key {
                INVENTORY => self.is_enabled(),
                JOBS => is_out,
                _ => is_out && self.is_shown(),
            };
            if taken && is_out {
                self.put_away();
                self.hide();
            }
            if taken && key == INVENTORY {
                if let Some(windows) = game_windows::now() {
                    unsafe { game_windows::xr_rs_game_windows_switch_menu(windows) };
                }
            }
            return taken;
        }
        if self.is_pending() {
            return false;
        }
        let is_simple = psActorFlags.get() & AF_SIMPLE_PDA != 0;
        match key {
            RELOAD => {
                let zoomed = !self.pda().raised.zoomed;
                zoom(zoomed);
                if zoomed || is_simple {
                    look(zoomed);
                }
            }
            FUNC if is_simple => return false,
            FUNC => {
                let on = !self.is_enabled();
                if !on {
                    zoom(false);
                }
                look(on);
            }
            _ => {
                if is_simple {
                    zoom(true);
                }
                look(true);
            }
        }
        true
    }

    /// `OnMovementChanged`: who sprints does not look at it.
    fn sprints(&self) {
        if self.is_shown() && self.is_enabled() && Hands::now().and_then(|hands| hands.game().player()).is_some_and(|player| player.sprints) {
            self.change(|pda| pda.raised.zoomed = false);
            self.enable(false);
        }
    }

    /// `LookAway`
    fn looks_away(&self) {
        if self.is_enabled() {
            self.change(Pda::look_away);
            self.enable(false);
        }
    }

    /// `OnH_B_Independent`: out of the hands without a motion
    fn is_dropped(&self) {
        let hand = self.hand();
        if !hand.is_players() || !Hands::now().is_some_and(|hands| hands.holds(hand.item())) {
            return;
        }
        hand.sound(goodbye(self.is_powered()), At::Item);
        hand.switch_to(state::HIDDEN);
        hand.pending(false);
        self.change(Pda::lower);
        self.close();
        self.reset_thumb(true);
        self.call_stick(None);
        hand.let_go();
    }

    /// `OnMoveToRuck`. `from_slot`: it was at hand.
    fn is_stowed(&self, from_slot: bool) {
        let hand = self.hand();
        if !hand.is_players() {
            return;
        }
        if from_slot {
            hand.switch_to(state::HIDDEN);
            self.call_stick(None);
            hand.let_go();
        }
        self.close();
        hand.stop();
        hand.pending(false);
    }
}

/// The thumb rests again.
fn rest_thumb(at_once: bool) {
    if let Some(hands) = Hands::now() {
        for finger in &mut hands.seen().fingers {
            if at_once {
                finger.turn = Vec3::ZERO;
            }
            finger.target = Vec3::ZERO;
        }
    }
}

/// `XrRsPdaGame::thumb`: its three bones go there, or back without them.
pub fn move_thumb(bones: Option<&[Vec3; 3]>) {
    let Some(bones) = bones else { return rest_thumb(false) };
    if let Some(hands) = Hands::now() {
        hands.seen().fingers.iter_mut().zip(bones).for_each(|(finger, turn)| finger.target = *turn);
    }
}

fn seconds() -> f32 {
    // SAFETY: the engine has it for good.
    unsafe { (*data()).time.global }
}

/// Without the one in the hands
fn is_flat() -> bool {
    psActorFlags.get() & AF_3D_PDA == 0
}

/// `JoystickCallback`
///
/// # Safety
/// [`HeldPda::call_stick`] gave it the PDA, which takes it back before it goes.
unsafe extern "C-unwind" fn stick_bone(bone: *mut Instance) {
    let pda = HeldPda::of((*bone).callback_param().cast());
    let Some(window) = pda.window() else { return };
    let seen = pda_window::xr_rs_pda_window_hand(window.face());
    let mut stick = Joystick {
        time: (*data()).time.delta,
        target: (*seen).stick_to,
        target_press: (*seen).press_to,
        turn: (*seen).stick,
        press: (*seen).press,
        clicks: 0,
        moved: Matrix::IDENTITY,
    };
    (*pda.kept()).move_stick(&mut stick);
    ((*seen).stick, (*seen).press) = (stick.turn, stick.press);
    let place = bone.cast::<Matrix>(); // the matrix comes first
    if stick.clicks != 0 {
        pda.hand().sound_at(if stick.clicks == 1 { c"sndButtonPress" } else { c"sndButtonRelease" }, (*place).c);
    }
    *place = (*place).mul_43(&stick.moved);
}

impl Phone {
    unsafe fn read(it: *mut Phone, name: &CStr) {
        let Phone { me, held, .. } = *it;
        me.with_section_of_game(name, |from| {
            let texts = (*it).kept.seen.read(from);
            let text = |text: Text| (!text.is_null()).then(|| CStr::from_ptr(text).to_owned());
            (*it).function = text(texts.function).unwrap_or_default();
            (*it).stick = text(texts.stick);
        });
        let sounds: [(&CStr, &CStr, bool); 7] = [
            (c"snd_draw", c"sndShow", true),
            (c"snd_holster", c"sndHide", true),
            (c"snd_draw_empty", c"sndShowEmpty", true),
            (c"snd_holster_empty", c"sndHideEmpty", true),
            (c"snd_btn_press", c"sndButtonPress", false),
            (c"snd_btn_release", c"sndButtonRelease", false),
            (c"snd_empty", c"sndEmptyBattery", true),
        ];
        for (line, alias, is_exclusive) in sounds {
            held.hand.add_sound(name, line, alias, is_exclusive);
        }
    }

    /// `shedule_Update`
    unsafe fn thinks(it: *mut Phone) {
        let Phone { me, held, .. } = *it;
        let Some(owner) = me.object.parent() else { return };
        if !me.object.is_enabled() {
            me.object.set_position(owner.position());
        }
        let pda = &raw mut (*it).kept.seen;
        if (*pda).is_off || crate::things::owner() != Some(owner) {
            return;
        }
        if !held.is_alive(owner) {
            (*pda).is_off = true;
            return;
        }
        let reach = (*pda).radius;
        (*it).near.update(&mut Feels { it, reach }, (*data()).time.global_ms);
        (*pda).contacts = Phone::contacts(it);
    }

    /// `UpdateActiveContacts`
    unsafe fn contacts(it: *mut Phone) -> u32 {
        let held = (*it).held;
        (*it).near.all().into_iter().filter_map(Object::new).filter(|&who| held.is_alive(who) && !who.is(Part::BaseMonster)).count() as u32
    }

    /// `feel_touch_contact`: whom it notices at all. `GetPDA() == this` for its owner
    unsafe fn notices(it: *mut Phone, who: Object) -> bool {
        let Phone { me, held, .. } = *it;
        if !who.is(Part::EntityAlive) {
            return false;
        }
        let is_own = me.object.parent() == Some(who) && (*held.item).thing.slot_now() == Some(PDA_SLOT);
        who.is(Part::BaseMonster) || who.is(Part::InventoryOwner) && !is_own
    }

    /// The player hears of whom it notices or loses, nobody else.
    unsafe fn tells(it: *mut Phone, who: Object, is_new: bool) {
        let me = (*it).me;
        let Some(player) = me.object.parent().filter(|owner| owner.is(Part::Actor)) else { return };
        if !who.is(Part::InventoryOwner) {
            return;
        }
        if is_new {
            meets(who);
        } else {
            xr_rs_map_marks_remove_person(who.id());
        }
    }
}

/// `NewPdaContact`: the player notices somebody.
unsafe fn meets(who: Object) {
    let windows = game_windows::now().expect("the player has a screen");
    xr_rs_hud_blink(windows.display(), crate::crews::is_alive(who));
    xr_rs_map_marks_add_person(who.part(Part::InventoryOwner).expect("somebody who has things").as_ptr());
}

/// What it feels at the moment, and how far
struct Feels {
    it: *mut Phone,
    reach: f32,
}

// SAFETY: of all of these: the PDA and what is near are in the level.
impl Touch for Feels {
    fn gather(&mut self) {
        let it = unsafe { &*self.it };
        let near: Vec<_> = area::touching(it.me.object.position(), self.reach).into_iter().map(Object::address).collect();
        it.near.set_near(&near);
    }
    fn destroyed(&mut self, who: *mut c_void) -> bool {
        Object::new(who).is_none_or(Object::goes)
    }
    fn contact(&mut self, who: *mut c_void) -> bool {
        Object::new(who).is_some_and(|who| unsafe { Phone::notices(self.it, who) })
    }
    fn begin(&mut self, who: *mut c_void) {
        if let Some(who) = Object::new(who) {
            unsafe { Phone::tells(self.it, who, true) }
        }
    }
    fn end(&mut self, who: *mut c_void) {
        if let Some(who) = Object::new(who) {
            unsafe { Phone::tells(self.it, who, false) }
        }
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        let it: *mut Phone = self;
        _ = LAST.compare_exchange(it, null_mut(), Relaxed, Relaxed);
    }
}

impl Phone {
    /// What C++ and scripts know of one
    pub(crate) unsafe fn seen<'a>(object: Object) -> Option<&'a mut Pda> {
        object.whole::<Phone>().map(|it| &mut (*it).kept.seen)
    }
}

/// What it does in the hands in its own way
pub(super) struct OfPda;

fn pda(hand: Hand) -> HeldPda {
    let it = hand.object().and_then(|object| object.whole()).expect("the PDA in the hands");
    // SAFETY: it is there, and only the main thread works on it.
    unsafe { HeldPda::of(it) }
}

impl Ways for OfPda {
    fn moves(&self, hand: Hand, command: u32) {
        /// `mcSprint`
        const SPRINT: u32 = 1 << 12;
        if command == SPRINT {
            pda(hand).sprints();
        }
    }
    fn looks_away(&self, hand: Hand) {
        pda(hand).looks_away();
    }
    fn own(&self, hand: Hand) -> (Sort, u32, *mut c_void) {
        (Sort::Pda, 0, pda(hand).kept().cast())
    }
}

impl Whole for Phone {
    const IS: u32 = 0;
    const WANTS: u32 = What::Reads.bit() | What::AfterTaken.bit() | What::Forgets.bit() | holdable::WANTS;

    unsafe fn new(me: Me) -> Phone {
        Phone { me, held: Held::with(me, null_mut()), kept: PdaKept::new(), near: Touching::default(), function: CString::default(), stick: None }
    }

    unsafe fn held(it: *mut Phone) -> Option<Held> {
        Some((*it).held)
    }

    unsafe fn does(it: *mut Phone, deed: Deed) -> bool {
        let pda = HeldPda::of(it);
        let HeldPda { me, held, .. } = pda;
        match deed.what {
            What::Reads => {
                me.usual(deed);
                Phone::read(it, deed.text());
            }
            What::Comes => {
                let comes = me.usual(deed);
                let owner = me.record(deed).of::<ALifeItemPDAFields>().original_owner;
                pda.change(|pda| pda.owner = owner);
                return comes;
            }
            What::Goes => {
                me.usual(deed);
                (*it).near.clear();
                pda.change(|pda| (pda.is_off, pda.contacts) = (true, 0));
            }
            What::Frame => {
                me.usual(deed);
                pda.frame();
            }
            What::Think => {
                me.usual(deed);
                Phone::thinks(it);
            }
            What::Save => {
                me.usual(deed);
                deed.packet().w_string_z(b"").expect("no room in the packet"); // a name that nobody asked for
            }
            What::Load => {
                me.usual(deed);
                me.text(deed);
            }
            What::AfterTaken => {
                // Only that of its first owner is on.
                if me.object.parent().is_some_and(|owner| owner.id() == pda.pda().owner) {
                    pda.change(|pda| pda.is_off = false);
                }
                me.usual(deed);
            }
            What::BeforeLetGo => {
                me.usual(deed);
                pda.change(|pda| pda.is_off = true);
                pda.is_dropped();
            }
            What::ToBag => {
                me.usual(deed);
                pda.is_stowed(deed.which != 0);
            }
            What::Key => return pda.key(deed.which, *deed.answer::<u32>() & PRESSED != 0) || me.usual(deed),
            What::StateComes => {
                let before = *deed.answer::<u32>();
                me.usual(deed);
                if held.hand.is_players() {
                    pda.enters(deed.which, before);
                }
            }
            What::MotionEnds => {
                me.usual(deed);
                pda.motion_ended(deed.which);
            }
            What::Raised => {
                if held.hand.is_players() {
                    held.hand.switch_to(state::SHOWING);
                }
            }
            What::Forgets => {
                (*it).near.forget(&mut Feels { it, reach: 0.0 }, deed.with());
                me.usual(deed);
            }
            _ => return me.usual(deed),
        }
        true
    }
}

impl HeldPda {
    /// `Action` with all that every item does
    ///
    /// # Safety
    /// It is there.
    pub unsafe fn hears(&self, key: u32, is_press: bool) -> bool {
        let mut flags = if is_press { PRESSED } else { RELEASED };
        self.key(key, is_press) || self.me.usual(Deed::of(What::Key, key, &mut flags))
    }
}

// ---- for C++: src/xrGame/PDA.h ----

impl PdaKept {
    pub fn new() -> PdaKept {
        let seen = Pda {
            raised: Raised::NEW,
            radius: 0.0,
            dim: 0.0,
            low_charge: 0.0,
            on_delay: 0.0,
            off_delay: 0.0,
            switches_at: 0.0,
            thumb: [0.0; 2],
            near_wall: 0.0,
            interference: 0.0,
            brightness: 1.0,
            later: DEFAULT,
            contacts: 0,
            owner: u16::MAX,
            stick: u16::MAX,
            is_off: true,
            noticed_empty: false,
            saves: false,
            enabled: true,
            is_fixed: false,
        };
        PdaKept { seen, frames: Frames::default(), stick_frames: Frames::default() }
    }

    pub fn place(&mut self, held: &mut InHands, q: &DeviceSway, hand: &mut Matrix) -> bool {
        self.seen.raised.place(&mut self.frames, held, q, q.dt / 0.25, hand)
    }

    /// `JoystickCallback`. `q.time` is that of the frame.
    pub fn move_stick(&mut self, q: &mut Joystick) {
        q.time = self.stick_frames.next(q.time);
        q.decide();
    }
}

impl Pda {
    /// `CPda::Load`
    pub fn read(&mut self, from: &Section) -> PdaTexts {
        let number = |key, usual| if_there(from, key).unwrap_or(usual);
        self.radius = needed(from, c"radius");
        self.dim = number(c"power_saving_brightness", 0.6);
        self.low_charge = number(c"power_saving_charge", 0.15);
        self.on_delay = number(c"screen_on_delay", 0.0);
        self.off_delay = number(c"screen_off_delay", 0.0);
        self.thumb = [c"thumb_rot_x", c"thumb_rot_y"].map(|key| number(key, 0.0));
        self.near_wall = number(c"nearwall_zoomed_range", 0.1);
        PdaTexts { function: if_there(from, c"play_function").unwrap_or(c"".as_ptr()), stick: if_there(from, c"joystick_bone").unwrap_or(null()) }
    }

    /// `OnStateSwitch`
    fn enter(&mut self, to: u32, from: u32, powered: bool, now: f32) -> Option<PdaMove> {
        let pick = |usual: &'static CStr, empty: &'static CStr, is_empty: bool| if is_empty { empty } else { usual };
        match to {
            state::SHOWING => {
                self.switches_at = now + self.on_delay;
                Some(PdaMove {
                    sound: pick(c"sndShow", c"sndShowEmpty", !powered),
                    motion: pick(c"anm_show", c"anm_show_empty", self.noticed_empty),
                })
            }
            state::HIDING if from != state::HIDING => {
                self.raised.zoomed = false;
                self.switches_at = now + self.off_delay;
                Some(PdaMove {
                    sound: goodbye(powered),
                    motion: pick(c"anm_hide", c"anm_hide_empty", self.noticed_empty),
                })
            }
            state::HIDDEN if from != state::HIDDEN => {
                self.lower();
                None
            }
            state::EMPTY_BATTERY => {
                self.noticed_empty = true;
                Some(PdaMove { sound: c"sndEmptyBattery", motion: c"anm_empty" })
            }
            _ => None,
        }
    }

    /// Away from the eyes at once
    fn lower(&mut self) {
        (self.raised.zoomed, self.raised.zoom) = (false, 0.0);
    }

    /// The end of `UpdateCL`. `leaves` if it is put away or has no power
    fn light_up(&self, dt: f32, now: f32, leaves: bool, brightness: &mut f32, visible: &mut f32) {
        let mut screen = Screen {
            time: dt,
            now,
            switches_at: self.switches_at,
            goes_off: leaves as u32,
            saves: self.saves as u32,
            is_fixed: self.is_fixed as u32,
            fixed: self.brightness,
            dim: self.dim,
            brightness: *brightness,
            visible: *visible,
        };
        screen.decide();
        (*brightness, *visible) = (screen.brightness, screen.visible);
    }

    /// `SetPdaBrightness`
    pub fn fix_brightness(&mut self, value: f32) {
        (self.brightness, self.is_fixed) = (scalar::clamp(value, 0.0, 1.5), true);
    }

    /// The head looks away, or a script moves the hands: the window lets go until that is over.
    fn look_away(&mut self) {
        self.later = if self.raised.zoomed { ENABLE_ZOOMED } else { ENABLE };
        self.raised.zoomed = false;
    }

    /// It is looked at again.
    fn look_again(&mut self) {
        self.raised.zoomed = self.later == ENABLE_ZOOMED;
        self.later = DEFAULT;
    }
}

/// The sound of putting it away
fn goodbye(powered: bool) -> &'static CStr {
    if powered { c"sndHide" } else { c"sndHideEmpty" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pda_comes_back_to_the_eyes() {
        let mut pda = PdaKept::new().seen;
        pda.raised.zoomed = true;
        pda.look_away();
        assert!(!pda.raised.zoomed);
        pda.look_again();
        assert!(pda.raised.zoomed && pda.later == DEFAULT);
        pda.fix_brightness(2.0);
        assert_eq!(pda.brightness, 1.5);
    }
}

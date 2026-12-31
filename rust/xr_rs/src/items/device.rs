//! What is in the hand that holds no weapon, Rust as a whole ([`crate::whole`]): devices, detectors, the dosimeter and the flashlight, from
//! `CCustomDevice` and `CFlashlight`. What such a one keeps and which motion belongs to which state is in [`super::devices`], what detectors
//! do in [`super::gadget`], and what shines in [`super::lamps`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on things of C++.

use crate::persistent::pda_screen;
use crate::player::Player;
use crate::items::hand_calls::Ways;
use crate::items::hud_item::Kind as Sort;
use crate::items::holdable;
use super::bag::{BagKept, Carried};
use super::carried::WEARS;
use super::devices::{Device, DeviceKept};
use super::gadget::{self, points_of, Gadget};
use super::hand_calls::{At, Hand, Item};
use super::hands_play;
use super::holdable::{heard, Held};
use super::lamps::{FreeLook, Lamp};
use super::motions::Holding;
use super::on_screen::Hands;
use crate::actor_movement::{CLIMB, SPRINT};
use crate::engine_device::data;
use crate::engine_settings::{flags, psDeviceFlags};
use crate::game_settings::g_uCommonFlags;
use crate::gear::hands::{self, device_after, starts, state, turns, window, zoom_movement, NONE};
use crate::gear::optics;
use crate::math::Matrix;
use crate::object::{Kind as Part, Object};
use crate::scripts::ask;
use crate::things::{owner, viewer};
use crate::whole::{config, Deed, Kind, Me, What, Whole};
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;
use std::ffi::CString;

/// Whether the player moves so now: [`CLIMB`] and the like
fn player_moves(how: u32) -> bool {
    Player::current().is_some_and(|player| player.movement().walk.real & how != 0)
}

pub(super) fn stop_sprint() {
    if let Some(player) = Player::current() {
        player.movement().walk.wishful &= !SPRINT;
    }
}

/// `can_use_dynamic_lights`: whether what this one has with it lights up other things. For NPCs the player chooses.
pub(crate) fn lights_up(owner: Option<Object>) -> bool {
    const USED_BY_AI: u32 = 1;
    g_uCommonFlags.get() & USED_BY_AI != 0 || !owner.is_some_and(|who| who.is(Part::Stalker))
}

/// Where the player's body looks while the head turns away from the hands, and how far
pub(super) fn free_look() -> Option<FreeLook> {
    let player = Hands::now()?.game().player().filter(|player| player.free_look != 0)?;
    // SAFETY: it lies in the player.
    Some(FreeLook { body_yaw: player.torso_yaw, part: unsafe { player.look_share.read_unaligned() } })
}

/// Every renderer but the first
pub(crate) fn is_modern() -> bool {
    psDeviceFlags.get() & (flags::rsR2 | flags::rsR3 | flags::rsR4) != 0
}

/// Whether a lamp goes on or off now
pub(super) unsafe fn may_change(lamp: &mut Lamp, flashlight: bool) -> bool {
    lamp.is_due((*data()).time.global) && optics::flickers(crate::math::crt::rand() % 100 + 1, lamp.flicker_chance, flashlight)
}

/// An item in the other hand
#[derive(Clone, Copy, Default)]
pub struct OtherNow {
    state: u32,
    /// `BaseSlot`
    slot: u16,
    busy: bool,
    weapon: bool,
    missile: bool,
    /// A weapon at the eyes
    zoomed: bool,
    /// More than half the way there
    near: bool,
}

impl OtherNow {
    fn seen(&self) -> hands::Other {
        use hands::Kind::*;
        let kind = if self.missile { Missile } else if self.weapon { Weapon } else { Thing };
        hands::Other { kind, state: self.state, busy: self.busy, zoomed: self.zoomed }
    }
}

/// What it does right now
struct Now {
    state: u32,
    /// The player is on a ladder.
    climbs: bool,
    in_hand: bool,
    /// The last motion was that of being taken out beside a weapon at the eyes.
    shown_zoomed: bool,
}

/// `XrRsDeviceWanted`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub enum Wanted {
    Other,
    Out,
    Away,
}

/// `inventory_space.h`
mod slot {
    pub const NONE: u16 = 0;
    pub const KNIFE: u16 = 1;
    pub const PISTOL: u16 = 2;
    pub const RIFLE: u16 = 3;
    pub const BOLT: u16 = 6;
}

/// The light of a flashlight, with the name of its section
struct Flashlight {
    lamp: Lamp,
    light: CString,
}

pub struct Tool {
    me: Me,
    held: Held,
    kept: DeviceKept,
    gadget: Gadget,
    flashlight: Option<Flashlight>,
}

/// `torch_active` of a flashlight
pub(crate) unsafe fn shines(object: Object) -> bool {
    object.whole::<Tool>().is_some_and(|it| (*it).flashlight.as_ref().is_some_and(|light| light.lamp.on))
}

impl Tool {
    fn is_flashlight(&self) -> bool {
        self.flashlight.is_some()
    }

    unsafe fn seen(it: *mut Tool) -> *mut Device {
        &raw mut (*it).kept.seen
    }

    unsafe fn is_players(it: *mut Tool) -> bool {
        (*it).me.object.parent().is_some_and(|who| who.is(Part::Actor))
    }

    /// `IsWorking`
    unsafe fn works(it: *mut Tool) -> bool {
        let parent = (*it).me.object.parent();
        (*Tool::seen(it)).works && parent.is_some() && parent == viewer()
    }

    /// `in_world` of the flashlight
    unsafe fn is_in_world(it: *mut Tool) -> bool {
        lights_up((*it).me.object.parent())
    }

    /// `TurnDeviceInternal`, but for the light
    unsafe fn turn_itself(it: *mut Tool, on: bool) {
        (*Tool::seen(it)).works = on;
        if Tool::is_players(it) {
            pda_screen()[0] = if on { 1.0 } else { 0.0 };
            if !on {
                (*it).gadget.shows_nothing();
            }
        }
    }

    unsafe fn turn(it: *mut Tool, on: bool) {
        Tool::turn_itself(it, on);
        if (*it).is_flashlight() {
            let in_world = Tool::is_in_world(it);
            if let Some(light) = &(*it).flashlight {
                light.lamp.shine(on, in_world);
            }
        }
    }

    /// Its charge and the least that it works with. `None` if it needs none
    unsafe fn battery(it: *mut Tool) -> Option<(f32, f32)> {
        let thing = &(*(*it).held.item).thing;
        thing.is(WEARS).then_some((thing.condition, thing.least_charge))
    }

    /// Goes on if there is power for it. A flashlight does no matter what scripts say.
    unsafe fn starts(it: *mut Tool) {
        let battery = Tool::battery(it);
        let (charge, least) = battery.unwrap_or_default();
        if starts(battery.is_some(), (*it).is_flashlight() || (*Tool::seen(it)).enabled, charge, least) {
            Tool::turn(it, true);
        }
    }

    unsafe fn now(it: *mut Tool) -> Now {
        Now {
            state: (*(*it).held.state).state,
            climbs: player_moves(CLIMB),
            in_hand: (*it).gadget.is_in_hands(),
            shown_zoomed: (*it).held.hand.last_motion() == c"anm_zoom_show",
        }
    }

    unsafe fn bag<'a>(it: *mut Tool) -> &'a BagKept {
        (*(*it).held.item).bag.as_ref().expect("somebody has the device")
    }

    /// What is in the other hand on the screen, or what the owner has in hand
    unsafe fn other(it: *mut Tool, of_owner: bool) -> Option<Item> {
        match (*(*it).held.item).bag.as_ref().filter(|_| of_owner) {
            Some(bag) => {
                let thing = bag.in_hands();
                thing.is_there().then(|| Hand::of(thing.object())).flatten().map(Hand::item)
            }
            None => Hands::now()?.in_right(),
        }
    }

    unsafe fn look_at(other: Item) -> OtherNow {
        let hand = Hand::new(other);
        let (state, thing) = (hand.state(), hand.it().object.expect("a thing in the hands"));
        let gun = Hands::now().and_then(|hands| hands.game().gun(other));
        OtherNow {
            state: state.state,
            slot: Carried::of(thing).own_slot(),
            busy: state.is_pending(),
            weapon: thing.is(Part::Weapon),
            missile: thing.is(Part::Missile),
            zoomed: gun.is_some_and(|gun| gun.zoom.on),
            near: gun.is_some_and(|gun| gun.zoom.raised > 0.5),
        }
    }

    /// Whether the weapon in the other hand is at the eyes and at least half the way there, if this one can be, too
    unsafe fn aims(it: *mut Tool) -> [bool; 2] {
        let Some(other) = (*Tool::seen(it)).can_be_zoomed.then(|| Tool::other(it, false)).flatten() else { return [false; 2] };
        let other = Tool::look_at(other);
        [other.zoomed, other.zoomed && other.near]
    }

    /// `CheckCompatibilityInt`: whether it fits to `other`
    unsafe fn fits(it: *mut Tool, other: Item) -> bool {
        let other = Tool::look_at(other);
        matches!(other.slot, slot::PISTOL | slot::KNIFE | slot::BOLT) && other.seen().leaves_a_hand((*Tool::seen(it)).can_be_zoomed)
    }

    /// The slot with something for one hand that can be taken instead of `other`, or [`slot::NONE`] if `other` can stay.
    /// `None` if the device cannot be taken out.
    unsafe fn makes_room(it: *mut Tool, other: Item) -> Option<u16> {
        if Tool::fits(it, other) {
            return Some(slot::NONE);
        }
        let other = Tool::look_at(other);
        if matches!(other.slot, slot::PISTOL | slot::KNIFE | slot::BOLT) || !other.seen().leaves_a_hand((*Tool::seen(it)).can_be_zoomed) {
            return None;
        }
        [slot::PISTOL, slot::RIFLE, slot::KNIFE, slot::BOLT].into_iter().find(|&place| {
            let thing = Tool::bag(it).in_slot(place);
            thing.is_there() && (!matches!(place, slot::PISTOL | slot::RIFLE) || thing.own_slot() != slot::RIFLE)
        })
    }

    /// `CheckCompatibility`
    unsafe fn gives_way(it: *mut Tool, other: Item) -> bool {
        let fits = other.is_null() || Tool::fits(it, other);
        if !fits {
            Tool::toggle(it, true, Wanted::Away);
        }
        fits
    }

    /// `ToggleDevice`, `ShowDevice`, `HideDevice`
    unsafe fn toggle(it: *mut Tool, fast: bool, wanted: Wanted) {
        let is_away = Tool::now(it).state == state::HIDDEN;
        if wanted == if is_away { Wanted::Away } else { Wanted::Out } {
            return;
        }
        ((*Tool::seen(it)).waits, (*Tool::seen(it)).fast) = (false, fast);
        let hand = (*it).held.hand;
        if !is_away {
            return hand.switch_to(state::HIDING);
        }
        match Tool::other(it, true).map_or(Some(slot::NONE), |other| Tool::makes_room(it, other)) {
            Some(slot::NONE) => hand.switch_to(state::SHOWING),
            Some(slot) => {
                Tool::bag(it).activate(slot, false);
                (*Tool::seen(it)).waits = true;
            }
            None => {}
        }
    }

    /// `UpdateVisibility` and what comes of the battery, in every frame
    unsafe fn updates(it: *mut Tool) {
        let hand = (*it).held.hand;
        let (now, device) = (Tool::now(it), *Tool::seen(it));
        let shown = Tool::other(it, false);
        let seen = shown.and_then(|_| Tool::other(it, true)).map_or(OtherNow::default(), |other| Tool::look_at(other)).seen();
        let question = hands::Device {
            state: now.state,
            climbs: now.climbs,
            throws: device.throws,
            can_be_zoomed: device.can_be_zoomed,
            shown_zoomed: now.shown_zoomed,
            fits: device.waits && !now.climbs && shown.is_some_and(|other| Tool::fits(it, other)),
        };
        let step = question.step(now.in_hand, shown.map(|_| seen), device.waits);
        if step.stops_throw {
            hand.switch_to(state::IDLE);
        }
        if step.hides {
            Tool::toggle(it, true, Wanted::Away);
        }
        if step.shows {
            Tool::toggle(it, true, Wanted::Out); // decides itself whether to wait any longer
        } else if step.waits {
            (*Tool::seen(it)).waits = true;
        }
        if step.next != NONE {
            hand.switch_to(step.next);
        }

        // The motion of raising it follows how far it is raised
        let device = *Tool::seen(it);
        match zoom_movement(Tool::now(it).state, device.two_movements, device.raised.zoom) {
            1 => {
                if let Some(hands) = Hands::now() {
                    hands_play::set_time(hands.0, 1, device.raised.zoom, 0.0, null_mut());
                }
            }
            2 => {
                hand.play_so(c"anm_idle", state::IDLE, 1.0, false, false); // against a small jump as motions are mixed
                hand.switch_to(state::IDLE);
            }
            _ => {}
        }

        if let Some((charge, least)) = Tool::battery(it) {
            let device = *Tool::seen(it);
            match turns(device.works, device.enabled, Tool::now(it).state, charge, least) {
                window::ON => Tool::turn(it, true),
                window::OFF => Tool::turn(it, false),
                _ => {}
            }
        }
    }

    /// `OnStateSwitch`
    unsafe fn enters(it: *mut Tool, to: u32, from: u32) {
        let hand = (*it).held.hand;
        let mut aims = [false; 2];
        if to == state::SHOWING {
            hand.take();
            if !(*it).is_flashlight() {
                Tool::starts(it);
            }
            hand.sound(c"sndShow", At::Screen);
            aims = Tool::aims(it);
        } else if to == state::HIDING && from != state::HIDING {
            hand.sound(c"sndHide", At::Screen);
        }
        let mut device = *Tool::seen(it);
        let step = device.enter(to, from, aims, (*it).is_flashlight(), |motion| hand.has_motion(motion));
        *Tool::seen(it) = device;
        if step.idles {
            hand.play_idle();
        } else if let Some(motion) = step.motion {
            if to == state::SHOWING { hand.play_first(motion) } else { hand.play(motion) }
        } else if step.next != NONE {
            hand.switch_to(step.next);
        }
        if step.busy != window::AS_IT_IS {
            hand.pending(step.busy == window::ON);
        }
    }

    /// `OnAnimationEnd`
    unsafe fn motion_ended(it: *mut Tool, deed: Deed) {
        let state = deed.which;
        let hand = (*it).held.hand;
        if (*it).is_flashlight() && state == state::SHOWING {
            Tool::starts(it);
            if Tool::aims(it)[0] {
                return hand.switch_to(state::IDLE_ZOOM);
            }
            hand.switch_to(state::IDLE);
        }
        (*it).me.usual(deed);
        let next = device_after(state, state == state::SHOWING && Tool::aims(it)[0]);
        if next == NONE {
            return;
        }
        if next == state::HIDDEN {
            Tool::turn(it, false);
        }
        hand.switch_to(next);
        if next == state::HIDDEN {
            hand.let_go();
            (*Tool::seen(it)).raised.zoom = 0.0;
        }
    }

    /// `CFlashlight::OnMotionMark`: the thumb is on the switch.
    unsafe fn motion_mark(it: *mut Tool, state: u32) {
        match state {
            state::SHOWING => Tool::starts(it),
            state::HIDING => Tool::turn(it, false),
            _ => {}
        }
    }

    /// `UpdateCL`
    unsafe fn frame(it: *mut Tool, deed: Deed) {
        let me = (*it).me;
        me.usual(deed);
        if me.object.parent() != owner() {
            return;
        }
        Tool::updates(it);
        if Tool::works(it) {
            let (time, numbers) = (&(*data()).time, &(*data()).numbers);
            let now = gadget::Now {
                at: me.object.position(),
                eyes: numbers.position,
                time: time.global_ms,
                seconds: time.global,
                passed: time.delta,
            };
            (*it).gadget.works(&now, &config());
        }
        if (*it).is_flashlight() && Tool::is_players(it) && Tool::works(it) {
            Tool::shines(it);
        }
    }

    /// `CFlashlight::UpdateCL`
    unsafe fn shines(it: *mut Tool) {
        if !(*it).gadget.is_in_hands() {
            return Tool::turn(it, false);
        }
        let points = points_of((*it).held.hand);
        let (place, look) = (Matrix { c: points.muzzle, ..points.particles }, free_look());
        let in_world = Tool::is_in_world(it);
        let Some(Flashlight { lamp, .. }) = &mut (*it).flashlight else { return };
        lamp.point(&place, look.as_ref());
        if may_change(lamp, true) {
            lamp.blink(in_world);
        }
        lamp.paint((*data()).time.global, in_world);
    }

    unsafe fn read(it: *mut Tool, name: &CStr) {
        let Tool { me, held, .. } = *it;
        held.add_sound(name, c"snd_draw", c"sndShow", heard::AS_IT_SAYS);
        held.add_sound(name, c"snd_holster", c"sndHide", heard::AS_IT_SAYS);
        me.with_section_of_game(name, |from| {
            (*it).kept.read(from);
            (*it).gadget.read(from);
            if let Some(light) = &mut (*it).flashlight {
                light.light = CStr::from_ptr(light.lamp.read(from, false).light).to_owned();
            }
        });
    }

    unsafe fn comes(it: *mut Tool, deed: Deed) -> bool {
        Tool::turn(it, false);
        let me = (*it).me;
        if !me.usual(deed) {
            return false;
        }
        if let Some(Flashlight { lamp, light }) = &mut (*it).flashlight {
            me.with_section_of_game(light, |from| lamp.load(from, is_modern(), false, true));
        }
        true
    }

    /// `shedule_Update`
    unsafe fn thinks(it: *mut Tool) {
        let object = (*it).me.object;
        if let Some(owner) = object.parent() {
            let works = Tool::works(it);
            if works {
                object.set_position(owner.position());
            }
            (*it).gadget.looks_around(&owner.position(), works);
        }
    }

    unsafe fn is_dropped(it: *mut Tool) {
        if !(*it).held.is_hidden() {
            // It leaves the hands and its motion stops in OnH_A_Independent.
            Tool::turn(it, false);
            (*it).held.hand.switch_to(state::HIDDEN);
        }
        (*it).gadget.is_dropped();
    }
}

/// A device for others: `CCustomDevice`
#[derive(Clone, Copy)]
pub struct HandDevice(*mut Tool);

// SAFETY of all of these: the device is there, and only the main thread works on it.
impl HandDevice {
    /// None for all other things
    pub fn of(thing: Object) -> Option<HandDevice> {
        thing.part(Part::CustomDevice).map(|it| HandDevice(it.as_ptr().cast()))
    }

    pub fn object(self) -> Object {
        unsafe { (*self.0).me.object }
    }

    pub fn is_hidden(self) -> bool {
        unsafe { (*self.0).held.is_hidden() }
    }

    /// `ToggleDevice`, `ShowDevice`, `HideDevice`: nothing happens if it is so already.
    pub fn toggle(self, fast: bool, wanted: Wanted) {
        unsafe { Tool::toggle(self.0, fast, wanted) }
    }

    /// `ForceHide`: it is gone at once.
    pub fn let_go(self) {
        unsafe { (*self.0).held.hand.let_go() }
    }

    pub fn is_detector(self) -> bool {
        unsafe { xr_rs_device_is_detector(self.0) }
    }

    /// None for all but a flashlight
    pub fn lamp<'a>(self) -> Option<&'a mut Lamp> {
        unsafe { (*self.0).flashlight.as_mut() }.map(|light| &mut light.lamp)
    }
}

impl Tool {
    /// What C++ and scripts know of one
    pub(crate) unsafe fn for_scripts<'a>(object: Object) -> Option<&'a mut Device> {
        object.whole::<Tool>().map(|it| &mut *Tool::seen(it))
    }
}

/// What it does in the hands in its own way
pub(super) struct OfDevice;

fn tool(hand: Hand) -> *mut Tool {
    hand.object().and_then(|object| object.whole()).expect("a device in the hands")
}

// SAFETY of all of these: it is there, and only the main thread works on it.
impl Ways for OfDevice {
    fn reaches(&self, hand: Hand, state: u32, _: &CStr) {
        let it = tool(hand);
        unsafe {
            if matches!((*it).me.kind, Kind::Flashlight) {
                Tool::motion_mark(it, state);
            }
        }
    }
    fn has_screen(&self, hand: Hand) -> bool {
        unsafe { Tool::works(tool(hand)) }
    }
    fn draws_screens(&self, hand: Hand) {
        unsafe { (*tool(hand)).gadget.draws(&config()) };
        hand.draws_screen(); // the usual sides are drawn again
    }
    fn is_held(&self, hand: Hand) {
        hand.gets_screen();
        unsafe {
            let it = tool(hand);
            ask::tell(c"_G.CCustomDevice__on_a_hud_attach", ());
            (*it).me.with_section(|from| (*it).gadget.is_taken(from));
        }
    }
    fn is_let_go(&self, hand: Hand) {
        hand.is_quiet();
        unsafe {
            ask::tell(c"_G.CCustomDevice__on_b_hud_detach", ());
            (*tool(hand)).gadget.is_put_away();
        }
    }
    fn fits(&self, hand: Hand, with: Item) -> bool {
        unsafe { Tool::gives_way(tool(hand), with) }
    }
    fn own(&self, hand: Hand) -> (Sort, u32, *mut c_void) {
        (Sort::Device, 0, unsafe { (&raw mut (*tool(hand)).kept).cast() })
    }
}

impl Whole for Tool {
    const IS: u32 = 0;
    const WANTS: u32 = What::Reads.bit() | holdable::WANTS;

    unsafe fn new(me: Me) -> Tool {
        let held = Held::new(me, DeviceKept::new());
        let does = match me.kind {
            Kind::SimpleDetector => gadget::Kind::Simple,
            Kind::AdvancedDetector => gadget::Kind::Advanced,
            Kind::EliteDetector => gadget::Kind::Elite,
            Kind::ScientificDetector => gadget::Kind::Scientific,
            Kind::Dosimeter => gadget::Kind::Dosimeter,
            _ => gadget::Kind::Nothing,
        };
        let flashlight = matches!(me.kind, Kind::Flashlight);
        Tool {
            me,
            held,
            kept: DeviceKept::new(),
            gadget: Gadget::new(does, held.hand, me.object),
            flashlight: flashlight.then(|| Flashlight { lamp: Lamp::new(), light: c"torch_definition".to_owned() }),
        }
    }

    unsafe fn held(it: *mut Tool) -> Option<Held> {
        Some((*it).held)
    }

    unsafe fn does(it: *mut Tool, deed: Deed) -> bool {
        let Tool { me, held, .. } = *it;
        match deed.what {
            What::Reads => {
                me.usual(deed);
                Tool::read(it, deed.text());
            }
            What::Comes => return Tool::comes(it, deed),
            What::BeforeLetGo => {
                me.usual(deed);
                Tool::is_dropped(it);
            }
            What::Frame => Tool::frame(it, deed),
            What::Think => {
                me.usual(deed);
                Tool::thinks(it);
            }
            What::ToBag => {
                me.usual(deed);
                if deed.which != 0 {
                    held.hand.switch_to(state::HIDDEN);
                    held.hand.let_go();
                }
                Tool::turn(it, false);
                held.hand.stop();
            }
            What::StateComes => {
                let before = *deed.answer::<u32>();
                me.usual(deed);
                Tool::enters(it, deed.which, before);
            }
            What::MotionEnds => Tool::motion_ended(it, deed),
            What::Raised => {}
            What::Looks => {
                me.usual(deed);
                (*deed.answer::<Holding>()).device = true;
            }
            _ => return me.usual(deed),
        }
        true
    }
}

impl Drop for Tool {
    fn drop(&mut self) {
        // SAFETY: the classes before are still there.
        unsafe { Tool::turn_itself(self, false) };
    }
}

// ---- for C++ and scripts: src/xrGame/CustomDevice.h ----

pub unsafe extern "C" fn xr_rs_device_is_detector(it: *const Tool) -> bool {
    matches!((*it).me.kind, Kind::SimpleDetector | Kind::AdvancedDetector | Kind::EliteDetector | Kind::ScientificDetector)
}


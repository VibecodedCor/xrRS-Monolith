//! What an item in the hands does, the same for missiles, knives, devices and weapons.

use super::device::OfDevice;
use super::gun::ways::OfGun;
use super::hand_item::Play;
use super::hud_item::{Kind as Sort, Pick};
use super::missile::OfMissile;
use super::motions::{self, Act, Holding};
use super::on_screen::Hands;
use super::pda::OfPda;
use crate::math::Vec3;
use crate::object::Object;
use crate::whole::{Deed, Kind, What};
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;

/// `XrRsHandSoundAt`
#[repr(u8)]
#[derive(Clone, Copy)]
pub enum At {
    /// Where the one is who has it
    Owner,
    /// The middle of the item
    Middle,
    /// No matter if it has this one, as with the next ones
    Item,
    /// Always as loud for the player
    Screen,
    /// Of a weapon
    Barrel,
    /// Under the barrel
    Launcher,
}

/// A `CHudItem`
pub type Item = *mut c_void;

/// The state that the item is in, for [`Hand::play_so`]
pub const NOW: u32 = u32::MAX;

/// What a kind of thing does in the hands in its own way: the virtual functions of `CHudItem`. The usual way is that of a thing that has
/// none, and what comes with its states goes to it as a deed ([`What`]).
pub(super) trait Ways {
    /// `SwitchState`
    fn switch_to(&self, hand: Hand, state: u32) {
        hand.asks_for(state);
    }
    /// `SendHiddenItem`
    fn hides(&self, hand: Hand) {
        hand.sends_hiding();
    }
    /// `OnMotionMark`
    fn reaches(&self, _hand: Hand, _state: u32, _mark: &CStr) {}
    /// Where the shots of a weapon leave it, or those of the launcher under the barrel
    fn barrel(&self, _hand: Hand, _launcher: bool) -> Vec3 {
        Vec3::ZERO
    }
    /// `g_fireParams`: from where and which way the player throws it
    fn aims(&self, _hand: Hand, _pick: &mut Pick) {}

    // ---- while the hands are drawn ----
    /// `render_hud_mode`: the light of a shot
    fn shows_light(&self, _hand: Hand) {}
    /// `need_renderable`
    fn is_drawn(&self, _hand: Hand) -> bool {
        true
    }
    /// `render_item_3d_ui_query`
    fn has_screen(&self, _hand: Hand) -> bool {
        true
    }
    /// `render_item_3d_ui`
    fn draws_screens(&self, hand: Hand) {
        hand.draws_screen();
    }

    // ---- for the hands ----
    /// `on_a_hud_attach`
    fn is_held(&self, hand: Hand) {
        hand.gets_screen();
    }
    /// `on_b_hud_detach`
    fn is_let_go(&self, hand: Hand) {
        hand.is_quiet();
    }
    /// `CheckCompatibility`: whether it may be used beside this one. If not it is put away.
    fn fits(&self, _hand: Hand, _with: Item) -> bool {
        true
    }
    /// `OnMovementChanged`: of the player, `EMoveCommand`
    fn moves(&self, _hand: Hand, _command: u32) {}
    /// A weapon is not at the eye any more, or nobody looks at the PDA now.
    fn looks_away(&self, _hand: Hand) {}
    /// What it is, which of the places for the hands it goes to, and what it has for [`ItemNow`](super::hud_item::ItemNow)
    fn own(&self, _hand: Hand) -> (Sort, u32, *mut c_void) {
        (Sort::Thing, 0, null_mut())
    }
}

/// Artefacts, flares and a scope
struct Usual;
impl Ways for Usual {}

/// One item: its `CHudItem`. Each of these can come back to Rust, so nothing of the item may be borrowed during a call. What it does by
/// itself is in [`super::hand_item`].
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Hand(Item);

// The safety of all of these: the item is there, and what Rust holds of it goes when it does.
impl Hand {
    pub fn new(item: Item) -> Hand {
        Hand(item)
    }

    pub fn item(self) -> Item {
        self.0
    }

    /// In which way its kind does things
    pub(super) fn ways(self) -> &'static dyn Ways {
        match self.object().and_then(Object::whole_kind) {
            Some(Kind::Gun) => &OfGun,
            Some(Kind::Bolt | Kind::Grenade) => &OfMissile,
            Some(
                Kind::Device
                | Kind::SimpleDetector
                | Kind::AdvancedDetector
                | Kind::EliteDetector
                | Kind::ScientificDetector
                | Kind::Dosimeter
                | Kind::Flashlight,
            ) => &OfDevice,
            Some(Kind::Pda) => &OfPda,
            _ => &Usual,
        }
    }

    /// All that comes with the new state is done when this is back, and another state may have come after it.
    pub fn switch_to(self, state: u32) {
        self.ways().switch_to(self, state);
    }

    /// A motion for this state is over: `OnAnimationEnd`
    pub fn motion_over(self, state: u32) {
        let done = self.object().and_then(|object| unsafe { object.deed(Deed::of(What::MotionEnds, state, null_mut::<c_void>())) });
        if done.is_none() {
            self.motion_ends(state);
        }
    }

    /// Its `CGameObject`, null for a scope
    pub fn address(self) -> *mut crate::attached::host::Object {
        self.it().object.map_or(null_mut(), |object| object.address().cast())
    }

    pub fn pending(self, busy: bool) {
        self.state().set_pending(busy)
    }

    pub fn is_pending(self) -> bool {
        self.state().is_pending()
    }

    /// The motion belongs to the state it is in now.
    pub fn play(self, motion: &CStr) {
        self.play_so(motion, NOW, 1.0, true, false)
    }

    /// Nothing is left of the motion before it.
    pub fn play_first(self, motion: &CStr) {
        self.play_so(motion, NOW, 1.0, false, true)
    }

    /// For a state, as fast as `speed` says. `mixes`: the end of what came before is mixed in. `first`: but not in the model of
    /// the item.
    pub fn play_so(self, motion: &CStr, state: u32, speed: f32, mixes: bool, first: bool) {
        let state = if state == NOW { self.state().state } else { state };
        self.play_motion(motion, Play { mix: mixes, mix_item: !first, state, speed, end: 0.0 });
    }

    /// The motion at rest, that of the owner's steps if they are shown
    pub fn play_idle(self) {
        motions::play(self, Act::Idle);
    }

    /// `Holding`
    pub fn look(self, now: &mut Holding) {
        match self.object() {
            Some(object) => {
                unsafe { object.deed(Deed::of(What::Looks, 0, now)) };
            }
            None => (now.kind, now.state) = (motions::kind::SCOPE, self.state().state),
        }
    }

    /// Into the player's hands, if it is the player's.
    pub fn take(self) {
        if let Some(hands) = Hands::now().filter(|_| self.is_players()) {
            hands.take(self.on_screen());
        }
    }

    pub fn let_go(self) {
        if let Some(hands) = Hands::now() {
            hands.let_go_of(self.0);
        }
    }

    /// `g_fireParams`: from where and which way it is thrown or shoots
    pub(crate) fn aims(self) -> *const Pick {
        self.ways().aims(self, &mut self.it().pick);
        &raw const self.it().pick
    }

    /// `SendHiddenItem`
    pub(crate) fn is_put_away(self) {
        self.ways().hides(self);
    }

    /// `IsHidden`
    pub(crate) fn is_hidden(self) -> bool {
        self.state().state == super::holdable::HIDDEN
    }

    pub fn is_carried(self) -> bool {
        self.it().object.is_some_and(|object| object.parent().is_some())
    }

    pub fn visible(self, visible: bool) {
        if let Some(object) = self.it().object {
            object.show(visible);
        }
    }

    pub fn enabled(self, enabled: bool) {
        if let Some(object) = self.it().object {
            object.enable(enabled);
        }
    }
}

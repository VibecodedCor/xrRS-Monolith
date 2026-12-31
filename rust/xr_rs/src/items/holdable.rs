//! What can be in the hands and is Rust as a whole ([`crate::whole`]): its hand, what it keeps besides, and what it asks of the game.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on things of C++.

use super::hand_calls::Hand;
use super::in_hands::InHands;
use super::item::Item;
use crate::crews::is_alive;
use crate::engine_cpp;
use crate::engine_device::data;
use crate::math::Vec3;
use crate::object::{Kind as Part, Object};
use crate::reactions::bone_effects;
use crate::reactions::effects::FOREVER;
use crate::game_server::events::ev;
use crate::graphics::scene::Scene;
use super::motions::Holding;
use crate::whole::{Deed, Me, What};
use crate::zones::speed_of;
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;

/// What such a thing hears for its hands' sake: each has to have it in its own [`Whole::WANTS`](crate::whole::Whole::WANTS).
pub(crate) const WANTS: u32 =
    What::Reads.bit() | What::Drawn.bit() | What::BeforeTaken.bit() | What::BeforeLetGo.bit() | What::AfterLetGo.bit();

/// What every thing for the hands does then, `CHudItemObject`, after or before the thing to carry that it is
pub(crate) unsafe fn usual(me: Me, deed: Deed) -> bool {
    let hand = Hand::of(me.object).expect("something for the hands");
    let to_hands = || me.object.deed(Deed::of(What::FollowsHands, 0, null_mut::<c_void>()));
    match deed.what {
        What::Reads => {
            me.before(deed);
            hand.read(deed.text());
        }
        What::Frame => {
            me.before(deed);
            hand.frame();
        }
        What::Drawn => {
            to_hands();
            if hand.is_drawn((*deed.with().cast::<Scene>()).is_of_hands()) {
                me.before(deed);
            }
        }
        What::ToBag => {
            me.before(deed);
            hand.switch_to(HIDDEN);
        }
        What::Event => {
            me.before(deed);
            if deed.which == u32::from(ev::WPN_STATE_CHANGE) {
                let state = deed.packet().r_u8().unwrap_or_default();
                let mut before = hand.state().state;
                me.object.deed(Deed::of(What::StateComes, state.into(), &raw mut before));
            }
        }
        What::BeforeTaken => {
            me.before(deed);
            hand.stop();
        }
        What::BeforeLetGo => {
            hand.is_dropped();
            to_hands();
            me.before(deed);
        }
        What::AfterLetGo => {
            hand.is_loose();
            me.before(deed);
        }

        What::StateComes => hand.enters(deed.which, *deed.answer::<u32>()),
        What::MotionEnds => hand.motion_ends(deed.which),
        What::Looks => hand.tell_holding(&mut *deed.answer::<Holding>()),
        What::FollowsHands => {
            Item::follow_hands(Item::of(me.object).expect("something to carry"));
        }
        What::Raised => {}
        What::Key => return false,
        _ => return me.before(deed),
    }
    true
}

/// `CHUDState::EHudStates` that all of them have
pub const IDLE: u32 = 0;
pub const HIDDEN: u32 = 3;

/// `ESoundTypes`: what others who hear it take it for
pub mod heard {
    /// `sg_SourceType`: what the sound itself says
    pub const AS_IT_SAYS: u32 = u32::MAX;
    pub const ITEM_HIDING: u32 = 0x4100_0000;
    pub const WEAPON_RECHARGING: u32 = 0x8004_0000;
}

/// `BI_NONE`
const NO_BONE: u16 = u16::MAX;
/// `kWPN_FIRE`
pub const FIRE: u32 = 30;
/// `CMD_START` and `CMD_STOP`
pub const PRESSED: u32 = 1 << 0;
pub const RELEASED: u32 = 1 << 1;

/// A thing that can be in the hands. As with [`Me`], nothing of it may be borrowed while the game is asked.
#[derive(Clone, Copy)]
pub struct Held {
    object: Object,
    pub hand: Hand,
    pub state: *mut InHands,
    pub item: *mut Item,
    own: *mut c_void,
    free: unsafe fn(*mut c_void),
}

impl Held {
    /// For a thing that is just made. It keeps `own` until [`Held::ends`].
    pub unsafe fn new<T>(me: Me, own: T) -> Held {
        Held { free: |own| drop(Box::from_raw(own.cast::<T>())), ..Held::with(me, Box::into_raw(Box::new(own)).cast()) }
    }

    /// The same, if `own` is not its to end
    pub unsafe fn with(me: Me, own: *mut c_void) -> Held {
        let hand = Hand::made(Some(me.object));
        let item = Item::of(me.object).expect("something to carry");
        Held { object: me.object, hand, state: hand.state(), item, own, free: |_| () }
    }

    /// Nobody uses it any more: the thing is gone.
    pub(crate) unsafe fn ends(self) {
        self.hand.goes();
        (self.free)(self.own);
    }

    pub fn own<T>(self) -> *mut T {
        self.own.cast()
    }

    // ---- its state ----

    pub unsafe fn is_hidden(self) -> bool {
        (*self.state).state == HIDDEN
    }

    /// `SetState`: it is in this one, without a word.
    pub unsafe fn set_state(self, state: u32) {
        let now = (*data()).time.global_ms;
        (*self.state).state = state;
        ((*self.state).since, (*self.state).step_since) = (now, now);
    }

    /// `SetState` and `SetNextState`
    pub unsafe fn stay_in(self, state: u32) {
        self.set_state(state);
        (*self.state).next_state = state;
    }

    /// `heard_as`: of [`heard`]
    pub unsafe fn add_sound(self, section: &CStr, line: &CStr, alias: &CStr, heard_as: u32) {
        self.hand.add_sound_as(section, line, alias, false, heard_as);
    }

    // ---- its particles ----

    pub unsafe fn begin_effects(self, name: &CStr, bone: Option<u16>, millis: i32, stops: bool) {
        let left = if stops { millis as u32 } else { FOREVER };
        bone_effects::show(self.object, name, bone.unwrap_or(NO_BONE), self.object.id(), left);
    }

    pub unsafe fn end_effects(self, name: &CStr) {
        bone_effects::hide(self.object, name);
    }

    /// They go along with who has it.
    pub unsafe fn drift_effects(self) {
        let owner = self.object.parent().filter(|owner| owner.is(Part::PhysicsShellHolder));
        bone_effects::drift(self.object, match owner { Some(owner) => speed_of(owner), None => Vec3::ZERO });
    }

    // ---- others ----

    pub unsafe fn time(self) -> u32 {
        engine_cpp::time(engine_cpp::Which::Game)
    }

    pub unsafe fn is_alive(self, who: Object) -> bool {
        who.is(Part::EntityAlive) && is_alive(who)
    }
}

crate::rules::ffi::exports! {
    /// Nobody sees it in the hands.
    fn xr_rs_held_is_hidden(object: Object) -> bool {
        object.held().is_none_or(|held| held.is_hidden())
    }
}

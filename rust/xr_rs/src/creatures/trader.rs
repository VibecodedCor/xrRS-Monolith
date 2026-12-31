//! Traders, who talk, move and take things as scripts tell them. From `ai/trader/ai_trader.cpp` and `ai/trader/trader_animation.cpp`.

use super::put;
use crate::conversations::Talks;
use crate::levels;
use crate::scheduler::Planned;
use crate::entities::fields::ALifeTraderAbstractFields;
use crate::game_server::events::ev;
use crate::graphics::hands::{self as models, Blend, Instance, Moves};
use crate::handles::{Sound, ONCE};
use crate::items::bag::Carried;
use crate::items::owner::Owner;
use crate::items::prices::{all_there, SELLS};
use crate::math::{angle, Matrix, Vec3};
use crate::mutants::settings::needed;
use crate::object::{Kind, Object};
use crate::scripts::listeners::Event;
use crate::scripts::owners::Carrier;
use crate::scripts::people::is_scripted;
use crate::scripts::player::trader_of;
use crate::things::bits;
use crate::whole::{Deed, Me, What, Whole};
use core::cell::{Cell, RefCell};
use core::ffi::{c_char, c_void, CStr};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// `MotionID::invalidate`
const NONE: u32 = u32::MAX;
/// `ESoundTypes`
const SOUND_TYPE_WORLD: u32 = 1 << 27;
/// `ALife::eRelationTypeDummy`
const NO_RELATION: u32 = u32::MAX;

/// `CAI_Trader`. The rig looks at the first two: oracle/rules/creatures_faces.h. Scripts come back to him while they are told something, so all that changes then is in cells.
#[repr(C)]
pub struct Trader {
    /// The motions that play, [`NONE`] if they are over. Whoever moves the bones on says so, in any thread.
    body: AtomicU32,
    head: AtomicU32,
    /// He has ever had a motion of the body.
    has_moved: Cell<bool>,
    /// What he says
    voice: RefCell<Option<Sound>>,
    pub(crate) talks: Talks,
    me: Me,
}

impl Trader {
    /// `CTraderAnimation::reinit`
    fn be_fresh(&self) {
        self.body.store(NONE, Relaxed);
        self.head.store(NONE, Relaxed);
        self.has_moved.set(false);
        self.voice.replace(None);
    }

    unsafe fn moves(&self) -> Moves {
        models::moves(self.me.model())
    }

    unsafe fn play(&self, which: &AtomicU32, name: *const c_char) {
        let motion = models::motion(self.moves(), name);
        assert!(motion != NONE, "a trader has no motion {:?}", CStr::from_ptr(name));
        which.store(motion, Relaxed);
        models::play_told(self.moves(), motion, true, motion_ends, (which as *const AtomicU32).cast_mut().cast());
    }

    /// `set_animation`
    unsafe fn move_body(&self, name: *const c_char) {
        self.has_moved.set(true);
        self.play(&self.body, name);
    }

    unsafe fn say(&self, line: &CStr) {
        self.hush();
        let voice = Sound::of_kind(line, SOUND_TYPE_WORLD);
        voice.play_by(self.me.object.address(), ONCE);
        self.voice.replace(Some(voice));
    }

    /// `remove_sound`
    fn hush(&self) {
        if let Some(voice) = self.voice.take() {
            if voice.plays() {
                voice.stop();
            }
        }
    }

    /// None if he says nothing, or else whether it is still heard
    fn speaks(&self) -> Option<bool> {
        self.voice.borrow().as_ref().map(Sound::plays)
    }

    /// `CTraderAnimation::update_frame`: his motions and lines come from scripts, one after the other.
    unsafe fn go_on(&self) {
        let object = self.me.object;
        match self.speaks() {
            Some(true) => {
                if let Some(voice) = &*self.voice.borrow() {
                    voice.move_to(&object.position());
                }
            }
            Some(false) => {
                object.tell(Event::TraderSoundEnd, ());
                self.hush();
            }
            None => {}
        }
        if self.body.load(Relaxed) == NONE {
            object.tell(Event::TraderBody, ());
            if self.has_moved.get() {
                self.head.store(NONE, Relaxed);
            }
        }
        if self.head.load(Relaxed) == NONE && self.speaks() == Some(true) {
            object.tell(Event::TraderHead, ());
        }
    }
}

/// How his head turns to look at somebody
fn look_at(form: &Matrix, whom: Vec3) -> Matrix {
    let heading = whom.sub(form.c).h();
    let turn = angle::normalize_signed(heading - form.hpb().0);
    let bend = if turn > 0.0 { -turn.abs() } else { turn.abs() };
    Matrix::from_hpb(0.0, -bend, 0.0)
}

/// `BoneCallback`: any thread may ask. SAFETY: the head of a trader, tied to him
unsafe extern "C-unwind" fn turn_head(bone: *mut Instance) {
    let trader = &*(*bone).callback_param().cast::<Trader>();
    let turn = look_at(&trader.me.object.place(), super::played().position());
    let place = Instance::matrices(bone).0;
    *place = (*place).mul_43(&turn);
}

/// A motion is over. SAFETY: whom it tells is one of the two of the trader whose model this is.
unsafe extern "C-unwind" fn motion_ends(blend: *mut Blend) {
    (*(*blend).callback_param.cast::<AtomicU32>()).store(NONE, Relaxed);
}

impl Whole for Trader {
    const IS: u32 = 0;

    const WANTS: u32 = What::Reads.bit() | What::BeginsAgain.bit();

    unsafe fn new(me: Me) -> Trader {
        Trader { body: AtomicU32::new(NONE), head: AtomicU32::new(NONE), has_moved: Cell::new(false), voice: RefCell::new(None), talks: Talks::new(me.object, false), me }
    }

    unsafe fn does(it: *mut Trader, deed: Deed) -> bool {
        let it = &*it;
        let me = it.me;
        let object = me.object;
        if deed.what == What::Struck {
            return true; // nothing hurts him so
        }
        if !me.usual(deed) {
            return false;
        }
        match deed.what {
            What::Reads => {
                let (health, most) = me.with_section_of_game(deed.text(), |section| (needed(section, c"Health"), needed::<f32>(section, c"max_item_mass")));
                super::set_health(object, health);
                let bag = Owner::bag(own(object));
                bag.max_weight().set(most * 1000.0);
                bag.weigh();
            }
            What::BeginsAgain => it.be_fresh(),
            What::Comes => {
                me.show(true, true);
                Owner::has_money(own(object), me.record(deed).of::<ALifeTraderAbstractFields>().money, false);
                let model = me.model();
                models::tie(model, models::find(model, c"bip01_head".as_ptr()), models::CUSTOM, turn_head, (&raw const *it).cast_mut().cast(), false);
                Planned::set_pace(object.planned(), 100, 2500);
            }
            What::Frame => {
                if !(is_scripted(object) || levels::plays_ordered_motion(object)) {
                    it.go_on();
                }
            }
            What::Event => match deed.which as u16 {
                ev::TRADE_BUY | ev::TAKE => takes(me, deed),
                ev::TRADE_SELL | ev::REJECT => gives(me, deed),
                _ => {}
            },
            _ => {}
        }
        true
    }
}

/// What he has as somebody who carries things
unsafe fn own(trader: Object) -> *mut Owner {
    Owner::of(trader).expect("a trader carries things")
}

unsafe fn takes(me: Me, deed: Deed) {
    let id = deed.packet().r_u16().expect("a trader is not told what he gets");
    let bag = Owner::bag(own(me.object));
    if let Some(thing) = me.find(id).filter(|thing| bag.can_take(Carried::of(*thing))) {
        me.hold(thing, true, false);
        bag.comes(Carried::of(thing), true, false);
    } else {
        let mut packet = super::event(ev::REJECT, me.object.id());
        put(packet.w_u16(id));
        super::send(packet);
    }
}

unsafe fn gives(me: Me, deed: Deed) {
    let packet = deed.packet();
    let id = packet.r_u16().expect("a trader is not told what he gives");
    let Some(thing) = me.find(id) else {
        return;
    };
    let goes_soon = !packet.r_eof() && packet.r_u8().is_ok_and(|soon| soon != 0);
    let bits = &raw mut (*thing.state()).bits;
    *bits = if goes_soon { *bits | bits::GOES_SOON } else { *bits & !bits::GOES_SOON };
    Owner::bag(own(me.object)).goes(Carried::of(thing), goes_soon, deed.which as u16 == ev::TRADE_SELL || goes_soon);
}

// ---- what C++ and scripts ask him ----

/// `XrRsScriptAct`: a script or a dialog tells him to move or to speak.
pub(crate) unsafe fn act(trader: *const c_void, what: u32, name: *const c_char, head: *const c_char) {
    let trader = &*trader.cast::<Trader>();
    match what {
        0 => trader.move_body(name),
        1 => trader.play(&trader.head, name),
        2 => {
            trader.hush();
            trader.play(&trader.head, head);
            trader.say(CStr::from_ptr(name));
        }
        3 => {
            trader.say(CStr::from_ptr(name));
            trader.head.store(NONE, Relaxed);
        }
        _ => trader.hush(),
    }
}

/// `tfGetRelationType`: how he sees somebody
#[no_mangle]
pub(crate) unsafe fn relation(me: Object, to: Object) -> u32 {
    if to.is(Kind::InventoryOwner) && !to.is(Kind::BaseMonster) {
        if let (Some(he), Some(other)) = (Carrier::of(me), Carrier::of(to)) {
            let relation = he.relation(&other);
            if relation != NO_RELATION {
                return relation;
            }
        }
    }
    me.as_living().relation(&to.as_living()) as u32
}

impl Trader {
    /// `AllowItemToTrade`: whoever loots a dead trader can have it all.
    pub(crate) unsafe fn offers(&self, thing: Object) -> bool {
        let me = self.me.object;
        super::health(me) <= 0.0 || (!thing.is(Kind::Pda) && (*trader_of(me)).trades(all_there(), SELLS, CStr::from_ptr(thing.section().c_text())))
    }

    /// `g_WeaponBones`: the left hand and two of the right one
    pub(crate) unsafe fn hands(&self) -> [i32; 3] {
        let model = self.me.model();
        [c"bip01_l_finger1", c"bip01_r_hand", c"bip01_r_finger2"].map(|name| i32::from(models::find(model, name.as_ptr())))
    }
}

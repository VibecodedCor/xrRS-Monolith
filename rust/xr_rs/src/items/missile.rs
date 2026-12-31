//! What is thrown by hand, Rust as a whole ([`crate::whole`]): grenades and bolts, from `CMissile`, `CGrenade` and `CBolt`. The one in the
//! hands gets another one of its section that flies in its place, and is destroyed itself then. The rules are in [`crate::gear::throws`],
//! the numbers in [`super::thrown`], and what an explosion does in [`super::explosion`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on things of C++.

use crate::engine_device::spaces::hands_space;
use crate::items::hand_calls::Hand;
use crate::items::hud_item::Pick;
use crate::items::hand_calls::Ways;
use crate::items::hud_item::Kind as Sort;
use crate::items::{holdable, holder};
use super::bag::{BagKept, Carried};
use super::carried::CAN_TAKE;
use super::explosion::{self, ground};
use super::explosive::{self, Explosion};
use super::hand_calls::At;
use super::on_screen::Hands;
use super::holdable::{heard, Held, FIRE, PRESSED};
use super::item::Item;
use super::thrown::{Grenade, Thrown, NEVER};
use crate::engine_device::data;
use crate::entities::for_game;
use crate::entities::fields::ALifeObjectFields;
use crate::game_object::wants_to_go;
use crate::game_server::events::ev;
use crate::gear::throws::{self, state, NONE};
use crate::graphics::hands as models;
use crate::interface::overlay::xr_rs_overlay_ahead;
use crate::interface::hud_page::{xr_rs_throw_force_draw, xr_rs_throw_force_make};
use crate::math::Vec3;
use crate::mutants::beast::{self, Beast};
use crate::object::{Kind as Part, Object};
use crate::physics::hands::{self as bodies, Contact, Toucher};
use crate::physics::mover::Mover;
use crate::ragdoll::support;
use crate::scripts::bind::offer::{offer, overload, New, Pointer, Text};
use crate::scripts::game_class::{game_class, GameClass};
use crate::scripts::lua::State;
use crate::scripts::calls::Function;
use crate::scripts::gear::{put, Table};
use crate::scripts::listeners::there;
use crate::scripts::records::GameObject;
use crate::solids;
use crate::text_and_console::settings::say;
use crate::player::Player;
use crate::stalkers::parts::Parts;
use crate::whole::{everybody, is, Deed, Kind, Me, What, Whole};
use core::ffi::{c_void, CStr};
use core::ptr::{null, null_mut};
use std::ffi::CString;

/// `kWPN_NEXT` and `kWPN_ZOOM`
const NEXT: u32 = 29;
const ZOOM: u32 = 31;
/// `inventory_space.h`
const GRENADE_SLOT: u16 = 4;
const BOLT_SLOT: u16 = 6;
/// `CSE_ALifeObject::flCanSave`
const CAN_SAVE: u32 = 1 << 9;
/// `default_k_w`
const USUAL_SPIN_RESISTANCE: f32 = 0.05;

/// What only a grenade has
struct Charge {
    rules: Grenade,
    /// What it has touched
    material: CString,
    /// The function of a script to call when it explodes
    script: CString,
    blast: explosive::Charge,
    /// The mutant that holds it in the air and lets go of it when it is gone
    beast: *const Beast,
}

#[repr(C)]
pub struct Missile {
    /// C++ reads it.
    pub seen: Thrown,
    me: Me,
    held: Held,
    /// Not to be seen once it flies
    bones: Vec<CString>,
    /// `m_fake_missile`: the one that will fly
    flies: Option<Object>,
    /// The frames in which its sounds and itself were put where it is
    sounds_in: u32,
    placed_in: u32,
    /// Who has just thrown it. It does not touch them.
    thrown_by: Option<Object>,
    grenade: Option<Box<Charge>>,
}

pub(crate) fn missile(object: Object) -> Option<*mut Missile> {
    object.whole()
}

/// `CBolt`
pub(crate) fn is_bolt(thing: Object) -> bool {
    thing.whole_kind() == Some(crate::whole::Kind::Bolt)
}

/// What Rust has of a grenade
pub(crate) fn grenade(thing: Object) -> Option<*mut Missile> {
    thing.whole::<Missile>().filter(|_| thing.whole_kind() == Some(crate::whole::Kind::Grenade))
}

/// The grenade explodes.
pub(crate) fn is_exploding(thing: Object) -> bool {
    grenade(thing).is_some_and(|it| Missile::explodes(it))
}

impl Missile {
    /// `DiscardState` of a grenade
    pub(crate) unsafe fn calms_down(it: *mut Missile) {
        let mut before = Missile::state(it);
        if before == state::READY || before == state::THROW {
            Missile::state_comes(it, Deed::of(What::StateComes, state::IDLE, &raw mut before));
        }
    }

    /// `Initiator` of a grenade
    pub(crate) unsafe fn initiator(it: *const Missile) -> u16 {
        (*it).grenade.as_ref().map_or(u16::MAX, |charge| (*charge.blast.at()).blast.by)
    }

    unsafe fn state(it: *mut Missile) -> u32 {
        (*(*it).held.state).state
    }

    fn is_bolt(&self) -> bool {
        self.grenade.is_none()
    }

    unsafe fn is_players(it: *mut Missile) -> bool {
        (*it).me.object.parent().is_some_and(|who| who.is(Part::Actor))
    }

    /// What is carried with it, if somebody has it
    unsafe fn bag<'a>(it: *mut Missile) -> Option<&'a BagKept> {
        (*(*it).held.item).bag.as_ref()
    }

    /// `DestroyObject`
    unsafe fn leaves(it: *mut Missile) {
        let object = (*it).me.object;
        if object.is_local() {
            wants_to_go(object);
        }
    }

    /// `_G.CBolt__State`: whether bolts are gone once this player has thrown them. `None` if nobody says so
    unsafe fn counts_bolts(it: *mut Missile) -> Option<bool> {
        if (*(*it).held.item).bag.is_null() || !Missile::is_players(it) {
            return None;
        }
        let player = (*it).me.object.parent()?;
        Function::find_for::<bool>(b"_G.CBolt__State").map(|script| script.ask((f64::from(player.id()),)))
    }

    // ---- its states ----

    /// `OnStateSwitch`
    unsafe fn enters(it: *mut Missile, state: u32, before: u32) {
        let hand = (*it).held.hand;
        match state {
            state::SHOWING => {
                hand.take();
                hand.pending(true);
                hand.play_first(c"anm_show");
                hand.sound(c"sndShow", At::Owner);
            }
            state::IDLE => {
                hand.pending(false);
                hand.play_idle();
            }
            state::HIDING if before != state::HIDING && hand.is_carried() => {
                hand.pending(true);
                hand.play(c"anm_hide");
                hand.sound(c"sndHide", At::Owner);
            }
            state::HIDDEN => {
                hand.stop();
                if hand.is_carried() {
                    hand.visible(false);
                    hand.enabled(false);
                }
                hand.pending(false);
            }
            state::THROW_START => {
                hand.pending(true);
                (*it).seen.force = (*it).seen.force_min;
                hand.play(c"anm_throw_begin");
                hand.sound(c"sndCheckout", At::Middle);
            }
            state::READY => hand.play(c"anm_throw_idle"),
            state::THROW => {
                hand.pending(true);
                (*it).seen.throws = false;
                hand.play(c"anm_throw");
                hand.sound(c"sndThrow", At::Middle);
            }
            state::THROW_END => {
                Missile::has_left(it);
                hand.switch_to(state::SHOWING);
            }
            _ => {}
        }
    }

    unsafe fn state_comes(it: *mut Missile, deed: Deed) {
        let before = *deed.answer::<u32>();
        (*it).me.usual(deed);
        Missile::enters(it, deed.which, before);
    }

    /// The one that flies has left the hands, and the one in them goes too if they are counted.
    unsafe fn has_left(it: *mut Missile) {
        if !(*it).seen.is_away {
            return;
        }
        solids::drop_shell((*it).me.solid);
        if (*it).is_bolt() {
            if Missile::counts_bolts(it) != Some(true) {
                (*it).seen.is_away = false;
                return;
            }
        } else {
            (*it).seen.ends_at = NEVER;
        }
        if Missile::next_in_hands(it) {
            (*it).seen.is_away = false;
        }
        Missile::leaves(it);
    }

    /// `PutNextToSlot`: the next one of these. False if a script gives something else.
    unsafe fn next_in_hands(it: *mut Missile) -> bool {
        let object = (*it).me.object;
        let Some(bag) = Missile::bag(it) else {
            say(format!("! PutNextToSlot : m_pInventory = NULL [{}][{}]", object.id(), (*data()).frame));
            return false;
        };
        let own = Carried::of(object);
        bag.to_bag(own, false);
        let holder = object.parent().expect("somebody has thrown it");
        holder.send_event(ev::ITEM_TO_RUCK, |packet| packet.w_u16(object.id()).expect("a number"));
        if !holder.is(Part::InventoryOwner) || (*(*it).held.item).bag.is_null() {
            return false;
        }

        let kind = (*it).me.kind;
        let same_kind = |thing: Carried| Some(thing).filter(|thing| thing.is_there() && thing.object().whole_kind() == Some(kind));
        let slot = if (*it).is_bolt() { BOLT_SLOT } else { GRENADE_SLOT };
        let Some(mut next) = same_kind(bag.same(own)).or_else(|| same_kind(bag.for_slot(slot, own))) else { return true };
        // What a script wants to be in the hands instead of this one
        if let Some(script) = Function::find_for::<Pointer<GameObject>>(b"_g.CMissile__PutNextToSlot") {
            let given: Pointer<GameObject> = script.ask((next.object().for_scripts(),));
            match there(given.0).filter(|given| given.whole_kind() == Some(kind)) {
                Some(given) => next = Carried::of(given),
                None => return false,
            }
        }
        let slot = next.own_slot();
        if bag.to_slot(slot, next, true, false) {
            let thing = next.object();
            thing.parent().expect("it is in a bag").send_event(ev::ITEM_TO_SLOT, |packet| {
                let told = packet.w_u16(thing.id()).and_then(|()| packet.w_u16(slot)).and_then(|()| packet.w_u8(0)); // it is to be in use
                told.expect("three numbers");
            });
            bag.use_slot(slot);
        }
        true
    }

    /// `OnAnimationEnd`
    unsafe fn motion_ended(it: *mut Missile, deed: Deed) {
        let hand = (*it).held.hand;
        match deed.which {
            state::HIDING => hand.visible(false),
            state::SHOWING => hand.visible(true),
            state::THROW_START if (*it).flies.is_none() && !(*it).me.object.parent().is_some_and(|holder| holder.is(Part::Missile)) => {
                Missile::prepares(it);
            }
            _ => {}
        }
        match throws::after_animation(deed.which, (*it).seen.throws, !(*it).is_bolt()) {
            NONE => {
                (*it).me.usual(deed);
            }
            next => hand.switch_to(next),
        }
    }

    unsafe fn hears_key(it: *mut Missile, deed: Deed) -> bool {
        let is_down = *deed.answer::<u32>() & PRESSED != 0;
        if (*it).me.usual(deed) {
            return true;
        }
        match deed.which {
            FIRE | ZOOM => {
                let holds = deed.which == ZOOM;
                if holds {
                    xr_rs_throw_force_make();
                }
                let next = (*it).seen.key(Missile::state(it), holds, is_down);
                if next != NONE {
                    (*it).held.hand.switch_to(next);
                }
                true
            }
            NEXT if !(*it).is_bolt() => {
                if let Some(bag) = Missile::bag(it).filter(|_| is_down) {
                    bag.change_grenade();
                }
                true
            }
            _ => false,
        }
    }

    // ---- the throw ----

    /// `spawn_fake_missile`: the server makes the one that will fly. It is not saved.
    unsafe fn prepares(it: *mut Missile) {
        let object = (*it).me.object;
        if object.goes() {
            return;
        }
        let record = object.make_supply(object.section().c_str().unwrap_or_default()).expect("another one like this");
        record.of::<ALifeObjectFields>().flags &= !CAN_SAVE;
        for_game::send(record.address());
    }

    /// `throw_force`: how hard somebody throws this
    unsafe fn force_of(&self, who: Object) -> f32 {
        let usual = if self.seen.usual_force { self.seen.force_const } else { self.seen.force };
        if let Some(player) = Player::of(who) {
            player.throw_force(self.me.object, usual)
        } else if let Some(him) = Parts::of(who) {
            him.throw_force()
        } else {
            usual
        }
    }

    /// `Throw`
    unsafe fn throws(it: *mut Missile) {
        let Some(flies) = (*it).flies.and_then(missile) else { return };
        if !(*it).is_bolt() && (*it).seen.is_away {
            return;
        }
        let me = (*it).me;
        let object = me.object;
        let holder = object.parent().expect("somebody throws it");
        let now = (*data()).time.global_ms;
        let after = (*it).seen.ends_after;
        if (*it).is_bolt() {
            if Missile::counts_bolts(it) == Some(false) {
                (*(*flies).held.item).thing.set(CAN_TAKE, false);
            }
            (*flies).seen.end_in(now, throws::bolt_delay(after, bodies::time_factor()));
        } else {
            (*flies).seen.end_in(now, after);
            if let Some(blast) = Missile::blast(flies) {
                (*blast).blast.by = holder.id();
            }
        }

        let (from, dir) = if holder::holds(holder, object) {
            holder::aim(holder)
        } else {
            let place = object.place();
            (place.c, place.k)
        };
        (*it).seen.aims(from, dir);
        let force = holder::throw_force(holder, object, &(*it).seen);
        (*it).seen.hand_over(&mut (*flies).seen, force);
        if object.is_local() {
            let id = (*flies).me.object.id();
            object.send_event(ev::REJECT, |packet| packet.w_u16(id).expect("a number"));
        }

        if (*it).is_bolt() {
            Missile::prepares(it);
        } else {
            (*flies).me.work(true);
        }
        (*it).seen.is_away = true;
    }

    /// `activate_physic_shell` of the one that flies: false if this one just falls.
    pub(crate) unsafe fn flies(it: *mut Missile) -> bool {
        let me = (*it).me;
        let object = me.object;
        if !object.parent().is_some_and(|holder| holder.is(Part::Missile)) {
            return false;
        }
        let who = object.root();
        let spins = who.is(Part::InventoryOwner) && !who.is(Part::Stalker); // those aim
        let start = (*it).seen.start;
        object.set_place(start);
        let feet = Some(who).filter(|who| who.is(Part::EntityAlive)).and_then(|who| support::of(who).as_ref());
        let walks = feet.map_or(Vec3::ZERO, |feet| Mover::own_speed(feet.mover));
        let (speed, spin) = (*it).seen.launch(walks, spins, &mut *everybody().random_unlocked());

        let body = solids::make_shell(me.solid);
        bodies::launch(body, &start, &speed, &spin);
        bodies::trace(body);
        (*it).thrown_by = Some(who).filter(|who| who.is(Part::EntityAlive));
        bodies::hear_touch(body, true, passes_thrower);
        bodies::resist_air(body, 0.0, 0.0);
        bodies::keep_speed(body, 1.0, 1.0);

        let model = me.model();
        if (*it).seen.force != 0.0 {
            for bone in &(*it).bones {
                let bone = models::find(model, bone.as_ptr());
                if bone != u16::MAX && models::is_seen(model, bone) {
                    models::show(model, bone, false, true);
                }
            }
        }
        models::calculate_anew(model);
        true
    }

    /// It has its body and nobody holds it any more.
    pub(crate) unsafe fn is_loose(it: *mut Missile) {
        let Some(body) = (*it).me.object.body() else { return };
        if (*it).is_bolt() {
            bodies::resist_air(body, 0.0001, USUAL_SPIN_RESISTANCE);
        } else {
            bodies::hear_touch(body, true, grenade_touches);
        }
    }

    // ---- a grenade ----

    /// `CGrenade::IsExploding`
    fn explodes(it: *mut Missile) -> bool {
        // SAFETY: the explosion is there as long as the grenade.
        unsafe { Missile::blast(it).is_some_and(|blast| explosion::is_going_on(blast)) }
    }
    pub(super) unsafe fn blast(it: *const Missile) -> Option<*mut Explosion> {
        (*it).grenade.as_ref().map(|grenade| grenade.blast.at())
    }

    /// A mutant that holds it in the air need not do so any more.
    unsafe fn tells_beast(it: *mut Missile) {
        let beast = (*it).grenade.as_mut().map_or(null(), |grenade| core::mem::replace(&mut grenade.beast, null()));
        if !beast.is_null() {
            beast::drops_grenade(beast, (*it).me.object);
        }
    }

    /// `Destroy`: its time is over.
    unsafe fn is_over(it: *mut Missile) {
        let Some(blast) = Missile::blast(it) else { return Missile::leaves(it) };
        Missile::tells_beast(it);
        let object = (*it).me.object;
        explosion::announce(blast, object, object.position(), ground(object));
    }

    /// `ContactUpdateCL`: one that goes off as soon as it touches something
    unsafe fn goes_off(it: *mut Missile) {
        let object = (*it).me.object;
        let Some(grenade) = (*it).grenade.as_mut() else { return };
        if !grenade.rules.goes_off() {
            return;
        }
        let at = grenade.rules.position;
        if let Some(body) = object.body() {
            bodies::set_speed(body, &Vec3::ZERO);
            bodies::set_spin(body, &Vec3::ZERO);
            bodies::hear_touch(body, false, grenade_touches);
            bodies::wake(body, false);
        }
        object.set_position(at);
        Missile::is_over(it);
    }

    // ---- the rest ----

    unsafe fn read(it: *mut Missile, name: &CStr) {
        let Missile { me, held, .. } = &*it;
        for (line, alias, heard_as) in [
            (c"snd_draw", c"sndShow", heard::ITEM_HIDING),
            (c"snd_holster", c"sndHide", heard::ITEM_HIDING),
            (c"snd_throw", c"sndThrow", heard::ITEM_HIDING),
            (c"snd_checkout", c"sndCheckout", heard::WEAPON_RECHARGING),
        ] {
            if me.with_section_of_game(name, |from| from.ask_text(line, false).is_some()) {
                held.add_sound(name, line, alias, heard_as);
            }
        }
        (*it).bones = me.with_section_of_game(name, |from| (*it).seen.read(from));
        if (*it).is_bolt() {
            return;
        }
        if let Some(blast) = Missile::blast(it) {
            explosion::read(blast, name);
        }
        if let Some(grenade) = (*it).grenade.as_mut() {
            grenade.script = me.with_section_of_game(name, |from| grenade.rules.read(from));
        }
    }

    unsafe fn comes(it: *mut Missile, deed: Deed) -> bool {
        let me = (*it).me;
        let is_there = me.usual(deed);
        (*it).placed_in = u32::MAX;
        (*it).seen.spawned();
        if let Some(blast) = Missile::blast(it) {
            let size = me.object.bounds().map_or(Vec3::ZERO, |bounds| bounds.max.sub(bounds.min));
            (*blast).blast.size = Vec3::splat(throws::explosion_size(size));
            (*it).seen.is_away = false;
        }
        is_there
    }

    unsafe fn goes(it: *mut Missile, deed: Deed) {
        Missile::tells_beast(it);
        (*it).me.usual(deed);
        (*it).flies = None;
        if let Some(blast) = Missile::blast(it) {
            (*blast).forget();
        }
    }

    /// `OnH_B_Independent`
    unsafe fn is_let_go(it: *mut Missile, deed: Deed) {
        let object = (*it).me.object;
        (*it).me.usual(deed);
        if deed.which == 0 {
            if let Some(body) = object.body() {
                bodies::resist_air(body, 0.0, 0.0);
                bodies::keep_speed(body, 1.0, 1.0);
            }
            if Missile::state(it) == state::THROW {
                say("Throw on reject");
                Missile::throws(it);
            }
        }
        if (*it).seen.ends_at == 0 {
            Missile::leaves(it);
        }
    }

    unsafe fn frame(it: *mut Missile, deed: Deed) {
        let Missile { me, held, .. } = &*it;
        let (me, held) = (*me, *held);
        me.usual(deed);
        held.hand.gets_bored(true);
        let is_players = Missile::is_players(it);
        if Missile::state(it) == state::READY && (*it).seen.waits((*data()).time.delta_ms, is_players) {
            held.hand.switch_to(state::THROW);
        }
        let frame = (*data()).frame;
        if core::mem::replace(&mut (*it).sounds_in, frame) != frame {
            // They go with its middle, and that of the throw with the one that flies.
            held.hand.move_sounds(me.object.center().unwrap_or(me.object.position()));
            if let Some(flies) = (*it).flies {
                held.hand.move_sound(c"sndThrow", flies.position());
            }
        }
        if !(*it).is_bolt() {
            if let Some(blast) = Missile::blast(it) {
                explosion::frame(blast, me.object);
            }
            Missile::goes_off(it);
        }
    }

    /// `OnEvent`: it gets the one that flies and lets go of it.
    unsafe fn hears(it: *mut Missile, deed: Deed) {
        const SHORT: &str = "the event of a missile is too short";
        let me = (*it).me;
        me.usual(deed);
        let packet = deed.packet();
        let event = deed.which as u16;
        if event == ev::TAKE {
            let thing = me.find(packet.r_u16().expect(SHORT)).filter(|thing| thing.is(Part::Missile));
            (*it).flies = thing;
            if let Some(thing) = thing {
                me.hold(thing, true, false);
                thing.set_position(me.object.position());
            }
        } else if event == ev::REJECT {
            let id = packet.r_u16().expect(SHORT);
            if (*it).flies.is_some_and(|flies| flies.id() == id) {
                (*it).flies = None;
                (*me.object.state()).is_forced = true;
            }
            if let Some(thing) = me.find(id).filter(|thing| thing.is(Part::Missile)) {
                me.hold(thing, false, !packet.r_eof() && packet.r_u8().expect(SHORT) != 0);
            }
        }
        if let Some(blast) = Missile::blast(it) {
            explosion::hears(blast, me.object, deed.packet(), deed.which);
        }
    }

    /// `UpdateXForm`: where others see it
    unsafe fn follows_hands(it: *mut Missile) {
        let frame = (*data()).frame;
        if core::mem::replace(&mut (*it).placed_in, frame) == frame {
            return;
        }
        let item = (*it).held.item;
        let Some((holder, bones)) = Item::holder(item) else { return };
        let body = models::bones(holder.visual().cast());
        models::calculate(body, false);
        let (one, other) = (*models::bone(body, bones[2] as u16), *models::bone(body, bones[1] as u16));
        let in_hands = throws::held(one.c, other.c, other.j);
        (*it).me.object.set_place(holder.place().mul_43(&in_hands).mul(&(*item).offset));
    }

    unsafe fn is_useful(it: *mut Missile, deed: Deed) -> bool {
        match Missile::blast(it) {
            None => (*it).me.also(What::CanTake, deed),
            Some(blast) => (*it).seen.ends_at == NEVER && (*blast).blast.flags == 0 && (*(*it).me.object.life()).server_flags & CAN_SAVE != 0,
        }
    }
}

/// What it does in the hands in its own way
pub(super) struct OfMissile;

fn in_hand(hand: Hand) -> *mut Missile {
    hand.object().and_then(|object| object.whole()).expect("a grenade or a bolt in the hands")
}

// SAFETY of all of these: it is there, and only the main thread works on it.
impl Ways for OfMissile {
    /// A grenade without its pin is thrown, and the player keeps one that is ready.
    fn hides(&self, hand: Hand) {
        let it = in_hand(hand);
        unsafe {
            if !(*it).is_bolt() {
                if Missile::state(it) == state::THROW {
                    Missile::throws(it);
                }
                if Missile::is_players(it) && matches!(Missile::state(it), state::READY | state::THROW) {
                    return;
                }
            }
        }
        hand.sends_hiding();
    }
    fn reaches(&self, hand: Hand, state: u32, _: &CStr) {
        let it = in_hand(hand);
        unsafe {
            if state == state::THROW && !(*it).seen.throws && (*it).me.object.parent().is_some() {
                Missile::throws(it);
            }
        }
    }
    fn aims(&self, hand: Hand, pick: &mut Pick) {
        let seen = unsafe { &(*in_hand(hand)).seen };
        let space = hands_space(false);
        let mut place = throws::aim(&space.camera(), seen.point, seen.aim);
        space.matrix(&mut place);
        (pick.start, pick.dir) = (place.c, place.k);
    }
    fn own(&self, hand: Hand) -> (Sort, u32, *mut c_void) {
        (Sort::Missile, 0, unsafe { (&raw mut (*in_hand(hand)).seen).cast() })
    }
}

impl Whole for Missile {
    const IS: u32 = is::LIVELY;
    const WANTS: u32 =
        What::Reads.bit() | What::BeginsAgain.bit() | What::Forgets.bit() | What::AfterTaken.bit() | holdable::WANTS;

    unsafe fn new(me: Me) -> Missile {
        let charge = Charge { rules: Grenade::NEW, material: CString::default(), script: CString::default(), blast: explosive::Charge::new(false), beast: null() };
        Missile {
            seen: Thrown::NEW,
            me,
            held: Held::new(me, ()),
            bones: Vec::new(),
            flies: None,
            sounds_in: 0,
            placed_in: u32::MAX,
            thrown_by: None,
            grenade: matches!(me.kind, Kind::Grenade).then(|| Box::new(charge)),
        }
    }

    unsafe fn held(it: *mut Missile) -> Option<Held> {
        Some((*it).held)
    }

    unsafe fn does(it: *mut Missile, deed: Deed) -> bool {
        let (me, held) = ((*it).me, (*it).held);
        match deed.what {
            What::Reads => {
                me.usual(deed);
                Missile::read(it, deed.text());
            }
            What::BeginsAgain => {
                me.usual(deed);
                (*it).seen.reset();
                held.hand.pending(false);
                (*it).flies = None;
                held.set_state(state::HIDDEN);
            }
            What::Comes => return Missile::comes(it, deed),
            What::Goes => Missile::goes(it, deed),
            What::AfterTaken => {
                if !(*it).is_bolt() {
                    (*it).seen.ends_at = NEVER;
                }
                me.usual(deed);
                if let Some(who) = me.object.parent().and_then(Object::parent).filter(|_| (*it).is_bolt()) {
                    (*it).seen.thrower = who.id();
                }
            }
            What::BeforeLetGo => Missile::is_let_go(it, deed),
            What::Forgets => {
                held.hand.forget(deed.with());
                let gone = Object::new(deed.with());
                if let (Some(blast), Some(gone)) = (Missile::blast(it), gone) {
                    explosion::forget(blast, gone);
                }
                me.usual(deed);
                if (*it).thrown_by == gone {
                    (*it).thrown_by = None;
                }
                if (*it).flies == gone {
                    (*it).flies = None;
                }
            }
            What::Frame => Missile::frame(it, deed),
            What::Think => {
                me.usual(deed);
                let object = me.object;
                let lies = object.parent().is_none() && object.is_visible() && object.body().is_some();
                if lies && (*it).seen.is_over(everybody().server_time()) {
                    Missile::is_over(it);
                }
            }
            What::Event => Missile::hears(it, deed),
            What::Useful => return Missile::is_useful(it, deed),
            What::Key => return Missile::hears_key(it, deed),
            What::StateComes => Missile::state_comes(it, deed),
            What::MotionEnds => Missile::motion_ended(it, deed),
            What::Raised => {
                held.hand.switch_to(state::SHOWING);
                held.stay_in(state::IDLE);
            }
            What::FollowsHands => Missile::follows_hands(it),
            What::GetsBody => {
                let place = me.object.place();
                bodies::activate(solids::make_shell(me.solid), &place, &place);
                models::calculate_anew(me.model());
            }
            _ => return me.usual(deed),
        }
        true
    }
}

// ---- what they touch, within a step of the physics -----------------------------------------

/// Both that touch. `None` for the level
unsafe fn both(touch: *mut Contact) -> [Option<Object>; 2] {
    [false, true].map(|second| {
        let mut side = Toucher { holder: null_mut(), was_at: Vec3::ZERO, is_pushed: false };
        bodies::toucher(touch, second, &mut side).then(|| Object::of_holder(side.holder)).flatten()
    })
}

/// `g_fireParams`: from where and which way somebody shoots or throws what they have in the hands
unsafe fn line_of_fire(who: Object) -> (Vec3, Vec3) {
    let (mut from, mut dir) = (Vec3::ZERO, Vec3::ZERO);
    if who.is(Part::Actor) {
        let in_hands = Hands::now().and_then(|hands| {
            hands.seen().items[..2].iter().find_map(|item| item.as_ref()).filter(|item| !item.owner.is_null()).map(|item| Hand::new(item.owner))
        });
        let pick = match in_hands {
            Some(hand) => {
                let pick = &raw mut hand.it().pick;
                hand.ways().aims(hand, &mut *pick);
                pick
            }
            None => xr_rs_overlay_ahead(),
        };
        (from, dir) = ((*pick).start, (*pick).dir);
    } else if let Some(him) = Parts::of(who) {
        him.line_of_fire(&mut from, &mut dir);
    }
    (from, dir)
}

/// `ExitContactCallback`: it flies through the one who throws it.
unsafe extern "C-unwind" fn passes_thrower(collide: *mut bool, _: bool, touch: *mut Contact, _: *mut c_void, _: *mut c_void) {
    let [Some(one), Some(other)] = both(touch) else { return };
    let is_from = |thing: Object, who: Object| missile(thing).is_some_and(|it| (*it).thrown_by == Some(who));
    if is_from(one, other) || is_from(other, one) {
        *collide = false;
    }
}

/// `GrenadeContactCallback`: one that goes off as soon as it touches something stops there.
unsafe extern "C-unwind" fn grenade_touches(collide: *mut bool, _: bool, touch: *mut Contact, first: *mut c_void, second: *mut c_void) {
    let sides = both(touch);
    let grenade = |side: Option<Object>| side.and_then(missile).filter(|&it| !(*it).is_bolt());
    let (it, other, material, way) = match (grenade(sides[0]), grenade(sides[1])) {
        (Some(it), _) => (it, sides[1], second, 1.0),
        (None, Some(it)) => (it, sides[0], first, -1.0),
        _ => return,
    };
    let Some(charge) = (*it).grenade.as_mut().filter(|charge| charge.rules.waits_for_contact()) else { return };
    if bodies::is_passable(material) || other.is_some_and(|other| other.id() == (*charge.blast.at()).blast.by) {
        return;
    }
    let (mut at, mut facing) = (Vec3::ZERO, Vec3::ZERO);
    bodies::touch_place(touch, &mut at);
    bodies::touch_normal(touch, &mut facing);
    let object = (*it).me.object;
    charge.rules.touch(at, object.speed(), facing.mul(way));
    charge.material = CStr::from_ptr(bodies::material_name(material)).to_owned();
    let body = object.body().expect("what touches something has a body");
    bodies::collide(body, false);
    bodies::stop(body);
    bodies::fall(body, false);
    object.enable(false);
    *collide = false;
}

/// While a mutant holds a grenade in the air, it hears of it when that is gone. Null: nobody does any more.
pub(crate) unsafe fn held_by_beast(grenade: Object, beast: *const Beast) {
    if let Some(charge) = missile(grenade).and_then(|it| (*it).grenade.as_mut()) {
        charge.beast = beast;
    }
}

// ---- for C++: src/xrGame/Missile.h, Grenade.h ----

/// `time_from_begin_throw`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_missile_flies_for(it: *const Missile) -> i32 {
    (*it).seen.flies_for((*data()).time.global_ms)
}

/// `render_item_ui_query`: whether the player sees how far it will be thrown
pub(crate) unsafe fn shows_force(it: *mut Missile) -> bool {
    let waits = Missile::state(it) == state::READY && !(*it).seen.throws && Missile::is_players(it);
    waits && Missile::bag(it).is_some_and(|bag| bag.in_hands() == Carried::of((*it).me.object))
}

/// `render_item_ui`
pub(crate) unsafe fn draws_force(it: *const Missile) {
    let Thrown { force, force_min, force_max, .. } = (*it).seen;
    xr_rs_throw_force_draw(throws::bar(force, force_min, force_max));
}

/// `DropGrenade`: true if the pin was out, and it flies then
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_grenade_is_dropped(it: *mut Missile) -> bool {
    let flies = throws::is_primed(Missile::state(it)) && !(*it).seen.is_away;
    if flies {
        Missile::throws(it);
    }
    flies
}

impl Missile {
    /// `CGrenade::OnBeforeExplosion`: the function of a script that its section names is told of the explosion.
    pub(super) unsafe fn tells_end(it: *const Missile) {
        let Some(Charge { rules, material, script, .. }) = (*it).grenade.as_deref() else { return };
        if script.is_empty() {
            return;
        }
        let Some(function) = Function::find(script.as_bytes()) else { return };
        let object = (*it).me.object;
        let by_contact = rules.by_contact;
        let (at, speed, facing) = if by_contact {
            (rules.position, rules.velocity, rules.normal)
        } else {
            (object.position(), object.speed(), Vec3::new(0.0, 1.0, 0.0))
        };
        let material = if by_contact { material.clone() } else { CString::default() };
        let told = Table(move |l| {
            put(l, c"flag", by_contact);
            put(l, c"position", New(at));
            put(l, c"velocity", New(speed));
            put(l, c"normal", New(facing));
            put(l, c"material", Text(material.as_ptr()));
        });
        function.call((object.for_scripts(), told));
    }
}

// ---- for scripts ----

game_class! {
    /// `CMissile`
    ForScripts = "CMissile@";
}

/// # Safety
/// `l` is a state in which the class is registered.
pub unsafe fn offer_missiles(l: *mut State) {
    ForScripts::begin(l);
    macro_rules! one {
        ($($name:literal => |$it:ident| $answer:expr;)*) => {
            vec![$(($name, vec![overload(|it: *mut ForScripts| unsafe {
                let $it = &(*ForScripts::whole::<Missile>(it).ok_or("there is no grenade or bolt")?).seen;
                Result::<_, &'static str>::Ok($answer)
            })])),*]
        };
    }
    offer::<ForScripts>(l, one! {
        c"GetMinForce" => |it| it.force_min;
        c"GetMaxForce" => |it| it.force_max;
        c"GetThrowForce" => |it| it.force;
        c"GetConstForce" => |it| it.force_const;
        c"IsConstPower" => |it| it.usual_force;
        c"GetThrowPoint" => |it| New(it.point);
        c"GetThrowDir" => |it| New(it.aim);
    });
}

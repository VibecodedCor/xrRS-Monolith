//! The torch on the head, Rust as a whole ([`crate::whole`]): it is worn as soon as it is in a slot, goes on and off, flickers and shines from
//! the head of who wears it. From `CTorch`. Its light is in [`super::lamps`].
//!
//! The class also had sounds for on and off, but looked for them by names in other letters than it had kept them under, so that nobody has
//! ever heard one. They are gone; the game plays its own from scripts.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on things of C++.

use crate::player::Player;
use super::carried::Text;
use super::device::{is_modern, lights_up, may_change};
use super::item::Item;
use super::lamps::{Lamp, TorchCamera, TorchNow};
use super::small::item_of;
use crate::engine_device::data;
use crate::entities::fields::{ALifeItemTorchFields, VisualFields};
use crate::game_settings::r_optimize_torch;
use crate::game_sound::{calls::{Ini, Who}, ffi::{self as sounds, Heard}, weapon::Sounds};
use crate::gear::{optics, wearer::Wearer};
use crate::graphics::hands as models;
use crate::math::{Matrix, Vec2, Vec3};
use crate::object::{Kind as Part, Object};
use crate::things::be_crow;
use crate::whole::{Deed, Me, What, Whole};
use core::ffi::CStr;
use std::ffi::CString;

/// `eTorchActive` and `eAttached` in a packet
const IS_ON: u8 = 1 << 0;
const IS_WORN: u8 = 1 << 2;

/// `m_sounds`: how the torch of the player sounds as it goes on and off
struct Clicks(*mut Sounds);

impl Clicks {
    /// Lines of the section, and their names
    const ALL: [(&CStr, &CStr); 2] = [(c"snd_turn_off", c"sndTurnOff"), (c"snd_turn_on", c"sndTurnOn")];

    unsafe fn read(section: &CStr) -> Clicks {
        /// `SOUND_TYPE_ITEM_USING`
        const ITEM_USING: i32 = 0x4040_0000;
        let all = Box::into_raw(sounds::xr_rs_hand_sounds_new());
        for (line, name) in Clicks::ALL {
            if crate::things::line(section.to_bytes(), line.to_bytes()).is_some() {
                sounds::xr_rs_hand_sounds_load(&mut *all, Ini::SETTINGS, section.as_ptr(), line.as_ptr(), name.as_ptr(), false, ITEM_USING);
            }
        }
        Clicks(all)
    }
    unsafe fn play(&self, on: bool, player: Object) {
        let name = Clicks::ALL[usize::from(on)].1.as_ptr();
        if !self.0.is_null() && sounds::xr_rs_hand_sounds_has(&*self.0, name) {
            let in_hand = Player::of(player).is_some_and(|player| player.looks_out());
            let heard = Heard { place: player.position(), who: Who(core::ptr::null()), in_hand, looped: false, index: u8::MAX, volume: 1.0, pitch: 1.0, delay: 1.0 };
            sounds::xr_rs_hand_sounds_play(&mut *self.0, name, &heard);
        }
    }
}

impl Drop for Clicks {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: from `read`, and only here
            unsafe {
                sounds::xr_rs_hand_sounds_stop_all(&mut *self.0);
                sounds::xr_rs_hand_sounds_free(Box::from_raw(self.0));
            }
        }
    }
}

pub struct Torch {
    clicks: Clicks,
    me: Me,
    item: *mut Item,
    lamp: Lamp,
    /// `light_trace_bone`: it is to be seen while the torch shines.
    lens: CString,
    /// `m_light_section`
    light: CString,
    /// The bone that it shines from
    guide: u16,
}

unsafe fn text(text: Text) -> CString {
    if text.is_null() { CString::default() } else { CStr::from_ptr(text).to_owned() }
}

impl Torch {
    /// `can_use_dynamic_lights`: whether it also lights up other things
    unsafe fn is_in_world(it: *mut Torch) -> bool {
        lights_up((*it).me.object.parent())
    }

    /// `Switch`
    pub(crate) unsafe fn switch(it: *mut Torch, on: bool) {
        if let Some(player) = (*it).me.object.parent().filter(|who| on != (*it).lamp.on && who.is(Part::Actor)) {
            (*it).clicks.play(on, player);
        }
        let in_world = Torch::is_in_world(it);
        (*it).lamp.switch(on, in_world);
        if let Some(player) = (*it).me.object.parent().filter(|who| on && in_world && who.is(Part::Actor)) {
            let (_, look) = Torch::eyes(player);
            (*it).lamp.turned = Vec2::new(-look.x, -look.y);
        }
        Torch::show_lens(it, on);
    }

    /// The eyes of the player, and where the camera looks
    unsafe fn eyes(player: Object) -> (TorchCamera, Vec2) {
        Player::of(player).expect("the player wears it").torch_eyes()
    }

    unsafe fn show_lens(it: *mut Torch, on: bool) {
        if (*it).lens.is_empty() {
            return;
        }
        let body = (*it).me.model();
        models::show(body, models::find(body, (*it).lens.as_ptr()), on, true);
        models::calculate(body, true);
    }

    /// `LoadLightParams`: the torch of the player may shine in another way.
    unsafe fn take_light(it: *mut Torch) {
        let me = (*it).me;
        let mut name = (*it).light.clone();
        let is_players = me.object.parent().is_some_and(|who| who.is(Part::Actor));
        if is_players {
            let players = CString::new([name.to_bytes(), b"_actor"].concat()).expect("the name of a section");
            if me.game.has_section(&players) {
                name = players;
            }
        }
        let guide = me.with_section_of_game(&name, |from| (*it).lamp.load(from, is_modern(), true, is_players));
        (*it).guide = models::find(me.model(), guide);
    }

    unsafe fn comes(it: *mut Torch, deed: Deed) -> bool {
        let me = (*it).me;
        let record = me.record(deed);
        crate::things::change_model(me.object, record.of::<VisualFields>().visual_name);
        me.be_hit_by_bones();
        if !me.usual(deed) {
            return false;
        }
        Torch::take_light(it);
        Torch::switch(it, record.of::<ALifeItemTorchFields>().active);
        true
    }

    /// `Update`
    unsafe fn shines(it: *mut Torch) {
        if !(*it).lamp.on {
            return;
        }
        let me = (*it).me;
        let object = me.object;
        let (time, numbers) = (&(*data()).time, &(*data()).numbers);
        if may_change(&mut (*it).lamp, false) {
            let in_world = Torch::is_in_world(it);
            (*it).lamp.blink(in_world);
            Torch::show_lens(it, (*it).lamp.shines);
        }
        let mut now = TorchNow {
            time: time.global,
            camera: numbers.position,
            fov: numbers.fov,
            saves: r_optimize_torch.get() != 0,
            in_world: Torch::is_in_world(it),
            lies: false,
            worn: false,
            bone: *models::bone(me.model(), (*it).guide),
            place: Matrix::IDENTITY,
            owner: Matrix::IDENTITY,
            middle: Vec3::ZERO,
            radius: 0.0,
            players: None,
        };
        if let Some(owner) = object.parent() {
            be_crow(object);
            now.worn = true;
            now.owner = owner.place();
            let is_player = owner.is(Part::Actor);
            let eyes = is_player.then(|| Torch::eyes(owner).0);
            if !optics::is_near(now.owner.c, now.camera) {
                let ball = owner.bounds_now();
                (now.middle, now.radius) = (ball.p, ball.r);
            } else if eyes.as_ref().is_some_and(|eyes| eyes.first_person) {
                models::calculate(models::bones(owner.visual().cast()), true);
            }
            now.place = object.place(); // where the bones have brought it now
            now.players = eyes;
        } else {
            now.lies = object.is_visible() && object.body().is_some();
        }
        (*it).lamp.go_on(&now);
    }

    unsafe fn is_told(it: *mut Torch, deed: Deed) {
        let me = (*it).me;
        me.usual(deed);
        let is_worn = me.object.parent().is_some_and(|who| who.is(Part::Actor) && Wearer::has(who, me.object.id()));
        let flags = if (*it).lamp.on { IS_ON } else { 0 } | if is_worn { IS_WORN } else { 0 };
        deed.packet().w_u8(flags).expect("the packet of a thing is full");
    }

    /// Off, if it is on
    unsafe fn goes_out(it: *mut Torch) {
        if (*it).lamp.on {
            Torch::switch(it, false);
        }
    }
}

/// A torch for others: `CTorch`
#[derive(Clone, Copy)]
pub struct HeadTorch(*mut Torch);

// SAFETY of all of these: the torch is there, and only the main thread works on it.
impl HeadTorch {
    /// None for all other things
    pub fn of(thing: Object) -> Option<HeadTorch> {
        thing.part(Part::Torch).map(|it| HeadTorch(it.as_ptr().cast()))
    }

    pub fn switch(self, on: bool) {
        unsafe { Torch::switch(self.0, on) }
    }

    /// `enable`: it is to be worn, or not.
    pub fn turn(self, on: bool) {
        unsafe { Torch::is_turned(self.0, on) }
    }

    pub fn lamp<'a>(self) -> &'a mut Lamp {
        unsafe { &mut (*self.0).lamp }
    }
}

impl Whole for Torch {
    const IS: u32 = 0;
    const WANTS: u32 = What::Reads.bit() | What::BeforeLetGo.bit();

    unsafe fn new(me: Me) -> Torch {
        let item = item_of(me);
        Torch { clicks: Clicks(core::ptr::null_mut()), me, item, lamp: Lamp::new(), lens: CString::default(), light: CString::default(), guide: 0 }
    }

    unsafe fn does(it: *mut Torch, deed: Deed) -> bool {
        let Torch { me, item, .. } = *it;
        match deed.what {
            What::Reads => {
                me.usual(deed);
                (*it).clicks = Clicks::read(deed.text());
                me.with_section_of_game(deed.text(), |from| {
                    let texts = (*it).lamp.read(from, true);
                    ((*it).lens, (*it).light) = (text(texts.bone), text(texts.light));
                });
            }
            What::Comes => return Torch::comes(it, deed),
            What::Goes => {
                Torch::switch(it, false);
                me.usual(deed);
            }
            What::BeforeLetGo => {
                me.usual(deed);
                Torch::switch(it, false);
            }
            What::Frame => {
                me.usual(deed);
                Torch::shines(it);
            }
            What::Think => {
                me.usual(deed);
                if me.object.parent().is_some() && (*it).lamp.on && (*item).is_on {
                    be_crow(me.object);
                }
            }
            What::Tells => Torch::is_told(it, deed),
            What::ToSlot => {
                if let Some(owner) = me.object.parent().filter(|who| who.is(Part::InventoryOwner)) {
                    Wearer::put_on(owner, item);
                }
            }
            What::ToBag => {
                if deed.which != 0 {
                    Torch::switch(it, false);
                }
            }
            _ => return me.usual(deed),
        }
        true
    }
}

// ---- for C++ and scripts: src/xrGame/Torch.h ----

impl Torch {
    /// `can_be_attached`: the player wears it only in its slot.
    pub(crate) unsafe fn can_be_worn(it: *const Torch) -> bool {
        let Torch { me, item, .. } = &*it;
        !me.object.parent().is_some_and(|who| who.is(Part::Actor)) || Item::is_in_slot(*item)
    }

    /// `afterAttach` and `afterDetach`
    pub(crate) unsafe fn is_worn(it: *mut Torch, on: bool) {
        if on {
            Torch::take_light(it);
        } else {
            // Its frames are those of the slot: putting it on asked for none, so none are given back.
            Torch::switch(it, false);
        }
    }

    /// `enable`: it is to be worn, or not.
    pub(crate) unsafe fn is_turned(it: *mut Torch, on: bool) {
        let item = (*it).item;
        Item::turn(item, on);
        if !(*item).is_on {
            Torch::goes_out(it);
        }
    }
}

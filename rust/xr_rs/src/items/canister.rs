//! Canisters, gas bottles and other things to carry that burn and explode when they are hit, Rust as a whole ([`crate::whole`]):
//! `CExplosiveItem`. The explosion is in [`super::explosion`], the fuse in [`super::explosive`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on an object of the game, which is there as long as its canister is used.

use super::carried::WEARS;
use super::explosion::{self, ground};
use super::explosive::{Charge, Fuse};
use super::item::Item;
use super::small::item_of;
use crate::gear::small::explosive_hit;
use crate::mutants::settings::{if_there, needed};
use crate::object::Object;
use crate::reactions::bone_effects;
use crate::whole::{Deed, Me, What, Whole};
use core::ffi::CStr;

pub struct Canister {
    me: Me,
    item: *mut Item,
    fuse: Fuse,
    pub(super) blast: Charge,
}

impl Canister {
    /// `ChangeCondition`
    unsafe fn wears(it: *mut Canister, change: f32) {
        (*(*it).item).thing.wear(change);
    }

    unsafe fn condition(it: *mut Canister) -> f32 {
        (*(*it).item).thing.condition
    }

    /// What is seen while it burns
    unsafe fn effect(it: *mut Canister, name: Option<&CStr>) {
        let object = (*it).me.object;
        match name {
            Some(name) => bone_effects::show(object, name, bone_effects::ALL, object.id(), bone_effects::FOREVER),
            None => bone_effects::hide_of(object, object.id(), bone_effects::ALL),
        }
    }

    /// `CheckCondition`: it burns from now on if it is broken enough.
    unsafe fn lights(it: *mut Canister) -> bool {
        let me = (*it).me;
        let condition = Canister::condition(it);
        let Some(change) = (*it).fuse.light(me.now().0, condition) else { return false };
        Canister::wears(it, change);
        let name = CStr::from_ptr(me.with_section(|from| needed(from, c"set_timer_particles")));
        Canister::effect(it, Some(name));
        true
    }

    unsafe fn burns(it: *mut Canister) {
        let object = (*it).me.object;
        let condition = Canister::condition(it);
        let (change, explodes) = (*it).fuse.burn((*it).me.now().0, condition);
        if let Some(change) = change {
            Canister::wears(it, change);
        }
        if explodes {
            explosion::announce((*it).blast.at(), object, object.position(), ground(object));
            Canister::effect(it, None);
            object.tell_scripts(c"_G.CExplosiveItem__OnExplode");
        }
    }
}

impl Whole for Canister {
    const IS: u32 = 0;
    const WANTS: u32 = What::Reads.bit() | What::Forgets.bit();

    unsafe fn new(me: Me) -> Canister {
        Canister { me, item: item_of(me), fuse: Fuse::default(), blast: Charge::new(true) }
    }

    unsafe fn does(it: *mut Canister, deed: Deed) -> bool {
        let (me, blast) = ((*it).me, (*it).blast.at());
        let object = me.object;
        match deed.what {
            What::Reads => {
                me.usual(deed);
                explosion::read(blast, deed.text());
                me.with_section_of_game(deed.text(), |from| {
                    (*(*it).item).thing.set(WEARS, if_there(from, c"use_condition").unwrap_or(true));
                    (*it).fuse.read(from);
                });
            }
            What::Goes => {
                me.usual(deed);
                (*blast).forget();
            }
            What::Forgets => {
                if let Some(gone) = Object::new(deed.with()) {
                    explosion::forget(blast, gone);
                }
                me.usual(deed);
            }
            What::Event => {
                explosion::hears(blast, object, deed.packet(), deed.which);
                me.usual(deed);
            }
            What::Hit => {
                deed.blow().power = explosive_hit(deed.blow().power, (*it).fuse.burns);
                me.usual(deed);
                if !(*it).fuse.burns && Canister::lights(it) {
                    // whoever made it explode
                    if let Some(who) = deed.blow().who {
                        (*blast).blast.by = who.id();
                    }
                }
            }
            What::Frame => {
                explosion::frame(blast, object);
                me.usual(deed);
            }
            What::Think => {
                me.usual(deed);
                if (*it).fuse.burns {
                    Canister::burns(it);
                }
            }
            _ => return me.usual(deed),
        }
        true
    }
}

// ---- C interface, declared in src/xrGame/xr_rs_explosive.h ----

/// It thinks as long as it burns, wherever it is.
impl Canister {
    pub(crate) fn is_lit(&self) -> bool {
        self.fuse.burns
    }
}

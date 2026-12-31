//! Boxes that keep things: `CInventoryBox`. Scripts look into them in [`crate::scripts::owners`], the player with the menu.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bag::Chest;
use crate::entities::fields::ALifeInventoryBoxFields;
use crate::entities::kinds::Kind;
use crate::game_server::events::ev;
use crate::interface::game_windows;
use crate::object;
use crate::scripts::listeners::Event;
use crate::whole::{Deed, Me, What, Whole};

/// `CInventoryBox`, which starts with an `XrRsBox`
#[repr(C)]
pub struct Kept {
    chest: Chest,
    me: Me,
}

impl Kept {
    pub(crate) unsafe fn chest(b: *mut Kept) -> *mut Chest {
        &raw mut (*b).chest
    }
}

impl Whole for Kept {
    const IS: u32 = 0;

    unsafe fn new(me: Me) -> Kept {
        Kept { chest: Chest::new(), me }
    }

    unsafe fn does(b: *mut Kept, deed: Deed) -> bool {
        let me = (*b).me;
        if !me.usual(deed) {
            return false;
        }
        match deed.what {
            What::Comes => comes(b, deed),
            What::Event => match deed.which as u16 {
                ev::TAKE | ev::TRADE_BUY => takes(b, deed),
                ev::REJECT | ev::TRADE_SELL => gives(b, deed),
                _ => {}
            },
            _ => {}
        }
        true
    }
}

unsafe fn comes(b: *mut Kept, deed: Deed) {
    let me = (*b).me;
    me.show(true, true);
    me.set_tip(c"inventory_box_use".as_ptr());
    let record = me.record(deed);
    if record.is(Kind::ALifeInventoryBox) {
        let known = record.of::<ALifeInventoryBoxFields>();
        ((*b).chest.can_take, (*b).chest.closed) = (known.can_take, known.closed);
        me.set_tip(known.tip_text.c_text());
    }
}

unsafe fn takes(b: *mut Kept, deed: Deed) {
    let me = (*b).me;
    let id = deed.packet().r_u16().expect("a box is not told what it gets");
    let thing = me.find(id).expect("a box gets a thing that is not there");
    (*b).chest.put(id);
    me.hold(thing, true, false);
    me.show_other(thing, false, false);
    if let (Some(windows), Some(item)) = (game_windows::now(), thing.part(object::Kind::InventoryItem)) {
        windows.chest_has(me.object.address(), item.as_ptr());
    }
}

/// It may be that the thing is not there yet, because it comes with a later frame.
unsafe fn gives(b: *mut Kept, deed: Deed) {
    let me = (*b).me;
    let packet = deed.packet();
    let id = packet.r_u16().expect("a box is not told what it gives");
    let Some(thing) = me.find(id) else {
        return;
    };
    (*b).chest.take(id);
    let goes_soon = !packet.r_eof() && packet.r_u8().is_ok_and(|soon| soon != 0);
    me.hold(thing, false, deed.which as u16 == ev::TRADE_SELL || goes_soon);
    if (*b).chest.is_in_use() {
        if let Some(player) = crate::creatures::player() {
            player.tell(Event::ChestTake, (me.object.for_scripts(), thing.for_scripts()));
        }
    }
}

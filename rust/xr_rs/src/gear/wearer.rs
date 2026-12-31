//! Who wears what, such as the torch on a head or the detector on a belt, and what may be worn: `CAttachmentOwner`, which is a part of
//! everybody who carries things.

use crate::levels;
use super::attachments::worn;
use crate::game_sound::{item, item_count};
use crate::graphics::hands as models;
use crate::items::item::Item;
use crate::object::{Kind, Object};
use crate::stalkers::parts::Parts;
use crate::graphics::skeleton::body::Body;
use crate::items::owner::Owner;
use crate::items::torch::Torch;
use core::ffi::{c_void, CStr};

/// Things take themselves off before they go.
#[derive(Default)]
pub struct Wearer {
    /// The sections that may be worn
    may: Vec<Vec<u8>>,
    worn: Vec<*mut Item>,
}

impl Wearer {
    /// Of an object that is a [`Kind::InventoryOwner`]
    unsafe fn of(object: Object) -> *mut Wearer {
        (*Owner::of(object).expect("somebody who can wear things")).wearer
    }

    unsafe fn find(wearer: *const Wearer, id: u16) -> Option<usize> {
        (*wearer).worn.iter().position(|&it| (*it).object.id() == id)
    }

    /// Whether it wears the thing with this number
    pub unsafe fn has(object: Object, id: u16) -> bool {
        Wearer::find(Wearer::of(object), id).is_some()
    }

    /// All that it wears
    pub unsafe fn worn_by(object: Object) -> Vec<Object> {
        (*Wearer::of(object)).worn.iter().map(|&it| (*it).object).collect()
    }

    /// `net_Destroy`: whoever goes wears nothing any more.
    pub(crate) unsafe fn ends(object: Object) {
        assert!((*Wearer::of(object)).worn.is_empty(), "somebody goes who still wears something");
    }

    /// The bone that a thing hangs on
    unsafe fn hang(object: Object, it: *mut Item) {
        let body = models::bones(object.visual().cast());
        (*it).bone = models::find(body, (*it).bone_name.c_text());
    }

    /// `list`: the sections of what it may wear. `None`: nothing
    pub unsafe fn allow(object: Object, list: Option<&CStr>) {
        let list = list.map_or(&[][..], CStr::to_bytes);
        (*Wearer::of(object)).may = (0..item_count(list)).map(|i| item(list, i, 256).to_vec()).collect();
    }

    pub unsafe fn wears_any(object: Object) -> bool {
        !(*Wearer::of(object)).worn.is_empty()
    }

    /// `renderable_Render`: an `IDSGraphManager`
    pub unsafe fn draw(object: Object, with: *mut c_void) {
        for &it in &(*Wearer::of(object)).worn {
            Item::is_drawn(it, with.cast());
        }
    }

    /// After the model or the place of a thing has changed
    pub unsafe fn hang_again(object: Object) {
        for &it in &(*Wearer::of(object)).worn {
            Wearer::hang(object, it);
        }
    }

    /// One of each kind, if that may be worn. One that is about to go does not count.
    unsafe fn may_wear(wearer: *const Wearer, it: *mut Item) -> bool {
        let section = (*it).object.section();
        (*wearer).may.iter().any(|may| may == section.text())
            && !(*wearer).worn.iter().any(|&other| (*other).object.section().text() == section.text() && !Item::goes(other))
    }

    /// `can_attach`: a trader wears nothing, and what the player wears need not be turned on.
    unsafe fn lets(object: Object, it: *mut Item) -> bool {
        !object.is(Kind::Trader) && (object.is(Kind::Actor) || Item::is_on(it)) && Item::can_be_worn(it) && Wearer::may_wear(Wearer::of(object), it)
    }

    /// All that it wears
    pub unsafe fn all(object: Object) -> Vec<Object> {
        (*Wearer::of(object)).worn.iter().map(|&it| (*it).object).collect()
    }

    /// The torch on its head
    pub unsafe fn light_goes_out(object: Object) {
        if let Some(torch) = Wearer::all(object).into_iter().find_map(|thing| thing.whole::<Torch>()) {
            Torch::switch(torch, false);
        }
    }

    /// `attach`
    pub unsafe fn put_on(object: Object, it: *mut Item) {
        Wearer::puts_on(object, it);
        if let Some(stalker) = Parts::of(object) {
            stalker.light(Item::class(it), true);
        }
    }
    unsafe fn puts_on(object: Object, it: *mut Item) {
        let wearer = Wearer::of(object);
        let thing = (*it).object;
        if Wearer::find(wearer, thing.id()).is_some() || !Wearer::lets(object, it) {
            return;
        }
        Wearer::hang(object, it);
        (*wearer).worn.push(it);
        if (*wearer).worn.len() == 1 {
            object.watch(bones_moved, false);
        }
        thing.show(true);
        Item::is_worn(it, true);
    }

    /// `detach`. The last one takes its place.
    pub unsafe fn take_off(object: Object, it: *mut Item) {
        if let Some(stalker) = Parts::of(object) {
            stalker.light(Item::class(it), false);
        }
        let wearer = Wearer::of(object);
        let Some(at) = Wearer::find(wearer, (*it).object.id()) else { return };
        let gone = (*wearer).worn.swap_remove(at);
        Item::is_worn(gone, false);
        if (*wearer).worn.is_empty() {
            object.watch_no_more(bones_moved);
            (*it).object.show(false);
        }
    }
}

/// The bones of who wears something have moved.
unsafe extern "C-unwind" fn bones_moved(body: *const Body) {
    let body = body.cast_mut();
    let Some(object) = Object::new(models::watcher(body)) else { return };
    for &it in &(*Wearer::of(object)).worn {
        let bone = *models::bone_now(body, (*it).bone);
        (*it).object.set_place(worn(&object.place(), &bone, &(*it).offset));
    }
}

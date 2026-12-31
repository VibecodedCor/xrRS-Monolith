//! How the player's hands, what they hold and what scripts have attached to them are drawn: `player_hud::render_hud` and what is around it.

use crate::creatures;
use core::ptr::null_mut;
use super::both_hands::{LEFT, RIGHT};
use super::hand_calls::Hand;
use super::held_item::HeldItem;
use super::on_screen::Hands;
use crate::attached::host::{Bones, Graph, Look, Object};
use crate::attached::{owner, place, show, HUD, T};
use crate::graphics::hands::look;
use crate::graphics::scene::xr_rs_scene_add;
use crate::graphics::picture_list::{xr_rs_pictures_cull, EVERY_SIDE, USUAL_SIDE};
use crate::interface::screen::in_world;
use crate::math::{Matrix, Vec3};
use crate::scripts::ask;
use crate::scripts::bind::offer::{Answer, Argument, New, Value};
use crate::scripts::engine::engine;
use crate::scripts::lua::{lua, State};
use core::cell::Cell;
use core::ffi::{c_int, CStr};

/// `ShaderBus`: which part of the hands is drawn
mod tag {
    pub const ARMS: [u32; 2] = [1, 2];
    /// Those of the right hand and the left one, and the scope
    pub const ITEMS: [u32; 3] = [4, 8, 0x10];
    /// What a script plays with
    pub const PROP: u32 = 0x20;
}
/// `script_anim_part`: both hands
const BOTH: u8 = 2;

/// All that hangs on what is in the hands, or on the hands themselves
unsafe fn each_on(object: *mut Object, mut what: impl FnMut(T)) {
    if object.is_null() {
        return;
    }
    owner::each_of(object, |t| {
        if (*t).whole.seen.kind == HUD {
            what(t);
        }
    });
}

unsafe fn draw_here(t: T, g: *mut Graph) {
    let at = *(*t).at;
    show::draw_at(t, &at, g);
}

fn look_of(hands: Hands, model: super::hand_models::Model) -> Look {
    hands.look_of(model)
}

impl Hands {
    /// `model`: one of theirs
    pub(crate) fn look_of(self, model: super::hand_models::Model) -> Look {
        // SAFETY: the model is there as long as the hands have it.
        unsafe { look((self.models().bones)(model).cast()) }
    }
}

impl HeldItem {
    unsafe fn draw(it: *mut HeldItem, g: *mut Graph) {
        let hand = Hand::new((*it).owner);
        hand.ways().shows_light(hand);
        let by = hand.it().shown_by;
        if !by.is_null() && !(*by).whole.seen.draws_often {
            return;
        }
        let at = &raw mut (*it).place;
        xr_rs_scene_add(g, look((*it).bones.cast()), at);
        each_on(hand.address(), |t| draw_here(t, g));
    }
}

// SAFETY of all of these: as in `on_screen`. Things are drawn in the thread that updates them. A script may take away what hangs on the hands
// or on an item meanwhile, `each_of` knows of that.
impl Hands {
    fn item_at(self, place: usize) -> Option<*mut HeldItem> {
        Some(self.seen().items[place]).filter(|item| !item.is_null())
    }

    pub(crate) fn hand_at(self, place: usize) -> Option<Hand> {
        self.item_at(place).map(|item| Hand::new(unsafe { (*item).owner }))
    }

    /// Null if there is none
    fn player(self) -> *mut Object {
        creatures::player().map_or(null_mut(), |player| player.address().cast())
    }

    /// `render_hud`
    pub fn draw(self, g: *mut Graph) {
        let part = self.seen().script_part;
        let shown = |hand: usize| {
            self.hand_at(hand).is_some_and(|it| it.ways().is_drawn(it)) || part == hand as u8 || part == BOTH
        };
        // Bare hands are drawn with nothing in them. What is kept of that is a frame late after a motion that has just ended.
        if !shown(RIGHT) && !shown(LEFT) && !self.seen().bare_live && !self.are_bare() {
            return;
        }
        unsafe {
            for hand in [RIGHT, LEFT] {
                (*g).tag = tag::ARMS[hand];
                xr_rs_scene_add(g, look_of(self, self.seen().models[hand]), &raw mut self.seen().place[hand]);
            }
            for (place, tag) in tag::ITEMS.into_iter().enumerate() {
                (*g).tag = tag;
                if let Some(item) = self.item_at(place) {
                    HeldItem::draw(item, g);
                }
            }
            let prop = self.seen().script_model;
            if !prop.is_null() {
                (*g).tag = tag::PROP;
                xr_rs_scene_add(g, look_of(self, prop), &raw mut self.seen().item);
            }
            each_on(self.player(), |t| {
                (*g).tag = tag::ARMS[usize::from((*t).whole.seen.bone < place::LEFT_ARM_ENDS)];
                draw_here(t, g);
            });
        }
    }

    /// `render_item_ui_query`: whether anything in the hands draws a screen on itself
    pub fn has_screen(self) -> bool {
        if (0..3).any(|place| self.hand_at(place).is_some_and(|it| it.ways().has_screen(it))) {
            return true;
        }
        let mut has = false;
        unsafe { each_on(self.player(), |t| has = has || (*t).window.is_some()) };
        has
    }

    /// `render_item_ui`
    pub fn draw_screens(self) {
        in_world(|| {
            xr_rs_pictures_cull(EVERY_SIDE);
            for place in 0..3 {
                let Some(hand) = self.hand_at(place) else { continue };
                hand.ways().draws_screens(hand);
                unsafe { each_on(hand.address(), |t| show::draw_screens(t)) };
            }
            xr_rs_pictures_cull(USUAL_SIDE);
        });
        unsafe { each_on(self.player(), |t| show::draw_screens(t)) };
    }

    /// What scripts have hung on this item goes with it.
    pub(super) fn hang_on(self, item: *mut HeldItem) {
        unsafe {
            each_on(Hand::new((*item).owner).address(), |t| place::update(t, (*item).bones.cast(), &raw const (*item).place));
        }
    }

    /// The same for the hands
    pub(super) fn hang(self) {
        unsafe {
            each_on(self.player(), |t| {
                let hand = usize::from((*t).whole.seen.bone < place::LEFT_ARM_ENDS);
                place::update(t, self.bones(hand), &raw const self.seen().place[hand]);
            });
        }
    }

    /// `IKinematics` of a hand
    pub fn bones(self, hand: usize) -> Bones {
        unsafe { (self.models().bones)(self.seen().models[hand]).cast() }
    }

    /// `net_Relcase`: the object leaves the game.
    pub fn forget(self, object: *mut core::ffi::c_void) {
        for item in (0..3).filter_map(|place| self.item_at(place)) {
            Hand::new(unsafe { (*item).owner }).forget(object);
        }
    }
}

// ---- scripts and walls ----

/// The table that a script gets for an item near a wall. It stays when the script is done with it.
struct Wall<'a> {
    which: u32,
    offset: f32,
    dir: Vec3,
    place: Matrix,
    kept: &'a Cell<c_int>,
}

impl Answer for Wall<'_> {
    unsafe fn give(self, l: *mut State) -> c_int {
        let lua = lua();
        (lua.createtable)(l, 0, 5);
        let set = |name: &CStr, what: &mut dyn FnMut()| {
            (lua.pushstring)(l, name.as_ptr());
            what();
            (lua.rawset)(l, -3);
        };
        set(c"target", &mut || self.which.show(l));
        set(c"offset", &mut || self.offset.show(l));
        set(c"direction", &mut || _ = New(self.dir).give(l));
        set(c"matrix", &mut || _ = New(self.place).give(l));
        set(c"override", &mut || false.show(l));
        (lua.pushvalue)(l, -1);
        self.kept.set(lua.keep(l));
        1
    }
}

/// `_G.CActorHudOnNearWall` for the right item (1) or the left one (2). True if the script has seen to all of it
pub fn asks_script(which: u32, offset: f32, dir: Vec3, wall: &mut Matrix) -> bool {
    let kept = Cell::new(0);
    unsafe {
        if !ask::tell(c"_G.CActorHudOnNearWall", (Wall { which, offset, dir, place: *wall, kept: &kept },)) {
            return false;
        }
        let (l, lua) = (engine().vm.get(), lua());
        lua.kept(l, kept.get());
        (lua.pushstring)(l, c"matrix".as_ptr());
        (lua.gettable)(l, -2);
        *wall = Matrix::get(l, -1);
        lua.pop(l, 1);
        (lua.pushstring)(l, c"override".as_ptr());
        (lua.gettable)(l, -2);
        let is_done = bool::get(l, -1);
        lua.pop(l, 2);
        lua.forget(l, kept.get());
        is_done
    }
}

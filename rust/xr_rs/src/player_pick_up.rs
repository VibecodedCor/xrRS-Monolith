//! What the player picks up, and the names of what lies around while the key is held. Port of `CActor::PickupModeUpdate` and
//! `PickupModeUpdate_COD` of `src/xrGame/Actor_Feel.cpp`.
//!
//! Scripts are asked and told in between and may change everything, so nothing is borrowed over a question.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::area::{self, target, RayDefs};
use crate::frustum::Frustum;
use crate::game_settings::{drawPickupItemNames, flags::*, psActorFlags};
use crate::graphics::settings::psDeviceFlags2;
use crate::interface::screen::{font, letters, Which};
use crate::math::{Matrix, Vec2, Vec3};
use crate::engine_device::data;
use crate::interface::{game_windows, hud_page};
use crate::object::{Kind, Object};
use crate::game_server::events::ev;
use crate::items::bag::Carried;
use crate::player::hands::{deny, works_by_itself};
use crate::player::touched;
use crate::scripts::listeners::xr_rs_object_is_used;
use crate::physics::contacts::is_passable;
use crate::player::Player;
use crate::player_update::{is_nearer, look_at, name_at};
use crate::scripts::calls::Function;
use crate::graphics::fill::Align;
use core::cell::Cell;
use core::ffi::c_void;
use std::sync::Mutex;

/// What may still be picked up in this frame
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Allowed {
    /// Something else may still be picked up.
    pub allowed: bool,
    /// The scripts have been asked.
    pub asked: bool,
}
pub const ANYTHING: Allowed = Allowed { allowed: true, asked: false };

/// The picture, and the camera of the player
#[derive(Clone, Copy)]
struct Eye {
    /// `mFullTransform`
    full: Matrix,
    /// `vCameraPosition`
    place: Vec3,
    camera: Vec3,
    look: Vec3,
    size: [f32; 2],
    /// `dwFrame`
    frame: u32,
}

/// `STYPE_COLLIDEABLE`, `STYPE_OBSTACLE`
const COLLIDEABLE: u32 = 1 << 2;
const OBSTACLE: u32 = 1 << 6;
/// `FRUSTUM_P_LRTB | FRUSTUM_P_FAR`
const SIDES_AND_FAR: u32 = 0x2f;
/// `CDB::OPT_CULL`
const CULL: u32 = 1;
const NAME_COLOR: u32 = 0xffdd_dddd;

fn view(eye: &Eye) -> Frustum {
    let mut view = Frustum::default();
    view.create_from_matrix(&eye.full, SIDES_AND_FAR);
    view
}

/// The middle of its picture, or of the place where it is
fn center(thing: Object) -> Vec3 {
    thing.center().unwrap_or(thing.position())
}

/// `CanPickItem`: it is seen, and neither walls nor what stands around hides it.
unsafe fn is_seen(me: Object, view: &Frustum, from: Vec3, thing: Object) -> bool {
    if !thing.is_visible() {
        return false;
    }
    let to = center(thing);
    let Some((dir, range)) = look_at(from, to) else { return true }; // right in front of the eyes
    if !view.test_sphere_dirty(to, thing.radius().unwrap_or(0.0)) {
        return true;
    }
    let ray = RayDefs { start: from, dir, range, flags: CULL, target: target::OBJECT | target::STATIC };
    let is_hidden = Cell::new(false);
    area::each_hit(&ray, thing.address(), |hit| match Object::new(hit.object) {
        Some(object) => {
            if object != me && object.has_in_tree(OBSTACLE) {
                is_hidden.set(true);
            }
            true
        }
        None => {
            let goes_on = area::triangle(hit.element).is_some_and(|(_, material)| is_passable(material));
            if !goes_on {
                is_hidden.set(true);
            }
            goes_on
        }
    });
    !is_hidden.get()
}

/// None if there is no such function
unsafe fn ask_scripts(thing: Object) -> Option<bool> {
    let may = Function::find_for::<bool>(b"bind_stalker_ext.actor_on_item_before_pickup")?;
    Some(may.ask((thing.for_scripts(),)))
}

unsafe fn tell_scripts(thing: Option<Object>) {
    let Some(told) = Function::find(b"_G.CPickupModeUpdate_COD") else { return };
    match thing {
        Some(thing) => told.call((thing.for_scripts(),)),
        None => told.call(()),
    }
}

/// What lay within reach in a frame. Another thread may draw the names later in it.
struct Names {
    things: Vec<Object>,
    frame: u32,
}
// SAFETY: the objects of a frame stay until it is over, and `frame` says which one it was.
unsafe impl Send for Names {}
static NAMES: Mutex<Names> = Mutex::new(Names { things: Vec::new(), frame: 0 });

unsafe fn draw_names(me: Object, eye: &Eye) {
    let names = NAMES.lock().unwrap();
    if names.frame != eye.frame || drawPickupItemNames.get() == 0 {
        return; // some of them may be gone
    }
    let view = view(eye);
    for &thing in &names.things {
        let Some(item) = crate::items::item::Item::of(thing) else { continue };
        if !is_seen(me, &view, eye.place, thing) {
            continue;
        }
        if let Some([x, y]) = name_at(&eye.full, &thing.place(), eye.size) {
            let font = letters(font(Which::Letterica16));
            font.pen.align = Align::Center;
            font.pen.color = NAME_COLOR;
            font.write_at((*item).name.c_str().map_or(b"", |name| name.to_bytes()), Vec2::new(x, y));
        }
    }
}

/// Whether somebody just dropped or took it
unsafe fn is_denied(thing: Object) -> bool {
    crate::the_level::xr_rs_level_is_denied(thing.address())
}
/// What the player looks at can be taken by hand.
unsafe fn is_to_take(thing: Object) -> bool {
    thing.is(Kind::InventoryItem) && Carried::of(thing).is_useful() && works_by_itself(thing)
}
/// The same for what is near
unsafe fn may_be_taken(thing: Object) -> bool {
    thing.is(Kind::InventoryItem)
        && thing.parent().is_none()
        && Carried::of(thing).can_be_taken()
        && !thing.is(Kind::ExplosiveRocket)
        && (!thing.is(Kind::Missile) || Carried::of(thing).is_useful()) // grenades too
}
/// In the window: what could be taken, or nothing
unsafe fn show(item: *mut c_void) {
    if let Some(windows) = game_windows::now() {
        hud_page::xr_rs_hud_set_thing(windows.display(), item);
    }
}

impl Player {
    /// Its scripts are told who uses it, if it is something to use.
    unsafe fn uses(&self, thing: Object) {
        xr_rs_object_is_used(thing, self.me());
    }
    /// The server hears of it.
    unsafe fn wants(&self, thing: Object) {
        deny(thing);
        self.me().send_event(ev::TAKE, |packet| packet.w_u16(thing.id()).expect("room for a number"));
    }
    unsafe fn sees_from(&self) -> Eye {
        let device = &*data();
        let camera = self.camera().numbers();
        let size = [device.size[0] as f32, device.size[1] as f32];
        Eye { full: device.numbers.full, place: device.numbers.position, camera: camera.at, look: camera.dir, size, frame: device.frame }
    }

    /// While the key is held: takes what is in the middle of the view, and shows the names of what is within reach.
    pub(crate) unsafe fn pick_up(&self) -> Allowed {
        if !self.update().picks_up {
            return ANYTHING;
        }
        let result = self.take_looked_at();
        if !result.allowed {
            return result;
        }
        self.feels_around(self.me().position(), self.update().pickup_radius);
        let reached = touched(*self);
        let eye = self.sees_from();
        {
            let mut names = NAMES.lock().unwrap();
            names.things = reached;
            names.frame = eye.frame;
        }
        if game_windows::now().is_some_and(|windows| windows.shows_pda()) {
            self.update().names_wait = true;
        } else {
            draw_names(self.me(), &eye);
        }
        result
    }

    unsafe fn take_looked_at(&self) -> Allowed {
        let good = |&thing: &Object| is_to_take(thing) && !is_denied(thing);
        let Some(thing) = self.looks_at().filter(good) else { return ANYTHING };
        let said = ask_scripts(thing);
        let result = Allowed { allowed: said.unwrap_or(true), asked: said.is_some() };
        if result.allowed {
            self.uses(thing);
            self.wants(thing);
        }
        result
    }

    /// The one that is closest to the middle of the view, if nothing hides it and no script forbids it
    unsafe fn nearest(&self, eye: &Eye) -> Option<Object> {
        let view = view(eye);
        let mut near = Vec::new();
        area::things()?.in_frustum(COLLIDEABLE, &view, &mut near);
        let mut best = 1000.0;
        let mut nearest = None;
        for thing in near.iter().filter_map(|thing| Object::new(thing.object())) {
            if may_be_taken(thing)
                && is_nearer(center(thing), self.me().position(), eye.camera, eye.look, thing.goes(), &mut best)
            {
                nearest = Some(thing);
            }
        }
        nearest.filter(|&thing| is_seen(self.me(), &view, eye.place, thing) && !is_denied(thing))
    }

    /// Shows what is nearest to the middle of the view, and takes that if it is asked for.
    pub(crate) unsafe fn pick_up_nearest(&self, before: Allowed) {
        let eye = self.sees_from();
        if !self.is_viewed() {
            return;
        }
        if !self.has_first_eye() || !self.is_alive() || psDeviceFlags2.get() & rsCODPickup == 0 {
            return show(core::ptr::null_mut());
        }
        let nearest = self.nearest(&eye);
        show(nearest.map_or(core::ptr::null_mut(), |thing| self.item(thing).item()));
        tell_scripts(nearest);
        let Some(thing) = nearest.filter(|_| self.update().picks_up) else { return };
        let said = if before.asked { None } else { ask_scripts(thing) };
        if !said.unwrap_or(before.allowed) {
            return;
        }
        if self.looks_at().is_none() {
            self.uses(thing);
        }
        if psActorFlags.get() & AF_MULTI_ITEM_PICKUP == 0 {
            self.update().picks_up = false;
        }
        self.wants(thing);
    }
}

/// The names that waited for the picture of the PDA
///
/// # Safety
/// For the thread that draws
pub(crate) unsafe fn draw_waiting_names() {
    let Some(player) = Player::current() else { return };
    if core::mem::take(&mut player.update().names_wait) {
        draw_names(player.me(), &player.sees_from());
    }
}

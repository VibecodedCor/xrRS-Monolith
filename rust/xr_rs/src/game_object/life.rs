//! What a `CGameObject` does of itself from its first moment to its last: every function of its face, `src/xrGame/GameObject.h`, is one here.
//! It has all its fields in [`Life`], and what a `CObject` does is in [`crate::things`]. A class above that wants more does it before or
//! after calling these.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::{comes, is_told_to_go, moves, wants_to_go};
use crate::common_npc::Npc;
use crate::debug_shapes;
use crate::engine_settings::flags::rsDBGDrawVisBoxes;
use crate::graphics::settings::psDeviceFlags2;
use crate::attached::owner::{self, Named};
use crate::configs::{log, SharedStr};
use crate::engine_core::memory;
use crate::engine_device::data;
use crate::follow::leader::Leader;
use crate::game_server::events::ev;
use crate::graphics::hands::{self as models, Blend, Bones, Calculated};
use crate::graphics::skeleton::body::Body;
use crate::graphics::scene::{xr_rs_scene_add, Scene};
use crate::ground::{self, Event, Place};
use crate::hit::Blow;
use crate::math::Matrix;
use crate::net_packet::NetPacket;
use crate::object::{Kind as Is, Life, Object};
use crate::physics::show;
use crate::ragdoll::support::xr_rs_support_is_moved;
use crate::rules::ffi::exports;
use crate::scripts::class_makers::xr_rs_object_class_number;
use crate::scripts::listeners::{xr_rs_listeners_free, xr_rs_listeners_new, xr_rs_listeners_save, xr_rs_listeners_update};
use crate::shader_bus_ffi::{self as bus, xr_rs_sb_masks_live};
use crate::stalkers::detours::ffi::{xr_rs_footprint_free, xr_rs_footprint_moved};
use crate::things;
use crate::whole::{everybody, game, Deed, What};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;

/// `STYPE_REACTTOSOUND`
const HEARS: u32 = 1 << 4;

/// Who is called when the bones of its model were calculated anew, in this order
pub type Watchers = Vec<Calculated>;

/// What is told when a hit comes: `SetHitInfo`
#[repr(C)]
pub struct Struck {
    pub blow: *mut Blow,
    pub weapon: Option<Object>,
}

fn frame() -> u32 {
    // SAFETY: the engine keeps it.
    unsafe { (*data()).frame }
}

// SAFETY of all of these: the object is there, and only the main thread changes one.
impl Object {
    // ---- its place on the map ----

    unsafe fn is_nowhere(self) {
        *self.stands_on() = Place { cell: u32::MAX, point: u16::MAX };
    }

    // ---- scripts ----

    /// It is what its section says, from now on.
    pub(super) unsafe fn begins_anew(self) {
        let section = self.section();
        self.is_told(Deed::of(What::ReadsAgain, 0, section.c_text().cast_mut()));
        self.bind_again();
        self.is_told(Deed::of(What::BeginsAgain, 0, null_mut::<()>()));
        self.reinit_for_scripts();
    }

    // ---- an animation that leads it ----

    /// None: it goes by itself.
    pub fn leader(self) -> Option<*mut Leader> {
        // SAFETY: as for all here
        let leader = unsafe { (*self.life()).mover };
        (!leader.is_null()).then_some(leader)
    }
    /// `animation_movement_controlled`
    pub fn is_led(self) -> bool {
        self.leader().is_some_and(|leader| unsafe { (*leader).leads() })
    }
    /// Nothing leads it any more.
    pub unsafe fn stop_leading(self) {
        if self.leader().is_some() {
            self.is_led_no_more();
        }
    }
    /// `create_anim_mov_ctrl`. `start`: null for where it is
    pub(crate) unsafe fn lead(self, blend: *mut Blend, start: *const Matrix, is_local: bool) {
        let start = if start.is_null() { self.place() } else { *start };
        if let Some(leader) = self.leader().filter(|_| self.is_led()) {
            return (*leader).next(blend, &start, is_local);
        }
        self.stop_leading();
        let model = models::bones(self.visual().cast());
        (*self.life()).mover = Leader::begin(&raw mut (*self.form()).place, &start, model, blend);
        self.is_moved(true);
        if let Some(npc) = Npc::of(self) {
            npc.is_led();
        }
    }
    /// `destroy_anim_mov_ctrl`
    pub(crate) unsafe fn is_led_no_more(self) {
        let leader = (*self.life()).mover;
        (*self.life()).mover = null_mut();
        if !leader.is_null() {
            Leader::end(leader);
        }
        self.is_moved(false);
        if let Some(npc) = Npc::of(self) {
            npc.is_let_go();
        }
    }
    /// Its body only shows itself while an animation moves it.
    unsafe fn is_moved(self, on: bool) {
        if self.is(Is::PhysicsShellHolder) && !self.support().is_null() {
            xr_rs_support_is_moved(self.support(), on);
        }
    }
    /// The frame of the animation that leads it, if there is one
    pub(crate) unsafe fn follow_leader(self) {
        match self.leader() {
            Some(leader) if (*leader).leads() => (*leader).frame(),
            Some(_) => self.stop_leading(),
            None => {}
        }
    }

    // ---- who looks at its bones ----

    /// Null without a model that has bones
    pub unsafe fn bones(self) -> Bones {
        let look = self.visual();
        if look.is_null() { null_mut() } else { models::bones(look.cast()) }
    }
    /// Is called from now on whenever the bones of its model were calculated anew, before all others if it wants to be `first`. A second time
    /// is none. `whom` of the model is this object.
    pub unsafe fn watch(self, call: Calculated, first: bool) {
        let bones = self.bones();
        let all = &mut *(*self.life()).watchers;
        if !bones.is_null() && !all.iter().any(|&other| core::ptr::fn_addr_eq(other, call)) {
            if all.is_empty() {
                models::watch(bones, watched, self.address());
            }
            all.push(call);
        }
        if first && !all.is_empty() {
            let last = all.len() - 1;
            all.swap(0, last);
        }
    }
    pub unsafe fn watch_no_more(self, call: Calculated) {
        let bones = self.bones();
        let all = &mut *(*self.life()).watchers;
        let Some(place) = all.iter().position(|&other| core::ptr::fn_addr_eq(other, call)).filter(|_| !bones.is_null()) else { return };
        all.remove(place);
        if all.is_empty() {
            self.is_not_watched();
        }
    }
    unsafe fn is_not_watched(self) {
        let bones = self.bones();
        if !bones.is_null() {
            models::watch_nobody(bones);
        }
    }
    /// The model is about to go.
    pub(super) unsafe fn leaves_model(self) {
        let bones = self.bones();
        if !bones.is_null() {
            self.is_not_watched();
        }
        #[cfg(windows)] // where the renderer of the game is
        crate::graphics::game::forget_marks_at(self.place_pointer());
        let shown_by = (*self.life()).shown_by;
        if !shown_by.is_null() {
            crate::attached::show::stop_standing(shown_by);
        }
    }
}

/// The bones of the model of an object were calculated anew.
unsafe extern "C-unwind" fn watched(bones: *const Body) {
    let bones = bones.cast_mut();
    let Some(it) = Object::new(models::watcher(bones)) else { return };
    let all = (*it.life()).watchers;
    let mut i = 0;
    // One of them may leave meanwhile.
    while let Some(&call) = (&*all).get(i) {
        call(bones);
        i += 1;
    }
}

/// `eSA_World`
const IN_WORLD: u16 = 0;

/// Makes the box and the ball of its model large enough for what hangs on it.
unsafe extern "C-unwind" fn make_room(bones: *const Body) {
    let bones = bones.cast_mut();
    const GREEN: u32 = 0xff00_ff00;
    let Some(it) = Object::new(models::watcher(bones)) else { return };
    owner::grow(attached(it), bones, IN_WORLD);
    if psDeviceFlags2.get() & rsDBGDrawVisBoxes != 0 {
        let look = models::look(bones);
        let mut place = Matrix::IDENTITY;
        place.c = (*models::ball(look)).p;
        let size = &*models::range(look);
        debug_shapes::cube(&it.place().mul_43(&place), (size.max - size.min) * 0.5, GREEN, false);
    }
}

/// Whether something hangs on it, which wants room
pub(crate) unsafe fn has_room(it: Object, on: bool) {
    if on {
        it.watch(make_room, false)
    } else {
        it.watch_no_more(make_room)
    }
}

// ---- from its first moment to its last ----

/// What hangs on it
fn attached(it: Object) -> *mut Named {
    // SAFETY: only its place
    unsafe { (&raw mut (*it.life()).attachments).cast() }
}

pub(crate) unsafe fn is_made(it: Object) {
    it.life().write(Life {
        face: null_mut(),
        ground: memory::new(Place { cell: u32::MAX, point: u16::MAX }).cast(),
        ini: null_mut(),
        mover: null_mut(),
        obstacle: null_mut(),
        listeners: xr_rs_listeners_new().cast(),
        watchers: Box::into_raw(Box::default()),
        shown_by: null_mut(),
        attachments: Named::new(),
        server_flags: u32::MAX,
        story: u32::MAX,
        script_class: -1,
        may_go: false,
        spawned_at: 0,
        is_spawned: false,
        is_removed: false,
        whole_kind: crate::object::NO_WHOLE,
        whole: null_mut(),
    });
    attached(it).write(Named::new());
}
pub(crate) unsafe fn is_deleted(it: Object) {
    owner::clear(attached(it));
    attached(it).drop_in_place();
    it.is_led_no_more();
    let life = it.life();
    if !(*life).obstacle.is_null() {
        xr_rs_footprint_free((*life).obstacle.cast());
        (*life).obstacle = null_mut();
    }
    memory::free((*life).ground.cast());
    (*life).ground = null_mut();
    xr_rs_listeners_free((*life).listeners.cast());
    drop(Box::from_raw((*life).watchers));
    (&raw mut (*life).attachments).drop_in_place();
}
/// `Load`
pub(crate) unsafe fn reads(it: Object, section: &CStr) {
    things::load(it, section);
    it.set_in_tree(HEARS, false);
}
/// `reinit`
pub(crate) unsafe fn begins_again(it: Object) {
    (*(*it.life()).watchers).clear();
    it.is_nowhere();
    it.listeners().forget_all();
}

// ---- what comes from the server ----

/// `OnEvent`
pub(crate) unsafe fn happens(it: Object, packet: &mut NetPacket, event: u16) {
    match event {
        ev::HIT => {
            let mut blow = Blow { packet: event, ..Blow::NONE };
            blow.hear(packet).unwrap_or_else(|error| crate::crash::fatal(&error.to_string()));
            blow.who = game().find_any(blow.who_id);
            if blow.who.is_none() {
                log(format!("! ERROR: hitter object [{}] is NULL on client.", blow.who_id).as_bytes());
            }
            it.learns_who_hit(blow.who, game().find_any(blow.weapon_id));
            it.is_told(Deed::hit_with(&mut blow));
        }
        ev::DESTROY => is_told_to_go(it),
        _ => {}
    }
}
/// `net_Save`
pub(crate) unsafe fn saves(it: Object, packet: &mut NetPacket) {
    const FITS: &str = "NET_Packet overflow: an object exceeds the 16 KB of a packet";
    let start = packet.w_chunk_open16().expect(FITS);
    it.is_told(Deed::of(What::Save, 0, &raw mut *packet));
    xr_rs_listeners_save(it.listeners(), packet);
    packet.w_chunk_close16(start).expect(FITS);
}
/// `u_EventGen`
unsafe fn write_event(packet: &mut NetPacket, event: u16, to: u16) {
    const M_EVENT: u16 = 8;
    let time = everybody().server_time();
    let done = packet.w_begin(M_EVENT).and_then(|()| packet.w_u32(time)).and_then(|()| packet.w_u16(event)).and_then(|()| packet.w_u16(to));
    done.expect("an event has room in a new packet");
}

// ---- each frame ----

/// `UpdateCL`
pub(super) unsafe fn has_frame(it: Object) {
    things::update(it);
    owner::update(it.address().cast(), frame());
    if it.parent().is_some() {
        return;
    }
    if let Some(obstacle) = (*it.life()).obstacle.cast::<crate::stalkers::detours::Footprint>().as_ref() {
        xr_rs_footprint_moved(obstacle);
    }
}
/// `shedule_Update`
pub(crate) unsafe fn thinks(it: Object, milliseconds: u32) {
    things::planned_update(it);
    xr_rs_listeners_update(it.listeners(), milliseconds);
}
/// `renderable_Render`
pub(crate) unsafe fn is_drawn(it: Object, scene: *mut Scene) {
    things::be_crow(it);
    let shown_by = (*it.life()).shown_by;
    if !shown_by.is_null() && !(*shown_by).whole.seen.draws_often {
        return;
    }
    let tag = (*scene).tag;
    // One that is drawn by whoever holds it adds its own bits to his.
    let mask = (*it.form()).bus_mask;
    if it.parent().is_some() && mask != 0 {
        (*scene).tag = tag | mask & xr_rs_sb_masks_live(bus::game(), &mut [0; 3]);
    }
    xr_rs_scene_add(scene, it.visual().cast(), &raw const (*it.form()).place);
    models::seen_in(it.visual().cast(), frame());
    owner::draw(it.address().cast(), scene.cast());
    (*scene).tag = tag;
}
/// `OnChangeVisual`
pub(super) unsafe fn looks_else(it: Object) {
    things::looks_else(it);
    it.stop_leading();
}

exports! {
    fn xr_rs_object_is_made(it: Object) { is_made(it) }
    fn xr_rs_object_is_deleted(it: Object) { is_deleted(it) }
    fn xr_rs_object_reads_again(it: Object) { (*it.life()).script_class = xr_rs_object_class_number(it.class()) }
    fn xr_rs_object_begins_again(it: Object) { begins_again(it) }
    /// False: it can not
    fn xr_rs_object_comes(it: Object, record: *mut c_void) -> bool { comes(it, record) }
    fn xr_rs_object_wants_to_go(it: Object) { wants_to_go(it) }
    fn xr_rs_object_happens(it: Object, packet: &mut NetPacket, event: u16) { happens(it, packet, event) }
    fn xr_rs_object_saves(it: Object, packet: &mut NetPacket) { saves(it, packet) }
    fn xr_rs_object_begin_event(packet: &mut NetPacket, event: u16, to: u16) { write_event(packet, event, to) }
    fn xr_rs_object_send(packet: *mut NetPacket) { everybody().send(&mut *packet) }
    fn xr_rs_object_has_frame(it: Object) { has_frame(it) }
    fn xr_rs_object_thinks(it: Object, milliseconds: u32) { thinks(it, milliseconds) }
    fn xr_rs_object_is_drawn(it: Object, scene: *mut Scene) { is_drawn(it, scene) }
    fn xr_rs_object_looks_else(it: Object) { looks_else(it) }
    fn xr_rs_object_moves(it: Object) {
        moves(it);
        things::move_in_tree(it);
    }
    /// Its parent lets go of it.
    fn xr_rs_object_is_let_go(it: Object) { ground::happens(it, Event::LetGo, None) }

    // Led by an animation
    fn xr_rs_object_lead(it: Object, blend: *mut Blend, start: *const Matrix, is_local: bool) { it.lead(blend, start, is_local) }
    fn xr_rs_object_is_led_no_more(it: Object) { it.is_led_no_more() }
    fn xr_rs_object_is_led(it: Object) -> bool { it.is_led() }
    fn xr_rs_object_follows_leader(it: Object) { it.follow_leader() }

    // Its bones
    fn xr_rs_object_watch(it: Object, call: Calculated, first: bool) { it.watch(call, first) }
    fn xr_rs_object_watch_no_more(it: Object, call: Calculated) { it.watch_no_more(call) }
    fn xr_rs_object_show_body(it: Object) {
        let shell = if it.is(Is::PhysicsShellHolder) { it.body() } else { None };
        if let Some(shell) = shell {
            show::xr_rs_debug_shapes_body(shell, it.bones(), &it.place());
        }
    }
}

/// `CSE_Abstract::name_replace`, or its section if it has no name of its own
pub(super) fn name_of(section: SharedStr, own: *const c_char) -> SharedStr {
    // SAFETY: a text or null
    let own = if own.is_null() { c"" } else { unsafe { CStr::from_ptr(own) } };
    if own.is_empty() { section } else { crate::configs::shared(own.to_bytes()) }
}

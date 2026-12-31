//! The model of something attached: which one, what motion it plays, how it is drawn and with which shaders.

use super::host::{self, frame, item_bones, item_of, now, Bones, Graph, Look, Moves, Name, Object};
use super::{body, bones, family, owner, place, T, CAMERA, HUD, NO_KIND, WORLD};
use crate::gear::attachments::{motion_length, seen, Grown};
use crate::graphics::hands as models;
use crate::graphics::skeleton::body::Body;
use crate::items::hand_calls::{Hand, Item};
use crate::text_and_console::settings::say;
use crate::graphics::picture_list::{xr_rs_pictures_cull, xr_rs_pictures_world, EVERY_SIDE, USUAL_SIDE};
use crate::interface::screen::in_world;
use crate::math::{color, Matrix, Vec3};
use crate::scripts::added_motions;
use crate::scripts::bind::offer::{Answer, Pointer, Text};
use crate::scripts::calls::Function;
use crate::scripts::windows::{self, ScriptDialog};
use core::ffi::{c_char, CStr};
use crate::debug_shapes::xr_rs_debug_shapes_box;
use crate::engine_settings::flags;
use crate::graphics::scene::{xr_rs_scene_add, xr_rs_scene_add_screen, xr_rs_scene_object};
use crate::graphics::settings::psDeviceFlags2;
use crate::interface::native::face::{xr_rs_window_draw, xr_rs_window_update};
use core::ptr::{addr_of_mut, null_mut};

/// `ShaderBus`: whose hands something is in
const HUD_BITS: u32 = 0x3FF;
const BY_PLAYER: u32 = 0x40;
const BY_ITEM: u32 = 0x80;

fn is_near(kind: u16) -> bool {
    kind == HUD || kind == CAMERA
}

/// Those of a model, or null
pub unsafe fn bones_of(look: Look) -> Bones {
    if look.is_null() { null_mut() } else { models::bones(look) }
}

pub unsafe fn load(t: T, model: Text, keeps_follows: bool) {
    let model = host::name(model);
    if (*t).model.id == model.id {
        return;
    }
    (*t).model = model;
    let mut count_before = 0;
    let before = bones_of(host::own_look(t));
    if !before.is_null() {
        count_before = models::bone_count(before);
        family::leave_body(t);
        host::drop_model(t);
    }
    (*t).whole.seen.shaders = NO_KIND;
    let look = host::make_model(t, model);
    models::keep_near(look, is_near((*t).whole.seen.kind));
    family::join_body(t);
    body::renew(t);
    host::tree_moved(t);

    let now = models::bones(look);
    if keeps_follows && !(*t).follows.is_empty() && count_before <= models::bone_count(now) {
        for (&bone, &follow) in &(*t).follows {
            ((*follow).on, (*follow).on_other) = (now, false);
            bones::tie(now, bone, follow, (*follow).overwrites);
        }
        play(t, Text((*t).motion.text), false, 1.0);
    }
    models::watch(now, calculated, t.cast());
    models::draw_often(host::look(t), true);
    models::calculate_anew(bones::bones(t));
    refresh(t, (*t).whole.seen.kind);
}

/// Its bones are somewhere else now: its box has to have room for its children.
unsafe extern "C-unwind" fn calculated(b: *const Body) {
    let b = b.cast_mut();
    let t: T = models::watcher(b).cast();
    if t.is_null() {
        return;
    }
    if models::is_range_new(b) {
        grow(&raw const (*t).children, b, (*t).whole.seen.kind);
    }
    if psDeviceFlags2.get() & flags::rsDBGDrawVisBoxes != 0 {
        let (range, middle) = (*models::range(models::look(b)), (*models::ball(models::look(b))).p);
        let at = (*(*t).at).mul_43(&Matrix { c: middle, ..Matrix::IDENTITY });
        xr_rs_debug_shapes_box(&at, &range.max.sub(range.min).mul(0.5), color::argb(255, 150, 0, 150), (*t).whole.seen.kind == HUD);
    }
}

/// The box of what it hangs on takes up its own, from the inside out.
pub unsafe fn refresh(t: T, kind: u16) {
    let mut a = t;
    while !a.is_null() {
        let bones = bones::bones(a);
        if !bones.is_null() {
            models::calculate_anew(bones);
        }
        a = (*a).parent;
    }
    if !(*t).top.is_null() {
        owner::refresh((*t).top, kind);
    }
}

/// Makes room for those of a kind in the box and the ball of the model `b` that they hang on.
pub unsafe fn grow(all_that_hang: *const owner::Named, b: Bones, kind: u16) {
    let look = models::look(b);
    let (all, ball) = (models::range(look), models::ball(look));
    owner::each(all_that_hang, |child| {
        if (*child).whole.seen.kind != kind {
            return;
        }
        let other = *models::range(models::look(bones::bones(child)));
        let bone = *place::bone_of(child, b);
        let mut grown = Grown { other, bone, offset: (*child).whole.seen.hung.place, all: *all, ball: *ball };
        grown.decide();
        (*all, *ball) = (grown.all, grown.ball);
    });
}

pub unsafe fn set_kind(t: T, kind: u16) {
    let before = (*t).whole.seen.kind;
    if !(*t).whole.set_kind(kind) {
        return;
    }
    let kind = (*t).whole.seen.kind;
    let look = host::look(t);
    if !look.is_null() {
        models::keep_near(look, is_near(kind));
    }
    refresh(t, before);
    refresh(t, kind);
}

/// How long it takes in ms, 0 for one that goes on for ever or that there is not. Then it is "idle".
pub unsafe fn play(t: T, name: Text, mixes: bool, speed: f32) -> u32 {
    let a = models::moves(bones::bones(t));
    if a.is_null() {
        return 0;
    }
    let Some(motion) = motion(a, name.0).or_else(|| motion(a, c"idle".as_ptr())) else { return 0 };
    for part in 0..models::part_count(a) {
        models::play(a, part, motion, mixes, speed);
    }
    let length = length_of(a, motion, speed);
    (*t).whole.begin(now(), length);
    (*t).motion = host::name(name);
    (*t).on_end = None;
    models::go_on(a);
    models::calculate_anew(bones::bones(t));
    length
}

/// Null for a model without motions
pub unsafe fn moves_of(t: T) -> Moves {
    models::moves(bones::bones(t))
}

pub unsafe fn some_moves(t: T) -> Option<Moves> {
    Some(moves_of(t)).filter(|moves| !moves.is_null())
}

/// `PlayMotion_Add`: on top of what it plays
pub unsafe fn play_on_top(t: T, name: Text, mixes: bool, speed: f32) -> impl Answer {
    let numbers = added_motions::play_attached(moves_of(t), name, mixes, speed);
    if let Some(moves) = some_moves(t) {
        models::go_on(moves);
        models::calculate_anew(bones::bones(t));
    }
    numbers
}

unsafe fn motion(a: Moves, name: *const c_char) -> Option<u32> {
    let motion = models::motion(a, name);
    (motion != u32::MAX).then_some(motion)
}

unsafe fn length_of(a: Moves, motion: u32, speed: f32) -> u32 {
    if models::stops(a, motion) {
        motion_length(models::length(a, motion), models::usual_speed(a, motion), speed)
    } else {
        0
    }
}

/// Tells the script that wanted to know that its motion is over. No if there is none
unsafe fn tell_end(t: T) -> bool {
    let told = (*t).on_end.take();
    if let Some(function) = &told {
        function.call(());
    }
    told.is_some()
}

pub unsafe fn update(t: T, frame: u32) {
    if (*t).whole.seen.frame == frame {
        return;
    }
    (*t).whole.seen.frame = frame;
    // Children are drawn together with what they hang on, and what is in the level as a part of it.
    let root = core::ptr::read(&raw const (*family::root(t)).whole.seen);
    if (*t).whole.changes_shaders(&root) {
        let look = host::own_look(t);
        if !look.is_null() {
            models::set_hud(look, (*t).whole.seen.shaders == HUD);
        }
    }
    if let Some(window) = (*t).window {
        xr_rs_window_update(window);
    }
    if !stands_for_another(t) && (*t).whole.is_over(now()) && !tell_end(t) {
        play(t, Text(c"idle".as_ptr()), true, 1.0);
    }
    bones::update_follows(t);
    let bones = bones::bones(t);
    let a = models::moves(bones);
    if !a.is_null() {
        models::go_on(a);
    }
    models::calculate_anew(bones);
    family::each(t, |child| update(child, frame));
}

// ---- The model of an object, shown here instead of its own

pub unsafe fn stands_for_another(t: T) -> bool {
    !(*t).object.is_null() || !(*t).item.is_null()
}

/// What hangs on the object whose model it shows, as far as it is of the kind that would be seen there
pub unsafe fn each_of_owner(t: T, mut what: impl FnMut(T)) {
    if !stands_for_another(t) {
        return;
    }
    let owner = if (*t).object.is_null() { Hand::new((*t).item).address() } else { (*t).object };
    let kind = if (*t).whole.seen.kind == WORLD { WORLD } else { HUD };
    owner::each_of(owner, |other| {
        if (*other).whole.seen.kind == kind {
            what(other);
        }
    });
}

/// What hangs on the owner of its model moves with it, and is placed on it.
pub unsafe fn update_owner(t: T) {
    each_of_owner(t, |other| {
        update(other, frame());
        place::update(other, bones::bones(t), (*t).at);
    });
}

pub unsafe fn draw_owner_often(t: T, on: bool) {
    if (*t).whole.seen.draws_often == on {
        return;
    }
    (*t).whole.seen.draws_often = on;
    tell_owner(t, on);
}

unsafe fn tell_owner(t: T, often: bool) {
    if !(*t).object.is_null() {
        draw_object_often((*t).object, often);
    }
    if !(*t).item.is_null() {
        draw_item_often((*t).item, often);
    }
}

unsafe fn draw_object_often(object: *mut Object, on: bool) {
    let look = host::object_look(object);
    assert!(!look.is_null(), "an object without a model cannot be shown by something attached");
    models::draw_often(look, on);
}

unsafe fn draw_item_often(item: Item, on: bool) {
    models::draw_often(models::look(item_bones(Hand::new(item))), on);
}

/// Shows the model of an object from now on, in hands that of its item there. Null for its own.
pub unsafe fn stand_for(t: T, object: *mut Object, in_hands: bool) {
    if object.is_null() {
        return stop_standing(t);
    }
    let item = if in_hands { item_of(object).map_or(null_mut(), Hand::item) } else { null_mut() };
    let shown_by = if item.is_null() { host::object_shown_by(object) } else { &raw mut Hand::new(item).it().shown_by };
    if !(*shown_by).is_null() {
        stop_standing(*shown_by);
    }
    *shown_by = t;
    if !item.is_null() {
        (*t).item = item;
        draw_item_often(item, (*t).whole.seen.draws_often);
        return;
    }
    (*t).object = object;
    draw_object_often(object, (*t).whole.seen.draws_often);
    body::renew(t);
}

pub unsafe fn stop_standing(t: T) {
    if !stands_for_another(t) {
        return;
    }
    tell_owner(t, false);
    let (object, item): (*mut Object, Item) = ((*t).object, (*t).item);
    if !object.is_null() {
        *host::object_shown_by(object) = null_mut();
    }
    if !item.is_null() {
        Hand::new(item).it().shown_by = null_mut();
    }
    (*t).object = null_mut();
    (*t).item = null_mut();
    body::renew(t);
}

// ---- Drawing

pub unsafe fn draw(t: T, model: Bones, parent: &Matrix, g: *mut Graph) {
    draw_at(t, &place::placed(t, model, parent), g);
}

pub unsafe fn draw_at(t: T, at: &Matrix, g: *mut Graph) {
    let a = addr_of_mut!((*t).whole.seen);
    if !(*a).is_visible {
        return;
    }
    let look = host::look(t);
    models::seen_in(look, frame());
    if !(*g).is_of_hands() && (*t).parent.is_null() {
        xr_rs_scene_add_screen(g, host::drawn(t).cast());
    }
    // Its caller's tag comes back in the end. A new object of the graph leaves only its own bits in there.
    let tag_before = (*g).tag;
    // Read once, a script may change it on another thread.
    let whose = (&raw const (*a).hud_category).read_volatile();
    let mut tag = tag_before;
    if whose != 0 && (*g).is_of_hands() {
        tag = tag & !HUD_BITS | if whose == 1 { BY_PLAYER } else { BY_ITEM };
    }
    // The pixels belong to the object that draws it. In the level it draws itself, and where the graph has no object the
    // number stays as it is.
    let (object_before, kept_before, own) = ((*g).object, (*g).keep_place, host::drawn(t).cast());
    if !object_before.is_null() {
        (*a).owner = if object_before == own { u16::MAX } else { crate::drawn::number(object_before.cast()) as u16 };
    }
    xr_rs_scene_object(g, own, (*host::form(t)).bus_mask, true);
    tag |= (*g).tag;
    (*g).tag = tag;
    let fov_before = core::mem::replace(&mut (*g).fov, (*a).fov);
    xr_rs_scene_add(g, look, at);
    (*g).fov = fov_before;
    ((*g).object, (*g).keep_place, (*g).tag) = (object_before, kept_before, tag);

    each_of_owner(t, |other| draw(other, bones::bones(t), at, g));
    family::each(t, |child| draw(child, bones::bones(t), at, g));
    (*g).tag = tag_before;
}

/// The screens of its children and its own
pub unsafe fn draw_screens(t: T) {
    family::each(t, |child| draw_screens(child));
    if let Some(window) = (*t).window {
        let bone = place::bone_or_root(bones::bones(t), (*t).whole.seen.screen_bone);
        let at = seen(&*(*t).at, &*bone, Some(&(*t).whole.seen.screen.place));
        in_world(|| {
            xr_rs_pictures_cull(EVERY_SIDE);
            xr_rs_pictures_world(&at);
            xr_rs_window_draw(window);
            xr_rs_pictures_cull(USUAL_SIDE);
        });
    }
}

/// `function` makes its screen. Nothing for none
pub unsafe fn set_screen(t: T, function: Text) {
    if function.0.is_null() || *function.0 == 0 {
        (*t).screen = Name::NONE;
        (*t).window = None;
        return;
    }
    let name = host::name(function);
    if (*t).screen.id == name.id {
        return;
    }
    let called = CStr::from_ptr(function.0).to_bytes();
    let complain = |what: &str| {
        say([b"![Script Attachment]: ", what.as_bytes(), b" [", called, b"]"].concat());
    };
    let Some(make) = Function::find_for::<ScriptDialog>(called) else {
        return complain("There is no such function for a script UI:");
    };
    let Some(window) = windows::face_of_dialog(make.ask::<Pointer<ScriptDialog>>(())) else {
        return complain("Failed to load script UI");
    };
    (*t).window = Some(window);
    (*t).screen = name;
}

// ---- Shaders of its parts

/// Each part of its model with its number, or the whole model if it has none, until told to stop. False without a model
pub unsafe fn each_part(t: T, mut each: impl FnMut(Look, Option<u32>) -> bool) -> bool {
    let whole = host::look(t);
    if whole.is_null() {
        return false;
    }
    let (shown, hidden) = (models::all_parts(whole, false), models::all_parts(whole, true));
    if shown.is_none() && hidden.is_none() {
        each(whole, None);
    }
    for list in [shown, hidden].into_iter().flatten() {
        for &part in list {
            if !each(part, Some(models::number(part))) {
                return true;
            }
        }
    }
    true
}

/// The part with this number, or all of them if it is less than 1
pub unsafe fn change_parts(t: T, id: i32, change: &mut dyn FnMut(Look)) {
    each_part(t, |part, number| {
        if id < 1 || number.is_none_or(|number| number == id as u32) {
            change(part);
            return id < 1;
        }
        true
    });
}

/// The middle of its model, which may be nowhere
pub unsafe fn middle(t: T) -> Vec3 {
    crate::gear::attachments::middle((*models::ball(host::look(t))).p)
}

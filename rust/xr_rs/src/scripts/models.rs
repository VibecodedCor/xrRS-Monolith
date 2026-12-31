//! What scripts do with the models of objects (`game_object`): bones by number or name, where they are and whether they are seen,
//! shaders and textures of the parts, and where shots begin on what the player holds.
//!
//! Most of it works on two models: that in the world, and that in the player's hands. For the player the second one is the hands
//! themselves. The models are the engine's; what the hands hold and where is [`HeldItem`].

use crate::physics::hands as bodies;
use crate::game_object;
use super::bind::offer::{offer, overload, Answer, ByValue, New, Nothing, Text};
use super::engine::engine;
use super::lua::{lua, State};
use super::records::GameObject;
use crate::game_object::body::has_no_body;
use crate::graphics::hands::{self as models, Bones, Look};
use crate::items::held::{flag, Measures};
use crate::game_settings::print_bone_warnings;
use crate::items::hand_calls::Hand;
use crate::levels;
use crate::items::held_item::HeldItem;
use crate::items::on_screen::Hands;
use crate::object::{Kind as ObjectKind, Object};
use crate::physics::for_scripts;
use crate::player::Player;
use super::errors::Kind;
use crate::math::{Box3, Matrix, Vec3};
use core::ffi::{c_char, c_int, CStr};
use core::ptr::{null, null_mut};

/// An item as the player sees it. All of it is null while nobody holds it.
struct Held {
    item: *mut HeldItem,
    model: Bones,
    section: *const c_char,
}

/// The player's own legs, null while they are not shown
unsafe fn legs_of(player: Object) -> Look {
    let legs = Player::of(player).map_or(null_mut(), |player| player.own_legs());
    if legs.is_null() { null_mut() } else { models::look(legs) }
}

const NO_BONE: u16 = u16::MAX;
const NOTHING: Text = Text(c"".as_ptr());
/// Of the hands: up to this one a bone is looked up in the left arm.
const LAST_LEFT: u16 = 20;
/// Where C++ ended the game
const GONE: &str = "Accessing destroyed object";

type G = *mut GameObject;
type Try<T> = Result<T, &'static str>;

unsafe fn log(line: String) {
    engine().log(&[line.as_bytes()]);
}

unsafe fn complain(line: String) {
    engine().script_log(Kind::Error, line.as_bytes());
}

unsafe fn shown(t: *const c_char) -> String {
    if t.is_null() { "(null)".into() } else { CStr::from_ptr(t).to_string_lossy().into_owned() }
}

/// The hands, null if there are none. And where they are, now and before
unsafe fn arm(is_left: bool) -> (Bones, [Matrix; 2]) {
    let i = usize::from(is_left);
    let hands = Hands::now().filter(|hands| !hands.seen().models[i].is_null());
    hands.map_or((null_mut(), [Matrix::IDENTITY; 2]), |hands| {
        let seen = hands.seen();
        ((hands.models().bones)(seen.models[i]).cast(), [seen.place[i], seen.place_before[i]])
    })
}

/// Null if it has no model, or one without bones
unsafe fn model_of(object: Object) -> Bones {
    let look: Look = object.visual().cast();
    if look.is_null() { null_mut() } else { models::bones(look) }
}

/// A script has asked for a bone that there is not.
unsafe fn wrong_bone(object: Object) {
    if engine().is_debug() && print_bone_warnings.get() != 0 {
        let name = object.section();
        log(format!("![bone_position] Incorrect bone_id provided for {} ({}), fallback to root bone", String::from_utf8_lossy(name.text()), object.id()));
        engine().print_stack();
    }
}

/// What a script means by a game object: nothing if that is gone
#[derive(Clone, Copy)]
struct Thing(Option<Object>);

impl Thing {
    unsafe fn of(g: G) -> Thing {
        Thing(super::owners::object(g).ok().and_then(|object| Object::new(object.cast())))
    }

    fn there(self) -> Try<Object> {
        self.0.ok_or(GONE)
    }

    /// None if it is nothing that can be held
    unsafe fn held(self) -> Option<Held> {
        let item = Hand::of(self.0?)?.on_screen();
        let none = Held { item, model: null_mut(), section: null() };
        Some(item.as_ref().map_or(none, |it| Held { item, model: it.model.cast(), section: it.section().as_ptr() }))
    }

    unsafe fn is_player(self) -> bool {
        self.0.is_some_and(|it| it.is(ObjectKind::Actor))
    }

    /// Its model. In the hands there may be none.
    unsafe fn model(self, in_hands: bool, is_left: bool) -> Try<Bones> {
        if !in_hands {
            Ok(model_of(self.there()?))
        } else if let Some(held) = self.held() {
            Ok(held.model)
        } else if self.is_player() {
            Ok(arm(is_left).0)
        } else {
            Ok(null_mut())
        }
    }
}

// ---- where it is ----

/// The model in the player's hands as a whole, if that is what is asked for
unsafe fn whole_in_hands(it: Thing, in_hands: bool) -> Option<Look> {
    let held = if in_hands { it.held() } else { None };
    held.filter(|held| !held.model.is_null()).map(|held| models::look(held.model))
}

unsafe fn center(g: G, in_hands: bool) -> Try<New<Vec3>> {
    let it = Thing::of(g);
    if let Some(whole) = whole_in_hands(it, in_hands) {
        return Ok(New((*models::ball(whole)).p));
    }
    Ok(New(it.there()?.bounds_now().p))
}

unsafe fn bounding_box(g: G, in_hands: bool) -> Try<New<Box3>> {
    let it = Thing::of(g);
    Ok(New(match whole_in_hands(it, in_hands) {
        Some(whole) => *models::range(whole),
        None => it.there()?.bounds().unwrap_or_default(),
    }))
}

unsafe fn place(g: G, in_hands: bool) -> Try<New<Matrix>> {
    let it = Thing::of(g);
    let object = it.there()?;
    if !in_hands {
        return Ok(New(object.place()));
    }
    match it.held().and_then(|held| held.item.as_ref()) {
        Some(item) => Ok(New(item.place)),
        None => {
            log(format!("!CScriptGameObject::XForm xform is null for {}", String::from_utf8_lossy(object.name().text())));
            Ok(New(Matrix::IDENTITY))
        }
    }
}

// ---- bones ----

/// Which bone a script means
trait Which: Copy {
    unsafe fn number(self, it: Thing, in_hands: bool) -> Try<u16>;
}

impl Which for u16 {
    unsafe fn number(self, _: Thing, _: bool) -> Try<u16> {
        Ok(self)
    }
}

impl Which for Text {
    unsafe fn number(self, it: Thing, in_hands: bool) -> Try<u16> {
        let model = it.model(in_hands, false)?;
        let has_name = !self.0.is_null() && *self.0 != 0;
        Ok(if model.is_null() || !has_name { NO_BONE } else { models::find(model, self.0) })
    }
}

/// A script has asked for a bone that there is not.
unsafe fn warns_of_bone(object: Object) {
    if print_bone_warnings.get() != 0 && engine().is_debug() {
        let (section, id) = (shown(object.section().c_text()), object.id());
        log(format!("![bone_position] Incorrect bone_id provided for {section} ({id}), fallback to root bone"));
        engine().print_stack();
    }
}

/// Where a bone is, or the first one if there is no such bone
unsafe fn bone_place(g: G, bone: impl Which, in_hands: bool, before: bool) -> Try<Matrix> {
    let it = Thing::of(g);
    let mut bone = bone.number(it, in_hands)?;
    let is_left = bone <= LAST_LEFT;
    let model = it.model(in_hands, is_left)?;
    if model.is_null() {
        return Ok(Matrix::IDENTITY);
    }
    let whole = if !in_hands {
        // Where it was before is only known in the hands.
        it.there()?.place()
    } else if let Some(held) = it.held() {
        held.item.as_ref().map_or(Matrix::IDENTITY, |item| if before { item.place_before } else { item.place })
    } else {
        arm(is_left).1[usize::from(before)]
    };
    if bone == NO_BONE {
        wrong_bone(it.there()?);
    }
    if bone >= models::bone_count(model) {
        bone = models::root(model);
    }
    Ok(whole.mul_43(&*models::bone(model, bone)))
}

fn turn(place: Matrix) -> New<Vec3> {
    let (h, p, b) = place.hpb();
    New(Vec3::new(h, p, b))
}

unsafe fn bone_parent(g: G, bone: impl Which, in_hands: bool) -> Try<f64> {
    let it = Thing::of(g);
    let bone = bone.number(it, in_hands)?;
    let model = it.model(in_hands, false)?;
    let has_none = model.is_null() || bone == models::root(model) || bone >= models::bone_count(model);
    Ok(if has_none { NO_BONE } else { models::parent(model, bone) }.into())
}

unsafe fn name_of(it: Thing, bone: u16, in_hands: bool) -> Try<Text> {
    if bone == NO_BONE {
        return Ok(NOTHING);
    }
    let model = it.model(in_hands, false)?;
    Ok(if model.is_null() { NOTHING } else { Text(models::bone_name(model, bone)) })
}

unsafe fn is_visible(g: G, bone: impl Which, in_hands: bool) -> Try<bool> {
    let it = Thing::of(g);
    let bone = bone.number(it, in_hands)?;
    if bone == NO_BONE {
        return Ok(false);
    }
    let model = it.model(in_hands, bone <= LAST_LEFT)?;
    Ok(!model.is_null() && models::is_seen(model, bone))
}

unsafe fn show(g: G, bone: impl Which, on: bool, all: bool, in_hands: bool) -> Try<Nothing> {
    let it = Thing::of(g);
    let bone = bone.number(it, in_hands)?;
    if bone == NO_BONE {
        return Ok(Nothing);
    }
    let model = it.model(in_hands, bone <= LAST_LEFT)?;
    if !model.is_null() && on != models::is_seen(model, bone) {
        models::show(model, bone, on, all);
        renew_body(it.there()?);
    }
    Ok(Nothing)
}

/// One with a ragdoll keeps it: a new one would forget its pose and could make the model jump. What is not to be carried needs its record
/// for a new one.
unsafe fn new_body(o: Object) -> bool {
    let Some(kind) = o.whole_kind().filter(|kind| kind.level().is_carried()) else {
        return false;
    };
    if !o.body().is_some_and(|body| crate::physics::hands::is_active(body)) {
        return false;
    }
    game_object::body::has_no_body(o);
    levels::is_thrown(o, kind);
    true
}

/// Says whether it was one that can be.
unsafe fn is_made_anew(it: Object) -> bool {
    let has_active_body = || it.support().is_null() && it.body().is_some_and(|body| bodies::is_active(body));
    match it.whole_kind() {
        // One with a ragdoll keeps it: a new one would forget its pose and could make the model jump. Things of the level need what the
        // server knew of them for a new one.
        Some(kind) if kind.level().is_carried() && has_active_body() => {
            has_no_body(it);
            levels::is_thrown(it, kind);
            true
        }
        _ => false,
    }
}

/// The body of a thing has a shape for each bone that is seen. To make it anew may show and hide bones too, such as those of what
/// hangs on a weapon, so they are put back.
unsafe fn renew_body(object: Object) {
    let model = model_of(object);
    let seen = if model.is_null() { 0 } else { models::seen(model) };
    // A script may still hold what it had of the body before.
    let handle = object.body().map_or(null_mut(), |body| for_scripts::let_go(body));
    let is_new = is_made_anew(object);
    for_scripts::follow(handle, object.body().unwrap_or(null_mut()));
    if !is_new || model.is_null() {
        return;
    }
    let changed = models::seen(model) ^ seen;
    for bone in 0..models::bone_count(model).min(64) {
        if changed >> bone & 1 != 0 {
            models::show(model, bone, seen >> bone & 1 != 0, false);
        }
    }
}

// ---- tables ----

/// Puts something into the table at the top.
unsafe fn put(l: *mut State, key: &CStr, value: impl Answer) {
    lua().push(l, key.to_bytes());
    value.give(l);
    (lua().rawset)(l, -3);
}

/// What `fill` leaves in a new table
struct Table<F>(F);

impl<F: FnOnce(*mut State)> Answer for Table<F> {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().createtable)(l, 0, 0);
        self.0(l);
        1
    }
}

unsafe fn list_bones(g: G, in_hands: bool) -> Try<impl Answer> {
    let model = Thing::of(g).model(in_hands, false)?;
    Ok(Table(move |l: *mut State| unsafe {
        if !model.is_null() {
            models::each_name(model, |name, bone| {
                (lua().pushnumber)(l, f64::from(bone));
                (lua().pushstring)(l, name);
                (lua().rawset)(l, -3);
            });
        }
    }))
}

// ---- shaders and textures ----

/// All parts with their numbers, or the model itself as the first if it has no lists of them
unsafe fn tell_parts(whole: Look, at_first: bool, l: *mut State) {
    let one = |number: i32, part: Look| {
        let first = if at_first { 3 } else { 1 };
        (lua().pushnumber)(l, f64::from(number));
        (lua().createtable)(l, 0, 0);
        put(l, c"shader", Text(models::text(part, first)));
        put(l, c"texture", Text(models::text(part, first + 1)));
        (lua().rawset)(l, -3);
    };
    let (seen, hidden) = (models::all_parts(whole, false), models::all_parts(whole, true));
    if seen.is_none() && hidden.is_none() {
        return one(1, whole);
    }
    for &part in seen.unwrap_or_default().iter().chain(hidden.unwrap_or_default()) {
        one(models::number(part) as i32, part);
    }
}

/// The part with this number, or all of them if it is less than 1
unsafe fn change_parts(whole: Look, number: i32, change: impl Fn(Look)) {
    let (seen, hidden) = (models::all_parts(whole, false), models::all_parts(whole, true));
    if seen.is_none() && hidden.is_none() {
        return change(whole);
    }
    let mut all = seen.unwrap_or_default().iter().chain(hidden.unwrap_or_default()).copied();
    if number < 1 {
        all.for_each(change);
    } else if let Some(part) = all.find(|&part| models::number(part) as i32 == number) {
        change(part);
    }
}

/// The model in the hands, or that in the world if there is none
unsafe fn dressed(it: Thing, in_hands: bool) -> Try<Option<Look>> {
    let in_hands = if in_hands { it.model(true, false)? } else { core::ptr::null_mut() };
    let model = if in_hands.is_null() { it.model(false, false)? } else { in_hands };
    Ok((!model.is_null()).then(|| models::look(model)))
}

unsafe fn shaders(g: G, in_hands: bool, at_first: bool) -> Try<impl Answer> {
    let whole = dressed(Thing::of(g), in_hands)?;
    Ok(Table(move |l: *mut State| unsafe {
        match whole {
            Some(whole) => tell_parts(whole, at_first, l),
            None => put(l, c"error", true),
        }
    }))
}

unsafe fn dress(g: G, number: i32, in_hands: bool, change: impl Fn(Look) + Copy) -> Try<Nothing> {
    let it = Thing::of(g);
    if in_hands && it.held().is_none() && it.is_player() {
        for arm in [arm(false).0, arm(true).0] {
            if !arm.is_null() {
                change_parts(models::look(arm), number, change);
            }
        }
    } else if let Some(whole) = dressed(it, in_hands)? {
        change_parts(whole, number, change);
    }
    Ok(Nothing)
}

/// What only the player has, for a function of this name
unsafe fn of_player(g: G, function: &str, what: impl Fn(Option<Object>) -> Look) -> Option<Look> {
    let it = Thing::of(g);
    if !it.is_player() {
        complain(format!("CActor : cannot access class member {function}!"));
        return None;
    };
    Some(what(it.0)).filter(|part| !part.is_null())
}

unsafe fn used(_: Option<Object>) -> Look {
    let hands = Hands::now().filter(|hands| !hands.seen().script_model.is_null());
    hands.map_or(null_mut(), |hands| hands.look_of(hands.seen().script_model))
}

/// The player's own, null while they are not shown
/// The player's legs, null while they are not shown
unsafe fn legs(player: Option<Object>) -> Look {
    let model = player.and_then(Player::of).map_or(null_mut(), |player| player.seen_legs());
    if model.is_null() { null_mut() } else { models::look(model) }
}

fn told(whole: Option<Look>) -> impl Answer {
    Table(move |l: *mut State| unsafe {
        if let Some(whole) = whole {
            tell_parts(whole, false, l);
        }
    })
}

unsafe fn put_on(whole: Option<Look>, number: i32, change: impl Fn(Look)) -> Nothing {
    if let Some(whole) = whole {
        change_parts(whole, number, change);
    }
    Nothing
}

unsafe fn wear(shader: Text, texture: Text) -> impl Fn(Look) + Copy {
    move |part| unsafe { models::set_shader(part, shader.0, texture.0) }
}

fn undress(part: Look) {
    unsafe { models::reset_shader(part) }
}

// ---- where shots begin ----

/// What a function of this name works on. Without it the script's error is told.
unsafe fn in_hands(it: Thing, function: &str) -> Option<Held> {
    let held = it.held().filter(|held| !held.item.is_null());
    if held.is_none() {
        complain(format!("CGameObject : cannot access class member {function}!"));
    }
    held
}

unsafe fn ask<T>(g: G, function: &str, of: impl FnOnce(&Measures) -> T) -> Option<T> {
    in_hands(Thing::of(g), function).map(|held| of(&(*held.item).measures))
}

unsafe fn point(g: G, function: &str, of: impl FnOnce(&Measures) -> Vec3) -> New<Vec3> {
    New(ask(g, function, of).unwrap_or(Vec3::ZERO))
}

unsafe fn set_point(g: G, function: &str, set: impl FnOnce(&mut Measures)) -> Nothing {
    if let Some(held) = in_hands(Thing::of(g), function) {
        set(&mut (*held.item).measures);
    }
    Nothing
}

/// A bone from which something is shot
struct Muzzle {
    ask: &'static str,
    set: &'static str,
    flag: u8,
    /// Known even if no config has set it
    always: bool,
    of: fn(&mut Measures) -> &mut u16,
}

const MUZZLES: [Muzzle; 3] = [
    Muzzle { ask: "hud_fire_bone", set: "set_hud_fire_bone", flag: flag::FIRE_POINT, always: false, of: |m| &mut m.fire_bone },
    Muzzle { ask: "hud_fire_bone2", set: "set_hud_fire_bone2", flag: flag::FIRE_POINT_2, always: false, of: |m| &mut m.fire_bone_2 },
    Muzzle {
        ask: "hud_fire_bone_silencer",
        set: "set_hud_fire_bone_silencer",
        flag: flag::FIRE_POINT_SILENCER,
        always: true,
        of: |m| &mut m.fire_bone_silencer,
    },
];

unsafe fn muzzle(it: Thing, which: usize) -> u16 {
    let muzzle = &MUZZLES[which];
    let Some(held) = in_hands(it, muzzle.ask) else { return NO_BONE };
    let measures = &mut (*held.item).measures;
    if muzzle.always || measures.flags & muzzle.flag != 0 { *(muzzle.of)(measures) } else { NO_BONE }
}

unsafe fn muzzle_name(g: G, which: usize) -> Text {
    let it = Thing::of(g);
    name_of(it, muzzle(it, which), true).unwrap_or(NOTHING)
}

unsafe fn set_muzzle(g: G, which: usize, bone: impl Which) -> Try<Nothing> {
    let (it, muzzle) = (Thing::of(g), &MUZZLES[which]);
    let bone = bone.number(it, true)?;
    let Some(held) = in_hands(it, muzzle.set) else { return Ok(Nothing) };
    if held.model.is_null() {
        return Ok(Nothing);
    }
    if bone >= models::bone_count(held.model) {
        log(format!("![{}] Invalid HUD fire bone id {bone}", shown(held.section)));
    } else {
        let measures = &mut (*held.item).measures;
        *(muzzle.of)(measures) = bone;
        measures.flags |= muzzle.flag;
    }
    Ok(Nothing)
}

/// Offers the functions of `game_object` that deal with models.
///
/// # Safety
/// `l` is a state that has the class.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scripts_offer_models(l: *mut State) {
    // By number or by name, in the world or in the hands
    macro_rules! of_bone {
        (|$g:ident, $bone:ident, $in_hands:ident| $does:expr) => {
            vec![
                overload(|$g: G, $bone: u16| unsafe { let $in_hands = false; $does }),
                overload(|$g: G, $bone: u16, $in_hands: bool| unsafe { $does }),
                overload(|$g: G, $bone: Text| unsafe { let $in_hands = false; $does }),
                overload(|$g: G, $bone: Text, $in_hands: bool| unsafe { $does }),
            ]
        };
    }
    let find = || {
        vec![
            overload(|g: G, name: Text| unsafe { name.number(Thing::of(g), false).map(f64::from) }),
            overload(|g: G, name: Text, in_hands: bool| unsafe { name.number(Thing::of(g), in_hands).map(f64::from) }),
        ]
    };
    let mut places = of_bone!(|g, bone, in_hands| bone_place(g, bone, in_hands, false).map(New));
    places.insert(2, overload(|g: G, bone: u16, in_hands: bool, before: bool| unsafe { bone_place(g, bone, in_hands, before).map(New) }));
    places.push(overload(|g: G, bone: Text, in_hands: bool, before: bool| unsafe { bone_place(g, bone, in_hands, before).map(New) }));

    macro_rules! muzzles {
        ($which:literal) => {
            (
                overload(|g: G| unsafe { f64::from(muzzle(Thing::of(g), $which)) }),
                overload(|g: G| unsafe { muzzle_name(g, $which) }),
                vec![
                    overload(|g: G, bone: u16| unsafe { set_muzzle(g, $which, bone) }),
                    overload(|g: G, bone: Text| unsafe { set_muzzle(g, $which, bone) }),
                ],
            )
        };
    }
    let ((first, first_name, set_first), (second, second_name, set_second), (silencer, silencer_name, set_silencer)) =
        (muzzles!(0), muzzles!(1), muzzles!(2));

    let functions = vec![
        (c"center", vec![overload(|g: G, in_hands: bool| unsafe { center(g, in_hands) })]),
        (c"xform", vec![overload(|g: G, in_hands: bool| unsafe { place(g, in_hands) })]),
        (c"bounding_box", vec![overload(|g: G, in_hands: bool| unsafe { bounding_box(g, in_hands) })]),
        (c"get_bone_id", find()),
        (c"bone_id", find()),
        (
            c"bone_name",
            vec![
                overload(|g: G, bone: u16| unsafe { name_of(Thing::of(g), bone, false) }),
                overload(|g: G, bone: u16, in_hands: bool| unsafe { name_of(Thing::of(g), bone, in_hands) }),
            ],
        ),
        (c"bone_position", of_bone!(|g, bone, in_hands| bone_place(g, bone, in_hands, false).map(|place| New(place.c)))),
        (c"bone_direction", of_bone!(|g, bone, in_hands| bone_place(g, bone, in_hands, false).map(turn))),
        (c"bone_transform", places),
        (c"bone_parent", of_bone!(|g, bone, in_hands| bone_parent(g, bone, in_hands))),
        (c"bone_visible", of_bone!(|g, bone, in_hands| is_visible(g, bone, in_hands))),
        (
            c"set_bone_visible",
            vec![
                overload(|g: G, bone: u16, on: bool, all: bool| unsafe { show(g, bone, on, all, false) }),
                overload(|g: G, bone: u16, on: bool, all: bool, in_hands: bool| unsafe { show(g, bone, on, all, in_hands) }),
                overload(|g: G, bone: Text, on: bool, all: bool| unsafe { show(g, bone, on, all, false) }),
                overload(|g: G, bone: Text, on: bool, all: bool, in_hands: bool| unsafe { show(g, bone, on, all, in_hands) }),
            ],
        ),
        (c"list_bones", vec![overload(|g: G, in_hands: bool| unsafe { list_bones(g, in_hands) })]),
        (c"hud_fire_point", vec![overload(|g: G| unsafe { point(g, "hud_fire_point", |m| m.fire_point) })]),
        (c"hud_fire_point2", vec![overload(|g: G| unsafe { point(g, "hud_fire_point2", |m| m.fire_point_2) })]),
        (c"hud_fire_point_silencer", vec![overload(|g: G| unsafe { point(g, "hud_fire_point_silencer", |m| m.fire_point_silencer) })]),
        (
            c"set_hud_fire_point",
            vec![overload(|g: G, ByValue(to): ByValue<Vec3>| unsafe { set_point(g, "set_hud_fire_point", |m| m.fire_point = to) })],
        ),
        (
            c"set_hud_fire_point2",
            vec![overload(|g: G, ByValue(to): ByValue<Vec3>| unsafe { set_point(g, "set_hud_fire_point2", |m| m.fire_point_2 = to) })],
        ),
        (
            c"set_hud_fire_point_silencer",
            vec![overload(|g: G, ByValue(to): ByValue<Vec3>| unsafe {
                set_point(g, "set_hud_fire_point_silencer", |m| {
                    m.fire_point_silencer = to;
                    m.flags |= flag::FIRE_POINT_SILENCER;
                })
            })],
        ),
        (c"hud_fire_bone_id", vec![first]),
        (c"hud_fire_bone2_id", vec![second]),
        (c"hud_fire_bone_silencer_id", vec![silencer]),
        (c"hud_fire_bone_name", vec![first_name]),
        (c"hud_fire_bone2_name", vec![second_name]),
        (c"hud_fire_bone_silencer_name", vec![silencer_name]),
        (c"set_hud_fire_bone", set_first),
        (c"set_hud_fire_bone2", set_second),
        (c"set_hud_fire_bone_silencer", set_silencer),
        (c"get_shaders", vec![overload(|g: G, in_hands: bool| unsafe { shaders(g, in_hands, false) })]),
        (c"get_default_shaders", vec![overload(|g: G, in_hands: bool| unsafe { shaders(g, in_hands, true) })]),
        (
            c"set_shader",
            vec![overload(|g: G, number: i32, shader: Text, texture: Text, in_hands: bool| unsafe {
                dress(g, number, in_hands, wear(shader, texture))
            })],
        ),
        (c"reset_shader", vec![overload(|g: G, number: i32, in_hands: bool| unsafe { dress(g, number, in_hands, undress) })]),
        (c"get_hud_motion_item_shaders", vec![overload(|g: G| unsafe { told(of_player(g, "GetHudMotionItemShaders", |o| used(o))) })]),
        (
            c"set_hud_motion_item_shader",
            vec![overload(|g: G, number: i32, shader: Text, texture: Text| unsafe {
                put_on(of_player(g, "SetHudMotionItemShader", |o| used(o)), number, wear(shader, texture))
            })],
        ),
        (
            c"reset_hud_motion_item_shader",
            vec![overload(|g: G, number: i32| unsafe { put_on(of_player(g, "ResetHudMotionItemShader", |o| used(o)), number, undress) })],
        ),
        (c"get_legs_shaders", vec![overload(|g: G| unsafe { told(of_player(g, "GetLegsShaders", |o| legs(o))) })]),
        (
            c"set_legs_shader",
            vec![overload(|g: G, number: i32, shader: Text, texture: Text| unsafe {
                put_on(of_player(g, "SetLegsShader", |o| legs(o)), number, wear(shader, texture))
            })],
        ),
        (
            c"reset_legs_shader",
            vec![overload(|g: G, number: i32| unsafe { put_on(of_player(g, "ResetLegsShader", |o| legs(o)), number, undress) })],
        ),
    ];
    offer::<GameObject>(l, functions);
}

/// `CScriptGameObject::object`
pub(crate) unsafe fn object_of(g: *mut GameObject) -> *mut crate::attached::host::Object {
    Thing::of(g).0.map_or(core::ptr::null_mut(), |object| object.address().cast())
}

/// `CScriptGameObject::bone_id` for the rest of the engine
///
/// # Safety
/// `g` is a game object of scripts.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_script_bone(g: *mut GameObject, name: Text, in_hands: bool) -> u16 {
    name.number(Thing::of(g), in_hands).unwrap_or(NO_BONE)
}

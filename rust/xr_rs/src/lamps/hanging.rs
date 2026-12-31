//! Lamps that stand, hang and swing: `CHangingLamp`. A light, sometimes a second one for the room around it, and a glow. They follow bones
//! of the model, change their color with an animation, flicker, and go out for good when the bulb is hit.

use super::{animated_color, bone_of, colors_named, kind, Beam, Colors, Light, NO_BONE};
use crate::scripts::bind::offer::{offer, Text};
use crate::scripts::game_class::{done, functions, game_class, GameClass};
use crate::scripts::lua::State;
use crate::solids::skeleton::Skeleton;
use crate::configs::log;
use crate::entities::fields::{ALifeObjectHangingLampFields, Entity};
use crate::graphics::hands as models;
use crate::materials::is_true;
use crate::math::color::Color;
use crate::math::scalar::is_zero;
use crate::math::{Matrix, Vec3, EPS_S};
use crate::physics::hands as bodies;
use crate::solids;
use crate::whole::{is, Deed, Me, What, Whole};
use core::ffi::CStr;
use core::ptr::null_mut;

extern "C" {
    fn rand() -> i32;
}

/// `CSE_ALifeObjectHangingLamp`
mod flag {
    pub const SWINGS: u16 = 1;
    pub const CASTS_SHADOW: u16 = 1 << 1;
    pub const IS_SPOT: u16 = 1 << 4;
    pub const HAS_AMBIENT: u16 = 1 << 5;
    pub const HAS_VOLUME: u16 = 1 << 6;
}

/// `CHangingLamp`: starts with an `XrRsLamp`.
#[repr(C)]
pub struct Lamp {
    is_on: bool,
    flickers: bool,
    me: Me,
    /// What breaks off it
    skeleton: Skeleton,

    /// Its lights follow its bones.
    moves: bool,
    is_spot: bool,
    light_bone: u16,
    ambient_bone: u16,

    light: Option<Light>,
    ambient: Option<Light>,
    colors: Option<Colors>,
    usual_colors: Option<Colors>,

    health: f32,
    brightness: f32,
    /// Of the second light, compared with the first one
    ambient_part: f32,
    color: Color,

    last_flicker: f32,
    flicker_pause: f32,
    /// Out of 100, how often it does not flicker
    flicker_chance: i32,
}

fn fresh(me: Me) -> Lamp {
    Lamp {
        is_on: true,
        flickers: false,
        me,
        skeleton: Skeleton::default(),
        moves: false,
        is_spot: false,
        light_bone: NO_BONE,
        ambient_bone: NO_BONE,
        light: None,
        ambient: None,
        colors: None,
        usual_colors: None,
        health: 100.0,
        brightness: 1.0,
        ambient_part: 0.0,
        color: Color::default(),
        last_flicker: 0.0,
        flicker_pause: 0.0,
        flicker_chance: 0,
    }
}

/// Where a light is, from the body and the bone it hangs on. With `whole` a bone that is squashed flat does not count.
fn light_place(body: &Matrix, bone: Option<&Matrix>, whole: bool) -> Matrix {
    let place = bone.map_or(*body, |bone| body.mul(bone));
    if whole && bone.is_some() && is_zero(place.determinant(), EPS_S) {
        *body
    } else {
        place
    }
}

/// Whether it is time to flicker. `last` is 0 before the first time.
fn flickers_now(now: f32, last: &mut f32, pause: f32) -> bool {
    if *last == 0.0 {
        *last = now;
    }
    let due = now - *last >= pause;
    if due {
        *last = now;
    }
    due
}

impl Lamp {
    fn is_whole(&self) -> bool {
        self.health > 0.0
    }
}

/// It hangs and shines. `level` is what the level says about it.
unsafe fn appear(l: *mut Lamp, deed: Deed, level: &ALifeObjectHangingLampFields) {
    let me = (*l).me;
    let model = me.model();
    if !model.is_null() {
        (*l).light_bone = models::find(model, level.light_main_bone.c_text());
        (*l).ambient_bone = models::find(model, level.light_ambient_bone.c_text());
    }
    (*l).brightness = level.brightness;
    let color = Color { a: 1.0, ..Color::from_u32(level.color) }.mul_rgb(level.brightness);
    (*l).color = color;

    let has = |flag: u16| level.flags & flag != 0;
    (*l).is_spot = has(flag::IS_SPOT);
    let (light, ambient) = me.with_section(|from| {
        let says = |key: &CStr, usual: bool| from.ask_text(key, false).map_or(usual, |text| is_true(text.to_bytes()));
        let light = Beam {
            texture: level.light_texture.c_str().unwrap_or_default(),
            kind: if has(flag::IS_SPOT) { kind::SPOT } else { kind::POINT },
            range: level.range,
            cone: Some(level.spot_cone_angle),
            color,
            casts_shadow: says(c"shadow", has(flag::CASTS_SHADOW)),
            has_volume: says(c"volumetric", has(flag::HAS_VOLUME)),
        };
        let ambient = has(flag::HAS_AMBIENT).then(|| Beam {
            texture: level.ambient_texture.c_str().unwrap_or_default(),
            kind: kind::POINT,
            range: level.ambient_radius,
            cone: None,
            color: color.mul_rgb(level.ambient_power),
            casts_shadow: says(c"ambient_shadow", false),
            has_volume: says(c"ambient_volumetric", false),
        });
        (light, ambient)
    });
    let light = light.make();
    light.set_volume(&Vec3::new(level.volumetric_quality, level.volumetric_intensity, level.volumetric_distance));
    (*l).light = Some(light);
    if let Some(ambient) = ambient {
        (*l).ambient_part = level.ambient_power;
        (*l).ambient = Some(ambient.make());
    }
    (*l).health = level.health;
    (*l).usual_colors = colors_named(Some(level.color_animator.c_str().unwrap_or_default()));
    (*l).colors = (*l).usual_colors;

    me.skeleton_comes(deed);
    let moves = if model.is_null() { null_mut() } else { models::moves(model) };
    if !moves.is_null() {
        models::play_needed(moves, c"idle".as_ptr());
    }
    (*l).moves |= !moves.is_null() || has(flag::SWINGS);
    if !model.is_null() {
        models::calculate_anew(model);
    }
    if (*l).is_whole() && (*l).is_on {
        turn_on(l);
    } else {
        // Resting starts from here. A lamp that was saved without light goes on working.
        me.work(true);
        turn_off(l);
    }
}

/// `SpawnInitPhysics`: what swings gets a body, fixed at the bones that the level names, or at the root.
unsafe fn get_body(me: Me, record: Entity) {
    let level = record.of::<ALifeObjectHangingLampFields>();
    let model = me.model();
    if model.is_null() {
        return;
    }
    if level.flags & flag::SWINGS != 0 && me.shell().is_null() {
        let names = level.fixed_bones.c_str();
        let fixed: Vec<u16> = match names {
            Some(names) => crate::cars::names(Some(names)).map(|name| bone_needed(model, &name)).collect(),
            None => vec![models::root(model)],
        };
        let shell = me.make_shell(true);
        for part in fixed.into_iter().map(|bone| bodies::built_part(shell, bone)).filter(|part| !part.is_null()) {
            bodies::fix(part, true);
        }
        *bodies::frame(shell) = me.object.place();
        bodies::resist_air(shell, 0.001, 0.02);
        solids::rest_as_told(me.solid);
        solids::apply(me.solid, (*me.object.life()).ini, names.is_some_and(|names| !names.is_empty()));
    }
    models::calculate_anew(model);
}

unsafe fn bone_needed(model: models::Bones, name: &CStr) -> u16 {
    let bone = models::find(model, name.as_ptr());
    assert!(bone != NO_BONE, "wrong fixed bone {name:?} of a lamp");
    bone
}

/// Gives its lights the color, and the second one its part of it.
unsafe fn paint(l: *mut Lamp, color: Color) {
    let l = &*l;
    if let Some(light) = &l.light {
        light.set_color(&color);
    }
    if let Some(ambient) = &l.ambient {
        ambient.set_color(&color.mul_rgb(l.ambient_part));
    }
}

/// Its lights go where their bones are.
unsafe fn place_lights(l: *mut Lamp, in_motion: bool) {
    let me = (*l).me;
    let body = me.object.place();
    let mut place = light_place(&body, bone_of(me, (*l).light_bone).as_ref(), in_motion);
    if let Some(light) = &(*l).light {
        if !in_motion || (*l).is_spot {
            light.turn(&place);
        }
        light.move_to(&place.c);
    }
    if let Some(ambient) = &(*l).ambient {
        if (*l).ambient_bone != (*l).light_bone {
            place = light_place(&body, bone_of(me, (*l).ambient_bone).as_ref(), false);
        }
        ambient.turn(&place);
        ambient.move_to(&place.c);
    }
}

unsafe fn turn_on(l: *mut Lamp) {
    if !(*l).is_whole() {
        return;
    }
    let me = (*l).me;
    let at = me.object.position();
    if let Some(light) = &(*l).light {
        light.move_to(&at);
        light.shine(true);
    }
    if let Some(ambient) = &(*l).ambient {
        ambient.move_to(&at);
        ambient.shine(true);
    }
    let model = me.model();
    if !model.is_null() {
        models::show(model, (*l).light_bone, true, true);
        models::calculate_anew(model);
        // The pose may have hidden it again.
        models::show(model, (*l).light_bone, true, true);
    }
    place_lights(l, false);
    me.work(true);
    (*l).is_on = true;
}

unsafe fn turn_off(l: *mut Lamp) {
    if !(*l).is_on {
        return;
    }
    let me = (*l).me;
    if let Some(light) = &(*l).light {
        light.shine(false);
    }
    if let Some(ambient) = &(*l).ambient {
        ambient.shine(false);
    }
    let model = me.model();
    if !model.is_null() {
        models::show(model, (*l).light_bone, false, true);
    }
    me.work(false);
    (*l).is_on = false;
}

/// `UpdateCL`
unsafe fn shine(l: *mut Lamp) {
    let me = (*l).me;
    me.follow_shell();
    if !(*l).is_whole() {
        return;
    }
    if (*l).moves {
        place_lights(l, true);
    }
    let (now, _) = me.now();
    if let Some(colors) = (*l).colors {
        paint(l, animated_color(colors.at(now), (*l).brightness));
    }
    if (*l).flickers && flickers_now(now, &mut (*l).last_flicker, (*l).flicker_pause) && rand() % 100 + 1 >= (*l).flicker_chance {
        if (*l).is_on {
            turn_off(l);
        } else {
            turn_on(l);
        }
    }
}

impl Lamp {
    /// `CopySpawnInit`: a part of it has come off, or it is one.
    pub(crate) unsafe fn breaks(l: *mut Lamp) {
        if !models::is_seen((*l).me.model(), (*l).light_bone) {
            turn_off(l);
        }
    }
}

impl Whole for Lamp {
    const IS: u32 = is::SAVED | is::WITHOUT_CELLS;

    unsafe fn new(me: Me) -> Lamp {
        fresh(me)
    }

    unsafe fn does(l: *mut Lamp, deed: Deed) -> bool {
        let me = (*l).me;
        match deed.what {
            What::Comes => {
                me.usual(deed);
                me.be_hit_by_bones();
                let record = me.record(deed);
                if me.object.visual().is_null() && record.of::<ALifeObjectHangingLampFields>().flags & flag::SWINGS != 0 {
                    log(&[b"! WARNING: lamp, obj name [", me.object.name().text(), b"],flag physics set, but has no visual"].concat());
                }
                appear(l, deed, record.of());
                me.show(!me.object.visual().is_null(), !me.object.shape().is_null());
            }
            What::Goes => {
                *l = fresh(me);
                if !me.object.visual().is_null() {
                    me.skeleton_goes();
                }
                me.usual(deed);
            }
            What::Frame => {
                me.usual(deed);
                shine(l);
            }
            What::Think => {
                me.skeleton_thinks();
                me.usual(deed);
            }
            What::Save => {
                me.usual(deed);
                deed.packet().w_u8((*l).is_on.into()).expect("the packet of a lamp is full");
            }
            What::Load => {
                me.usual(deed);
                (*l).is_on = me.byte(deed) != 0;
            }
            What::SaveState => {
                me.usual(deed);
                me.skeleton_saves(deed);
            }
            What::Body => get_body(me, me.record(deed)),
            What::Hit => {
                let (bone, damage) = me.struck(deed);
                hit(l, bone, damage);
            }
            _ => return me.usual(deed),
        }
        true
    }

    unsafe fn skeleton(it: *mut Lamp) -> Option<*mut Skeleton> {
        Some(&raw mut (*it).skeleton)
    }
}

/// No hit but one on the bulb puts it out at once.
unsafe fn hit(l: *mut Lamp, bone: u16, damage: f32) {
    let was_whole = (*l).is_whole();
    (*l).health = if bone == (*l).light_bone { 0.0 } else { (*l).health - damage * 100.0 };
    if was_whole && !(*l).is_whole() {
        turn_off(l);
    }
}

// ---- for scripts ----

/// `SetLanim`
unsafe fn animate(l: *mut Lamp, name: &CStr, flickers: bool, chance: i32, pause: f32, rate: f32) {
    (*l).colors = colors_named(Some(name));
    if let Some(colors) = (*l).colors.filter(|_| rate != 0.0) {
        colors.set_rate(rate);
    }
    (*l).flickers = flickers;
    if flickers {
        ((*l).flicker_chance, (*l).flicker_pause) = (chance, pause);
    }
}

/// `ResetLanim`: as it was at first, and it shines
unsafe fn calm(l: *mut Lamp) {
    if let Some(colors) = (*l).colors {
        colors.set_rate(0.0);
        (*l).colors = (*l).usual_colors;
    }
    paint(l, (*l).color);
    (*l).flickers = false;
    turn_on(l);
}

game_class! {
    /// `CHangingLamp`
    ForLamp = "CHangingLamp@";
}

unsafe fn lamp(it: *mut ForLamp) -> Result<*mut Lamp, &'static str> {
    ForLamp::whole::<Lamp>(it).ok_or("there is no lamp")
}

/// # Safety
/// `l` is a state in which the class is registered.
pub unsafe fn offer_lamps(l: *mut State) {
    ForLamp::begin(l);
    offer::<ForLamp>(l, functions! { ForLamp, lamp;
        c"turn_on" => |it| done!(turn_on(it));
        c"turn_off" => |it| done!(turn_off(it));
        c"set_color_animator" => |it, name: Text, flickers: bool, chance: i32, pause: f32, rate: f32| {
            let name = if name.0.is_null() { c"" } else { CStr::from_ptr(name.0) };
            done!(animate(it, name, flickers, chance, pause, rate))
        };
        c"reset_color_animator" => |it| done!(calm(it));
        c"is_on" => |it| (*it).is_on;
        c"is_flickering" => |it| (*it).flickers;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flickers_after_the_pause() {
        let mut last = 0.0;
        assert!(!flickers_now(10.0, &mut last, 0.5));
        assert!(!flickers_now(10.25, &mut last, 0.5));
        assert!(flickers_now(10.5, &mut last, 0.5));
        assert_eq!(last, 10.5);
    }

    #[test]
    fn light_keeps_to_the_body_if_the_bone_is_flat() {
        let flat = Matrix::scale(Vec3::new(1.0, 0.0, 1.0));
        let body = Matrix::translate(Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(light_place(&body, Some(&flat), true), body);
        assert_ne!(light_place(&body, Some(&flat), false), body);
    }
}

//! Lights and glows that scripts make, `script_light` and `script_glow`, and the light that hangs on a `ScriptAttachment`,
//! `attachment_script_light`. From `src/xrGame/script_light_inline.h`.

use super::bind::offer::{known, overload, worked_out, ByValue, New, Nothing, Shown, Text};
use super::bind::whole::Whole;
use super::lua::State;
use crate::handles::{kind, Light};
use crate::light_anim::{xr_rs_lanim_color, xr_rs_lanim_name, xr_rs_lanims_find, Animation};
use crate::math::color::Color;
use crate::math::scalar::similar;
use crate::math::{Matrix, Vec3, EPS};
use core::ffi::{c_char, CStr};
use core::ptr::null;
use std::ffi::CString;
use std::sync::Mutex;

const WHITE: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
const RIGHT: Vec3 = Vec3::new(1.0, 0.0, 0.0);

/// What scripts give a light and a glow
struct Look {
    color: Color,
    range: f32,
    texture: Option<CString>,
    /// Colors that change with the time, or null. Those stay as long as the engine.
    colors: *const Animation,
    /// How bright these are
    brightness: f32,
}

impl Look {
    fn new() -> Self {
        Look { color: WHITE, range: 0.0, texture: None, colors: null(), brightness: 1.0 }
    }
    unsafe fn paint(&mut self, name: Text) -> &CStr {
        self.texture = (!name.0.is_null()).then(|| CStr::from_ptr(name.0).into());
        self.texture.as_deref().unwrap_or_default()
    }
    fn texture(&self) -> Text {
        Text(self.texture.as_ref().map_or(null(), |name| name.as_ptr()))
    }
    unsafe fn colors(&self) -> Text {
        Text(self.colors.as_ref().map_or(null::<c_char>(), |colors| xr_rs_lanim_name(colors)))
    }
    /// The color of now, if it changes
    unsafe fn color_at(&self, seconds: f32) -> Option<Color> {
        let [b, g, r, _] = xr_rs_lanim_color(self.colors.as_ref()?, seconds, 1, &mut 0).to_le_bytes();
        let part = |v| f32::from(v) * self.brightness;
        Some(Color { r: part(b), g: part(g), b: part(r), a: 1.0 })
    }
}

/// `ScriptLight`
pub struct Lamp {
    light: Light,
    look: Look,
    kind: i32,
    shadow: bool,
    volumetric: bool,
    /// How good that looks, how bright it is and how far it is seen
    volume: Vec3,
}

/// `ScriptGlow`. Nothing draws it any more: it only keeps what scripts say.
pub struct Halo {
    is_on: bool,
    look: Look,
}

/// `AttachmentScriptLight`: its place is one from what it hangs on.
#[repr(C)]
pub struct Carried {
    lamp: Lamp,
    offset: Matrix,
}
known!(Lamp, Halo, Carried = "AttachmentScriptLight@");

/// All that there are now, in the order in which they were made
struct All(Vec<*mut Lamp>);
// SAFETY: they are only used while the list is locked, and take themselves off it before they go.
unsafe impl Send for All {}
static ALL: Mutex<All> = Mutex::new(All(Vec::new()));

fn all() -> std::sync::MutexGuard<'static, All> {
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

impl Lamp {
    fn new() -> Self {
        let mut lamp =
            Lamp { light: Light::new(), look: Look::new(), kind: 0, shadow: false, volumetric: false, volume: Vec3::new(0.5, 0.5, 0.5) };
        lamp.set_kind(kind::POINT as i32);
        lamp.set_shadow(false);
        lamp.set_range(10.0);
        lamp.light.set_color(&WHITE);
        lamp.light.set_in_hands(false);
        lamp.light.shine(true);
        lamp.set_volumetric(false);
        lamp.light.set_volume(&lamp.volume);
        lamp
    }
    fn set_kind(&mut self, kind: i32) {
        self.light.set_kind(kind as u32);
        self.kind = kind;
    }
    fn set_shadow(&mut self, on: bool) {
        self.light.set_shadow(on);
        self.shadow = on;
    }
    fn set_range(&mut self, range: f32) {
        if !similar(self.look.range, range, EPS) {
            // The light ignores a change of less than ten percent, so it goes far beyond that first.
            self.light.set_range(range * 2.0 + 1.0);
            self.light.set_range(range);
            self.look.range = range;
        }
    }
    fn set_volumetric(&mut self, on: bool) {
        self.light.set_volumetric(on);
        self.volumetric = on;
        if on {
            self.set_shadow(true);
        }
    }
    fn change_volume(&mut self, change: impl FnOnce(&mut Vec3)) {
        change(&mut self.volume);
        self.light.set_volume(&self.volume);
    }
    fn set_color(&mut self, color: Color) {
        self.look.colors = null();
        self.light.set_color(&color);
        self.look.color = color;
    }
}

impl Drop for Lamp {
    fn drop(&mut self) {
        let me: *const Lamp = self;
        all().0.retain(|&lamp| !core::ptr::eq(lamp, me));
    }
}

impl Halo {
    fn new() -> Self {
        Halo { is_on: true, look: Look { range: 10.0, ..Look::new() } }
    }
    fn set_color(&mut self, color: Color) {
        self.look.colors = null();
        self.look.color = color;
    }
}

impl Carried {
    fn turn(&mut self, angles: Vec3) {
        let c = self.offset.c;
        self.offset = Matrix { c, ..Matrix::from_hpb(angles.x, angles.y, angles.z) };
    }
    fn put(&self, at: &Matrix) {
        let place = at.mul_43(&self.offset);
        self.lamp.light.move_to(&place.c);
        self.lamp.light.turn(&place);
    }
}

unsafe fn new_lamp() -> *mut Lamp {
    let lamp = Box::into_raw(Box::new(Lamp::new()));
    all().0.push(lamp);
    lamp
}

unsafe fn new_carried() -> *mut Carried {
    let carried = Box::into_raw(Box::new(Carried { lamp: Lamp::new(), offset: Matrix::IDENTITY }));
    all().0.push(&raw mut (*carried).lamp);
    carried
}

unsafe fn new_halo() -> *mut Halo {
    Box::into_raw(Box::new(Halo::new()))
}

/// The colors that change, once a frame
#[no_mangle]
pub extern "C" fn xr_rs_script_lights_update(seconds: f32) {
    let all = all();
    // SAFETY: what is on the lists is there.
    unsafe {
        for lamp in all.0.iter().map(|&lamp| &*lamp) {
            if let Some(color) = lamp.look.color_at(seconds) {
                lamp.light.set_color(&color);
            }
        }
    }
}

/// What a light hangs on is there now.
///
/// # Safety
/// It is one that a script has made and still has.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_script_light_put(light: *const Carried, at: &Matrix) {
    (*light).put(at);
}

type L = *mut Lamp;
type C = *mut Carried;
type H = *mut Halo;

fn lamp_fields() -> Vec<Shown> {
    vec![
        worked_out::<Lamp, Color>(c"color", |l| unsafe { (*l).look.color }, |l, color| unsafe { (*l).set_color(color) }),
        worked_out::<Lamp, Text>(c"texture", |l| unsafe { (*l).look.texture() }, |l, name| unsafe {
            let Lamp { look, light, .. } = &mut *l;
            light.set_texture(look.paint(name));
        }),
        worked_out::<Lamp, bool>(c"enabled", |l| unsafe { (*l).light.shines() }, |l, on| unsafe { (*l).light.shine(on) }),
        worked_out::<Lamp, i32>(c"type", |l| unsafe { (*l).kind }, |l, kind| unsafe { (*l).set_kind(kind) }),
        worked_out::<Lamp, f32>(c"range", |l| unsafe { (*l).look.range }, |l, range| unsafe { (*l).set_range(range) }),
        worked_out::<Lamp, bool>(c"shadow", |l| unsafe { (*l).shadow }, |l, on| unsafe { (*l).set_shadow(on) }),
        worked_out::<Lamp, Text>(c"lanim", |l| unsafe { (*l).look.colors() }, |l, name| unsafe { (*l).look.colors = xr_rs_lanims_find(name.0) }),
        worked_out::<Lamp, f32>(c"lanim_brightness", |l| unsafe { (*l).look.brightness }, |l, to| unsafe { (*l).look.brightness = to }),
        worked_out::<Lamp, bool>(c"volumetric", |l| unsafe { (*l).volumetric }, |l, on| unsafe { (*l).set_volumetric(on) }),
        worked_out::<Lamp, f32>(c"volumetric_quality", |l| unsafe { (*l).volume.x }, |l, to| unsafe { (*l).change_volume(|v| v.x = to) }),
        worked_out::<Lamp, f32>(c"volumetric_intensity", |l| unsafe { (*l).volume.y }, |l, to| unsafe { (*l).change_volume(|v| v.y = to) }),
        worked_out::<Lamp, f32>(c"volumetric_distance", |l| unsafe { (*l).volume.z }, |l, to| unsafe { (*l).change_volume(|v| v.z = to) }),
        worked_out::<Lamp, bool>(c"hud_mode", |l| unsafe { (*l).light.is_in_hands() }, |l, on| unsafe { (*l).light.set_in_hands(on) }),
        worked_out::<Lamp, bool>(c"ortho", |l| unsafe { (*l).light.is_straight() }, |l, on| unsafe {
            (*l).light.set_straight(on)
        }),
        worked_out::<Lamp, bool>(c"player_light", |l| unsafe { (*l).light.is_players() }, |l, on| unsafe { (*l).light.set_players(on) }),
    ]
}

fn halo_fields() -> Vec<Shown> {
    vec![
        worked_out::<Halo, bool>(c"enabled", |h| unsafe { (*h).is_on }, |h, on| unsafe { (*h).is_on = on }),
        worked_out::<Halo, Text>(c"texture", |h| unsafe { (*h).look.texture() }, |h, name| unsafe {
            (*h).look.paint(name);
        }),
        worked_out::<Halo, f32>(c"range", |h| unsafe { (*h).look.range }, |h, range| unsafe { (*h).look.range = range }),
        worked_out::<Halo, Color>(c"color", |h| unsafe { (*h).look.color }, |h, color| unsafe { (*h).set_color(color) }),
        worked_out::<Halo, Text>(c"lanim", |h| unsafe { (*h).look.colors() }, |h, name| unsafe { (*h).look.colors = xr_rs_lanims_find(name.0) }),
        worked_out::<Halo, f32>(c"lanim_brightness", |h| unsafe { (*h).look.brightness }, |h, to| unsafe { (*h).look.brightness = to }),
    ]
}

/// A function that takes a vector or its three numbers
macro_rules! of_vector {
    ($t:ty, |$it:ident, $v:ident| $does:expr) => {
        [
            overload(|$it: $t, ByValue($v): ByValue<Vec3>| {
                $does;
                Nothing
            }),
            overload(|$it: $t, x: f32, y: f32, z: f32| {
                let $v = Vec3::new(x, y, z);
                $does;
                Nothing
            }),
        ]
    };
}

/// # Safety
/// `l` is the state of the scripts.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_lights(l: *mut State) {
    let turned = overload(|l: L, ByValue(ahead): ByValue<Vec3>, ByValue(right): ByValue<Vec3>| {
        (*l).light.turn_by(&ahead, &right, EPS);
        Nothing
    });
    let mut turns = Vec::from(of_vector!(L, |l, ahead| (*l).light.turn_by(&ahead, &RIGHT, EPS)));
    turns.push(turned);
    Whole::<Lamp>::new(c"script_light")
        .made_there_by(|| new_lamp())
        .fields(lamp_fields())
        .functions(vec![
            (c"set_position", of_vector!(L, |l, at| (*l).light.move_to(&at)).into()),
            (c"get_position", vec![overload(|l: L| New((*l).light.place()[0]))]),
            (c"set_direction", turns),
            (c"get_direction", vec![overload(|l: L| New((*l).light.place()[1]))]),
            (c"get_right", vec![overload(|l: L| New((*l).light.place()[2]))]),
            (c"set_cone", vec![overload(|l: L, cone: f32| {
                (*l).light.set_cone(cone);
                Nothing
            })]),
            (c"get_cone", vec![overload(|l: L| (*l).light.cone())]),
            // Colors change by themselves.
            (c"update", vec![overload(|_: L| Nothing)]),
        ])
        .register(l, None);

    let mut turns = Vec::from(of_vector!(C, |c, angles| (*c).turn(angles)));
    turns.push(overload(|c: C, ByValue(angles): ByValue<Vec3>, _right: ByValue<Vec3>| {
        (*c).turn(angles);
        Nothing
    }));
    Whole::<Carried>::new(c"attachment_script_light")
        .derived_from::<Lamp>(0)
        .made_there_by(|| new_carried())
        .functions(vec![
            (c"set_position", of_vector!(C, |c, at| (*c).offset.c = at).into()),
            (c"get_position", vec![overload(|c: C| New((*c).offset.c))]),
            (c"set_direction", turns),
            (c"get_direction", vec![overload(|c: C| {
                let (h, p, b) = (*c).offset.hpb();
                New(Vec3::new(h, p, b))
            })]),
        ])
        .register(l, None);

    Whole::<Halo>::new(c"script_glow")
        .made_there_by(|| new_halo())
        .fields(halo_fields())
        .functions(vec![
            (c"set_position", of_vector!(H, |_h, _at| ()).into()),
            (c"set_direction", of_vector!(H, |_h, _ahead| ()).into()),
        ])
        .register(l, None);
}

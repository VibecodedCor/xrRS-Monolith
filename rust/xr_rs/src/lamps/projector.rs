//! Search lights: `CProjector`. Some lights with a glow, and joints that turn them to a place, a direction or angles that scripts give.

use super::{animated_color, bone_of, colors_named, kind, Beam, Colors, Light, NO_BONE};
use crate::scripts::bind::offer::{offer, ByValue, Text};
use crate::scripts::game_class::{done, functions, game_class, GameClass};
use crate::scripts::lua::State;
use crate::solids::skeleton::Skeleton;
use crate::cars::names;
use crate::graphics::hands as models;
use crate::math::color::Color;
use crate::math::{scalar, Matrix, Vec2, Vec3};
use crate::num;
use crate::physics::hands as bodies;
use crate::solids;
use crate::vehicles::{joints, mounts::{self, Aim}};
use crate::weather_config::{Config, Section};
use crate::whole::{is, Deed, Me, What, Whole};
use core::ffi::{c_char, CStr};
use core::mem::offset_of;
use std::ffi::CString;

/// `CProjector`
pub struct Projector {
    /// Its joints turn.
    is_active: bool,
    me: Me,
    /// What breaks off it
    skeleton: Skeleton,
    lights: Vec<Lit>,
    /// The bones have the address of each of them while its joints turn.
    controls: Vec<Control>,
}

/// `SProjectorLight`
struct Lit {
    section: CString,
    light: Light,
    colors: Option<Colors>,
    brightness: f32,
    bone: u16,
    /// Seen only while it shines, none if there is no such bone
    beam_bone: u16,
}

/// `SProjectorControl`: `XrRsProjectorControl`. The bones read `now`.
#[repr(C)]
pub struct Control {
    /// How its joints are turned: up and down, left and right
    now: Vec2,
    aim: Aim,
    bones: [u16; 2],
    section: CString,
}

const _: () = assert!(offset_of!(Control, now) == 0);

/// `CProjector::eActive` and the others
mod what {
    pub const TURNS: i32 = 0;
    pub const SHINES: i32 = 1;
    pub const TO_PLACE: i32 = 2;
    pub const TO_DIR: i32 = 3;
    pub const TO_ANGLES: i32 = 4;
}

const USUAL: &CStr = c"projector_definition";

/// `IsSection`: scripts name the one that they do not mean, or none for all.
fn is_meant(section: &CStr, name: Option<&CStr>) -> bool {
    name.is_none_or(|name| name.is_empty() || name != section)
}

unsafe fn load(p: *mut Projector) {
    let me = (*p).me;
    let ini = models::settings(me.model());
    let config = me.config_at(ini);
    let exists = |name: &CStr| me.has_section(ini, name);
    let list = |key: &CStr| {
        let list = Section::new(&config, USUAL).ask_text(key, false).unwrap_or(USUAL);
        names(Some(list)).take_while(|name| !name.is_empty())
    };
    let lights = list(c"lights").map(|name| {
        let from = Section::new(&config, if exists(&name) { &name } else { USUAL });
        load_light(p, &from, name.clone())
    });
    (*p).lights = lights.collect();
    let controls = list(c"controls").take_while(|name| exists(name)).filter_map(|name| load_control(p, &config, name));
    (*p).controls = controls.collect();
}

unsafe fn load_light(p: *mut Projector, from: &Section, section: CString) -> Lit {
    let me = (*p).me;
    let model = me.model();
    let or_zero = |key| from.float_if(key).unwrap_or(0.0);
    let text = |key| from.ask_text(key, false).unwrap_or_default();
    let bone = |key| from.ask_text(key, false).map_or(NO_BONE, |name| models::find(model, name.as_ptr()));

    let colors = colors_named(from.ask_name(c"color_animator", false));
    let asked = from.ask_text(c"type", false).map(|kind| num::atoi(kind.to_bytes()) as u16 as u32);
    let mut color = [0.0; 4];
    num::scan_floats(from.ask_text(c"color", false).unwrap_or_default().to_bytes(), &mut color);
    let [red, green, blue, alpha] = color;
    let color = Color::new(red, green, blue, alpha);
    let beam = Beam {
        texture: text(c"spot_texture"),
        kind: asked.filter(|&kind| kind <= kind::SPOT).unwrap_or(kind::SPOT),
        range: or_zero(c"range"),
        cone: Some(scalar::deg2rad(or_zero(c"spot_angle"))),
        color,
        casts_shadow: true,
        has_volume: false,
    };
    let light = beam.make();
    let (bone, beam_bone) = (bone(c"light_bone"), bone(c"guide_bone"));
    if beam_bone != NO_BONE {
        models::show(model, beam_bone, false, true);
    }
    Lit { section, light, colors, brightness: color.intensity(), bone, beam_bone }
}

/// None without its bones
unsafe fn load_control(p: *mut Projector, config: &Config, section: CString) -> Option<Control> {
    let model = (*p).me.model();
    let from = Section::new(config, &section);
    let bones = joints::named(model, &from);
    if !joints::are_there(bones) {
        return None;
    }
    let speed = |key| from.float_if(key).unwrap_or(10.0);
    let speed = Vec2::new(speed(c"rotate_x_speed"), speed(c"rotate_y_speed"));
    let [up, side] = joints::binds(model, bones);
    let aim = Aim {
        place: Matrix::IDENTITY,
        to_joints: [up.invert(), side.invert()],
        dir: Vec3::ZERO,
        angles: Vec2::ZERO,
        by_angles: 0,
        on_car: 0,
        how: mounts::TURNS,
        straight: Vec2::new(up.k.p(), side.k.h()),
        limits: joints::limits(model, bones),
        slowest: speed,
        fastest: speed,
        time: 0.0,
        now: Vec2::ZERO,
        target: Vec2::ZERO,
        ready: 0,
    };
    Some(Control { now: Vec2::ZERO, aim, bones, section })
}

/// Bones get the address of a control, so it is given one that may be used later.
unsafe fn control(p: *mut Projector, i: usize) -> *mut Control {
    (&mut (*p).controls).as_mut_ptr().add(i)
}

/// `SpawnInitPhysics`: a body that stands on its root
pub(crate) unsafe fn get_body(me: Me) {
    let model = me.model();
    let shell = me.make_shell(false);
    let root = bodies::built_part(shell, models::root(model));
    if !root.is_null() {
        bodies::fix(root, true);
    }
    bodies::be_exact(shell);
    solids::apply(me.solid, (*me.object.life()).ini, true);
    solids::apply(me.solid, models::settings(model), true);
    models::calculate_anew(model);
    bodies::hit(shell, &Vec3::new(0.0, -1.0, 0.0), 0.1);
}

impl Whole for Projector {
    const IS: u32 = is::LIVELY | is::OBSTACLE | is::WITHOUT_CELLS | is::SAVED;

    unsafe fn new(me: Me) -> Projector {
        Projector { is_active: false, me, skeleton: Skeleton::default(), lights: vec![], controls: vec![] }
    }

    unsafe fn does(p: *mut Projector, deed: Deed) -> bool {
        let me = (*p).me;
        match deed.what {
            What::Comes => {
                if !me.usual(deed) {
                    return false;
                }
                me.skeleton_comes(deed);
                load(p);
                me.show(true, true);
                me.work(true);
                bodies::wake(me.shell(), true);
                me.ignore_some();
                // The script of the object ran before this, so another one may change what was read here.
                me.tell_script(c"net_spawn_after");
            }
            What::Goes => {
                me.usual(deed);
                me.skeleton_goes();
                me.work(false);
            }
            What::Frame => {
                me.usual(deed);
                shine(p);
            }
            What::Think => {
                me.usual(deed);
                me.skeleton_thinks();
            }
            What::SaveState => {
                me.usual(deed);
                me.skeleton_saves(deed);
                let place = me.object.place();
                for v in [place.c, place.xyz()] {
                    deed.packet().w_vec3([v.x, v.y, v.z]).expect("the packet of a search light is full");
                }
            }
            What::Body => get_body(me),
            _ => return me.usual(deed),
        }
        true
    }

    unsafe fn skeleton(it: *mut Projector) -> Option<*mut Skeleton> {
        Some(&raw mut (*it).skeleton)
    }
}

/// `UpdateCL`
unsafe fn shine(p: *mut Projector) {
    let me = (*p).me;
    if me.follow_shell() {
        models::calculate(me.model(), false);
    }
    let place = me.object.place();
    let (now, passed) = me.now();
    if (*p).is_active {
        for control in &mut (*p).controls {
            (control.aim.place, control.aim.time) = (place, passed);
            control.aim.decide();
            control.now = control.aim.now;
        }
    }
    for lit in &(*p).lights {
        if let Some(colors) = lit.colors {
            let color = animated_color(colors.at(now), lit.brightness);
            lit.light.set_color(&color);
        }
        let at = bone_of(me, lit.bone).map_or(place, |bone| place.mul_43(&bone));
        lit.light.turn(&at);
        lit.light.move_to(&at.c);
    }
}

// ---- for scripts ----

/// `Action`: its joints turn or stay, or its lights go on or out.
unsafe fn act(p: *mut Projector, what: i32, flags: u32, section: *const c_char) {
    let (me, on) = ((*p).me, flags == 1);
    if what == what::TURNS && (*p).is_active != on {
        (*p).is_active = on;
        for i in 0..(&(*p).controls).len() {
            let control = control(p, i);
            if on {
                joints::take(me.model(), (*control).bones, &raw const (*control).now);
            } else {
                joints::give_back(me.shell(), me.model(), (*control).bones);
            }
        }
    } else if what == what::SHINES {
        let name = (!section.is_null()).then(|| CStr::from_ptr(section));
        for lit in (&(*p).lights).iter().filter(|lit| is_meant(&lit.section, name)) {
            if lit.light.shines() != on {
                lit.light.shine(on);
                if lit.beam_bone != NO_BONE {
                    models::show(me.model(), lit.beam_bone, on, true);
                }
            }
        }
    }
}

/// `SetParam`: where its joints turn to
unsafe fn aim(p: *mut Projector, what: i32, to: Vec3, section: *const c_char) {
    let me = (*p).me;
    let name = (!section.is_null()).then(|| CStr::from_ptr(section));
    for control in (&mut (*p).controls).iter_mut().filter(|control| is_meant(&control.section, name)) {
        let aim = &mut control.aim;
        match what {
            what::TO_PLACE => {
                let from = me.object.place().mul_43(&*models::bone(me.model(), control.bones[1])).c;
                (aim.dir, aim.by_angles) = (mounts::look_at(to, from), 0);
            }
            what::TO_DIR => (aim.dir, aim.by_angles) = (to.normalize_safe(), 0),
            what::TO_ANGLES => (aim.angles, aim.by_angles) = (Vec2::new(to.x, to.y), 1),
            _ => {}
        }
    }
}

game_class! {
    /// `CProjector`
    ForProjector = "CProjector@";
}

unsafe fn projector(it: *mut ForProjector) -> Result<*mut Projector, &'static str> {
    ForProjector::whole::<Projector>(it).ok_or("there is no search light")
}

/// # Safety
/// `l` is a state in which the class is registered.
pub unsafe fn offer_projectors(l: *mut State) {
    ForProjector::begin(l);
    offer::<ForProjector>(l, functions! { ForProjector, projector;
        c"Action" => |it, what: i32, flags: u32, section: Text| done!(act(it, what, flags, section.0));
        c"SetParam" => |it, what: i32, to: ByValue<Vec3>, section: Text| done!(aim(it, what, to.0, section.0));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_name_the_one_they_do_not_mean() {
        assert!(is_meant(c"a", None) && is_meant(c"a", Some(c"")) && is_meant(c"a", Some(c"b")));
        assert!(!is_meant(c"a", Some(c"a")));
    }
}

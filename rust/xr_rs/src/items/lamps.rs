//! What Rust holds of the torch on the head (`CTorch`) and of the flashlight in the hand (`CFlashlight`): what their
//! configs say of the light, how it follows the camera, how it flickers, and the light itself. The rules are in [`crate::gear::optics`].

use super::carried::Text;
use crate::gear::optics::{self, Beam, Flicker};
use crate::handles::{self, kind, Colors};
use crate::math::color::Color;
use crate::math::{crt, scalar, Matrix, Vec2, Vec3, EPS, PI};
use crate::mutants::settings::{if_there, needed};
use crate::weather_config::Section;
use core::ffi::CStr;
use core::ptr::null;

/// The light of a torch or a flashlight
pub struct Lamp {
    pub color: Color,
    pub brightness: f32,
    /// How far it is turned to the side to light up the middle
    pub tilt: f32,
    /// Heading and pitch, behind those of the camera
    pub turned: Vec2,
    /// From the head
    pub offset: Vec3,
    pub omni_offset: Vec3,
    pub speed_max: f32,
    pub speed_min: f32,
    pub limit: f32,
    /// When it last could flicker, 0 before the first time
    pub flickered_at: f32,
    pub flicker_delay: f32,
    /// In a hundred: that of a change for a torch, that of none for a flashlight
    pub flicker_chance: i32,
    pub flickers: bool,
    /// Follows the camera with a delay, also in the first person
    pub lags: bool,
    /// Switched on, though it may be dark for a moment
    pub on: bool,
    pub shines: bool,
    bulbs: Bulbs,
}

/// What the engine shows of it
struct Bulbs {
    main: handles::Light,
    /// Around it
    omni: handles::Light,
    colors: Option<Colors>,
    /// Those of its config
    usual_colors: Option<Colors>,
}

/// What the section of the lamp names
#[derive(Clone, Copy)]
pub struct LampTexts {
    /// The bone that is to be seen while it shines
    pub bone: Text,
    /// The section of [`Light`]
    pub light: Text,
}

/// What the config says of the light
struct Light {
    color: Color,
    omni_color: Color,
    range: f32,
    omni_range: f32,
    /// Radians
    cone: f32,
    quality: f32,
    intensity: f32,
    distance: f32,
    /// `IRender_Light::LT`
    kind: u8,
    omni_kind: u8,
    volumetric: bool,
    /// Drawn with the hands
    hud: bool,
    /// The color animation
    animator: Text,
    /// The bone that a torch is on
    guide: Text,
    texture: Text,
}

/// From the head, for the light and for that around it
const OFFSET: Vec3 = Vec3::new(-0.2, 0.1, -0.3);
const OMNI_OFFSET: Vec3 = Vec3::new(-0.2, 0.1, -0.1);
const SPEED_MAX: f32 = 7.5;
const SPEED_MIN: f32 = 0.5;
const LIMIT: f32 = PI / 6.0;

impl Bulbs {
    fn new() -> Bulbs {
        let light = |kind, shadow| {
            let light = handles::Light::new();
            light.set_kind(kind);
            light.set_shadow(shadow);
            light
        };
        let (main, omni) = (light(kind::SPOT, true), light(kind::POINT, false));
        Bulbs { main, omni, colors: None, usual_colors: None }
    }

    /// Not `in_world`: this lights up nothing.
    fn shine(&self, on: bool, in_world: bool) {
        if in_world {
            self.main.shine(on);
            self.omni.shine(on);
        }
    }

    fn paint(&self, color: &Color, in_world: bool) {
        if in_world {
            self.main.set_color(color);
            self.omni.set_color(color);
        }
    }
}

impl Lamp {
    pub fn new() -> Lamp {
        Lamp {
            color: Color::default(),
            brightness: 1.0,
            tilt: 0.0,
            turned: Vec2::new(0.0, 0.0),
            offset: OFFSET,
            omni_offset: OMNI_OFFSET,
            speed_max: SPEED_MAX,
            speed_min: SPEED_MIN,
            limit: LIMIT,
            flickered_at: 0.0,
            flicker_delay: 0.0,
            flicker_chance: 0,
            flickers: false,
            lags: false,
            on: false,
            shines: false,
            bulbs: Bulbs::new(),
        }
    }

    /// `Load`
    pub fn read(&mut self, from: &Section, torch: bool) -> LampTexts {
        let light = if_there(from, c"light_section").unwrap_or(c"torch_definition".as_ptr());
        if !torch {
            return LampTexts { bone: if_there(from, c"light_trace_bone").unwrap_or(c"".as_ptr()), light };
        }
        let vector = |key, usual| if_there(from, key).map_or(usual, |[x, y, z]: [f32; 3]| Vec3::new(x, y, z));
        let number = |key, usual| if_there(from, key).unwrap_or(usual);
        self.offset = vector(c"torch_offset", OFFSET);
        self.omni_offset = vector(c"omni_offset", OMNI_OFFSET);
        self.speed_max = number(c"torch_inertion_speed_max", SPEED_MAX);
        self.speed_min = number(c"torch_inertion_speed_min", SPEED_MIN);
        self.limit = number(c"torch_inertion_clamp", LIMIT);
        self.lags = if_there(from, c"torch_inertion").unwrap_or(true);
        LampTexts { bone: needed(from, c"light_trace_bone"), light }
    }

    /// `modern` for every renderer but the first
    fn read_light(&mut self, from: &Section, modern: bool, torch: bool) -> Light {
        let of = |old: &'static CStr, new: &'static CStr| if modern { new } else { old };
        let number = |key, usual| if_there(from, key).unwrap_or(usual);
        let color = |key| {
            let [r, g, b, a] = needed(from, key);
            Color::new(r, g, b, a)
        };
        let light = Light {
            color: color(of(c"color", c"color_r2")),
            omni_color: color(of(c"omni_color", c"omni_color_r2")),
            range: needed(from, of(c"range", c"range_r2")),
            omni_range: needed(from, of(c"omni_range", c"omni_range_r2")),
            cone: scalar::deg2rad(needed(from, c"spot_angle")),
            quality: number(c"volumetric_quality", 1.0),
            intensity: number(c"volumetric_intensity", 1.0),
            distance: number(c"volumetric_distance", 1.0),
            kind: if_there(from, c"type").unwrap_or(2),
            omni_kind: if_there(from, c"omni_type").unwrap_or(1),
            volumetric: if_there(from, c"volumetric").unwrap_or(false),
            hud: !torch && if_there(from, c"hud_mode").unwrap_or(false),
            animator: needed(from, c"color_animator"),
            guide: if torch { needed(from, c"guide_bone") } else { null() },
            texture: if_there(from, c"spot_texture").unwrap_or(null()),
        };
        self.color = light.color;
        self.brightness = light.color.intensity();
        if torch {
            self.tilt = optics::tilt(light.range, self.offset.x);
        }
        light
    }

    /// `LoadLightParams`, `CFlashlight::net_Spawn`: the light becomes as the config says. `players`: the player has this torch.
    /// Answers the bone that a torch is on.
    ///
    /// # Safety
    /// The texts of the config are there.
    pub unsafe fn load(&mut self, from: &Section, modern: bool, torch: bool, players: bool) -> Text {
        let light = self.read_light(from, modern, torch);
        let text = |text: Text| if text.is_null() { c"" } else { unsafe { CStr::from_ptr(text) } };
        let Bulbs { main, omni, .. } = &self.bulbs;
        if !torch {
            main.set_in_hands(light.hud);
            omni.set_in_hands(light.hud);
        }
        if players {
            main.set_players(true);
        }
        main.set_color(&light.color);
        main.set_range(light.range);
        omni.set_color(&light.omni_color);
        omni.set_range(light.omni_range);
        main.set_cone(light.cone);
        main.set_texture(text(light.texture));
        main.set_volumetric(light.volumetric);
        main.set_volume(&Vec3::new(light.quality, light.intensity, light.distance));
        main.set_kind(light.kind.into());
        omni.set_kind(light.omni_kind.into());

        self.bulbs.usual_colors = Colors::find(text(light.animator));
        self.bulbs.colors = self.bulbs.usual_colors;
        light.guide
    }

    /// `Switch`. `in_world`: it also lights up other things.
    pub fn switch(&mut self, on: bool, in_world: bool) {
        (self.on, self.shines) = (on, on);
        self.bulbs.shine(on, in_world);
    }

    /// `SwitchLightOnly`: dark for a moment, or not any more
    pub fn blink(&mut self, in_world: bool) {
        self.shines = !self.shines;
        self.bulbs.shine(self.shines, in_world);
    }

    /// `TurnDeviceInternal` of the flashlight, which knows by itself whether it is on
    pub fn shine(&self, on: bool, in_world: bool) {
        self.bulbs.shine(on, in_world);
    }

    /// `SetLanim`: other colors, and whether it flickers. `rate`: pictures in a second, 0 as usual
    pub fn animate(&mut self, name: &CStr, rate: f32) {
        self.bulbs.colors = Colors::find(name);
        if let Some(colors) = self.bulbs.colors.filter(|_| rate != 0.0) {
            colors.set_rate(rate);
        }
    }

    /// `ResetLanim`
    pub fn calm(&mut self, in_world: bool) {
        if let Some(colors) = self.bulbs.colors {
            colors.set_rate(0.0);
            self.bulbs.colors = self.bulbs.usual_colors;
        }
        self.bulbs.paint(&self.color, in_world);
        self.flicker(false, 0, 0.0);
    }

    /// The colors of now
    pub fn paint(&self, now: f32, in_world: bool) {
        if let Some(colors) = self.bulbs.colors {
            let Vec3 { x, y, z } = optics::glow(colors.at(now), self.brightness);
            self.bulbs.paint(&Color::new(x, y, z, 1.0), in_world);
        }
    }

    /// `CTorch::Update`: a picture with a torch that is on
    pub fn go_on(&mut self, now: &TorchNow) {
        if now.worn {
            let mut at = if optics::is_near(now.owner.c, now.camera) {
                now.place.mul_43(&now.bone)
            } else {
                Matrix { c: optics::head(now.middle, now.radius), ..now.owner }
            };
            if let Some(camera) = &now.players {
                let steady = !self.lags && camera.first_person;
                if steady {
                    at = camera.eye;
                }
                self.follow_camera(camera, steady, at);
            } else {
                // `CRenderDevice::GetPerceivedDist`
                let distance = now.camera.distance_to(at.c) * crt::tanf(scalar::deg2rad(now.fov) * 0.5);
                self.follow(&at, distance, now.saves, now.in_world);
            }
        } else if now.lies {
            self.on = false;
            self.bulbs.shine(false, true);
        }
        if self.on {
            self.paint(now.time, now.in_world);
        }
    }

    /// The torch of somebody else shines from `place`. `distance`: how far away that seems to be; what is far away moves only now and then.
    fn follow(&self, place: &Matrix, distance: f32, saves: bool, in_world: bool) {
        let (near, turned) = if saves { (optics::tolerance(distance), 0.01) } else { (0.001, 0.001) };
        let Bulbs { main, omni, .. } = &self.bulbs;
        if in_world {
            for light in [main, omni] {
                light.move_by(&place.c, near);
                light.turn_by(&place.k, &place.i, turned);
            }
        }
    }

    /// The flashlight shines from `place` along its front, or where the body looks while the head turns away.
    pub fn point(&self, place: &Matrix, look: Option<&FreeLook>) {
        let dir = look.map_or(place.k, |look| optics::free_look(place.k, look.body_yaw, look.part));
        let Bulbs { main, omni, .. } = &self.bulbs;
        for light in [main, omni] {
            light.move_by(&place.c, EPS);
            light.turn_by(&dir, &place.i, EPS);
        }
    }

    /// Whether it flickers from now on
    pub fn flicker(&mut self, on: bool, chance: i32, delay: f32) {
        self.flickers = on;
        if on {
            (self.flicker_chance, self.flicker_delay) = (chance, delay);
        }
    }

    /// Whether it may change now, which is left to chance then
    pub fn is_due(&mut self, now: f32) -> bool {
        if !self.flickers {
            return false;
        }
        let mut flicker = Flicker { now, delay: self.flicker_delay, last: self.flickered_at, due: 0 };
        flicker.decide();
        self.flickered_at = flicker.last;
        flicker.due != 0
    }

    /// The player's torch shines from `frame`: the head, or the camera if it is `steady`.
    fn follow_camera(&mut self, camera: &TorchCamera, steady: bool, frame: Matrix) {
        let beam = Beam {
            time: camera.time,
            yaw: camera.yaw,
            pitch: camera.pitch,
            speed_min: self.speed_min,
            speed_max: self.speed_max,
            limit: self.limit,
            tilt: self.tilt,
            steady,
            offset: self.offset,
            frame,
        };
        let shines = beam.follow(self.turned);
        self.turned = shines.turned;
        let Bulbs { main, omni, .. } = &self.bulbs;
        const NEAR: f32 = 0.001;
        main.move_by(&shines.place, NEAR);
        omni.move_by(if steady { &shines.place } else { &frame.c }, NEAR);
        main.turn_by(&shines.dir, &shines.right, NEAR);
        omni.turn_by(&shines.dir, &shines.right, NEAR);
    }
}

/// That of the player who wears a torch
pub struct TorchCamera {
    /// Seconds since the last picture
    pub time: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// In the first person
    pub eye: Matrix,
    pub first_person: bool,
}

/// A picture with a torch that is on
pub struct TorchNow {
    pub time: f32,
    pub camera: Vec3,
    pub fov: f32,
    /// `r_optimize_torch`
    pub saves: bool,
    pub in_world: bool,
    /// Nobody has it, and it can be seen.
    pub lies: bool,
    pub worn: bool,
    /// The bone that shines, in the torch
    pub bone: Matrix,
    pub place: Matrix,
    pub owner: Matrix,
    /// Of the owner, only for one who is far away
    pub middle: Vec3,
    pub radius: f32,
    /// None for the torch of somebody else
    pub players: Option<TorchCamera>,
}

/// `XrRsFreeLook`: the player's head turns away from what the hands do.
#[repr(C)]
#[derive(Default)]
pub struct FreeLook {
    pub body_yaw: f32,
    pub part: f32,
}

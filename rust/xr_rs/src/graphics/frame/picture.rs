//! The order in which a picture is made: `CRender::Render`, its second half for things that are seen through, and the pictures of
//! items for the inventory. Ported from `r4_R_render.cpp` and `r4_rendertarget_phase_scene.cpp`. What the level has to draw is
//! found and drawn by C++ in between ([`Act`]).

use crate::graphics::light_draw::Gloss;
use crate::graphics::lighting::mask_rect;
use crate::graphics::passes::canvas::{
    Brush, Depth, Host as PassHost, Scope, Shader, State, Stencil, Target, ALL_COLORS, ALWAYS, CULL_CCW,
};
use crate::graphics::passes::Pass;
use crate::math::{Matrix, Vec3, EPS};
use core::ffi::c_void;

/// `XR_RS_FRAME_ACTS`, in the same order
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
#[rustfmt::skip]
pub(in crate::graphics) enum Act {
    Begin, MenuPicture, MenuDistort, LampsStart, ForgetTextures, Start, SunBegin, RainBegin, Look, Find, SkyMoves,
    Anisotropy, NoAnisotropy, Solid, IceWater, FindLamps, Grass, Hud, BusMask, Wallmarks, Rain, BusScene, SmallShadows, Sun,
    Accumulate, FromCamera, Emissive, EmissiveBloom, LampsKnown, LampsAsked, Combine, GrassDone,
    LevelSecond, ThingsSecond, Faded, Sorted, HudUi, HudSorted, Icons,
}
/// `XrRsFramePart`: what is measured
#[repr(u32)]
#[derive(Clone, Copy)]
pub(in crate::graphics) enum Part {
    First,
    Second,
    Sun,
    Lights,
    End,
}
/// `XrRsFrameStepsHost`
#[repr(C)]
pub struct Host {
    pub(in crate::graphics) pass: PassHost,
    pub(in crate::graphics) act: extern "C-unwind" fn(Act),
    pub(in crate::graphics) run: extern "C-unwind" fn(Pass),
    pub(in crate::graphics) timed: extern "C-unwind" fn(Part, part: extern "C-unwind" fn(*mut c_void), data: *mut c_void),
}
/// `XrRsFrameView`: the settings, as they are when the picture begins
#[repr(C)]
pub struct Picture {
    /// The menu draws the picture.
    pub(in crate::graphics) menu: u32,
    /// The level is drawn.
    pub(in crate::graphics) scene: u32,
    pub(in crate::graphics) frame: u32,
    /// After how many pictures those textures are looked for that are not used any more
    pub(in crate::graphics) forget_textures: u32,
    /// Of what is shown, and of what is drawn
    pub(in crate::graphics) target_size: [u32; 2],
    pub(in crate::graphics) real_size: [u32; 2],
    pub(in crate::graphics) sun: u32,
    pub(in crate::graphics) wet: u32,
    /// This picture is for a scope.
    pub(in crate::graphics) second: u32,
    pub(in crate::graphics) msaa: u32,
    pub(in crate::graphics) scope_3d: u32,
    pub(in crate::graphics) wallmarks: u32,
    /// Screen Space Shaders 24, and modules of any version
    pub(in crate::graphics) sss_24: u32,
    pub(in crate::graphics) sss_moves: u32,
    pub(in crate::graphics) sss_ice: u32,
    pub(in crate::graphics) sss_terrain: u32,
    pub(in crate::graphics) sss_bloom: u32,
    pub(in crate::graphics) sss_volumetric: u32,
    /// Small shadows: the module, and what they are for
    pub(in crate::graphics) shadows: u32,
    pub(in crate::graphics) shadows_sun: u32,
    pub(in crate::graphics) shadows_lamps: u32,
    pub(in crate::graphics) gloss: Gloss,
    pub(in crate::graphics) sun_color: Vec3,
    pub(in crate::graphics) view: *const Matrix,
    pub(in crate::graphics) camera_to_world: *const Matrix,
    pub(in crate::graphics) project: *const Matrix,
    pub(in crate::graphics) full: *const Matrix,
    /// Written before the light: from in front of the camera to the last picture, the projection, and from in front of the
    /// camera then to now
    pub(in crate::graphics) previous: *mut Matrix,
    pub(in crate::graphics) current: *mut Matrix,
    pub(in crate::graphics) previous_to_current: *mut Matrix,
}
/// `XrRsFrameKept`: from one picture to the next
#[repr(C)]
pub struct Kept {
    /// Nothing was drawn since the last reset.
    pub(in crate::graphics) after_reset: u32,
    /// What the ground is made of is to be drawn again.
    pub(in crate::graphics) terrain: u32,
    /// Something is in these pictures.
    pub(in crate::graphics) shadows_sun: u32,
    pub(in crate::graphics) shadows_lamps: u32,
    pub(in crate::graphics) view: Matrix,
    pub(in crate::graphics) full: Matrix,
}
/// `XrRsIcons`
#[repr(C)]
pub struct Icons {
    /// Of the picture with all icons, and of the screen
    pub(in crate::graphics) size: [u32; 2],
    pub(in crate::graphics) screen: [u32; 2],
    pub(in crate::graphics) msaa: u32,
    pub(in crate::graphics) view: *const Matrix,
    pub(in crate::graphics) project: *mut Matrix,
    pub(in crate::graphics) full: *mut Matrix,
}
/// `XrRsIconsKept`
#[repr(C)]
pub struct IconsKept {
    pub(in crate::graphics) active: u32,
    /// As they were before
    pub(in crate::graphics) project: Matrix,
    pub(in crate::graphics) full: Matrix,
}
const _: () = assert!(size_of::<Host>() == 216 && size_of::<Picture>() == 184 && size_of::<Kept>() == 144 && size_of::<Icons>() == 48 && size_of::<IconsKept>() == 132);

impl Host {
    fn act(&self, what: Act) {
        (self.act)(what);
    }
    fn run(&self, pass: Pass) {
        (self.run)(pass);
    }
    fn timed<F: FnMut()>(&self, which: Part, mut part: F) {
        extern "C-unwind" fn run<F: FnMut()>(part: *mut c_void) {
            // Safety: `timed` of the host calls this at once, with what it got.
            unsafe { (*part.cast::<F>())() }
        }
        (self.timed)(which, run::<F>, (&raw mut part).cast());
    }
}

const NOTHING: [Target; 3] = [Target::None; 3];
fn only(target: Target) -> [Target; 3] {
    [target, Target::None, Target::None]
}

impl Picture {
    fn depth(&self) -> Depth {
        if self.msaa != 0 { Depth::Msaa } else { Depth::Screen }
    }
}

/// `CRender::Render`
fn draw(host: &Host, p: &Picture, kept: &mut Kept) {
    let c = &Brush::new(&host.pass);
    host.act(Act::Begin);
    c.resize_screen(p.target_size);
    if p.menu != 0 {
        return c.scope(Scope::render_menu, || menu(host, c, p));
    }
    if p.scene == 0 {
        return c.targets(only(Target::Screen), Depth::Screen);
    }
    if core::mem::take(&mut kept.after_reset) != 0 {
        kept.terrain = 1;
        return host.act(Act::LampsStart);
    }
    c.resize_screen(p.real_size);
    if p.frame.is_multiple_of(p.forget_textures) {
        host.act(Act::ForgetTextures);
    }
    host.act(Act::Start);
    let sun = p.sun != 0 && p.gloss.of(p.sun_color) > EPS;
    if sun {
        host.act(Act::SunBegin);
    }
    if p.wet != 0 {
        host.act(Act::RainBegin);
    }
    host.act(Act::Look);
    c.scope(Scope::phase_scene_prepare, || clear(c, p));
    host.timed(Part::First, || solid(host, c, p));
    c.scope(Scope::DEFER_PART1_SPLIT, || host.timed(Part::Second, || rest(host, c, p)));
    marks(host, c, p, kept);
    if p.wet != 0 {
        c.scope(Scope::DEFER_RAIN, || host.act(Act::Rain));
    }
    host.act(Act::BusScene);
    if p.second == 0 {
        // Safety: C++ gives matrices that are there while the picture is drawn, and nothing else is done with them now.
        unsafe { movement(p, kept) };
        if p.shadows != 0 {
            small_shadows(host, c, p, kept);
        }
    }
    light(host, c, p, sun);
    c.scope(Scope::DEFER_LIGHT_COMBINE, || host.timed(Part::End, || host.act(Act::Combine)));
    host.act(Act::GrassDone);
}

/// The menu and what bends it, then both together on the screen
fn menu(host: &Host, c: &Brush, p: &Picture) {
    c.state(State::Cull, CULL_CCW);
    c.stencil(Stencil::off());
    c.state(State::Colors, ALL_COLORS);
    c.targets(only(if p.sss_24 != 0 { Target::SceneAa } else { Target::Generic0 }), Depth::Screen);
    host.act(Act::MenuPicture);
    c.targets(only(Target::Generic1), Depth::Screen);
    const STILL: f32 = 127.0 / 255.0;
    c.clear_to(Target::Generic1, STILL, STILL, 0.0, STILL);
    host.act(Act::MenuDistort);
    c.begin(Target::Screen, Depth::Screen, false, &mask_rect(p.target_size), Shader::Menu, 0);
    c.finish();
}

/// `phase_scene_prepare`
fn clear(c: &Brush, p: &Picture) {
    c.screen_targets(only(Target::Position), p.depth());
    c.clear(Target::Position);
    c.clear(Target::Heat);
    if p.msaa != 0 {
        c.clear_depth(Depth::Msaa);
    }
    c.clear_depth(Depth::Screen);
}

/// `phase_scene_begin`: what is drawn now writes where it is, its color, its heat and how it moves.
fn into_scene(host: &Host, c: &Brush, p: &Picture) {
    host.act(Act::Anisotropy);
    c.four_targets([Target::Position, Target::Color, Target::Heat, Target::MotionVectors], p.depth());
    c.stencil(Stencil::write(1, ALWAYS, 1, 0xFF, 0x7F));
    c.state(State::Cull, CULL_CCW);
    c.state(State::Colors, ALL_COLORS);
}

/// The level and most of the things in it, and which lamps may be seen
fn solid(host: &Host, c: &Brush, p: &Picture) {
    host.act(Act::Find);
    if p.sss_moves != 0 {
        c.scope(Scope::DEFER_SKY_MVECTORS, || {
            c.screen_targets([Target::None, Target::None, Target::MotionVectors], Depth::None);
            c.clear(Target::MotionVectors);
            c.stencil(Stencil::off());
            host.act(Act::SkyMoves);
        });
    }
    c.scope(Scope::DEFER_PART0_SPLIT, || {
        into_scene(host, c, p);
        host.act(Act::Solid);
        if p.sss_ice != 0 {
            c.copy(Target::SssTemp, Target::Color);
            c.copy(Target::SssAccum, Target::Position);
            host.act(Act::IceWater);
        }
        host.act(Act::NoAnisotropy);
    });
    if p.scope_3d != 0 {
        c.scope(Scope::DEFER_SCOPE_ZB_COPY, || c.keep_depth());
    }
    if p.msaa != 0 {
        c.only_depth(Depth::Msaa);
    }
    c.scope(Scope::DEFER_TEST_LIGHT_VIS, || {
        host.run(Pass::Occlusion);
        host.act(Act::FindLamps);
    });
}

/// Grass, the hands and what is far away
fn rest(host: &Host, c: &Brush, p: &Picture) {
    into_scene(host, c, p);
    host.act(Act::Grass);
    if p.sss_24 != 0 {
        c.copy(Target::Accumulator, Target::Position);
    }
    host.act(Act::Hud);

    // `phase_scene_end`
    host.act(Act::NoAnisotropy);
    c.no_fourth_target();
    host.act(Act::BusMask);
}

/// What is put on the finished ground and walls
fn marks(host: &Host, c: &Brush, p: &Picture, kept: &mut Kept) {
    if p.wallmarks != 0 {
        c.scope(Scope::DEFER_WALLMARKS, || {
            host.run(Pass::Wallmarks);
            host.act(Act::Wallmarks);
        });
    }
    if p.msaa != 0 {
        c.scope(Scope::MARK_MSAA_EDGES, || host.run(Pass::MsaaEdges));
    }
    if p.sss_24 != 0 {
        c.scope(Scope::phase_ssfx_special_pos, || {
            host.run(Pass::SssPosSpecial);
            if p.sss_terrain != 0 && core::mem::take(&mut kept.terrain) != 0 {
                host.run(Pass::SssTerrain);
            }
        });
    }
}

/// How the camera has moved since the last picture
///
/// # Safety
/// The matrices of `p` must be there.
unsafe fn movement(p: &Picture, kept: &mut Kept) {
    let view = *p.view;
    *p.previous = kept.full.mul(&*p.camera_to_world);
    *p.current = *p.project;
    *p.previous_to_current = view.mul_43(&kept.view.invert());
    kept.view = view;
    kept.full = *p.full;
}

fn small_shadows(host: &Host, c: &Brush, p: &Picture, kept: &mut Kept) {
    // Turned off, the picture must not stay as it was.
    let keep = |on: u32, drawn: &mut u32, picture: Target| {
        if core::mem::replace(drawn, on) != 0 && on == 0 {
            c.clear_to(picture, 1.0, 1.0, 1.0, 1.0);
        }
    };
    if p.shadows_sun != 0 {
        c.scope(Scope::phase_ssfx_sss, || host.run(Pass::SssShadows));
    }
    keep((p.shadows_sun != 0) as u32, &mut kept.shadows_sun, Target::SssShadows);
    if p.shadows_lamps != 0 {
        c.scope(Scope::phase_ssfx_sss_ext, || host.act(Act::SmallShadows));
    }
    keep((p.shadows_lamps != 0) as u32, &mut kept.shadows_lamps, Target::SssLampsTemp);
}

/// The sun, what shines by itself, and the lamps
fn light(host: &Host, c: &Brush, p: &Picture, sun: bool) {
    if sun {
        c.scope(Scope::DEFER_SUN, || host.timed(Part::Sun, || host.act(Act::Sun)));
    }
    c.scope(Scope::DEFER_SELF_ILLUM, || {
        host.act(Act::Accumulate);
        host.act(Act::FromCamera);
        c.stencil(Stencil::write(1, ALWAYS, 1, 0xFF, if p.msaa != 0 { 0x7F } else { 0xFF }));
        c.state(State::Cull, CULL_CCW);
        c.state(State::Colors, ALL_COLORS);
        host.act(Act::Emissive);
    });
    if p.sss_bloom != 0 {
        c.scope(Scope::DEFER_EMISSIVE_BLOOM, || {
            c.clear(Target::SssBloomEmissive);
            c.targets(only(Target::SssBloomEmissive), p.depth());
            host.act(Act::EmissiveBloom);
        });
    }
    c.scope(Scope::DEFER_LIGHT_NO_OCCQ, || {
        host.timed(Part::Lights, || {
            host.act(Act::Accumulate);
            host.act(Act::LampsKnown);
        });
    });
    c.scope(Scope::DEFER_LIGHT_OCCQ, || host.timed(Part::Lights, || host.act(Act::LampsAsked)));
    if p.sss_volumetric != 0 {
        c.scope(Scope::phase_ssfx_volumetric_blur, || host.run(Pass::SssVolumetric));
    }
}

/// How high the picture for one icon is, in metres, and from where to where it is seen: `UI_3D_ICON_` in device.h
const ICON_HEIGHT: f32 = 2.0;
const ICON_NEAR: f32 = 0.01;
const ICON_FAR: f32 = 100.0;

// ---- C interface, for tests, declared in oracle/common/xr_rs_picture.h ------------------------------

/// # Safety
/// The matrices of `p` must be there until it returns.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_frame_picture(host: &Host, p: &Picture, kept: &mut Kept) {
    draw(host, p, kept);
}
/// `CRender::render_forward`: things that are seen through, from back to front, and what is drawn on them
#[no_mangle]
pub extern "C-unwind" fn xr_rs_frame_forward(host: &Host) {
    for act in [Act::LevelSecond, Act::ThingsSecond, Act::Faded, Act::Sorted, Act::HudUi, Act::HudSorted] {
        host.act(act);
    }
}
/// `CRender::BeginUI3DIconAtlas`: items for the inventory are drawn into one picture from now on, as wide as that needs.
///
/// # Safety
/// The matrices of `icons` must be there, and must not be part of `kept`.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_frame_icons_begin(host: &Host, icons: &Icons, kept: &mut IconsKept) {
    *kept = IconsKept { active: 1, project: *icons.project, full: *icons.full };
    let [w, h] = icons.size.map(|x| x as f32);
    let project = Matrix::projection_ortho(ICON_HEIGHT * w / h, ICON_HEIGHT, ICON_NEAR, ICON_FAR);
    *icons.project = project;
    *icons.full = project.mul(&*icons.view);

    let c = Brush::new(&host.pass);
    let raw = if icons.msaa != 0 { Target::IconsRawMsaa } else { Target::IconsRaw };
    c.targets(only(raw), Depth::Icons);
    c.size(w, h);
    c.clear(raw);
    c.clear_depth(Depth::Icons);
}
/// `CRender::EndUI3DIconAtlas`: draws them, and the finished icons from that
///
/// # Safety
/// As `xr_rs_frame_icons_begin`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_frame_icons_end(host: &Host, icons: &Icons, kept: &mut IconsKept) {
    let c = Brush::new(&host.pass);
    c.state(State::DepthTest, 0);
    host.act(Act::Icons);
    c.screen_targets(NOTHING, Depth::None); // what is read next must not be a target
    if icons.msaa != 0 {
        c.resolve(Target::IconsRaw, Target::IconsRawMsaa);
    }
    host.run(Pass::Icons);
    *icons.project = kept.project;
    *icons.full = kept.full;
    c.targets(only(Target::Screen), Depth::Screen);
    c.size(icons.screen[0] as f32, icons.screen[1] as f32);
    c.state(State::DepthTest, 0);
    kept.active = 0;
}

#[cfg(test)]
mod tests {
    /// The list in C++ must be as long as the one here, and in the same order.
    #[test]
    fn acts_are_those_of_cpp() {
        let names = |text: &str| text.split(|c: char| !c.is_alphanumeric()).filter(|x| x.len() > 1).map(String::from).collect::<Vec<_>>();
        let header = include_str!("../../../oracle/common/xr_rs_picture.h").replace('\r', "");
        let cpp = names(header.split("#define XR_RS_FRAME_ACTS(X)").nth(1).unwrap().split("\n\n").next().unwrap());
        let rust = names(include_str!("picture.rs").replace('\r', "").split("enum Act {\n").nth(1).unwrap().split("\n}").next().unwrap());
        assert_eq!(cpp, rust);
    }
}

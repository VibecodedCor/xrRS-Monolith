//! What goes with the size of the screen: the targets and the shaders that draw into them, the pictures that the renderer
//! calculates itself, and what of all this others ask for. Ported from `CRenderTarget` (`r4_rendertarget.cpp`).

use super::*;
use crate::gpu::dx11::card::Owned;
use crate::gpu::dx11::card_pictures::{xr_rs_card_materials, xr_rs_card_picture, Kind};
use crate::gpu::dx11::objects::Answer;
use crate::graphics::color_maps::xr_rs_color_maps_free;
use crate::graphics::engine::for_model;
use crate::graphics::library::{xr_rs_shader_effect, xr_rs_shader_get};
use crate::graphics::made_pictures as made;
use crate::graphics::passes::canvas;
use crate::graphics::settings::*;
use crate::graphics::shared::Held;
use crate::graphics::targets;
use crate::graphics::upscaler::{self, xr_rs_fsr_stop};
use core::ffi::CStr;
use core::ptr::null;

/// A picture that is made here, and the texture that shows it to shaders
struct Picture {
    texture: Held<Texture>,
    surface: Owned,
}
impl Picture {
    /// `make`: its answer is an error of Direct3D if it is less than 0.
    unsafe fn new(name: &CStr, make: impl FnOnce(&mut Object) -> Answer) -> Self {
        let mut surface = null_mut();
        let answer = make(&mut surface);
        if answer < 0 {
            (engine().fatal)(name.as_ptr(), answer);
        }
        let texture = Held::over(textures::xr_rs_texture_get((engine().textures)(), name.as_ptr()));
        show(texture.at(), surface);
        Self { texture, surface: Owned(surface) }
    }
}
impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: nobody draws now.
        unsafe { show(self.texture.at(), null_mut()) };
    }
}

/// How materials reflect light, and the noise that shaders use
unsafe fn pictures() -> Vec<Picture> {
    let device = engine().device();
    let [width, height, count] = made::MATERIALS;
    let mut materials = made::no_materials();
    made::xr_rs_made_materials(&mut materials);
    let mut all = vec![Picture::new(c"$user$material", |to| xr_rs_card_materials(device, width, height, count, materials.as_ptr().cast(), to))];

    let side = made::NOISE_SIDE;
    let random = super::super::painter::random();
    let mut noise = made::no_noise();
    made::xr_rs_made_noise(random, &mut noise);
    let first = all.len();
    for (name, noise) in [c"$user$jitter_0", c"$user$jitter_1", c"$user$jitter_2", c"$user$jitter_3"].into_iter().zip(noise.iter()) {
        all.push(Picture::new(name, |to| xr_rs_card_picture(device, Kind::Noise, side, side, noise.as_ptr().cast(), to, None)));
    }
    let mut directions = made::no_directions();
    made::xr_rs_made_directions(random, ps_r_ssao.get(), &mut directions);
    all.push(Picture::new(c"$user$jitter_4", |to| xr_rs_card_picture(device, Kind::Directions, side, side, directions.as_ptr().cast(), to, None)));

    let mips = Picture::new(c"$user$jitter_mipped", |to| xr_rs_card_picture(device, Kind::NoiseMips, side, side, null(), to, None));
    card().orders().copy_first(mips.surface.0, all[first].surface.0);
    (parts().point_mips)(mips.surface.0);
    all.push(mips);
    all
}

pub(super) struct ScreenThings {
    pub kept: Box<Kept>,
    /// Shaders for icons, by how many bones move a vertex, from -1 on
    pub icons: [Held<Shader>; 6],
    pub water: Held<Shader>,
    pictures: Vec<Picture>,
}
impl ScreenThings {
    pub unsafe fn new() -> Self {
        // Only HDAO has the best quality.
        if ps_r_ssao_mode.get() != 2 {
            ps_r_ssao.set(ps_r_ssao.get().min(3));
        }
        let p = parts();
        let host = target_host();
        let mut kept = targets::Ask {
            options: options(),
            screen: *p.screen,
            real: *p.real_size,
            target: *p.target_size,
            icons: [ps_r4_atlas_width.get() as u32, ps_r4_atlas_height.get() as u32],
            icons_samples: if ps_r4_atlas.get() != 0 { 1 << ps_r4_atlas_msaa.get() } else { 0 },
            vendor: engine().card()[0],
            ssao: ps_r_ssao.get(),
            sun_shadow_sizes: ps_ssfx_sun_resolution.get(),
        }
        .make(&host, card().orders());

        let in_hands = engine().in_hands();
        let icons = core::array::from_fn(|n| for_model(n as i32 - 1, in_hands, || named(c"ui_icons")));

        card().window(true);
        card().target(1, null_mut());
        card().target(2, null_mut());

        let pictures = pictures();
        kept.size = *p.screen;
        *POST.at() = PostEffects::NONE;
        Self { kept, icons, water: Held::NONE, pictures }
    }
    /// Of water and ground, once there is a level
    pub unsafe fn ground_shaders(&mut self) {
        let o = options();
        if o.ssfx.water {
            self.water = named(c"ssfx_water");
        }
        if o.has_terrain_shader() {
            let terrain = Held::over(xr_rs_shader_effect(Effect::SsfxGround as u32, -1, null()));
            self.kept.set_shader(canvas::Shader::SssTerrain as u32, terrain);
        }
    }
}
impl Drop for ScreenThings {
    fn drop(&mut self) {
        // SAFETY: nobody draws now.
        unsafe { xr_rs_color_maps_free() };
        self.pictures.clear();
        xr_rs_fsr_stop();
        self.icons = Default::default();
        self.water = Held::NONE;
        // SAFETY: the table goes right after.
        unsafe { self.kept.free(&target_host()) };
    }
}
fn named(name: &CStr) -> Held<Shader> {
    // SAFETY: a text
    unsafe { Held::over(xr_rs_shader_get(name.as_ptr(), null())) }
}

/// What scripts and the game ask of the last pass. They tell it anew for every picture.
static POST: Mine<PostEffects> = Mine::new(PostEffects::NONE);
pub(super) fn post() -> *mut PostEffects {
    POST.at()
}

/// The picture so far is made as large as the screen.
pub(super) unsafe fn upscale(which: i32) {
    let seen = |target: Option<&target::Target>| target.map_or(null_mut(), |t| t.is.surface);
    let (p, n) = (parts(), &*numbers());
    let frame = upscaler::Frame {
        view: upscaler::View {
            frame: *p.frame,
            render: *p.real_size,
            target: *p.target_size,
            position: n.position,
            direction: n.direction,
            fov: n.fov,
            is_hidden: *p.precache_left > 0,
            is_scope: is(Ask::Second),
        },
        near: view::NEAR,
        far: weather().far,
        milliseconds: *p.milliseconds as f32,
        color: seen(target(Target::Generic0)),
        shown: seen(target(Target::SceneAa)),
        depth: seen(more_target(MoreTarget::UpscaledDepth)),
        motion: seen(target(Target::MotionVectors)),
    };
    scope(if which == upscaler::FSR { Scope::UPSCALER_FSR } else { Scope::UPSCALER_DLSS }, &mut || {
        act(Act::ForeignBegin);
        upscaler::xr_rs_upscale(which, &frame);
        act(Act::ForeignEnd);
    });
}

/// The picture on the screen is copied into the one of the PDA, or of a scope.
pub(crate) unsafe fn keep_shown(for_scope: bool) {
    let which = if for_scope { MoreTarget::SecondView } else { MoreTarget::Page };
    let screen = &*card().screen();
    let shown = Owned::make(|to| screen.swap_chain.GetBuffer(0, &crate::gpu::dx11::objects::id::TEXTURE_2D, to));
    if let (Some(shown), Some(to)) = (shown, more_target(which)) {
        card().orders().copy(to.is.surface, shown.0);
    }
}

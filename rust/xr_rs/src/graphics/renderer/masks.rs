//! The masks that mods ask for: their pictures, and how a thing is drawn into them. Which of it when is said by
//! [`bus_mask`](crate::graphics::bus_mask).

use super::{card, made, parts, target, target_host, Mine};
use crate::gpu::dx11::binding::{PIXEL, VERTEX};
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::drawing_states::xr_rs_states_blend_new;
use crate::graphics::backend::{State, Stencil};
use crate::graphics::blenders::effects::Effect;
use crate::graphics::bus_mask::{self, wanted, Corner, Depth, Facts, Paint, Target, Wants};
use crate::graphics::drawing::Item;
use crate::graphics::engine::engine;
use crate::graphics::library::xr_rs_code_pixel;
use crate::graphics::painter::ShaderRef;
use crate::graphics::shader_code::Code;
use crate::graphics::shaders::Element;
use crate::graphics::shared::Held;
use crate::graphics::states::{Blending, Setting};
use crate::graphics::target::{drop_one, make, Wish};
use crate::graphics::textures;
use core::ffi::{c_void, CStr};

use core::ptr::{null, null_mut};
use core::slice::from_raw_parts;

/// `D3DFMT_D24S8`, `D3DFMT_R32F`
const DEPTH_STENCIL: u32 = 75;
const FLOAT: u32 = 114;
/// By [`Target`]
const NAMES: [&CStr; 8] = [
    c"$user$bus_engine_mask",
    c"$user$bus_engine_object_id",
    c"$user$bus_engine_mask_layer",
    c"$user$bus_engine_particle_mask",
    c"$user$bus_engine_cover_mask",
    c"$user$bus_engine_cover_object_id",
    c"$user$bus_engine_cover_layer",
    c"$user$bus_hidden_depth",
];
/// By [`Paint`], up to [`Paint::Blend`]
const SHADERS: [&CStr; 7] =
    [c"bus_mask", c"bus_mask_particle", c"bus_mask_particle_add", c"bus_mask_particle_alpha_add", c"bus_mask", c"bus_mask_cutout", c"bus_mask_blend"];

/// Direct3D's
type Blending11 = crate::gpu::dx11::drawing_states::State<crate::graphics::states::Blend>;

/// A target of its own
struct Picture(*mut target::Target);
impl Picture {
    unsafe fn new(name: &CStr, size: [u32; 2], format: u32) -> Self {
        Self(make(&target_host(), name, &Wish { size, format, samples: 1, unordered: false, mips: false }))
    }
}
impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: its count is this one's.
        unsafe { drop_one(&target_host(), self.0) };
    }
}

/// The pictures that are there now, and how they are drawn
#[derive(Default)]
pub(super) struct Masks {
    pictures: [Option<Picture>; 8],
    shaders: [Held<Code>; 7],
    resolve: Option<ShaderRef>,
    /// The number that is written is a factor for what the shader writes.
    blending: Option<*const Blending11>,
}
unsafe fn masks() -> *mut Masks {
    &raw mut (*made()).masks
}
unsafe fn picture<'a>(which: Target) -> Option<&'a target::Target> {
    (*masks()).pictures[which as usize].as_ref().and_then(|p| p.0.as_ref())
}

/// A set of [`Target`]
pub(super) unsafe extern "C-unwind" fn there() -> u32 {
    (*masks()).pictures.iter().enumerate().fold(0, |all, (i, p)| all | (p.is_some() as u32) << i)
}

/// Makes the pictures that are needed now, empty, and lets the others go. True: the hands are drawn into the first too.
pub(super) unsafe fn begin() -> bool {
    let mut wants = Wants { hands: 0, live: 0, layer: 0, hidden: 0, forward: 0, ids: 0, particles: 0, cover: 0, msaa: 0 };
    if !(parts().mask_wants)(&mut wants) {
        return false;
    }
    static SAID: Mine<bool> = Mine::new(false);
    if (wants.hands != 0 || wants.live != 0) && wants.msaa != 0 && !SAID.at().replace(true) {
        engine().say("! [SHADER-BUS] mask target refused, it needs MSAA off");
    }

    let (needed, m) = (wanted(&wants), masks());
    for (i, name) in NAMES.into_iter().enumerate() {
        let is_depth = i == Target::HiddenDepth as usize;
        let place = &raw mut (*m).pictures[i];
        if needed >> i & 1 == 0 {
            *place = None;
            continue;
        }
        if (*place).is_none() {
            *place = Some(Picture::new(name, *parts().screen, if is_depth { DEPTH_STENCIL } else { FLOAT }));
        }
        if let (false, Some(p)) = (is_depth, &*place) {
            card().orders().clear_colours((*p.0).is.colours, [0.0; 4]);
        }
    }
    if picture(Target::Tags).is_some() && (*m).blending.is_none() {
        for (i, name) in SHADERS.into_iter().enumerate() {
            (*m).shaders[i] = Held::over(xr_rs_code_pixel(name.as_ptr()));
        }
        // D3DRS_ALPHABLENDENABLE; D3DRS_SRCBLEND: D3DBLEND_BLENDFACTOR; D3DRS_DESTBLEND: D3DBLEND_ZERO
        let settings = [Setting::render(27, 1), Setting::render(19, 14), Setting::render(20, 1)];
        (*m).blending = Some(xr_rs_states_blend_new((*card().screen()).device, settings.as_ptr(), 3));
    }
    if picture(Target::HiddenDepth).is_some() && (*m).resolve.is_none() {
        (*m).resolve = ShaderRef::effect(Effect::HiddenDepth as u32, c"");
    }

    let is_there = |which| picture(which).is_some();
    (parts().mask_is)(&wants, is_there(Target::Tags), is_there(Target::Ids), is_there(Target::Particles));
    wants.hands != 0 && is_there(Target::Tags)
}

/// The number of the object + 1, or 0
pub(super) unsafe extern "C-unwind" fn object_id(object: *mut c_void) -> u32 {
    if object.is_null() { 0 } else { (parts().number_of)(object) }
}

/// What was drawn to before the masks, and the depth then
static BEFORE: Mine<([Object; 4], Object)> = Mine::new(([null_mut(); 4], null_mut()));
/// Draws into the first picture alone
pub(super) unsafe fn bind() {
    let r = card();
    *BEFORE.at() = r.targets_now();
    r.target(0, picture(Target::Tags).map_or(null_mut(), |p| p.is.colours));
    (1..4).for_each(|i| r.target(i, null_mut()));
    r.draws_mask(true);
}
pub(super) unsafe fn unbind() {
    let r = card();
    r.draws_mask(false);
    r.blending(null(), 0.0);
    for (i, &to) in (0..).zip(&(*BEFORE.at()).0) {
        r.target(i, to);
    }
}
pub(super) unsafe extern "C-unwind" fn into(which: i32) {
    let to = (*masks()).pictures.get(which as usize).and_then(|p| p.as_ref()).map_or(null_mut(), |p| (*p.0).is.colours);
    card().target(0, to);
}
pub(super) unsafe extern "C-unwind" fn depth(which: Depth) {
    card().depth(match which {
        Depth::Scene => (*BEFORE.at()).1,
        Depth::Hidden => picture(Target::HiddenDepth).map_or(null_mut(), |p| p.is.depth),
        Depth::None => null_mut(),
    });
}
/// Nothing hides anything in the hidden depth.
pub(super) unsafe fn empty_depth() {
    if let Some(p) = picture(Target::HiddenDepth) {
        card().orders().clear_depth(p.is.depth, false);
    }
}

pub(super) unsafe extern "C-unwind" fn look(item: &Item, facts: &mut Facts) {
    let element = &*item.element.cast::<Element>();
    let pass = &*element.pass(0);
    const NONE: Blending = Blending { additive: 0, source: 0, alpha: 0, depth: 0 };
    let b = pass.blending().unwrap_or(&NONE);
    let when = |is: bool, bit: u32| if is { bit } else { 0 };
    facts.is = match (*item.visual).particles.as_ref() {
        Some(p) => {
            bus_mask::PARTICLE | when(p.in_hands(), bus_mask::IN_HANDS) | when(b.source == 1, bus_mask::ADD_ONE) | when(b.source == 2, bus_mask::ADD_ALPHA)
        }
        None => {
            let (vertex, pixel) = (&*pass.shader(VERTEX), &*pass.shader(PIXEL));
            when(b.additive != 0, bus_mask::ADDITIVE)
                | when(b.depth != 0, bus_mask::DEPTH)
                | when(b.alpha != 0, bus_mask::BLENDED)
                | when(vertex.place_first && pixel.reads_base, bus_mask::PICTURE)
                | when(pass.clips(), bus_mask::HOLES)
                | when(pixel.base[0] != 0, bus_mask::MOVED)
        }
    };
    facts.is |= when(element.is_strict(), bus_mask::STRICT);
    facts.id = object_id(item.object);
}

/// The picture of the thing, and how it is read, also at the first place, where the shaders of masks look
unsafe fn base_first(shader: &Code) {
    let r = card();
    let [place, sampler] = shader.base;
    if place != 0 {
        if let Some(base) = r.texture(place.into()).as_mut() {
            textures::xr_rs_texture_bind((engine().textures)(), base, 0);
        }
    }
    if sampler != 0 {
        r.orders().first_sampler_from(sampler.into());
        r.forget_pixel_samplers();
    }
}
/// There is again what the renderer thinks is there.
pub(super) unsafe fn own_picture() {
    match card().texture(0).as_mut() {
        Some(texture) => textures::xr_rs_texture_bind((engine().textures)(), texture, 0),
        None => card().view(0, null_mut()),
    }
}

/// `D3DCMP_`
const EQUAL: u32 = 3;
const LESS_EQUAL: u32 = 4;
const ALWAYS: u32 = 8;
/// The pixel shader and the tests for a thing instead of its own, after its element or states are set. It writes `value`.
pub(super) unsafe extern "C-unwind" fn paint(how: Paint, value: u32, element: *const c_void) {
    let r = card();
    r.stencil(&Stencil::OFF);
    if let Paint::Depth = how {
        r.state(State::DepthFunc, LESS_EQUAL);
        r.state(State::DepthTest, 1);
        r.state(State::DepthWrite, 1);
        return;
    }
    let shader = (*masks()).shaders[how as usize].at();
    r.shader(PIXEL, shader.as_ref().map_or(null_mut(), |s| s.object));
    if let Paint::Cutout | Paint::Blend = how {
        base_first(&*(*(*element.cast::<Element>()).pass(0)).shader(PIXEL));
    }
    match how {
        Paint::Seen => r.state(State::DepthFunc, EQUAL),
        Paint::Mesh | Paint::Cutout | Paint::Blend => r.state(State::DepthWrite, 0),
        _ => {}
    }
    r.blending((*masks()).blending.unwrap_or(null()), value as f32 * (1.0 / 16777216.0));
}

/// The depth of the scene into the hidden depth inside of these rectangles, and the nearest elsewhere
pub(super) unsafe extern "C-unwind" fn scene_depth(corners: *const Corner, rectangles: u32) {
    let r = card();
    let first = r.fill_with(from_raw_parts(corners, rectangles as usize * 4));
    let to = picture(Target::HiddenDepth).map_or(null_mut(), |p| p.is.depth);
    r.orders().clear_depth_to(to, 0.0);
    r.target(0, null_mut());
    r.depth(to);
    if let Some(shader) = &(*masks()).resolve {
        shader.set(0);
    }
    r.state(State::DepthFunc, ALWAYS);
    r.stencil(&Stencil::OFF);
    r.state(State::Cull, 1);
    super::pass::corners_geometry(0);
    r.triangles(first, rectangles * 4, 0, rectangles * 2);
    r.state(State::Cull, 3);
}

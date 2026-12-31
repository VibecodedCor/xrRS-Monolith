//! What lamps, the sun and rain draw with: the bodies that they light, and their shaders. What is drawn is said by
//! [`lighting`](crate::graphics::lighting).

use super::pass::{self, To};
use super::{card, kept, made, numbers, options, parts, is, Ask};
use crate::gpu::dx11::buffers::{xr_rs_buffers_make, Kind as Buffer};
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::objects::{Any, Device1};
use crate::graphics::engine::engine;
use crate::graphics::light_draw::Gloss;
use crate::graphics::lighting::bodies::{BALL, CONE, SIDE};
use crate::graphics::lighting::{slices, xr_rs_lighting_accumulate, Host, Kind, Lamp, LightShader, Now, SLICES};
use crate::graphics::painter::{Format, FLOAT3, FLOAT4, POSITION};
use crate::graphics::passes::canvas::Shader as PassShader;
use crate::graphics::settings::*;
use crate::graphics::shader_make::Element9;
use crate::graphics::shaders::{xr_rs_texture_list_put, Shader};
use crate::graphics::targets::MoreShader;
use crate::graphics::textures::xr_rs_texture_get;
use crate::math::{Matrix, Vec3, Vec4};
use core::ffi::c_void;
use core::ptr::null_mut;

pub(super) static PLACES: Format = Format::new(&[Element9::new(0, FLOAT3, POSITION, 0)], 12);
/// Corners of the box around the shadows of a map
pub(super) static BOX: Format = Format::new(&[Element9::new(0, FLOAT4, POSITION, 0)], 16);

struct Body {
    corners: Object,
    faces: Object,
    counts: [u32; 2],
}
impl Body {
    unsafe fn new(device: Device1, corners: &[[f32; 3]], faces: &[[u16; 3]]) -> Self {
        let make = |kind, size: usize, data: *const u8| {
            let mut buffer = null_mut();
            if xr_rs_buffers_make(device, kind, size as u32, data, &mut buffer) < 0 {
                engine().stop("the bodies of lights cannot be made");
            }
            buffer
        };
        Self {
            corners: make(Buffer::Vertices, size_of_val(corners), corners.as_ptr().cast()),
            faces: make(Buffer::Indices, size_of_val(faces), faces.as_ptr().cast()),
            counts: [corners.len() as u32, faces.len() as u32],
        }
    }
    unsafe fn draw(&self, [corners, faces]: [u32; 2]) {
        let r = card();
        r.mesh(PLACES.layouts(), self.corners, PLACES.stride, self.faces);
        r.triangles(0, corners, 0, faces);
    }
}
impl Drop for Body {
    fn drop(&mut self) {
        // SAFETY: they are this one's, and nothing is drawn now.
        unsafe {
            Any(self.faces).Release();
            Any(self.corners).Release();
        }
    }
}
/// In graphics memory
pub(super) struct Bodies {
    ball: Body,
    cone: Body,
    side: Body,
    slices: Body,
}
impl Bodies {
    pub unsafe fn new(device: Device1) -> Self {
        let body = |body: &crate::graphics::lighting::bodies::Body| Body::new(device, body.corners, body.faces);
        let mut corners = [[Vec3::ZERO; 4]; SLICES];
        let mut faces = [[0; 6]; SLICES];
        slices(&mut corners, &mut faces);
        let corners = corners.map(|four| four.map(|v| [v.x, v.y, v.z]));
        let faces = faces.map(|[a, b, c, d, e, f]| [[a, b, c], [d, e, f]]);
        Self { ball: body(&BALL), cone: body(&CONE), side: body(&SIDE), slices: Body::new(device, corners.as_flattened(), faces.as_flattened()) }
    }
}

extern "C-unwind" fn world(_: *mut c_void, place: *const Matrix, full: &mut Matrix) {
    unsafe {
        let r = card();
        r.transform(crate::graphics::backend::Transform::World, &*place);
        r.transform(crate::graphics::backend::Transform::View, &(*numbers()).view);
        r.transform(crate::graphics::backend::Transform::Project, &(*numbers()).project);
        *full = r.full_transform();
    }
}
/// `sample`: of a pixel, or -1 for all of it
unsafe fn shader<'a>(which: LightShader, lamp: *const Lamp, sample: i32) -> Option<&'a Shader> {
    let pick = |whole: u32, samples: MoreShader| if sample < 0 { whole } else { samples as u32 + sample as u32 };
    (*kept()).shader(match which {
        LightShader::Mask => pick(PassShader::LampMask as u32, MoreShader::LampMask0),
        LightShader::Sun => pick(MoreShader::Sun as u32, MoreShader::Sun0),
        LightShader::Mirror => pick(MoreShader::LampReflected as u32, MoreShader::LampReflected0),
        LightShader::Point => pick(MoreShader::LampPoint as u32, MoreShader::LampPoint0),
        LightShader::Spot => {
            if let Some(thrown) = lamp.as_ref().map(|l| &l.thrown).filter(|all| !all[0].at().is_null()) {
                return thrown[(sample + 1) as usize].at().as_ref();
            }
            pick(MoreShader::LampSpot as u32, MoreShader::LampSpot0)
        }
        LightShader::Rain => pick(MoreShader::Rain as u32, MoreShader::Rain0),
        LightShader::SunShafts => MoreShader::SunBeams as u32,
        LightShader::SunShaftsMinmax => MoreShader::SunBeamsMinMax as u32,
        LightShader::LampSlices => MoreShader::LampBeams as u32,
    })
}
extern "C-unwind" fn element(_: *mut c_void, which: LightShader, lamp: *const Lamp, sample: i32, element: u32) {
    unsafe {
        if let Some(element) = shader(which, lamp, sample).and_then(|s| s.element(element).as_ref()) {
            card().element(element, 0);
        }
    }
}
extern "C-unwind" fn give_map(_: *mut c_void, which: LightShader) {
    unsafe {
        let Some(shader) = shader(which, core::ptr::null(), -1) else { return };
        let list = (*(*shader.element(0)).pass(0)).textures();
        let name = if which == LightShader::LampSlices || !options().ssfx.is_24 { c"$user$smap_depth" } else { c"$user$sun_smap_depth2" };
        for (i, stage) in (0..).zip((*list).all()) {
            if stage.place == 0 {
                xr_rs_texture_list_put(list.cast_mut(), i, xr_rs_texture_get((engine().textures)(), name.as_ptr()));
            }
        }
    }
}
extern "C-unwind" fn volume(_: *mut c_void, kind: Kind) {
    unsafe {
        let all = &(*made()).lights;
        let body = match kind {
            Kind::Direct => return,
            Kind::Reflected | Kind::Point => &all.ball,
            Kind::Spot => &all.cone,
            Kind::Side => &all.side,
        };
        body.draw(body.counts);
    }
}
extern "C-unwind" fn draw_slices(_: *mut c_void, count: u32) {
    unsafe { (*made()).lights.slices.draw([count * 4, count * 2]) }
}
extern "C-unwind" fn set_box(to: *mut c_void, corners: &[Vec4; 8], faces: &[[u16; 3]; 12]) {
    unsafe {
        let (to, r) = (&mut *to.cast::<To>(), card());
        let room = r.fill(36, 0, &mut to.indices);
        if !room.is_null() {
            core::ptr::copy_nonoverlapping(faces.as_ptr().cast(), room, size_of_val(faces));
            r.filled(36, 0);
        }
        to.vertices = r.fill_with(corners);
    }
}
extern "C-unwind" fn draw_box(to: *mut c_void) {
    unsafe {
        let (to, r) = (&*to.cast::<To>(), card());
        r.frame_vertices(BOX.layouts(), BOX.stride, false);
        r.triangles(to.vertices, 8, to.indices, 12);
    }
}

pub(super) unsafe fn host(to: &mut To) -> Host {
    Host { canvas: pass::host(to), world, element, volume, set_box, draw_box, draw_slices, give_map }
}
pub(in crate::graphics) fn gloss() -> Gloss {
    let [new_min, new_max, _] = ps_ssfx_gloss_minmax.get();
    Gloss { method: ps_ssfx_gloss_method.get(), min: ps_r2_gloss_min.get(), factor: ps_r2_gloss_factor.get(), new_min, new_max, new_factor: ps_ssfx_gloss_factor.get() }
}
pub(super) unsafe fn now<'a>() -> Now<'a> {
    let (p, o, n) = (parts(), options(), numbers());
    let [x, y, z, w] = ps_ssfx_volumetric.get();
    Now {
        view: &(*n).view,
        camera_to_world: &*p.camera_to_world,
        full: &(*n).full,
        picture_to_world: &*p.picture_to_world,
        screen: *p.screen,
        frame: *p.frame,
        samples: if o.dx10_msaa { o.dx10_msaa_samples } else { 0 },
        samples_at_once: o.dx10_msaa_opt.into(),
        sss_24: o.ssfx.is_24.into(),
        sss_beams: o.ssfx.volumetric.into(),
        second: is(Ask::Second).into(),
        beams: Vec4::new(x, y, z, w),
        gloss: gloss(),
        map_size: o.smapsize,
        map_range: ps_r2_ls_depth_scale.get(),
        map_bias: ps_r2_ls_depth_bias.get(),
        unused: 0,
    }
}
/// The light of the whole picture, from now on
pub(super) unsafe fn accumulate() {
    xr_rs_lighting_accumulate(&host(&mut To::default()), &now(), &mut (*made()).light_kept);
}

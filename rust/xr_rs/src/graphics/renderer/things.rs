//! How the lists of a scene are drawn: what [`scene::draw`](crate::graphics::scene::draw) asks for.

use super::view::{self, Camera};
use super::{act, card, kept, made, masks, models, numbers, options, parts, target, weather, Act as GameAct};
use crate::graphics::backend::{Drawn, State, Transform};
use crate::graphics::draw_list::{LodOut, VisualPtr};
use crate::graphics::drawing::Item;
use crate::graphics::geometry::Geometry;
use crate::math::color::rgba_f;
use crate::graphics::model::Shape;
use crate::gpu::dx11::binding::{self, Draw};
use crate::gpu::dx11::drawing_states::ShaderStates;
use crate::graphics::painter::{Range, Stream};
use crate::graphics::passes::canvas::Target;
use crate::graphics::scene::draw::{xr_rs_scene_draw, xr_rs_scene_draw_level, xr_rs_scene_draw_things, Act, Drawer, Numbers, Shader, Step};
use crate::graphics::scene::{xr_rs_scene_fade, xr_rs_scene_fade_corners, Scene};
use crate::graphics::seen;
use crate::graphics::shaders::{self, Element};
use crate::graphics::targets::MoreShader;
use crate::math::Matrix;
use core::ffi::{c_void, CStr};
use core::mem::zeroed;
use core::ptr::null_mut;

/// What the game draws scenes with
pub static DRAWER: Drawer = Drawer {
    states,
    constants,
    textures,
    element,
    shader,
    place,
    object,
    thing,
    numbers: tell,
    render: models::draw_any,
    fov_begin: view::fov_begin,
    fov_end: view::fov_end,
    view: view::through,
    near: view::is_near,
    act: does,
    screen,
    tree_room,
    tree_lock,
    tree_unlock,
    tree_draw,
    mask_targets: masks::there,
    target: masks::into,
    depth: masks::depth,
    look: masks::look,
    paint: masks::paint,
    object_id: masks::object_id,
    scene_depth: masks::scene_depth,
};

unsafe extern "C-unwind" fn states(state: *mut c_void) {
    // What `choice::Pass` has of a pass: not the `shaders::State`, but what is in it
    if let Some(states) = state.cast::<ShaderStates>().as_ref() {
        card().states(states);
    }
}
unsafe extern "C-unwind" fn constants(table: *mut c_void) {
    card().constants(table.cast());
}
unsafe extern "C-unwind" fn textures(list: *mut c_void) {
    card().textures(list.cast());
    card().material();
}
unsafe extern "C-unwind" fn element(element: *const c_void) {
    if let Some(element) = element.cast::<Element>().as_ref() {
        card().element(element, 0);
    }
}
/// `CBackend::set_Shader`
pub(super) unsafe fn set_shader(shader: Option<&shaders::Shader>) {
    if let Some(shader) = shader {
        element(shader.element(0).cast());
    }
}
unsafe extern "C-unwind" fn shader(which: Shader, v: VisualPtr) {
    let kept = kept();
    match which {
        Shader::LensMask => set_shader((*kept).shader(MoreShader::ScopeMask as u32)),
        Shader::LensEdge => set_shader((*kept).shader(MoreShader::ScopeBorder as u32)),
        Shader::WaterMirrors => set_shader((*kept).shader(MoreShader::SssWaterMirror as u32)),
        Shader::Water => set_shader((*made()).things.water.get()),
        Shader::Ice => set_shader((*kept).shader(MoreShader::SssIce as u32)),
        Shader::Icon => {
            let all = &(*made()).things.icons;
            let bones = (*v).skinning + 1;
            assert!((0..all.len() as i32).contains(&bones), "a model with {bones} bones for a vertex");
            set_shader(all[bones as usize].get());
            card().textures((*(*(*(*v).shader).element(0)).pass(0)).textures());
        }
    }
}
unsafe extern "C-unwind" fn place(place: *const c_void) {
    card().transform(Transform::World, place.cast::<Matrix>().as_ref().unwrap_or(&Matrix::IDENTITY));
}
/// `CBackend::set_Object`, and what it is made of
unsafe extern "C-unwind" fn object(object: *mut c_void) {
    let mut drawn: Drawn = zeroed();
    if !object.is_null() {
        (parts().lit)(object, &mut drawn);
    }
    drawn.object = object;
    card().object(&drawn);
    card().material();
}
unsafe extern "C-unwind" fn thing(item: &Item) {
    card().transform(Transform::World, &*item.matrix.cast::<Matrix>());
    object(item.object);
}
unsafe fn number(name: &CStr, [x, y, z, w]: [f32; 4]) {
    let r = card();
    r.row(r.named(name), &[x, y, z, w]);
}
unsafe extern "C-unwind" fn tell(which: Numbers, v: VisualPtr) {
    match which {
        Numbers::None => {}
        Numbers::LensMask => number(c"m_center", [0.0, 0.0, 0.0, 1.0]),
        Numbers::LensEdge => {
            let middle = (*v).vis.bounds.center();
            number(c"m_center", [middle.x, middle.y, middle.z, 1.1]);
        }
        Numbers::Mirrors => {
            let (r, kept) = (card(), &*kept());
            let eye = kept.camera_before;
            number(c"cam_pos", [eye.x, eye.y, eye.z, 0.0]);
            r.matrix(r.named(c"m_current"), &kept.current);
            r.matrix(r.named(c"m_previous"), &kept.previous);
        }
        Numbers::Wind => {
            let w = weather();
            number(c"wind_setup", [w.wind_direction, w.wind_speed, 0.0, 0.0]);
        }
        Numbers::Still => number(c"ssfx_jitter", [0.0; 4]),
    }
}
unsafe extern "C-unwind" fn does(what: Act) {
    let colours = |which| target(which).map_or(null_mut(), |t| t.is.colours);
    match what {
        // Only with HDR10 both have the same format, so that the card can copy.
        Act::KeepScene if !options().dx11_hdr10 => {}
        Act::KeepScene => {
            if let (Some(to), Some(from)) = (target(Target::Accumulator), target(Target::Generic0)) {
                card().orders().copy(to.is.surface, from.is.surface);
            }
        }
        // Any picture will do.
        Act::ScopeTarget => card().target(3, colours(Target::SssTemp)),
        Act::ScopeTargetEnd => card().target(3, if options().ssfx.motionvectors { colours(Target::MotionVectors) } else { null_mut() }),
        Act::MaskBegin => masks::bind(),
        Act::MaskEnd => masks::unbind(),
        Act::EmptyDepth => masks::empty_depth(),
        Act::OwnPicture => masks::own_picture(),
    }
}
unsafe extern "C-unwind" fn screen(object: *mut c_void) {
    (parts().draw_screen)(object);
}

// ---- pictures of distant trees ----

unsafe fn far(first: VisualPtr) -> *const Geometry {
    if let Shape::Far { geometry, .. } = (*first).shape() { geometry.cast() } else { panic!("not something far away") }
}
unsafe extern "C-unwind" fn tree_room(first: VisualPtr) -> u32 {
    card().stream_size() / ((*far(first)).stride * 4)
}
unsafe extern "C-unwind" fn tree_lock(first: VisualPtr, trees: u32, offset: &mut u32) -> *mut LodOut {
    card().fill(trees * 4, (*far(first)).stride, offset).cast()
}
unsafe extern "C-unwind" fn tree_unlock(first: VisualPtr, trees: u32) {
    card().filled(trees * 4, (*far(first)).stride);
}
/// `SE_R1_LMODELS`
const FAR_ELEMENT: u32 = 4;
unsafe extern "C-unwind" fn tree_draw(first: VisualPtr, v: VisualPtr, pass: u32, offset: u32, trees: u32) {
    let r = card();
    if let Some(element) = (*(*v).shader).element(FAR_ELEMENT).as_ref().filter(|e| !e.pass(pass).is_null()) {
        r.element(element, pass);
        r.geometry(far(first));
        r.triangles(offset, 4 * trees, 0, 2 * trees);
    }
    r.count_far_trees(4 * trees, *parts().phase == super::models::SHADOWS);
}

// ---- lists ----

pub(super) unsafe fn draw(s: *mut Scene, step: Step) {
    let mask = step == Step::Hud && masks::begin();
    xr_rs_scene_draw(s, &models::drawing(), step, mask);
}
/// What is solid of the level, first or second. `keep`: the lists stay.
pub(super) unsafe fn draw_level(s: *mut Scene, second: bool, keep: bool) {
    xr_rs_scene_draw_level(s, &models::drawing(), second, keep);
}
pub(super) unsafe fn draw_things(s: *mut Scene, second: bool) {
    xr_rs_scene_draw_things(s, &models::drawing(), second);
}

/// Openings that are too far away to be looked through, in the color of the weather
pub(super) unsafe fn draw_fade(s: *mut Scene) {
    let corners = xr_rs_scene_fade_corners(s);
    if corners == 0 {
        return;
    }
    let r = card();
    let mut first = 0;
    let format = Stream::Lines.format();
    let to = r.fill(corners, size_of::<seen::Corner>() as u32, &mut first);
    if to.is_null() {
        return;
    }
    let a = weather().ambient;
    xr_rs_scene_fade(s, rgba_f(a.x, a.y, a.z, 0.0), to.cast());
    r.filled(corners, size_of::<seen::Corner>() as u32);

    r.transform(Transform::World, &Matrix::IDENTITY);
    if let Some(shader) = &(*made()).portal {
        shader.set(0);
    }
    r.state(State::Cull, 1);
    r.frame_vertices(format.layouts(), format.stride, true);
    r.draw(corners, &Draw { how: binding::PLAIN, primitive: 4, primitives: corners / 3, start: first, base: 0, instances: 0, first_instance: 0 });
    r.state(State::Cull, 3);
}

/// What the game draws by itself, on items or beside the camera
pub(super) unsafe fn draw_screens(on_hands: bool) {
    let scene = if on_hands { Camera::hands() } else { Camera::fixed() };
    view::range(Range::Near);
    act(if on_hands { GameAct::HandsScreen } else { GameAct::CameraScreen });
    view::range(Range::All);
    scene.back();
}

pub(super) unsafe fn draw_icons() {
    let (r, n) = (card(), numbers());
    let before = [Transform::World, Transform::View, Transform::Project].map(|which| (which, r.transform_now(which)));
    let full = (*n).full;
    (*n).full = (*n).full_icons;
    r.transform(Transform::View, &(*n).view);
    r.transform(Transform::Project, &(*n).project_icons);
    draw(parts().icons, Step::Icons);
    (*n).full = full;
    for (which, m) in &before {
        r.transform(*which, m);
    }
}

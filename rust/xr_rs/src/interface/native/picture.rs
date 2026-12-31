//! What windows show: the picture of a `Static`, frames, lines, round scales, and the textures and shaders for them.

use crate::game_settings;
use super::super::drawing::{BarLook, Canvas, Clip, FrameLook, PartCalls, Pic, StaticLook};
use super::super::hud::DialPoint;
use super::super::textures;
use super::*;
use super::super::screen::{cut, to_screen};
use crate::graphics::kept_shaders::xr_rs_ui_shader;
use crate::graphics::{painter, picture_list};
use crate::math::scalar::i_floor;

pub(super) const DEFAULT: &CStr = c"hud\\default";

/// `ui_shader`: a texture and how it is drawn, which the renderer counts. Null: none
#[repr(transparent)]
pub struct Shader(*mut c_void);

impl Default for Shader {
    fn default() -> Self {
        Shader(null_mut())
    }
}
impl Clone for Shader {
    fn clone(&self) -> Self {
        // SAFETY: it lives as long as somebody has it
        unsafe { Shader::hold(self.0) }
    }
}
impl Drop for Shader {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: counted for this one
            unsafe { painter::xr_rs_painter_drop_shader(self.0.cast()) }
        }
    }
}
impl Shader {
    /// One that somebody else has
    pub unsafe fn hold(it: *mut c_void) -> Shader {
        if !it.is_null() {
            painter::xr_rs_painter_hold_shader(it.cast());
        }
        Shader(it)
    }
    unsafe fn new(name: Name, texture: Name) -> Shader {
        Shader(xr_rs_ui_shader(name, texture, true).cast())
    }
    pub fn is_there(&self) -> bool {
        !self.0.is_null()
    }
    pub fn raw(&self) -> *mut c_void {
        self.0
    }
    unsafe fn draw(&self, draw: impl FnOnce(&Canvas)) {
        screen::draw_with(self.0.cast(), draw);
    }
}

/// The icons with this name, or all of them
pub unsafe fn icons(texture: Name) -> Shader {
    Shader::new(c"hud\\default".as_ptr(), if texture.is_null() { c"ui\\ui_icon_equipment".as_ptr() } else { texture })
}

/// A texture that may have a name in the list of textures: how it is drawn, and which part of the file it is if it has one
pub unsafe fn texture(name: Name, shader: Name) -> (Shader, Option<Rect>) {
    let mut rect = Rect::default();
    let file = textures::xr_rs_texture_find(name, &mut rect);
    if file.is_null() { (Shader::new(shader, name), None) } else { (Shader::new(shader, file), Some(rect)) }
}

/// What a `Static` shows: `CUIStaticItem`, and what the control adds to it
#[derive(Default)]
pub struct Picture {
    pub pic: Pic,
    pub shader: Shader,
    pub look: StaticLook,
    pub name: Option<CString>,
    /// The name of the text that comes up when the cursor rests on it
    pub hint: CString,
}

impl Picture {
    pub unsafe fn draw(&mut self, angle: Option<f32>) {
        let pic = &mut self.pic;
        self.shader.draw(|on| pic.draw(angle, on));
    }
    pub unsafe fn load(&mut self, name: Name, shader: Name) {
        let (shader, part) = texture(name, shader);
        self.shader = shader;
        match part {
            Some(part) => {
                self.pic.show_part(part);
                self.pic.set_size(part.size());
            }
            None => self.pic.forget_texture(),
        }
    }
}

/// `InitTextureEx` of a `Static`, whatever is derived from it
unsafe fn load_static(w: Face, name: Name, shader: Name) {
    let shader = if picture_list::xr_rs_pictures_is_film(name) { c"hud\\movie".as_ptr() } else { shader };
    let it = picture(w);
    it.load(name, shader);
    it.pic.pos = w.pos();
    if let Part::Sleep(s) = part(w) {
        s.picture.load(name, shader);
        s.picture.pic.pos = w.pos();
        s.picture.pic.set_size(Vec2::new(1.0, 1.0));
    }
    it.name = said_name(name);
}

/// `InitTexture` and, with a shader, `InitTextureEx`
pub unsafe fn load(w: Face, name: Name, shader: Option<Name>) {
    let shown_with = shader.unwrap_or(DEFAULT.as_ptr());
    match kind(w) {
        // It always has the same.
        Kind::Radio if shader.is_none() => {}
        Kind::Tab | Kind::Arrow if shader.is_none() => tab_button::xr_rs_tab_picture(held(w), name),
        Kind::Button | Kind::Check if shader.is_none() => button::xr_rs_button_picture(held_button(w), name),
        Kind::Edit => load_line(edit_box::xr_rs_edit_background(held(w)), name, shown_with),
        kind if is(kind, Kind::Frame) => load_frame(w, name, shown_with),
        kind if is(kind, Kind::Line) => load_line(w, name, shown_with),
        _ => load_static(w, name, shown_with),
    }
}

/// `SetTextureOffset`
pub unsafe fn set_offset(w: Face, by: Vec2) {
    if is(kind(w), Kind::Button) {
        button::xr_rs_button_move_pictures(held_button(w), &by);
    } else {
        picture(w).look.offset = by;
    }
}
pub unsafe fn set_mode(w: Face, mode: u32) {
    let it = picture(w);
    it.look.mode = mode;
    it.pic.fit = if mode == StaticLook::COVER { super::super::drawing::COVER } else { super::super::drawing::FILL };
}
/// `SetStretchTexture` and `SetCoverTexture`
pub unsafe fn choose_mode(w: Face, mode: u32, on: bool) {
    if on {
        set_mode(w, mode);
    } else if picture(w).look.mode == mode {
        set_mode(w, StaticLook::NATIVE);
    }
}
pub unsafe fn show_part(w: Face, part: Rect) {
    picture(w).pic.show_part(part);
    choose_mode(w, StaticLook::STRETCH, true);
}

/// `RenderTexture`. `is_pushed`: only of buttons
unsafe fn render(w: Face, is_pushed: Option<bool>) {
    let rect = w.on_screen();
    let it = picture(w);
    it.look.place(&mut it.pic, rect, is_pushed);
    let angle = it.look.is_turned.then_some(it.look.angle);
    let clip = if is_pushed.is_none() { clip_of(w) } else { None };
    match clip {
        Some(clip) => cut(&clip, || it.draw(angle)),
        None => it.draw(angle),
    }
}
/// What the nearest window around it that cuts off leaves of it
unsafe fn clip_of(w: Face) -> Option<Clip> {
    if !CUTS.load(Ordering::Relaxed) {
        return None;
    }
    let around = core::iter::successors(Some(w), |w| Some(w.parent()).filter(|p| !p.is_none())).find(|w| w.is_clipped())?;
    let rect = around.clip();
    let [lt, rb] = [rect.lt(), rect.rb()].map(|p| to_screen(p));
    let mut clip = Clip::default();
    clip.set_rect(Rect::from_corners(lt, rb));
    Some(clip)
}
/// `DrawTexture`
pub unsafe fn draw_texture(w: Face) {
    let kind = kind(w);
    if is(kind, Kind::Button) {
        if picture(w).look.is_shown {
            button::xr_rs_button_draw_picture(held_button(w));
        }
        if is(kind, Kind::Tab) {
            tab_button::xr_rs_tab_draw_icon(held(w));
        }
        return;
    }
    if picture(w).look.is_shown && picture(w).shader.is_there() {
        let is_pushed = (kind == Kind::PlainButton).then(|| button::xr_rs_button_press(held_button(w)) == button::Press::Down);
        render(w, is_pushed);
    }
}
/// The same between two slanted ends, each from its lower or upper corner to the other: see [`super::super::tab_row`]
pub unsafe fn draw_between(w: Face, ends: &[Vec2; 4]) {
    let p = ends.map(|p| to_screen(p));
    let mut clip = screen::shape();
    // The left side of an edge stays.
    let mut keep = |a: Vec2, b: Vec2| {
        let along = b.sub(a);
        clip.add_plane(a, Vec2::new(along.y, -along.x));
    };
    keep(p[0], p[1]);
    keep(p[3], p[2]);
    cut(&clip, || draw_texture(w));
}

/// `CUIProgressShape::Draw`
pub unsafe fn draw_scale(w: Face) {
    let Part::Scale { scale, has_text } = part(w) else { return };
    if *has_text {
        words::draw_text(w);
    }
    let count = scale.sectors as usize * 3;
    let mut texture_size = Vec2::ZERO;
    let shader = picture(w).shader.raw().cast();
    picture_list::choose(shader);
    picture_list::xr_rs_pictures_size_now(&mut texture_size);
    let rect = w.on_screen();
    let place = Rect::from_corners(to_screen(rect.lt()), to_screen(rect.rb()));
    let mut points = vec![DialPoint { at: Vec2::ZERO, color: 0, uv: Vec2::ZERO }; count];
    if count != 0 {
        scale.draw(place, picture(w).pic.texture, texture_size, &mut points);
    }
    let points = points.into_iter().map(|DialPoint { at, color, uv }| screen::Point { at, uv, color });
    screen::draw_points(shader, picture_list::kind::TRIANGLES, points);
}

pub unsafe fn update_sleep(w: Face) {
    let hour = super::game_time() / 3_600_000 % 24;
    let (pos, around) = (w.pos(), w.parent().pos());
    let mut night = Night { hours: hour as u32, first_hour: game_settings::psActorSleepTime.get(), kx: screen::narrow(), ..Night::default() };
    night.pos = Vec2::new(pos.x + around.x, pos.y + around.y);
    night.find();
    let first = &mut picture(w).pic;
    first.show_part(night.rect[0]);
    first.set_size(night.size[0]);
    first.pos = night.at[0];
    let Part::Sleep(Sleep { picture: second }) = part(w) else { return };
    second.pic.set_size(night.size[1]);
    if night.is_split != 0 {
        second.pic.show_part(night.rect[1]);
        second.pic.pos = night.at[1];
    }
}

#[derive(Default)]
pub struct FramePicture {
    pub look: FrameLook,
    shader: Shader,
}
#[derive(Default)]
pub struct BarPicture {
    pub look: BarLook,
    shader: Shader,
}
impl FramePicture {
    pub unsafe fn draw(&self, w: Face) {
        let rect = w.on_screen();
        self.shader.draw(|on| self.look.draw(&rect, on));
    }
}
impl BarPicture {
    pub unsafe fn draw(&self, w: Face) {
        let rect = w.on_screen();
        self.shader.draw(|on| self.look.draw(&rect, on));
    }
}

/// All parts of a frame have the same file, so the shader of the last one is right for all.
struct Load {
    shader: Name,
    last: Shader,
}
static PARTS: PartCalls = PartCalls { load: load_one, complain };
unsafe extern "C-unwind" fn load_one(with: *mut c_void, name: Name, to: *mut Rect) {
    let load = &mut *with.cast::<Load>();
    let (shader, part) = texture(name, load.shader);
    load.last = shader;
    if let Some(part) = part {
        *to = part;
    }
}
unsafe extern "C-unwind" fn complain(name: Name, border: *const [i32; 4], width: f32, height: f32) {
    let [l, t, r, b] = *border;
    let name = CStr::from_ptr(name).to_bytes();
    let rest = format!("] border_l/t/r/b ({l},{t},{r},{b}) do not fit the {}x{} texel slice - ignored", i_floor(width), i_floor(height));
    say(&[b"! [", name, rest.as_bytes()]);
}
unsafe fn load_frame(w: Face, name: Name, shader: Name) {
    let mut load = Load { shader, last: Shader::default() };
    let it = frame(w);
    let text = CStr::from_ptr(name);
    let fits = it.look.load(text.to_bytes(), (&raw mut load).cast(), &PARTS);
    it.shader = load.last;
    assert!(fits, "the parts of a frame do not fit each other: {}", text.to_string_lossy());
}
unsafe fn load_line(w: Face, name: Name, shader: Name) {
    let mut load = Load { shader, last: Shader::default() };
    let it = line(w);
    let text = CStr::from_ptr(name);
    let fits = it.look.load(text.to_bytes(), (&raw mut load).cast(), &PARTS);
    it.shader = load.last;
    assert!(fits, "the parts of a line do not fit each other: {}", text.to_string_lossy());
}

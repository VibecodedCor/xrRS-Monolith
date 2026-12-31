//! Pictures, frames and bars of the interface: what they look like and how they are drawn. From
//! `UIStaticItem.cpp`, `UIStatic.cpp`, `UIFrameWindow.cpp`, `UIFrameLineWnd.cpp` and `ui_base.cpp` in
//! `src/xrGame`. The C++ classes have what is here as their base and keep the shader, which belongs to the
//! renderer. Where corners are is decided in [`crate::rules::pictures`].

use super::textures;
use crate::graphics::picture_list::{self as list, Points};
use crate::math::scalar::similar;
use crate::math::shape::{clip, needs_clip, Corner};
use crate::math::{Plane2, Rect, Vec2, EPS};
use crate::rules::pictures::{borders_fit, part, Frame, FrameLine, Picture, Place, Quad, Quads, Turned, FIRST, MIDDLE, SECOND};
use core::ffi::{c_char, c_void, CStr};
use std::cell::RefCell;

/// `UI_FRUSTUM_MAXPLANES`
const MOST_PLANES: usize = 12;

/// What is outside of its planes is cut off. `XrRsClip`, the base of `C2DFrustum`
#[repr(C)]
#[derive(Clone)]
pub struct Clip {
    planes: [Plane2; MOST_PLANES],
    count: u32,
    /// What is inside needs no cutting.
    rect: Rect,
    /// Cuts always, because it is smaller than its rectangle.
    is_forced: u32,
}

impl Default for Clip {
    fn default() -> Self {
        let none = Plane2 { n: Vec2::ZERO, d: 0.0 };
        Clip { planes: [none; MOST_PLANES], count: 0, rect: Rect::default(), is_forced: 0 }
    }
}

impl Clip {
    pub fn set_rect(&mut self, rect: Rect) {
        self.rect = rect;
        self.is_forced = 0;
        let sides = [
            (rect.lt(), Vec2::new(-1.0, 0.0)),
            (rect.lt(), Vec2::new(0.0, -1.0)),
            (rect.rb(), Vec2::new(1.0, 0.0)),
            (rect.rb(), Vec2::new(0.0, 1.0)),
        ];
        self.count = sides.len() as u32;
        for (plane, (point, normal)) in self.planes.iter_mut().zip(sides) {
            *plane = Plane2::from_point_normal(point, normal);
        }
    }

    /// Nothing is cut off any more.
    pub fn clear(&mut self) {
        (self.count, self.is_forced) = (0, 0);
    }

    /// Planes without room are left out.
    pub fn add_plane(&mut self, point: Vec2, normal: Vec2) {
        if let Some(plane) = self.planes.get_mut(self.count as usize) {
            *plane = Plane2::from_point_normal(point, normal);
            self.count += 1;
        }
        self.is_forced = 1;
    }

    /// Gives `left` what is left, which can be nothing.
    fn cut<R>(&self, shape: &[Corner], left: impl FnOnce(&[Corner]) -> R) -> R {
        if needs_clip(shape, &self.rect, self.is_forced != 0) {
            clip(shape, &self.planes[..self.count as usize], left)
        } else {
            left(shape)
        }
    }

    /// The most points that triangles can need after cutting.
    fn points(&self, corners: u32) -> u32 {
        3 * (corners + self.count).wrapping_sub(2)
    }
}

/// What is drawn on, and with: [`super::screen::draw_with`] makes it.
pub struct Canvas<'a> {
    /// How pixels follow from the numbers of the interface, 1 in the world.
    pub(super) scale: Vec2,
    /// Of the shader that is set.
    pub(super) texture_size: Vec2,
    /// The shape of the screen.
    pub(super) kx: f32,
    pub(super) points: Points,
    pub(super) screen: &'a Clip,
    pub(super) world: &'a Clip,
    /// Of a window that cuts off what is in it.
    pub(super) custom: Option<&'a Clip>,
}

impl Canvas<'_> {
    fn is_in_world(&self) -> bool {
        self.points == Points::InWorld
    }

    /// The most points that will come. Always comes first, and once.
    fn start(&self, points: u32) {
        // SAFETY: these three only for the thread that draws, as all of this
        unsafe { list::xr_rs_pictures_start(points, list::kind::TRIANGLES, self.points) }
    }

    fn fan(&self, corners: &[Corner], color: u32) {
        const _: () = assert!(size_of::<Corner>() == size_of::<list::Corner>());
        unsafe { list::xr_rs_pictures_fan(corners.as_ptr().cast(), corners.len() as u32, color) }
    }

    fn pixels(&self, rect: &Rect) -> Rect {
        Rect::from_corners(rect.lt().mul_v(self.scale), rect.rb().mul_v(self.scale))
    }

    /// `make` gives the quads, and returns how many points they need.
    fn quads(&self, color: u32, make: impl FnOnce(&mut Quads) -> u32, points: impl FnOnce(u32) -> u32) {
        thread_local!(static ROOM: RefCell<Vec<Quad>> = const { RefCell::new(Vec::new()) });
        let mut to = ROOM.take();
        to.clear();
        let needed = make(&mut Quads { to: &mut to, texture_size: self.texture_size, in_world: self.is_in_world() });
        self.start(points(needed));
        match self.custom {
            Some(clip) => {
                for quad in &to {
                    clip.cut(&quad.corners(), |left| self.fan(left, color));
                }
            }
            // SAFETY: as above, and it only reads the quads
            None => unsafe { list::xr_rs_pictures_quads(to.as_ptr().cast(), to.len() as u32, color) },
        }
        ROOM.set(to);
    }
}

// The bits of `Pic::flags`
const HAS_SIZE: u8 = 1 << 0;
const HAS_RECT: u8 = 1 << 1;
const HAS_PIVOT: u8 = 1 << 2;
const KEEPS_CORNER: u8 = 1 << 3;

/// `XrRsPic::ETextureFit`
pub const FILL: u32 = 0;
pub const COVER: u32 = 1;

/// One picture. `XrRsPic`. C++ reads and writes all of it.
#[repr(C)]
pub struct Pic {
    /// The part of the texture that is shown.
    pub texture: Rect,
    pub pivot: Vec2,
    pub offset: Vec2,
    pub flags: u8,
    pub pos: Vec2,
    pub size: Vec2,
    pub color: u32,
    pub fit: u32,
}

impl Default for Pic {
    fn default() -> Self {
        let (texture, zero) = (Rect::default(), Vec2::ZERO);
        Pic { texture, pivot: zero, offset: zero, flags: 0, pos: zero, size: zero, color: 0xffff_ffff, fit: FILL }
    }
}

impl Pic {
    fn has(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    pub fn show_part(&mut self, part: Rect) {
        self.texture = part;
        self.flags |= HAS_RECT;
    }

    /// Around which point it turns, how far it is moved then, and if its corner stays where it is. None: around its middle
    pub fn turn_around(&mut self, pivot: Option<(Vec2, Vec2, bool)>) {
        self.flags &= !(HAS_PIVOT | KEEPS_CORNER);
        if let Some((at, offset, keeps_corner)) = pivot {
            (self.pivot, self.offset) = (at, offset);
            self.flags |= HAS_PIVOT | if keeps_corner { KEEPS_CORNER } else { 0 };
        }
    }

    pub fn set_size(&mut self, size: Vec2) {
        self.size = size;
        self.flags |= HAS_SIZE;
    }

    /// Nothing is known of its new texture yet.
    pub fn forget_texture(&mut self) {
        self.flags &= !(HAS_SIZE | HAS_RECT);
    }

    /// `angle`: only if it is turned. One without a size gets that of its texture.
    pub fn draw(&mut self, angle: Option<f32>, on: &Canvas) {
        if !self.has(HAS_SIZE) {
            self.set_size(on.texture_size);
        }
        if !self.has(HAS_RECT) {
            self.texture = Rect::from_corners(Vec2::ZERO, on.texture_size);
            self.flags |= HAS_RECT;
        }
        let corners = Picture {
            pos: self.pos,
            size: self.size,
            texture_size: on.texture_size,
            scale: on.scale,
            texture: self.texture,
            is_cover: self.fit == COVER,
            in_world: on.is_in_world(),
            turned: angle.map(|angle| Turned { angle, pivot: self.has(HAS_PIVOT).then_some(self.pivot), offset: self.offset, kx: on.kx }),
        }
        .corners();

        let show = |left: &[Corner]| on.fan(left, self.color);
        if angle.is_some() {
            on.start(32);
            return on.custom.unwrap_or(on.screen).cut(&corners, show);
        }
        // The world is cut twice, so that eight corners can be left
        on.start(on.custom.map_or(8, |custom| custom.points(if on.is_in_world() { 8 } else { 4 })));
        match on.custom {
            Some(custom) if on.is_in_world() => on.world.cut(&corners, |left| {
                if !left.is_empty() {
                    custom.cut(left, show)
                }
            }),
            Some(custom) => custom.cut(&corners, show),
            None if on.is_in_world() => on.world.cut(&corners, show),
            None => on.screen.cut(&corners, show),
        }
    }
}

/// How a static shows its picture. `XrRsStaticLook`, a base of `CUIStatic`. C++ reads and writes all of it.
#[repr(C)]
pub struct StaticLook {
    pub mode: u32,
    pub is_shown: bool,
    pub is_turned: bool,
    pub keeps_turn: bool,
    pub angle: f32,
    pub offset: Vec2,
}

impl Default for StaticLook {
    fn default() -> Self {
        StaticLook { mode: Self::NATIVE, is_shown: true, is_turned: false, keeps_turn: false, angle: 0.0, offset: Vec2::ZERO }
    }
}

impl StaticLook {
    // `ETextureMode`
    pub const NATIVE: u32 = 0;
    pub const STRETCH: u32 = 1;
    /// Fills the control, and what is too much is cut off.
    pub const COVER: u32 = 2;

    /// `is_pushed`: only of buttons.
    pub fn place(&self, pic: &mut Pic, rect: Rect, is_pushed: Option<bool>) {
        let (pos, size) = Place {
            rect,
            offset: self.offset,
            texture_size: pic.texture.size(),
            is_native: if is_pushed.is_some() { self.mode != Self::STRETCH } else { self.mode == Self::NATIVE },
            is_turned: self.is_turned,
            keeps_corner: pic.has(KEEPS_CORNER),
            is_button: is_pushed.is_some(),
            is_pushed: is_pushed == Some(true),
        }
        .find();
        pic.pos = pos;
        pic.set_size(size);
    }
}

/// The list of textures. `XrRsPartCalls`
#[repr(C)]
pub struct PartCalls {
    /// Takes the shader of this texture, and tells which part of it to show.
    pub(super) load: unsafe extern "C-unwind" fn(with: *mut c_void, name: *const c_char, to: *mut Rect),
    pub(super) complain: unsafe extern "C-unwind" fn(name: *const c_char, border: *const [i32; 4], width: f32, height: f32),
}

/// Names of textures that have the same beginning.
struct Names<'a> {
    first: &'a [u8],
    name: Vec<u8>,
}

impl<'a> Names<'a> {
    fn new(first: &'a [u8]) -> Self {
        Names { first, name: Vec::with_capacity(first.len() + 8) }
    }

    fn with(&mut self, end: &str) -> *const c_char {
        self.name.clear();
        self.name.extend_from_slice(self.first);
        self.name.extend_from_slice(end.as_bytes());
        self.name.push(0);
        self.name.as_ptr().cast()
    }
}

fn same(all: &[(f32, f32)]) -> bool {
    all.iter().all(|&(a, b)| similar(a, b, EPS))
}

/// The look of a window with a frame. `XrRsFrameLook`, a base of `CUIFrameWindow`
#[repr(C)]
pub struct FrameLook {
    /// By [`part`].
    texture: [Rect; 9],
    pub color: u32,
    pub is_shown: bool,
}

impl Default for FrameLook {
    fn default() -> Self {
        FrameLook { texture: Default::default(), color: 0xffff_ffff, is_shown: false }
    }
}

impl FrameLook {
    /// Whether its parts fit each other.
    pub fn load(&mut self, name: &[u8], with: *mut c_void, calls: &PartCalls) -> bool {
        use part::*;
        self.is_shown = true;
        let mut names = Names::new(name);
        for (part, end) in [(BACK, "_back"), (L, "_l"), (R, "_r"), (T, "_t"), (B, "_b"), (LT, "_lt"), (RB, "_rb"), (RT, "_rt"), (LB, "_lb")] {
            // SAFETY: a function of the face
            unsafe { (calls.load)(with, names.with(end), &mut self.texture[part]) }
        }
        let size = |part: usize| self.texture[part].size();
        let heights = [(LT, T), (LT, RT), (L, R), (LB, B), (LB, RB)].map(|(a, b)| (size(a).y, size(b).y));
        let widths = [(LT, L), (LT, LB), (T, B), (RT, R), (RT, RB)].map(|(a, b)| (size(a).x, size(b).x));
        same(&heights) && same(&widths)
    }

    pub fn fit(&self, size: Vec2, scale: Vec2) -> Vec2 {
        if self.is_shown {
            Frame::fit(&self.texture, size, scale)
        } else {
            size
        }
    }

    /// As in the original, there is no more room for points where a window cuts it.
    pub fn draw(&self, rect: &Rect, on: &Canvas) {
        let frame = Frame { rect: on.pixels(rect), texture: &self.texture };
        on.quads(self.color, |quads| frame.draw(quads), |points| points);
    }
}

/// The look of a bar with two ends. `XrRsBarLook`, a base of `CUIFrameLineWnd`
#[repr(C)]
pub struct BarLook {
    /// First end, middle, second end.
    texture: [Rect; 3],
    border: [[i32; 4]; 3],
    pub color: u32,
    pub is_shown: bool,
    pub is_horizontal: bool,
    pub is_cap_scaled: bool,
    has_border: bool,
}

impl Default for BarLook {
    fn default() -> Self {
        BarLook {
            texture: Default::default(),
            border: Default::default(),
            color: 0xffff_ffff,
            is_shown: false,
            is_horizontal: true,
            is_cap_scaled: false,
            has_border: false,
        }
    }
}

impl BarLook {
    /// Whether its parts fit each other.
    pub fn load(&mut self, name: &[u8], with: *mut c_void, calls: &PartCalls) -> bool {
        self.is_shown = true;
        self.has_border = false;
        self.border = [[0; 4]; 3];
        let mut names = Names::new(name);
        for (part, end) in [(MIDDLE, "_back"), (FIRST, "_b"), (SECOND, "_e")] {
            let name = names.with(end);
            // SAFETY: a function of the face, and the name is a text
            let border = unsafe {
                (calls.load)(with, name, &mut self.texture[part]);
                textures::border(CStr::from_ptr(name))
            };
            let size = self.texture[part].size();
            if border == [0; 4] {
                continue;
            }
            if borders_fit(border, size) {
                self.border[part] = border;
                self.has_border = true;
            } else {
                // SAFETY: a function of the face
                unsafe { (calls.complain)(name, &border, size.x, size.y) }
            }
        }
        let across = self.texture.map(|part| if self.is_horizontal { part.size().y } else { part.size().x });
        same(&[(across[FIRST], across[SECOND]), (across[FIRST], across[MIDDLE])])
    }

    pub fn draw(&self, rect: &Rect, on: &Canvas) {
        let bar = FrameLine {
            rect: on.pixels(rect),
            ui_rect: *rect,
            texture: &self.texture,
            border: &self.border,
            is_horizontal: self.is_horizontal,
            is_cap_scaled: self.is_cap_scaled,
            has_border: self.has_border,
        };
        on.quads(self.color, |quads| bar.draw(quads), |points| on.custom.map_or(points, |custom| (points / 6).wrapping_mul(custom.points(4))));
    }
}

const _: () = assert!(size_of::<Clip>() == 168 && size_of::<Pic>() == 60 && size_of::<StaticLook>() == 20);
const _: () = assert!(size_of::<FrameLook>() == 152 && size_of::<BarLook>() == 104);

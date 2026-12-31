//! What the layout files say about each control: `UIXmlInit.cpp`.
//!
//! C++ parses the file, finds the element and makes the window. Here the attributes of the element
//! become numbers and switches, with the value for each that is missing. Texts that only pass through,
//! such as names of textures, stay C++.

use crate::math::color::argb;
use crate::math::scalar::{deg2rad, is_zero};
use crate::math::{Rect, Vec2, EPS_S, PI_MUL_2};
use crate::num;
use core::ffi::CStr;

/// `atof` for nearly every number in layout files: digits and at most one point, up to 15 digits. Both parts
/// of the division are then exact, so it rounds as `atof` does. None: something else, for [`num::atof`].
fn plain_number(text: &[u8]) -> Option<f64> {
    const TENS: [f64; 16] = [1.0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15];
    let (is_negative, digits) = match text {
        [b'-', rest @ ..] => (true, rest),
        _ => (false, text),
    };
    if digits.len() > 15 {
        return None;
    }
    let (mut number, mut point) = (0u64, None);
    for (i, &c) in digits.iter().enumerate() {
        match c {
            b'0'..=b'9' => number = number * 10 + u64::from(c - b'0'),
            b'.' if point.is_none() => point = Some(i),
            _ => return None,
        }
    }
    let decimals = point.map_or(0, |at| digits.len() - 1 - at);
    if digits.len() == usize::from(point.is_some()) {
        return None;
    }
    let value = number as f64 / TENS[decimals];
    Some(if is_negative { -value } else { value })
}

/// An element of a layout file, or none: then every attribute is missing.
pub trait Node {
    fn attribute(&self, name: &CStr) -> Option<&[u8]>;

    fn text(&self, name: &CStr) -> &[u8] {
        self.attribute(name).unwrap_or_default()
    }
    /// `ReadAttribInt`
    fn int(&self, name: &CStr, missing: i32) -> i32 {
        self.attribute(name).map_or(missing, num::atoi)
    }
    /// `ReadAttribFlt`
    fn float(&self, name: &CStr, missing: f32) -> f32 {
        self.attribute(name).map_or(missing, |t| plain_number(t).unwrap_or_else(|| num::atof(t)) as f32)
    }
    /// Any number but 0 switches it on.
    fn on(&self, name: &CStr) -> u32 {
        (self.int(name, 0) != 0) as u32
    }
    fn on_unless_told(&self, name: &CStr) -> u32 {
        (self.int(name, 1) != 0) as u32
    }
    /// Only 1 switches it on.
    fn one(&self, name: &CStr, missing: i32) -> u32 {
        (self.int(name, missing) == 1) as u32
    }
    fn point(&self, x: &CStr, y: &CStr) -> Vec2 {
        Vec2::new(self.float(x, 0.0), self.float(y, 0.0))
    }
}

/// Place and size of a window, as the file gives them.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub pos: Vec2,
    pub size: Vec2,
}

pub fn place(n: &impl Node) -> Place {
    Place { pos: n.point(c"x", c"y"), size: n.point(c"width", c"height") }
}

/// `GetFRect`
pub fn rect(n: &impl Node) -> Rect {
    let Place { pos: p, size: s } = place(n);
    Rect::new(p.x, p.y, p.x + s.x, p.y + s.y)
}

/// `InitAlignment`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Alignment {
    /// The place is the middle of the window.
    pub centered: u32,
    /// An older attribute that no longer moves anything.
    pub old: u32,
}

pub fn alignment(n: &impl Node) -> Alignment {
    Alignment {
        centered: n.text(c"alignment").contains(&b'c') as u32,
        old: n.text(c"align").iter().any(|c| b"rbc".contains(c)) as u32,
    }
}

/// The colour in `r`, `g`, `b` and `a`. `missing` is for the first three.
pub fn color(n: &impl Node, missing: i32) -> u32 {
    let part = |name, missing| n.int(name, missing) as u32;
    argb(part(c"a", 0xff), part(c"r", missing), part(c"g", missing), part(c"b", missing))
}

const LA_CYCLIC: u32 = 1;
const LA_ONLYALPHA: u32 = 2;
const LA_TEXTCOLOR: u32 = 4;
const LA_TEXTURECOLOR: u32 = 8;

/// `InitStatic`, `Init3dStatic` and `InitTextWnd`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Static {
    pub cover: u32,
    /// The picture can turn.
    pub heading: u32,
    /// It is turned by this angle for good.
    pub turned: u32,
    pub angle: f32,
    /// `LA_...`: what the colour animation changes.
    pub color_animation: u32,
    pub cyclic_motion: u32,
    pub complex_text: u32,
}

/// `only_text`: there is no picture that the colour animation could change.
pub fn static_control(n: &impl Node, only_text: bool) -> Static {
    let mut color_animation = (n.on_unless_told(c"la_cyclic") * LA_CYCLIC) | (n.on(c"la_alpha") * LA_ONLYALPHA);
    if only_text {
        color_animation |= LA_TEXTCOLOR;
    } else {
        color_animation |= (n.on_unless_told(c"la_text") * LA_TEXTCOLOR) | (n.on_unless_told(c"la_texture") * LA_TEXTURECOLOR);
    }
    let angle = n.float(c"heading_angle", 0.0);
    let turned = !is_zero(angle, EPS_S);
    Static {
        cover: n.on(c"cover"),
        heading: n.on(c"heading"),
        turned: turned as u32,
        angle: if turned { deg2rad(angle) } else { 0.0 },
        color_animation,
        cyclic_motion: n.on_unless_told(c"xform_anim_cyclic"),
        complex_text: n.on(c"complex_mode"),
    }
}

/// Which of these a text is, counted from 1. 0: none.
fn which(text: &[u8], of: &[&[u8]]) -> i32 {
    of.iter().position(|&t| t == text).map_or(0, |i| i as i32 + 1)
}

/// `InitText`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Text {
    /// 0: not told, 1: in the middle, 2: right, 3: left.
    pub align: i32,
    /// 0: not told, 1: in the middle, 2: bottom, 3: top.
    pub vert_align: i32,
    pub complex: u32,
    pub offset: Vec2,
}

pub fn text(n: &impl Node) -> Text {
    Text {
        align: which(n.text(c"align"), &[b"c", b"r", b"l"]),
        vert_align: which(n.text(c"vert_align"), &[b"c", b"b", b"t"]),
        complex: n.on(c"complex_mode"),
        offset: n.point(c"x", c"y"),
    }
}

/// The font of `InitFont`, counted from 1 in the order below. 0: not told, -1: no such font.
pub fn font(n: &impl Node) -> i32 {
    const FONTS: [&[u8]; 11] = [
        b"graffiti19",
        b"graffiti22",
        b"graffiti32",
        b"graffiti50",
        b"arial_14",
        b"medium",
        b"small",
        b"letterica16",
        b"letterica18",
        b"letterica25",
        b"di",
    ];
    match n.attribute(c"font") {
        None => 0,
        Some(name) => match which(name, &FONTS) {
            0 => -1,
            i => i,
        },
    }
}

/// Which of these a text is in any case, counted from 1. 0: none.
fn which_any_case(text: &[u8], of: &[&[u8]]) -> i32 {
    of.iter().position(|t| t.eq_ignore_ascii_case(text)).map_or(0, |i| i as i32 + 1)
}

/// `ESystemDepends`: what a change of an option needs. 0: no such thing.
pub fn option_depends(depend: &[u8]) -> i32 {
    which_any_case(depend, &[b"vid", b"snd", b"restart", b"runtime"])
}

/// `Init3tButton`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Button {
    pub frame_mode: i32,
    pub vertical: u32,
}

pub fn button(n: &impl Node) -> Button {
    Button { frame_mode: n.int(c"frame_mode", 0), vertical: n.one(c"vertical", 0) }
}

/// `InitDragDropListEx`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cells {
    pub size: [i32; 2],
    pub space: [i32; 2],
    /// Columns and rows.
    pub count: [i32; 2],
    pub unlimited: u32,
    pub group_similar: u32,
    pub custom_placement: u32,
    pub vertical_placement: u32,
    pub always_show_scroll: u32,
    pub condition_bar: u32,
    pub virtual_cells: u32,
}

pub fn cells(n: &impl Node) -> Cells {
    let two = |x, y| [n.int(x, 0), n.int(y, 0)];
    Cells {
        size: two(c"cell_width", c"cell_height"),
        space: two(c"cell_sp_x", c"cell_sp_y"),
        count: two(c"cols_num", c"rows_num"),
        unlimited: n.on(c"unlimited"),
        group_similar: n.on(c"group_similar"),
        custom_placement: n.on_unless_told(c"custom_placement"),
        vertical_placement: n.on(c"vertical_placement"),
        always_show_scroll: n.on(c"always_show_scroll"),
        condition_bar: n.on(c"condition_progress_bar"),
        virtual_cells: n.on(c"virtual_cells"),
    }
}

/// `InitProgressBar`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProgressBar {
    /// `EOrientMode`
    pub mode: i32,
    pub no_delay: u32,
    pub min: f32,
    pub max: f32,
    pub pos: f32,
    pub inertia: f32,
}

pub fn progress_bar(n: &impl Node) -> ProgressBar {
    const HORIZONTAL: i32 = 0;
    const VERTICAL: i32 = 1;
    let mode = if n.one(c"horz", 0) != 0 {
        HORIZONTAL
    } else {
        match which_any_case(n.text(c"mode"), &[b"horz", b"vert", b"back", b"down"]) {
            0 => VERTICAL,
            i => i - 1,
        }
    };
    ProgressBar {
        mode,
        no_delay: n.one(c"snap_no_delay", 0),
        min: n.float(c"min", 0.0),
        max: n.float(c"max", 0.0),
        pos: n.float(c"pos", 0.0),
        inertia: n.float(c"inertion", 0.0),
    }
}

/// `InitProgressShape`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProgressShape {
    pub text: u32,
    pub sectors: i32,
    pub clockwise: u32,
    pub blend: u32,
    pub begin: f32,
    pub end: f32,
}

pub fn progress_shape(n: &impl Node) -> ProgressShape {
    ProgressShape {
        text: n.on(c"text"),
        sectors: n.int(c"sector_count", 8),
        clockwise: n.on(c"clockwise"),
        blend: n.one(c"blend", 1),
        begin: n.float(c"begin_angle", 0.0),
        end: n.float(c"end_angle", PI_MUL_2),
    }
}

/// The icons of `InitTabControl`: the place, the largest size, and which point of the icon lies on the
/// same point of the tab, from 0 (left or top) to 1.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Icons {
    pub place: Place,
    pub anchor: Vec2,
}

pub fn icons(n: &impl Node) -> Icons {
    let anchor = |text: &[u8], first: &[u8], last: &[u8]| {
        if text == first {
            0.0
        } else if text == last {
            1.0
        } else {
            0.5
        }
    };
    Icons {
        place: place(n),
        anchor: Vec2::new(anchor(n.text(c"align"), b"l", b"r"), anchor(n.text(c"vert_align"), b"t", b"b")),
    }
}

/// `InitCustomEdit`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit {
    /// One of the four below is told.
    pub limited: u32,
    pub most_letters: i32,
    pub only_numbers: u32,
    pub read_only: u32,
    pub file_name: u32,
    pub password: u32,
}

pub fn edit(n: &impl Node) -> Edit {
    let most = n.int(c"max_symb_count", 0);
    let [only_numbers, read_only, file_name] = [c"num_only", c"read_only", c"file_name_mode"].map(|name| n.one(name, 0));
    Edit {
        limited: (most > 0 || (only_numbers | read_only | file_name) != 0) as u32,
        most_letters: if most > 0 { most } else { 32 },
        only_numbers,
        read_only,
        file_name,
        password: n.on(c"password"),
    }
}

/// `InitAnimatedStatic`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Animated {
    pub offset: Vec2,
    pub frame: Vec2,
    pub frames: i32,
    pub duration: i32,
    pub columns: i32,
    pub cyclic: u32,
    pub play: u32,
}

pub fn animated(n: &impl Node) -> Animated {
    Animated {
        offset: n.point(c"x_offset", c"y_offset"),
        frame: n.point(c"frame_width", c"frame_height"),
        frames: n.int(c"frames", 0),
        duration: n.int(c"duration", 0),
        columns: n.int(c"columns", 0),
        cyclic: n.on(c"cyclic"),
        play: n.on(c"autoplay"),
    }
}

/// `InitTexture`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Texture {
    pub rect: Rect,
    /// Only this part of the picture is shown.
    pub is_part: u32,
    pub stretch: u32,
}

pub fn texture(control: &impl Node, texture: &impl Node) -> Texture {
    let r = rect(texture);
    Texture { rect: r, is_part: (r.x2 - r.x1 != 0.0 && r.y2 - r.y1 != 0.0) as u32, stretch: control.on(c"stretch") }
}

/// `InitScrollView`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollView {
    /// Space at the right, the left, the top and the bottom.
    pub indents: [f32; 4],
    pub between: f32,
    pub inverse: u32,
    pub flip: u32,
    pub always_show_scroll: u32,
    pub can_select: u32,
}

pub fn scroll_view(n: &impl Node) -> ScrollView {
    ScrollView {
        indents: [c"right_ident", c"left_ident", c"top_indent", c"bottom_indent"].map(|name| n.float(name, 0.0)),
        between: n.float(c"vert_interval", 0.0),
        inverse: n.one(c"inverse_dir", 0),
        flip: n.one(c"flip_vert", 0),
        always_show_scroll: n.one(c"always_show_scroll", 1),
        can_select: n.one(c"can_select", 0),
    }
}

/// `InitListBox`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListBox {
    pub item_height: f32,
    pub complex: i32,
    pub wrap: i32,
}

/// `menu` is the element that tells how the lines of every list look.
pub fn list_box(n: &impl Node, menu: &impl Node) -> ListBox {
    ListBox { item_height: n.float(c"item_height", 20.0), complex: menu.int(c"complex_mode", 0), wrap: menu.int(c"line_wrap", 1) }
}

/// `InitTrackBar`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackBar {
    pub is_float: u32,
    pub invert: u32,
    pub step: f32,
}

pub fn track_bar(n: &impl Node) -> TrackBar {
    TrackBar { is_float: n.on(c"is_integer") ^ 1, invert: n.on(c"invert"), step: n.float(c"step", 0.1) }
}

/// `InitComboBox`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComboBox {
    pub list_length: i32,
    pub always_show_scroll: u32,
}

pub fn combo_box(n: &impl Node) -> ComboBox {
    ComboBox { list_length: n.int(c"list_length", 4), always_show_scroll: n.one(c"always_show_scroll", 1) }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Of(&'static [(&'static CStr, &'static str)]);
    impl Node for Of {
        fn attribute(&self, name: &CStr) -> Option<&[u8]> {
            self.0.iter().find(|a| a.0 == name).map(|a| a.1.as_bytes())
        }
    }

    #[test]
    fn plain_numbers() {
        for i in 0..200_000u64 {
            let n = i.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            let digits = format!("{:014}", n % 10u64.pow(1 + (n >> 60) as u32 % 14));
            let digits = &digits[(n >> 50) as usize % 13..];
            let at = (n >> 40) as usize % (digits.len() + 1);
            let text = format!("{}{}.{}", if n & 1 == 0 { "" } else { "-" }, &digits[..at], &digits[at..]);
            assert_eq!(plain_number(text.as_bytes()).map(f64::to_bits), Some(num::atof(text.as_bytes()).to_bits()), "{text}");
        }
        for text in ["", "-", ".", "-.", "1.2.3", " 1", "1e2", "+1", "1px", "1234567890123456"] {
            assert_eq!(plain_number(text.as_bytes()), None, "{text}");
        }
        for text in ["0", "-0", "7", "1024", "-3", "5.", ".5", "123456789012345"] {
            assert_eq!(plain_number(text.as_bytes()).map(f64::to_bits), Some(num::atof(text.as_bytes()).to_bits()), "{text}");
        }
    }

    #[test]
    fn places() {
        let n = Of(&[(c"x", "10"), (c"y", " -2.5px"), (c"width", "1e2"), (c"align", "lt"), (c"alignment", "c")]);
        assert_eq!(rect(&n), Rect::new(10.0, -2.5, 110.0, -2.5));
        assert_eq!(alignment(&n), Alignment { centered: 1, old: 0 });
        assert_eq!(texture(&n, &n).is_part, 0);
    }

    #[test]
    fn colors() {
        assert_eq!(color(&Of(&[]), 0), 0xff00_0000);
        assert_eq!(color(&Of(&[(c"r", "16"), (c"a", "256")]), 0xff), 0x0010_ffff);
        assert_eq!(color(&Of(&[]), -1), 0xffff_ffff);
    }

    #[test]
    fn what_is_missing() {
        let s = static_control(&Of(&[]), false);
        assert_eq!((s.color_animation, s.turned, s.cyclic_motion), (13, 0, 1));
        assert_eq!(static_control(&Of(&[(c"la_cyclic", "0")]), true).color_animation, LA_TEXTCOLOR);
        assert_eq!(edit(&Of(&[])).limited, 0);
        assert_eq!((edit(&Of(&[(c"num_only", "1")])).limited, edit(&Of(&[(c"num_only", "1")])).most_letters), (1, 32));
        assert_eq!((progress_shape(&Of(&[])).sectors, scroll_view(&Of(&[])).always_show_scroll), (8, 1));
        assert_eq!(icons(&Of(&[(c"align", "r")])).anchor, Vec2::new(1.0, 0.5));
    }

    #[test]
    fn names() {
        assert_eq!((font(&Of(&[])), font(&Of(&[(c"font", "di")])), font(&Of(&[(c"font", "Di")]))), (0, 11, -1));
        assert_eq!((option_depends(b"SND"), option_depends(b"")), (2, 0));
        let mode = |t| progress_bar(&Of(t)).mode;
        assert_eq!([mode(&[]), mode(&[(c"mode", "Back")]), mode(&[(c"mode", "back"), (c"horz", "1")])], [1, 2, 0]);
        assert_eq!(text(&Of(&[(c"align", "l"), (c"vert_align", "b")])).align, 3);
    }
}

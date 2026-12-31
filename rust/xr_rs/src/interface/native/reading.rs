//! What an element of a layout file says to a window: [`super::super::layout`] goes through it and calls these.

use super::super::drawing::StaticLook;
use super::super::layout::{self, Calls, Kind as LayoutKind, State};
use super::super::page::Look;
use super::super::settings;
use super::super::xml::{self, Node as _};
use super::super::{list_box, scroll};
use super::*;
use crate::math::color::Color;
use core::ptr::null;

pub unsafe fn file(file: File) -> layout::File {
    layout::File::new((*file).root(), (*file).name().as_ptr())
}

unsafe fn read_as(file: File, path: Name, index: i32, kind: LayoutKind, w: Face) {
    let element = page::node(file, path, index);
    let first = if index != 0 { page::node(file, path, 0) } else { element };
    let file = self::file(file);
    // A track bar has its place from the first one.
    if (if kind == LayoutKind::TrackBar { first } else { element }).is_null() {
        file.missing(path);
    }
    layout::xr_rs_layout_control(&file, element, first, kind, w);
}
/// Reads an element with this path. Whoever gives no `kind` has a window that is read as what it is.
pub unsafe fn read(file: File, path: Name, index: i32, kind: Kind, w: Face) {
    let as_what = match kind {
        Kind::Window | Kind::Fading | Kind::Dragged | Kind::Dialog => LayoutKind::Window,
        Kind::Static | Kind::Sleep | Kind::MessageBox => LayoutKind::Static,
        Kind::Model => LayoutKind::Static3d,
        Kind::Text => LayoutKind::Text,
        Kind::Frame | Kind::PopUp => LayoutKind::FrameWindow,
        Kind::Line | Kind::Row | Kind::MessageRow => LayoutKind::FrameLine,
        Kind::List | Kind::FixedList => LayoutKind::ScrollView,
        Kind::ListBox => LayoutKind::ListBox,
        Kind::Button | Kind::PlainButton | Kind::Tab | Kind::Radio | Kind::Arrow => LayoutKind::Button,
        Kind::Edit | Kind::TextField => LayoutKind::EditBox,
        Kind::Bar => LayoutKind::ProgressBar,
        Kind::Scale => LayoutKind::ProgressShape,
        Kind::Check => LayoutKind::Check,
        Kind::Combo => LayoutKind::ComboBox,
        Kind::TrackBar => LayoutKind::TrackBar,
        Kind::Spin | Kind::SpinWhole | Kind::SpinFloat | Kind::SpinNames => LayoutKind::Spin,
        Kind::Animated => LayoutKind::Animated,
        Kind::Tabs => LayoutKind::Tabs,
        Kind::Bars => return read_bars(file, path, w),
        Kind::Hint => return read_hint(file, path, w),
        Kind::ScrollBar | Kind::FixedBar => return,
    };
    read_as(file, path, index, as_what, w);
    if kind == Kind::Tabs {
        // Whoever reads on counts on it.
        page::root_at(file, null());
    }
}
/// The root of the file, whatever is made its root for a while
unsafe fn top_of(file: File) -> *const Node {
    (*file).top()
}
pub unsafe fn read_extras(file: File, path: Name, index: i32, w: Face) {
    let element = page::node(file, path, index);
    let element = if element.is_null() { top_of(file) } else { element };
    layout::xr_rs_layout_extras(&self::file(file), element, w);
}

/// `CUIDoubleProgressBar::InitFromXml`
unsafe fn read_bars(file: File, path: Name, w: Face) {
    let all = bars(w).all;
    for one in all {
        read(file, path, 0, Kind::Bar, one);
    }
    let color = |name: &[u8], missing: u32| {
        let path = CString::new([CStr::from_ptr(path).to_bytes(), name].concat()).expect("no zero inside");
        layout::xr_rs_layout_element_color(page::node(file, path.as_ptr(), 0), missing as i32)
    };
    bars(w).colors = [color(b":color_less", 0xffff_0000), color(b":color_more", 0xff00_ff00)];
    for (one, has_background) in all.into_iter().zip([true, false]) {
        (bar(one).gauge.low, bar(one).gauge.high) = (0.0, 100.0);
        fit_bar(one);
        bar(one).gauge.has_background = has_background;
    }
}
/// `UIHint::init_from_xml`
unsafe fn read_hint(file: File, path: Name, w: Face) {
    read(file, path, 0, Kind::Window, w);
    let inside = page::node(file, path, 0);
    let before = page::root_at(file, inside);
    let new = |kind: Kind, name: &CStr| {
        let one = super::make(kind);
        super::attach(w, one);
        one.set_owned(true);
        read(file, name.as_ptr(), 0, kind, one);
        one
    };
    (hint(w).frame, hint(w).text) = (new(Kind::Frame, c"background"), new(Kind::Text, c"text"));
    let background = layout::Element(page::node(file, c"background".as_ptr(), 0));
    hint(w).border = background.float(c"border", 0.0);
    page::root_at(file, before);
    hint(w).is_seen = false;
}

/// `InitButton`
pub unsafe fn init_button(w: Face, at: Vec2, size: Vec2) {
    let own = held_button(w);
    button::xr_rs_button_init(own, &at, &size);
    if kind(w) != Kind::Radio {
        return;
    }
    button::xr_rs_button_picture(own, c"ui_radio".as_ptr());
    let circle = || button_picture(w).pic.size;
    let round = circle();
    words::of(w).block.offset.x = round.x;
    button::xr_rs_button_init(own, &at, &Vec2::new(size.x, round.y - 5.0));
    let height = circle().y;
    let block = &mut words::of(w).block;
    (block.pos, block.size) = (at, Vec2::new(size.x, height));
}
/// What an enabled button shows
unsafe fn button_picture<'a>(w: Face) -> &'a mut Picture {
    super::picture(button::xr_rs_button_picture_in(held_button(w), Look::Enabled))
}
/// `InitCheckButton`
pub unsafe fn init_check(w: Face, at: Vec2, size: Vec2, texture: Name) {
    let own = held_button(w);
    button::xr_rs_button_init(own, &at, &size);
    button::xr_rs_button_picture(own, texture);
    let mark = &button_picture(w).pic;
    let (width, height) = (mark.texture.size().x, mark.size.y);
    let block = &mut words::of(w).block;
    block.offset.x += width;
    (block.pos, block.size) = (at, Vec2::new(size.x, height));
}

/// `CUITextWnd` and all with a picture have one. The reader only passes it on.
unsafe fn words<'a>(lines: *mut c_void) -> &'a mut Words {
    words::of(Face::at(lines))
}

fn look(state: State) -> Look {
    match state {
        State::Enabled => Look::Enabled,
        State::Disabled => Look::Disabled,
        State::Touched => Look::Touched,
        State::Highlighted => Look::Highlighted,
    }
}

pub static CALLS: Calls = Calls {
    stop,
    make,
    attach,
    font,
    window,
    name,
    lines,
    text,
    texture,
    state_color,
    option,
    picture,
    text_only,
    check,
    spin,
    button,
    button_made,
    button_texture,
    button_texture_on,
    button_rest,
    bar: bar_read,
    bar_part,
    bar_part_made,
    bar_colors,
    shape,
    line: line_read,
    line_made,
    edit_made,
    edit,
    animated,
    list,
    list_text,
    list_box,
    track_bar,
    track_bar_made,
    combo,
    combo_made,
    combo_scroll,
    combo_list,
    tab_icons,
    tab,
    tab_arrow,
};

unsafe fn align(w: Face, centered: bool) {
    if centered {
        w.set_centered();
    }
}

macro_rules! told {
    ($($name:ident($($arg:ident: $t:ty),*) $(-> $r:ty)? $body:block)*) => {
        $(unsafe extern "C-unwind" fn $name($($arg: $t),*) $(-> $r)? $body)*
    };
}

told! {
    stop(why: Name, what: Name, file: Name) { crate::configs::stop(&[page::said(why).to_bytes(), b"\n", page::said(what).to_bytes(), b"\n", page::said(file).to_bytes()].concat()) }
    make(kind: LayoutKind) -> Face {
        super::make(match kind {
            LayoutKind::Static => Kind::Static,
            LayoutKind::FrameLine => Kind::Line,
            LayoutKind::FrameWindow => Kind::Frame,
            LayoutKind::Text => Kind::Text,
            LayoutKind::TabButton => Kind::Tab,
            LayoutKind::RadioButton => Kind::Radio,
            LayoutKind::Arrow => Kind::Arrow,
            _ => unreachable!("a layout file makes no such window"),
        })
    }
    attach(parent: Face, w: Face) {
        w.set_owned(true);
        super::attach(parent, w);
    }
    font(number: i32) -> Font { screen::font_number(number) }

    window(w: Face, centered: bool, place: &xml::Place) {
        align(w, centered);
        w.set_pos(place.pos);
        resize(w, place.size);
    }
    name(w: Face, name: Name) { (*body(w)).name = said_name(name) }

    lines(_kind: LayoutKind, w: Face) -> *mut c_void { w.as_ptr() }
    text(lines: *mut c_void, v: &xml::Text, color: u32, number: i32, text: Name) {
        let words = words(lines);
        words.block.paint(color);
        let font = font(number);
        assert!(!font.is_null(), "a layout file names no font for a text, or none that there is");
        words.set_font(font);
        const RIGHT: u32 = 1;
        const BOTTOM: u32 = 2;
        if v.align != 0 {
            words.block.align = [words::CENTER, RIGHT, words::LEFT][v.align as usize - 1];
        }
        if v.vert_align != 0 {
            words.block.align_vertically = [words::MIDDLE, BOTTOM, 0][v.vert_align as usize - 1];
        }
        words.block.be_complex(v.complex != 0);
        words.block.offset = v.offset;
        if !text.is_null() {
            words.set(page::translated(page::said(text)));
        }
    }
    texture(kind: LayoutKind, w: Face, texture: Name, shader: Name, v: &xml::Texture, color: u32) {
        if !texture.is_null() {
            picture::load(w, texture, (!shader.is_null()).then_some(shader));
        }
        if kind == LayoutKind::FrameWindow {
            frame(w).look.color = color;
            return;
        }
        picture::choose_mode(w, StaticLook::STRETCH, v.stretch != 0);
        let it = super::picture(w);
        it.pic.color = color;
        if v.is_part != 0 {
            it.pic.show_part(v.rect);
        }
    }
    state_color(kind: LayoutKind, w: Face, state: State, color: u32) {
        let is_on = state == State::Enabled;
        match kind {
            LayoutKind::Spin => spin::xr_rs_spin_color(held(w), color, is_on),
            LayoutKind::ComboBox => combo_box::xr_rs_combo_color(held(w), color, is_on),
            LayoutKind::EditBox => words::of(w).block.paint(color),
            _ => button::xr_rs_button_set_color(held_button(w), look(state), color),
        }
    }
    option(_kind: LayoutKind, w: Face, entry: Name, group: Name, depend: Name, depends: i32) {
        let own = held(w);
        settings::xr_rs_setting_connect(own, entry, group);
        if depend.is_null() {
            return;
        }
        let works = match depends {
            1 => settings::Works::WithNewPicture,
            2 => settings::Works::WithNewSound,
            3 => settings::Works::WithNewGame,
            4 => settings::Works::Live,
            _ => {
                say(&[b"! unknown param [", CStr::from_ptr(depend).to_bytes(), b"] in optionsItem [", CStr::from_ptr(entry).to_bytes(), b"]"]);
                settings::Works::AtOnce
            }
        };
        settings::xr_rs_setting_works(own, works);
    }

    picture(kind: LayoutKind, w: Face, v: &xml::Static, offset: &Vec2, color_motion: Name, motion: Name, hint: Name) {
        picture::set_offset(w, *offset);
        if kind != LayoutKind::Static3d {
            picture::choose_mode(w, StaticLook::COVER, v.cover != 0);
        }
        let look = &mut super::picture(w).look;
        look.is_turned = v.heading != 0;
        if v.turned != 0 {
            (look.is_turned, look.keeps_turn, look.angle) = (true, true, v.angle);
        }
        set_light(w, color_motion, v.color_animation & 0xff, 0.0);
        set_swing(w, motion, v.cyclic_motion != 0);
        if v.complex_text != 0 {
            words::of(w).block.be_complex(true);
        }
        super::picture(w).hint = super::super::page::said(hint).to_owned();
    }
    text_only(w: Face, v: &xml::Static, color_motion: Name) {
        set_light(w, color_motion, v.color_animation & 0xff, 0.0);
        if v.complex_text != 0 {
            words::of(w).block.be_complex(true);
        }
        assert!(w.children().is_empty(), "a text has other windows in it");
    }
    check(w: Face, texture: Name) { init_check(w, w.pos(), w.size(), texture) }
    spin(w: Face) { spin::xr_rs_spin_init(held(w), &w.pos(), w.size().x) }

    button(w: Face, v: &xml::Button) { button::xr_rs_button_set_back(held_button(w), button::Back::numbered(v.frame_mode), v.vertical != 0) }
    button_made(w: Face) { init_button(w, w.pos(), w.size()) }
    button_texture(w: Face, state: i32, texture: Name) {
        const LOOKS: [Look; 4] = [Look::Enabled, Look::Disabled, Look::Touched, Look::Highlighted];
        match usize::try_from(state) {
            Ok(state) => button::xr_rs_button_picture_for(held_button(w), LOOKS[state], texture),
            Err(_) => picture::load(w, texture, None),
        }
    }
    button_texture_on(w: Face) { super::picture(w).look.is_shown = true }
    button_rest(w: Face, offset: &Vec2, sounds: &[Name; 2], keys: &[Name; 2], hint: Name) {
        picture::set_offset(w, *offset);
        for (i, &file) in sounds.iter().enumerate() {
            if !file.is_null() {
                (*body(w)).sounds[i] = Some(Sound::new(page::said(file)));
            }
        }
        for (i, &key) in keys.iter().enumerate() {
            if !key.is_null() {
                button::xr_rs_button_set_key(held_button(w), i as u32, crate::key_bindings::number_of(page::said(key)));
            }
        }
        if !hint.is_null() {
            button::xr_rs_button_set_hint(held_button(w), page::translated(page::said(hint)).as_ptr());
        }
    }

    bar_read(w: Face, centered: bool, place: &xml::Place, v: &xml::ProgressBar) {
        align(w, centered);
        bar(w).gauge.grows = v.mode as u32;
        w.set_pos(place.pos);
        resize(w, place.size);
        fit_bar(w);
        if v.no_delay != 0 {
            bar(w).gauge.snaps = true;
        }
        (bar(w).gauge.low, bar(w).gauge.high) = (v.min, v.max);
        fit_bar(w);
        set_bar(w, v.pos, false);
        bar(w).gauge.inertia = v.inertia;
    }
    bar_part(w: Face, is_background: bool) -> Face { if is_background { bar(w).back } else { bar(w).filling } }
    bar_part_made(w: Face, is_background: bool) {
        if is_background {
            bar(w).gauge.has_background = true;
        }
        resize(bar_part(w, is_background), w.size());
    }
    bar_colors(w: Face, least: u32, middle: u32, most: u32) {
        let gauge = &mut bar(w).gauge;
        gauge.is_colored = true;
        gauge.colors = [least, middle, most].map(Color::from_u32);
    }
    shape(w: Face, v: &xml::ProgressShape) {
        let Part::Scale { scale, has_text } = part(w) else { return };
        *has_text |= v.text != 0;
        scale.sectors = v.sectors as u32;
        (scale.is_clockwise, scale.is_soft, scale.from, scale.to) = (v.clockwise != 0, v.blend != 0, v.begin, v.end);
    }

    line_read(w: Face, centered: bool, color: u32) {
        align(w, centered);
        line(w).look.color = color;
    }
    line_made(w: Face, texture: Name, place: &xml::Place, is_level: bool) { init_line(w, texture, place.pos, place.size, is_level) }

    edit_made(w: Face) { edit_box::xr_rs_edit_place(held(w), &w.pos(), &w.size()) }
    edit(w: Face, v: &xml::Edit) {
        use crate::line_edit::Mode;
        if v.limited != 0 {
            let mode = if v.read_only != 0 {
                Mode::ReadOnly
            } else if v.only_numbers != 0 {
                Mode::Numbers
            } else if v.file_name != 0 {
                Mode::FileName
            } else {
                Mode::Text
            };
            edit_box::xr_rs_edit_start(held(w), v.most_letters as u32, mode);
        }
        if v.password != 0 {
            words::of(w).block.hide_letters();
        }
    }
    animated(w: Face, v: &xml::Animated) {
        if let Some(part) = film(w).start(v, clock().real) {
            super::picture(w).pic.show_part(part);
        }
    }

    list(w: Face, v: &xml::ScrollView, bar: Name) { scroll::xr_rs_list_set(held(w), w, v, bar) }
    list_text(w: Face, text: Face) {
        words::of(text).block.be_complex(true);
        let width = scroll::xr_rs_list_item_width(held(w), w);
        here::stretch(text, false, width);
        words::grow(text);
        scroll::xr_rs_list_add(held(w), text, true);
    }
    list_box(w: Face, color: u32, font: Font, v: &xml::ListBox) { list_box::xr_rs_rows_set(held(w), color, font, v) }
    track_bar(w: Face, is_float: bool) { track_bar::xr_rs_track_bar_init(held(w), &w.pos(), &w.size(), is_float) }
    track_bar_made(w: Face, v: &xml::TrackBar) {
        track_bar::xr_rs_track_bar_invert(held(w), v.invert != 0);
        track_bar::xr_rs_track_bar_set_step(held(w), v.step);
    }
    combo(w: Face, length: i32) { combo_box::xr_rs_combo_set_seen(held(w), length) }
    combo_made(w: Face) { combo_box::xr_rs_combo_init(held(w), &w.pos(), w.size().x) }
    combo_scroll(w: Face, always: bool) { scroll::xr_rs_list_set_has_bar(held(combo_box::xr_rs_combo_list(held(w))), always) }
    combo_list(w: Face, font: Font, color: u32) {
        let list = held(combo_box::xr_rs_combo_list(held(w)));
        list_box::set_letters(list, font, color);
    }

    tab_icons(w: Face, v: &xml::Icons) { tab_row::xr_rs_tabs_icons(held(w), &v.place.pos, &v.place.size, &v.anchor) }
    tab(w: Face, button: Face, id: Name, icon: Name, file: Name) {
        tab_button::xr_rs_tab_set_id(held(button), id);
        tab_row::xr_rs_tabs_take(held(w), button);
        if !icon.is_null() && !tab_row::xr_rs_tabs_set_icon(held(w), id, icon) {
            let [file, id, icon] = [file, id, icon].map(|t| super::super::page::said(t).to_bytes());
            say(&[b"! [", file, b"] tab [", id, b"]: <icon> art [", icon, b"] not found"]);
        }
    }
    // A place other than 0 stays where the skin has put it. Without a text there is none, the picture is the arrow itself.
    tab_arrow(w: Face, side: i32, arrow: Face, element: Name, file: Name) {
        let size = arrow.size();
        let has_face = super::picture(arrow).look.is_shown || !words::of(arrow).text().is_empty();
        if size.x > 0.0 && size.y > 0.0 && has_face {
            tab_row::xr_rs_tabs_take_arrow(held(w), side as u32, arrow);
        } else {
            let [file, element] = [file, element].map(|t| super::super::page::said(t).to_bytes());
            say(&[b"! [", file, b"] <", element, b"> needs a positive width/height and a texture or text, ignored"]);
            top::delete(arrow);
        }
    }
}

/// `InitFrameLineWnd`. The texture may be null, then the line keeps what it has.
pub unsafe fn init_line(w: Face, texture: Name, at: Vec2, size: Vec2, is_level: bool) {
    w.set_pos(at);
    w.set_size(size);
    line(w).look.is_horizontal = is_level;
    if !texture.is_null() {
        picture::load(w, texture, None);
    }
}

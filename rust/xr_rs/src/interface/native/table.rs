//! What [`super::super::page`], [`super::super::tab_button`] and the reader of layout files call: here they get the windows of the game,
//! in a test others.

use super::super::drawing::StaticLook;
use super::super::layout;
use super::super::page::{self, Calls, File, Look, Message};
use super::super::{list_box, scroll};
use super::*;
use crate::handles::TWO_D;
use core::ptr::null;
use std::sync::OnceLock;

/// Before there is a window
pub fn connect() {
    static NATIVE: OnceLock<Calls> = OnceLock::new();
    page::xr_rs_page_calls(NATIVE.get_or_init(|| calls()));
    static TABS: tab_button::Calls = tab_button::Calls {
        make,
        held,
        held_button,
        draw_picture: tab_picture,
        draw_text: tab_text,
        text_as,
        has_art,
        part,
        msg,
    };
    tab_button::xr_rs_tab_calls(&TABS);
    layout::xr_rs_layout_calls(&reading::CALLS);
}


fn calls() -> Calls {
    Calls {
        read,
        read_extras,
        font: read_font,
        color: read_color,
        make,
        make_own,
        base_show,
        base_draw,
        base_update,
        base_mouse,
        base_double_click,
        base_focus,
        base_hear,
        base_scroll,
        base_key,
        base_press,
        base_enable,
        base_stretch,
        base_reset,
        held: held_of,
        held_row,
        make_row,
        drop: top::delete,
        set_owner,
        attach,
        detach,
        detach_all,
        capture,
        capture_keys,
        show,
        enable,
        place,
        resize,
        center,
        stretch,
        find_static,
        draw: top::draw,
        update: top::update,
        reset_children,
        show_children,
        target,
        set_target,
        send,
        tell,
        name,
        lock,
        unlock,
        choose,
        is_chosen,
        choose_in_list,
        words_in,
        text,
        text_color,
        text_offset,
        text_font,
        font_in,
        color_in,
        text_in_middle,
        text_wraps,
        text_is_secret,
        text_starts,
        text_is_complex,
        grow_to_text,
        fit_width,
        text_blink,
        blink_again,
        picture,
        picture_from,
        picture_part,
        picture_size,
        show_picture,
        has_picture,
        picture_offset,
        stretch_picture,
        cover_with_picture,
        turn,
        lay,
        tint,
        blink,
        frame_picture,
        frame_tint,
        frame_keeps_ends,
        frame_lies,
        frame_draw,
        bar,
        bars,
        bar_without,
        list_clear,
        list_add,
        list_remove,
        list_to_begin,
        list_to_end,
        list_inner_height,
        list_child_width,
        list_at,
        list_to,
        list_step,
        list_nudge,
        list_changed,
        list_inside,
        scroll_init,
        scroll_range,
        scroll_at,
        scroll_step,
        next_to_type,
        type_here,
        button_color,
        press,
        is_pressed,
        is_released,
        button_init,
        button_picture,
        button_look,
        button_sound,
        button_hint,
    }
}

/// Functions with the calling convention of the tables. They only pass on.
macro_rules! passed_on {
    ($($name:ident($($arg:ident: $t:ty),*) $(-> $r:ty)? $body:block)*) => {
        $(unsafe extern "C-unwind" fn $name($($arg: $t),*) $(-> $r)? $body)*
    };
}

passed_on! {
    // ---- layout files ----
    read(file: File, path: Name, index: i32, kind: Kind, w: Face) { reading::read(file, path, index, kind, w) }
    read_extras(file: File, path: Name, w: Face) { reading::read_extras(file, path, 0, w) }
    read_font(file: File, path: Name, color: &mut u32) -> Font { layout::xr_rs_layout_font(&reading::file(file), page::node(file, path, 0), color) }
    read_color(file: File, path: Name, missing: u32) -> u32 { layout::xr_rs_layout_element_color(page::node(file, path, 0), missing as i32) }

    // ---- windows ----
    make(kind: Kind) -> Face { super::make(kind) }
    make_own(kind: Kind, held: *mut Held) -> Face {
        let w = make_with(kind, held, 0.0);
        if kind == Kind::Dialog {
            dialog(w).works_in_pause = true;
        }
        w
    }
    make_row(height: f32) -> Face { make_with(Kind::Row, null_mut(), height) }
    base_show(kind: Kind, w: Face, shown: bool) { base::show(kind, w, shown) }
    base_draw(kind: Kind, w: Face) { base::draw(kind, w) }
    base_update(kind: Kind, w: Face) {
        if kind == Kind::PlainButton { button::xr_rs_button_update_plain(super::held_button(w), w) } else { base::update(kind, w) }
    }
    base_mouse(kind: Kind, w: Face, x: f32, y: f32, action: i32) -> bool { base::mouse(kind, w, Vec2::new(x, y), action) }
    base_double_click(kind: Kind, w: Face) -> bool { base::double_click(kind, w) }
    base_focus(kind: Kind, w: Face, received: bool) { base::focus(kind, w, received) }
    base_hear(kind: Kind, w: Face, from: Face, what: i32, data: *mut c_void) { base::hear(kind, w, from, what, data) }
    base_scroll(kind: Kind, w: Face, wheel: i32) { base::scroll(kind, w, wheel) }
    base_key(kind: Kind, w: Face, key: i32, action: i32) -> bool {
        if action == STILL_HELD { base::held_key(kind, w, key) } else { base::key(kind, w, key, action) }
    }
    base_press(kind: Kind, w: Face, button: i32) -> bool { base::press(kind, w, button) }
    base_enable(kind: Kind, w: Face, on: bool) { base::enable(kind, w, on) }
    base_stretch(kind: Kind, w: Face, is_height: bool, length: f32) { base::stretch(kind, w, is_height, length) }
    base_reset(kind: Kind, w: Face) { base::reset(kind, w) }
    held_of(_kind: Kind, w: Face) -> *const Held { super::held(w) }
    held_row(w: Face) -> *const Held { if is(kind(w), Kind::Row) { super::held(w) } else { null() } }
    set_owner(w: Face, by_parent: bool) { w.set_owned(by_parent) }
    attach(parent: Face, w: Face) { super::attach(parent, w) }
    detach(parent: Face, w: Face) { super::detach(parent, w) }
    detach_all(w: Face) { super::detach_all(w) }
    capture(parent: Face, w: Face, on: bool) {
        if on {
            if !w.is_none() { parent.take_mouse(w, &TREE) }
        } else {
            w.give_mouse_back(&TREE)
        }
    }
    capture_keys(parent: Face, w: Face, on: bool) { parent.set_keyboard(w, on, &TREE) }
    show(w: Face, shown: bool) { top::show(w, shown) }
    enable(w: Face, on: bool) { top::enable(w, on) }
    place(w: Face, at: &Vec2) { w.set_pos(*at) }
    resize(w: Face, size: &Vec2) { super::resize(w, *size) }
    center(w: Face) { w.set_centered() }
    stretch(w: Face, is_height: bool, length: f32) { here::stretch(w, is_height, length) }
    find_static(w: Face, name: Name) -> Face { find(w, said_name(name).as_deref()).filter(|&w| is(kind(w), Kind::Static)).unwrap_or(Face::NONE) }
    reset_children(w: Face) { super::reset_children(w) }
    show_children(w: Face, shown: bool) { each_child(w, |child| top::show(child, shown)) }
    target(w: Face) -> Face { w.target() }
    set_target(w: Face, target: Face) { w.set_target(target) }
    send(to: Face, from: Face, what: Message) {
        // The `MESSAGE_BOX_..._CLICKED` of `EUIMessages`
        const NUMBERS: [i32; 7] = [39, 40, 43, 44, 45, 41, 42];
        top::message(to, from, NUMBERS[what as usize], null_mut())
    }
    tell(to: Face, from: Face, what: i32, data: *mut c_void) { top::message(to, from, i32::from(what as i16), data) }
    name(w: Face, name: Name) { (*body(w)).name = said_name(name) }
    lock(w: Face) { super::turn(w).stays() }
    unlock(w: Face) { (*body(w)).turns.end() }
    choose(w: Face, chosen: bool) { (*body(w)).is_chosen = chosen }
    is_chosen(w: Face) -> bool { (*body(w)).is_chosen }
    choose_in_list(list: Face, w: Face) { scroll::xr_rs_list_choose(super::held(list), w) }

    // ---- texts ----
    words_in(kind: Kind, w: Face) -> Name { if is_drawn(kind) { words::of(w).text().as_ptr() } else { words_of(w) } }
    text(kind: Kind, w: Face, text: Name, is_name: bool) {
        let text = if is_name { page::translated(page::said(text)).as_ptr() } else { text };
        if is_drawn(kind) { words::set(w, page::said(text)) } else { say_in(w, text) }
    }
    text_color(_kind: Kind, w: Face, color: u32) { words::of(w).block.paint(color) }
    text_offset(_kind: Kind, w: Face, by: &Vec2) { words::of(w).block.offset = *by }
    text_font(_kind: Kind, w: Face, font: Font) { words::of(w).set_font(font) }
    font_in(_kind: Kind, w: Face) -> Font { words::of(w).font() }
    color_in(_kind: Kind, w: Face) -> u32 { words::of(w).block.color }
    text_in_middle(_kind: Kind, w: Face) { words::of(w).block.align_vertically = words::MIDDLE }
    text_wraps(_kind: Kind, w: Face, on: bool) { words::of(w).block.wrap(on) }
    text_is_secret(_kind: Kind, w: Face) -> bool { words::of(w).block.is_secret() }
    text_starts(_kind: Kind, w: Face, at: &mut Vec2) {
        let words = words::of(w);
        let (offset, indent) = (words.block.offset, words.starts());
        *at = Vec2::new(at.x + offset.x + indent.x, at.y + offset.y + indent.y);
    }
    text_is_complex(_kind: Kind, w: Face, on: bool) { words::of(w).block.be_complex(on) }
    grow_to_text(_kind: Kind, w: Face) { words::grow(w) }
    fit_width(_kind: Kind, w: Face) { words::fit_width(w) }
    text_blink(w: Face, animation: Name) {
        set_light(w, animation, if animation.is_null() { 0 } else { lights::CYCLIC | lights::ONLY_ALPHA | lights::OF_TEXT }, 0.0)
    }
    blink_again(kind: Kind, w: Face) {
        let w = if kind == Kind::Bar { super::bar(w).filling } else { w };
        lights::xr_rs_light_restart(&mut (*body(w)).light, clock().real)
    }

    // ---- pictures ----
    picture(w: Face, name: Name) { picture::load(w, name, None) }
    picture_from(w: Face, texture: Name) { super::picture(w).shader = picture::icons(texture) }
    picture_part(w: Face, part: &Rect) { picture::show_part(w, *part) }
    picture_size(w: Face, size: &Vec2) { super::picture(w).pic.set_size(*size) }
    show_picture(w: Face, shown: bool) { super::picture(w).look.is_shown = shown }
    has_picture(w: Face) -> bool { super::picture(w).look.is_shown }
    picture_offset(w: Face, by: &Vec2) { picture::set_offset(w, *by) }
    stretch_picture(w: Face, on: bool) { picture::choose_mode(w, StaticLook::STRETCH, on) }
    cover_with_picture(w: Face) { picture::choose_mode(w, StaticLook::COVER, true) }
    turn(w: Face, angle: f32) { super::picture(w).look.angle = angle }
    lay(w: Face, on: bool, angle: f32) {
        let height = w.size().y;
        let it = super::picture(w);
        it.look.is_turned = on;
        if on {
            it.look.angle = angle;
        }
        it.pic.turn_around(on.then_some((Vec2::ZERO, Vec2::new(0.0, height), true)));
    }
    tint(w: Face, color: u32) { super::picture(w).pic.color = color }
    blink(w: Face, animation: Name) { set_light(w, animation, lights::CYCLIC | lights::ONLY_ALPHA | lights::OF_PICTURE, 0.0) }

    // ---- frames, lines and bars ----
    frame_picture(_kind: Kind, w: Face, name: Name) { picture::load(w, name, None) }
    frame_tint(_kind: Kind, w: Face, color: u32) {
        match super::part(w) {
            Part::Line(it) => it.look.color = color,
            _ => super::frame(w).look.color = color,
        }
    }
    frame_keeps_ends(w: Face) { line(w).look.is_cap_scaled = true }
    frame_lies(w: Face, on: bool) { line(w).look.is_horizontal = on }
    frame_draw(w: Face) { line(w).draw(w) }
    bar(w: Face, value: f32) { set_bar(w, value, false) }
    bars(w: Face, now: f32, other: f32) { set_bars(w, now, other) }
    bar_without(w: Face, background: bool, gradient: bool) {
        let gauge = &mut super::bar(w).gauge;
        gauge.has_background &= !background;
        gauge.is_gradient &= !gradient;
    }

    // ---- lists ----
    list_clear(w: Face) { scroll::xr_rs_list_clear(super::held(w), w) }
    list_add(w: Face, child: Face) { scroll::xr_rs_list_add(super::held(w), child, false) }
    list_remove(w: Face, child: Face) { scroll::xr_rs_list_remove(super::held(w), child) }
    list_to_begin(w: Face) { scroll::xr_rs_list_to_end(super::held(w), w, false) }
    list_to_end(w: Face) { scroll::xr_rs_list_to_end(super::held(w), w, true) }
    list_inner_height(w: Face) -> f32 {
        let mut size = Vec2::ZERO;
        scroll::xr_rs_list_inner_size(super::held(w), w, &mut size);
        size.y
    }
    list_child_width(w: Face) -> f32 { scroll::xr_rs_list_item_width(super::held(w), w) }
    list_at(w: Face) -> i32 {
        let mut now = [0; 3];
        scroll::xr_rs_list_scrolled(super::held(w), &mut now);
        now[2]
    }
    list_to(w: Face, at: i32) { scroll::xr_rs_list_scroll_to(super::held(w), w, at) }
    list_step(w: Face, forwards: bool) { scroll::xr_rs_list_step(super::held(w), forwards, false) }
    list_nudge(w: Face, forwards: bool) { scroll::xr_rs_list_step(super::held(w), forwards, true) }
    list_changed(w: Face) { scroll::xr_rs_list_changed(super::held(w)) }
    list_inside(w: Face) -> Face { scroll::xr_rs_list_inside(super::held(w)) }
    scroll_init(w: Face, at: &Vec2, length: f32) { scroll::xr_rs_bar_init(super::held(w), at, length, false, c"default".as_ptr()) }
    scroll_range(w: Face, shown: bool, most: i32, step: i32) {
        top::show(w, shown);
        top::enable(w, shown);
        let bar = super::held(w);
        scroll::xr_rs_bar_set_range(bar, 0, most);
        scroll::xr_rs_bar_set_pos(bar, 0);
        scroll::xr_rs_bar_set_step(bar, step);
        scroll::xr_rs_bar_set_page(bar, 1);
    }
    scroll_at(w: Face) -> i32 {
        let mut now = [0; 4];
        scroll::xr_rs_bar_numbers(super::held(w), &mut now);
        now[POS]
    }
    scroll_step(w: Face, forwards: bool) { scroll::xr_rs_bar_scroll(super::held(w), forwards) }

    // ---- to type in, and buttons ----
    next_to_type(w: Face, next: Face) { edit_box::xr_rs_edit_set_next(super::held(w), next) }
    type_here(w: Face, on: bool) { edit_box::xr_rs_edit_type_here(super::held(w), on) }
    button_color(w: Face, color: u32) { button::xr_rs_button_set_color(super::held_button(w), Look::Enabled, color) }
    press(w: Face, down: bool) { button::xr_rs_button_set_press(super::held_button(w), if down { button::Press::Down } else { button::Press::Not }) }
    is_pressed(w: Face) -> bool { button::xr_rs_button_press(super::held_button(w)) == button::Press::Down }
    is_released(w: Face) -> bool { button::xr_rs_button_press(super::held_button(w)) == button::Press::Not }
    button_init(w: Face, at: &Vec2, size: &Vec2) { reading::init_button(w, *at, *size) }
    button_picture(w: Face, name: Name) { picture::load(w, name, None) }
    button_look(w: Face, look: Look) { button::xr_rs_button_show_look(super::held_button(w), look) }
    button_sound(w: Face, for_click: bool) {
        if let Some(sound) = (*body(w)).sounds[for_click as usize].as_ref().filter(|sound| sound.exists()) {
            sound.play_by(null_mut(), TWO_D);
        }
    }
    button_hint(w: Face, name: Name) { button::xr_rs_button_set_hint(super::held_button(w), name) }

    // ---- tabs ----
    held(tab: Face) -> *const Held { super::held(tab) }
    held_button(tab: Face) -> *const Held { super::held_button(tab) }
    tab_picture(tab: Face, ends: *const [Vec2; 4]) {
        match ends.as_ref() {
            Some(ends) => picture::draw_between(tab, ends),
            None => picture::draw_texture(tab),
        }
    }
    tab_text(tab: Face) { words::draw_text(tab) }
    text_as(tab: Face, other: Face) {
        let (to, from) = (words::of(tab), words::of(other));
        to.set_font(from.font());
        (to.block.align, to.block.align_vertically, to.block.offset) = (from.block.align, from.block.align_vertically, from.block.offset);
    }
    has_art(name: *const c_char) -> bool {
        let file = super::super::textures::xr_rs_texture_find(name, &mut Rect::default());
        !super::super::page::said(file).is_empty()
    }
    part(picture: Face, to: &mut Rect) { *to = super::picture(picture).pic.texture }
    msg(text: *const c_char) { say(&[page::said(text).to_bytes()]) }
}

/// Where a scroll bar is, in what [`scroll::xr_rs_bar_numbers`] tells
const POS: usize = 2;

/// Who asks for one of these means the text that it draws. A box to type in only draws what fits in it.
fn is_drawn(kind: Kind) -> bool {
    matches!(kind, Kind::Static | Kind::Text)
}
/// The text of a window, or what is typed in it, or null
pub unsafe fn words_of(w: Face) -> Name {
    let kind = kind(w);
    if is(kind, Kind::TextField) {
        edit_box::xr_rs_edit_text(super::held(w))
    } else if kind == Kind::Hint {
        words::of(hint(w).text).text().as_ptr()
    } else if kind == Kind::MessageBox {
        message_box::xr_rs_message_box_text(&**message(w))
    } else if is(kind, Kind::Row) {
        words_of(list_box::xr_rs_row_text(super::held(w)))
    } else {
        words::of(w).text().as_ptr()
    }
}
/// `text`: may be null
pub unsafe fn say_in(w: Face, text: Name) {
    let kind = kind(w);
    if is(kind, Kind::TextField) {
        edit_box::xr_rs_edit_set_text(super::held(w), text);
    } else if kind == Kind::Hint {
        set_hint(w, text);
    } else {
        words::set(w, page::said(text));
    }
}

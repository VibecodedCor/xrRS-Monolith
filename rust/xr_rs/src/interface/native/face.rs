//! What C++ calls. The declarations are in `src/xrGame/xr_rs_windows.h`, keep them in step.

use super::super::drawing::{Pic, StaticLook};
use super::super::page::said;
use super::*;
pub use super::words::{CENTER, MIDDLE};
use crate::text_and_console::text_block::Text;

/// Functions for C++. They only pass on.
macro_rules! offered {
    ($($(#[$doc:meta])* $name:ident($($arg:ident: $t:ty),*) $(-> $r:ty)? $body:block)*) => {
        $($(#[$doc])* #[no_mangle] pub unsafe extern "C-unwind" fn $name($($arg: $t),*) $(-> $r)? $body)*
    };
}

offered! {
    // ---- how it lives ----
    xr_rs_window_delete(w: Face) { delete(w) }
    /// It is of this kind, or of one derived from it. False for none
    xr_rs_window_is(w: Face, of: Kind) -> bool { !w.is_none() && is(kind(w), of) }

    /// A new one. The file stays open for the next time.
    xr_rs_window_from(file: Name, path: Name) -> Face {
        let w = make(Kind::Window);
        reading::read(page::kept(page::said(file)).file(), path, 0, Kind::Window, w);
        w
    }

    // ---- what the class of C++ inherits ----
    xr_rs_window_draw(w: Face) { top::draw(w) }
    xr_rs_window_enable(w: Face, on: bool) { top::enable(w, on) }
    xr_rs_window_reset(w: Face) { top::reset(w) }
    xr_rs_window_update(w: Face) { top::update(w) }
    /// `action`: -1 if it is still held
    xr_rs_window_key(w: Face, key: i32, action: i32) -> bool { any_key(w, key, action) }

    // ---- the tree ----
    xr_rs_window_find(w: Face, name: Name) -> Face { find(w, said_name(name).as_deref()).unwrap_or(Face::NONE) }
    /// Null: it has no name
    xr_rs_window_name(w: Face) -> Name { (*body(w)).name.as_ref().map_or(core::ptr::null(), |n| n.as_ptr()) }
    xr_rs_window_set_name(w: Face, name: Name) { (*body(w)).name = said_name(name) }

    // ---- where it is ----
    xr_rs_window_clip(w: Face, on: bool) { set_clipped(w, on) }
    xr_rs_window_clip_to(w: Face, to: &Rect) { set_clip(w, to) }
    xr_rs_window_after_effects(w: Face, on: bool) { set_after_effects(w, on) }
    xr_rs_window_follow_mouse(w: Face, on: bool) { w.follow_mouse(on, &TREE) }
    /// Its turn after all other windows, see `on_top` of [`Game`]

    // ---- dialogs ----

    // ---- texts ----
    xr_rs_window_words(w: Face) -> *mut Words { words::of(w) }
    xr_rs_window_say(w: Face, text: Name) { table::say_in(w, text) }
    xr_rs_words_block(words: &mut Words) -> *mut Text { &mut words.block }
    xr_rs_words_say(words: &mut Words, text: Name, is_name: bool) { words.set(if is_name { page::translated(said(text)) } else { said(text) }) }
    xr_rs_words_said(words: &Words) -> Name { words.text().as_ptr() }
    xr_rs_words_set_font(words: &mut Words, font: Font) { words.set_font(font) }
    xr_rs_words_font(words: &Words) -> Font { words.font() }
    xr_rs_words_width(words: &Words, per_line: bool) -> f32 { words.width(per_line) }
    xr_rs_words_height(words: &mut Words, per_line: bool) -> f32 { words.all_height(per_line) }

    // ---- pictures ----
    /// Always as a picture does it, whatever is derived from that
    xr_rs_window_load_with(w: Face, texture: Name, shader: Name) { picture::load(w, texture, Some(shader)) }
    xr_rs_window_picture(w: Face) -> *mut Pic { &mut picture(w).pic }
    xr_rs_window_picture_look(w: Face) -> *mut StaticLook { &mut picture(w).look }
    xr_rs_window_picture_name(w: Face) -> Name { picture(w).name.as_ref().map_or(c"".as_ptr(), |n| n.as_ptr()) }
    xr_rs_window_light(w: Face) -> *mut Light { &mut (*body(w)).light }
    xr_rs_window_set_light(w: Face, animation: Name, flags: u32, delay: f32) { set_light(w, animation, flags, delay) }

    // ---- the others ----
    xr_rs_window_gauge(w: Face) -> *mut Gauge { &mut bar(w).gauge }
    /// The picture that fills a bar
    xr_rs_window_filling(w: Face) -> Face { bar(w).filling }
    xr_rs_window_hint_text(w: Face) -> Name { words::of(hint(w).text).text().as_ptr() }
}

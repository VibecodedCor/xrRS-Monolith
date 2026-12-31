//! What is known about a map for several players (`CUIMapInfo`): scripts make it and say which map it is.

#![allow(clippy::missing_safety_doc)]

use super::native;
use super::own::{Held, Own, What};
use super::page::{translated, Control, Font, Kind, Layout};
use super::scroll::{xr_rs_list_init, xr_rs_list_set_has_bar};
use super::shared::{OnceCell, Rc};
use super::window_tree::Face;
use crate::configs::Config;
use crate::file_system::game::files;
use crate::math::Vec2;
use core::ffi::{c_char, CStr};
use std::ffi::CString;

type Name = *const c_char;

/// The file about a map, or nothing if there is none
fn about(map: &CStr) -> Option<Config> {
    let name = [b"text\\map_desc\\", map.to_bytes(), b".ltx"].concat();
    let files = files();
    files.exists(Some(c"$game_config$"), &name).then(|| Config::of_file(&files.path_in(c"$game_config$", &name)))
}
/// The text of a line of the file, without the quotes around it
fn line(file: &Config, line: &CStr) -> Option<Vec<u8>> {
    let text = file.section(b"map_info")?.line(line.to_bytes())?.second.text();
    Some({
        let text = text.strip_suffix(b"\"").unwrap_or(text);
        text.strip_prefix(b"\"").unwrap_or(text).to_vec()
    })
}

struct MapInfo {
    list: OnceCell<Control>,
}

impl Own for MapInfo {
    fn what(&self) -> What {
        What::MapInfo
    }
}

impl MapInfo {
    fn list(&self) -> Control {
        *self.list.get().expect("made with the window")
    }

    unsafe fn add(&self, text: Control, words: &[u8]) {
        text.text(&CString::new(words).expect("no zero inside"));
        text.set_width(self.list().list_child_width());
        text.grow_to_text();
        self.list().list_add(text);
    }

    unsafe fn show(&self, map: Name, version: Name) {
        self.list().list_clear();
        if map.is_null() {
            return;
        }
        let map = CStr::from_ptr(map);
        let layout = Layout::open(c"ui_mapinfo.xml");
        let title = Control::alone(Kind::Text);
        title.read(&layout, c"map_name");
        let mut name = translated(map).to_bytes().to_vec();
        let Some(file) = about(map) else {
            self.add(title, &name);
            return;
        };
        if !version.is_null() {
            name = [&name, &b"["[..], CStr::from_ptr(version).to_bytes(), b"]"].concat();
        }
        self.add(title, &name);

        let (font, header) = layout.font(c"header");
        let [b, g, r, a] = layout.color(c"txt:text", 0).to_le_bytes();
        let add = |name: &CStr, value: &[u8]| {
            let color = format!("%c[{a},{r},{g},{b}]");
            let words = [translated(name).to_bytes(), b": ", color.as_bytes(), value, b"%c[default]\\n"].concat();
            self.add_words(font, header, &words);
        };
        let line = |name: &CStr, missing: &CStr| {
            let words = self::line(&file, name).unwrap_or_else(|| missing.to_bytes().to_vec());
            translated(&CString::new(words).expect("it was a text")).to_bytes().to_vec()
        };
        add(c"mp_players", &line(c"players", c"Unknown"));
        let modes = self::line(&file, c"modes").unwrap_or_default();
        let known = [c"st_deathmatch", c"st_team_deathmatch", c"st_artefacthunt"].into_iter().filter(|mode| {
            let mode = mode.to_bytes();
            modes.windows(mode.len()).any(|w| w == mode)
        });
        add(c"modes", &known.map(|mode| translated(mode).to_bytes()).collect::<Vec<_>>().join(&b", "[..]));
        add(c"mp_description", &line(c"short_desc", c""));
    }

    unsafe fn add_words(&self, font: Font, color: u32, words: &[u8]) {
        let text = Control::alone(Kind::Text);
        text.text_is_complex(true);
        text.text_color(color);
        text.text_font(font);
        self.add(text, words);
    }
}

pub unsafe fn make() -> Face {
    let own = Rc::new(MapInfo { list: OnceCell::new() });
    let w = native::make_with(Kind::Window, Held::new(Kind::Window, own.clone()), 0.0);
    _ = own.list.set(Control::new(Kind::List, Control::of(Kind::Window, w)));
    w
}
/// `InitMapInfo`
pub unsafe fn place(w: Face, at: Vec2, size: Vec2) {
    let window = Control::of(Kind::Window, w);
    window.place(at);
    window.resize(size);
    let list = window.own::<MapInfo>().list();
    list.resize(size);
    xr_rs_list_init(list.held(), list.face());
    xr_rs_list_set_has_bar(list.held(), false);
}
/// `InitMap`. `map`: its name, or null for none
pub unsafe fn show(w: Face, map: Name, version: Name) {
    Control::of(Kind::Window, w).own::<MapInfo>().show(map, version);
}

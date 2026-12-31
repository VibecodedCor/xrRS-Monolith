//! What Discord is told, and texts in UTF-8. Port of parts of `src/xrEngine/x_ray.cpp`. The loading screen is in
//! [`crate::loading_screen`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use core::ffi::{c_char, CStr};

// ---- what Discord is told ----

const TEXT: usize = 128;
pub type Text = [u8; TEXT];

/// `rpc_info`
#[repr(C)]
pub struct Info {
    pub(crate) main_menu: bool,
    pub(crate) load_screen: bool,
    pub(crate) in_game: bool,
    pub(crate) ex_update: bool,
    pub(crate) iron_man: bool,
    pub(crate) god_mode: bool,
    pub(crate) possessed_lives: i32,
    pub(crate) health: i32,
    pub(crate) lives_left: i32,
    pub(crate) level_icon: i32,
    pub(crate) task: Text,
    pub(crate) faction_name: Text,
    pub(crate) rank: Text,
    pub(crate) reputation: Text,
    pub(crate) level_name: Text,
    pub(crate) mode: Text,
    pub(crate) time: *const c_char,
    pub(crate) faction: *const c_char,
    pub(crate) level: *const c_char,
}

impl Info {
    /// `is_shown`: the loading screen
    pub fn loads(&mut self, is_shown: bool) {
        self.load_screen = is_shown;
        self.ex_update |= !is_shown;
    }
    /// What the player does. `title`: as the texts have it
    pub fn set_task(&mut self, title: &[u8]) {
        let title = to_utf8(title, self.task.len());
        let length = title.len().min(self.task.len() - 1);
        self.task[..length].copy_from_slice(&title.as_bytes()[..length]);
        self.task[length] = 0;
    }
    /// What it says has changed
    pub fn renew(&mut self) {
        self.ex_update = true;
    }
}

/// `rpc_strings`
#[repr(C)]
pub struct Strings {
    loading: Text,
    main_menu: Text,
    paused: Text,
    health: Text,
    lives_left: Text,
    dead: Text,
    lives_left_single: Text,
    lives_possessed: Text,
    lives_possessed_single: Text,
    god_mode: Text,
}

impl Strings {
    /// In the player's language
    pub fn translate<'a>(&mut self, translated: impl Fn(&'static CStr) -> &'a [u8]) {
        for (to, name) in [
            (&mut self.main_menu, c"st_main_menu"),
            (&mut self.paused, c"st_pause_menu"),
            (&mut self.loading, c"st_loading"),
            (&mut self.health, c"st_ui_health_sensor"),
            (&mut self.dead, c"st_player_dead"),
            (&mut self.lives_left, c"st_hardcore_lives_left"),
            (&mut self.lives_left_single, c"st_hardcore_lives_left_single"),
            (&mut self.lives_possessed, c"st_azazel_lives_possessed"),
            (&mut self.lives_possessed_single, c"st_azazel_lives_possessed_single"),
            (&mut self.god_mode, c"st_godmode"),
        ] {
            let text = to_utf8(translated(name), TEXT - 1);
            to.fill(0);
            to[..text.len()].copy_from_slice(text.as_bytes());
        }
    }
}

/// The texts to set
#[derive(Clone)]
pub struct Presence {
    /// Stays as it is from one time to the next, if nothing sets it
    pub state: Text,
    details: Text,
    large_image: Text,
    large_text: Text,
    small_image: Text,
    small_text: Text,
    /// Which of the last five there are
    set: [bool; 5],
}
impl Default for Presence {
    fn default() -> Self {
        let none = [0; TEXT];
        Presence { state: none, details: none, large_image: none, large_text: none, small_image: none, small_text: none, set: [false; 5] }
    }
}

fn text(t: &Text) -> &[u8] {
    &t[..t.iter().position(|&c| c == 0).unwrap_or(TEXT)]
}

/// `snprintf`
pub(crate) fn put(to: &mut Text, parts: &[&[u8]]) {
    let all = parts.concat();
    let n = all.len().min(TEXT - 1);
    to[..n].copy_from_slice(&all[..n]);
    to[n..].fill(0);
}

impl Presence {
    /// Details, the large picture and its text, the small one and its text
    pub fn wanted(&self) -> [Option<&Text>; 5] {
        let all = [&self.details, &self.large_image, &self.large_text, &self.small_image, &self.small_text];
        core::array::from_fn(|i| self.set[i].then_some(all[i]))
    }
    /// # Safety
    /// The texts of `info` are texts or null.
    pub unsafe fn fill(&mut self, info: &mut Info, strings: &Strings) {
        let (time, faction, level) = (bytes(info.time), bytes(info.faction), bytes(info.level));
        self.update(info, strings, time, faction, level);
    }

    fn details(&mut self, parts: &[&[u8]]) {
        put(&mut self.details, parts);
        self.set[0] = true;
    }
    fn large_image(&mut self, parts: &[&[u8]]) {
        put(&mut self.large_image, parts);
        self.set[1] = true;
    }
    fn large_text(&mut self, parts: &[&[u8]]) {
        put(&mut self.large_text, parts);
        self.set[2] = true;
    }
    fn small_image(&mut self, parts: &[&[u8]]) {
        put(&mut self.small_image, parts);
        self.set[3] = true;
    }
    fn small_text(&mut self, parts: &[&[u8]]) {
        put(&mut self.small_text, parts);
        self.set[4] = true;
    }
    fn no_level(&mut self) {
        self.large_image(&[b"gamelogo"]);
        self.large_text(&[]);
        self.small_image(&[]);
        self.small_text(&[]);
    }

    /// `updateDiscordPresence`. `time`, `faction` and `level` are the texts of `i`, if it has them.
    fn update(&mut self, i: &mut Info, s: &Strings, time: Option<&[u8]>, faction: Option<&[u8]>, level: Option<&[u8]>) {
        const BAR: &[u8] = b" | ";
        self.set = [false; 5];
        if i.main_menu {
            self.no_level();
            put(&mut self.state, &[text(if i.in_game { &s.paused } else { &s.main_menu })]);
            if !i.in_game {
                self.details(&[]);
            }
        } else if i.load_screen {
            self.no_level();
            put(&mut self.state, &[text(&s.loading)]);
            self.details(&[]);
            i.ex_update = true;
        } else if i.in_game {
            match time {
                Some(time) => self.large_text(&[text(&i.level_name), BAR, time]),
                None => self.large_text(&[text(&i.level_name)]),
            }
            if let Some(faction) = faction {
                self.small_image(&[faction]);
                self.small_text(&[text(&i.rank), BAR, text(&i.reputation)]);
            }
            match text(&i.task) {
                b"" => self.details(&[text(&i.mode)]),
                task => self.details(&[text(&i.mode), BAR, task]),
            }
            self.life(i, s);
            if let Some(level) = level.filter(|_| i.level_icon != 0) {
                let name = [level, b"_", i.level_icon.to_string().as_bytes()].concat();
                self.large_image(&[&name[..name.len().min(31)]]);
            }
        }
    }

    /// The state: health, and the lives of an iron man or of Azazel
    fn life(&mut self, i: &Info, s: &Strings) {
        if i.god_mode {
            return put(&mut self.state, &[text(&s.god_mode)]);
        }
        let alive = i.health != 0;
        let health = i.health.to_string();
        let start = if alive { [text(&s.health), b": ", health.as_bytes()].concat() } else { text(&s.dead).to_vec() };
        let (lives, many, one) = if i.iron_man && i.lives_left != 0 {
            (if alive { i.lives_left } else { i.lives_left.wrapping_sub(1) }, &s.lives_left, &s.lives_left_single)
        } else if i.possessed_lives != 0 {
            (i.possessed_lives, &s.lives_possessed, &s.lives_possessed_single)
        } else {
            return put(&mut self.state, &[&start]);
        };
        let word = if lives == 0 || lives > 1 { many } else { one };
        put(&mut self.state, &[&start, b" | ", lives.to_string().as_bytes(), b" ", text(word)]);
    }
}

// ---- C interface, see src/xrEngine/x_ray.h ----

unsafe fn bytes<'a>(s: *const c_char) -> Option<&'a [u8]> {
    (!s.is_null()).then(|| unsafe { CStr::from_ptr(s) }.to_bytes())
}

/// The letters of Windows-1251 from 0x80 on, up to those of the alphabet, which follow each other
const SIGNS: &str = "ЂЃ‚ѓ„…†‡€‰Љ‹ЊЌЋЏђ‘’“”•–—\u{98}™љ›њќћџ\u{a0}ЎўЈ¤Ґ¦§Ё©Є«¬\u{ad}®Ї°±Ііґµ¶·ё№є»јЅѕї";

/// `xr_ToUTF8`: from Windows-1251, as many letters as fit into `room` bytes
pub fn to_utf8(text: &[u8], room: usize) -> String {
    let mut to = String::new();
    for &b in text {
        let letter = match b {
            0..0x80 => b as char,
            0x80..0xc0 => SIGNS.chars().nth(b as usize - 0x80).unwrap_or('?'),
            _ => char::from_u32(0x410 + b as u32 - 0xc0).unwrap_or('?'),
        };
        if to.len() + letter.len_utf8() > room {
            break;
        }
        to.push(letter);
    }
    to
}

const _: () = assert!(size_of::<Info>() == 816 && core::mem::offset_of!(Info, time) == 792 && size_of::<Strings>() == 1280);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_of_windows_1251() {
        assert_eq!(SIGNS.chars().count(), 0x40);
        assert_eq!(to_utf8(b"\xcf\xf0\xe8\xe2\xe5\xf2, \xb8\xa8\x97\xff 1", 99), "Привет, ёЁ—я 1");
        assert_eq!(to_utf8(b"a\xcf\xf0", 4), "aП");
    }

    #[test]
    fn layouts() {
        assert_eq!((size_of::<Info>(), size_of::<Strings>(), size_of::<Presence>()), (816, 1280, 773));
        assert_eq!(core::mem::offset_of!(Info, time), 792);
    }
}

//! Fonts as the engine uses them (`CGameFont`): the letters with their picture, a pen that knows where and how the next text is
//! written, and the texts of a frame until they are drawn. The class in `src/xrEngine/GameFont.h` formats the texts, because they
//! come with the arguments of `printf`, and hands them over here.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::font_file::{letters, pictures, Missing};
use super::settings::say;
use super::ui_text::Font;
use crate::configs::{self, Config};
use crate::file_system::game;
use crate::graphics::fill::{Align, FontStyle, Line};
use crate::graphics::painter::{self, ShaderRef};
use crate::graphics::picture_list;
use crate::math::Vec2;
use crate::weather_config::Section;
use core::ffi::CStr;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::ffi::CString;

/// `XrRsPen`. C++ changes it directly.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Pen {
    /// Where the next text goes, in pixels
    pub at: Vec2,
    pub height: f32,
    /// Between letters and between lines, as part of their size
    pub interval: Vec2,
    pub color: u32,
    pub align: Align,
}
const _: () = assert!(size_of::<Pen>() == 28);

/// A text that waits to be drawn
struct Waiting {
    /// In [`GameFont::written`]
    from: usize,
    to: usize,
    x: f32,
    y: f32,
    height: f32,
    color: u32,
    align: Align,
}

/// `CGameFont`
#[repr(C)]
pub struct GameFont {
    pub pen: Pen,
    /// Darker at the bottom
    shaded: bool,
    letters: Vec<[f32; 3]>,
    wide: bool,
    /// Of the letters in the picture
    height: f32,
    shader: Option<ShaderRef>,
    /// The size of the picture. Nothing before it is drawn with for the first time
    picture: Option<[f32; 2]>,
    waiting: Vec<Waiting>,
    written: Vec<u8>,
}

/// How much larger letters are drawn than their font says, in each direction: they go through effects then, on a smaller layer.
/// Only the thread that draws changes it.
static SCALE: [AtomicU32; 2] = [const { AtomicU32::new(1.0f32.to_bits()) }; 2];
pub fn set_scale(to: Vec2) {
    SCALE[0].store(to.x.to_bits(), Relaxed);
    SCALE[1].store(to.y.to_bits(), Relaxed);
}
fn scale() -> Vec2 {
    let [x, y] = &SCALE;
    Vec2::new(f32::from_bits(x.load(Relaxed)), f32::from_bits(y.load(Relaxed)))
}

/// The picture for the language of the player. Fonts for numbers and for the console are the same in all of them.
fn of_language(picture: &[u8], settings: &Config) -> Vec<u8> {
    let has = |part: &[u8]| picture.windows(part.len()).any(|w| w == part);
    let lines = settings.lines();
    let language = Section::new(&lines, c"string_table").ask_text(c"font_prefix", true).unwrap_or_default().to_bytes();
    let for_all = has(b"ui_font_hud_01") || has(b"ui_font_hud_02") || has(b"ui_font_console_02");
    [picture, if for_all { b"" } else { language }].concat()
}
/// The file that says where the letters are, next to the picture
fn letters_file(picture: &[u8]) -> Vec<u8> {
    let end = picture.iter().rposition(|&c| c == b'.').unwrap_or(picture.len());
    [&picture[..end], b".ini"].concat()
}
const TEXTURES: &CStr = c"$game_textures$";

/// `GetFontTextureName`: the picture of a font in the settings that fits the height of the screen best and has a file with letters
pub fn picture_for<'a>(settings: &'a Config, section: &CStr, height: u32) -> &'a CStr {
    let lines = settings.lines();
    let needed = |line: &CStr| {
        let text = Section::new(&lines, section).ask_text(line, true).unwrap_or_default();
        // SAFETY: the text belongs to the settings, which are the caller's.
        unsafe { CStr::from_ptr(text.as_ptr()) }
    };
    let height = height.max(1);
    let name = section.to_string_lossy();
    let all = settings.section(section.to_bytes()).map_or(&[][..], |s| s.lines());
    // SAFETY: names of lines are texts that stay.
    let names = all.iter().filter(|l| !l.first.c_text().is_null()).map(|l| unsafe { CStr::from_ptr(l.first.c_text()) });
    for p in pictures(names, height) {
        let picture = needed(p.name);
        let (line, shown) = (p.name.to_string_lossy(), picture.to_string_lossy());
        if game::files().exists(Some(TEXTURES), &letters_file(&of_language(picture.to_bytes(), settings))) {
            let more = 100.0 * (p.made_for as f32 / height as f32 - 1.0);
            say(format!("* [font] h={height} [{name}] {line} = {shown} (authored {}, {more:+.1}%)", p.made_for));
            return picture;
        }
        say(format!("~[font] h={height} [{name}] {line} -> {shown} has no atlas, skipped"));
    }
    say(format!("~[font] h={height} [{name}] no usable rung, forcing texture"));
    needed(c"texture")
}

impl GameFont {
    pub fn new(shaded: bool) -> Self {
        GameFont {
            pen: Pen { at: Vec2::new(0.0, 0.0), height: 0.0, interval: Vec2::new(1.0, 1.0), color: 0, align: Align::Left },
            shaded,
            letters: Vec::new(),
            wide: false,
            height: 0.0,
            shader: None,
            picture: None,
            waiting: Vec::new(),
            written: Vec::new(),
        }
    }
    /// `Initialize`. Texts that wait stay.
    pub fn open(&mut self, settings: &Config, shader: &CStr, picture: &CStr) {
        let picture = of_language(picture.to_bytes(), settings);
        let file = letters_file(&picture);
        let path = game::files().path_in(TEXTURES, &file);
        if !game::files().exists(Some(TEXTURES), &file) {
            configs::stop(&[b"There is no file with the letters of a font: ", &path[..]].concat());
        }
        let config = Config::of_file(&path);
        let found = letters(config.sections()).unwrap_or_else(|Missing { section, line }| {
            let line = CString::new(line).unwrap_or_default();
            Section::new(&config.lines(), section).ask_text(&line, true); // stops
            Default::default()
        });
        self.letters = found.places;
        self.wide = found.wide;
        self.height = found.height;
        self.pen.height = self.height;
        self.pen.interval = Vec2::new(1.0, 1.0);
        self.pen.align = Align::Left;
        self.picture = None;
        self.shader = ShaderRef::make(shader, &CString::new(picture).unwrap_or_default());
    }
    /// `CGameFont(section, flags)`. `of_screen`: the size in the settings is a part of the height of the screen.
    pub fn of_section(settings: &Config, section: &CStr, of_screen: bool, shaded: bool) -> Self {
        let mut font = Self::new(shaded);
        font.open_section(settings, section, of_screen);
        font
    }
    /// `_InitializeFont`
    pub fn open_section(&mut self, settings: &Config, section: &CStr, of_screen: bool) {
        // SAFETY: the size stays where it is.
        let height = unsafe { (*crate::engine_device::data()).size[1] };
        let lines = settings.lines();
        let read = Section::new(&lines, section);
        // SAFETY: both texts are of the settings.
        let shader = read.ask_text(c"shader", true).unwrap_or_default().to_owned();
        self.open(settings, &shader, picture_for(settings, section, height));
        if let Some(size) = read.float_if(c"size") {
            self.pen.height = if of_screen { size * height as f32 } else { size };
        }
        if let Some(interval) = read.vec2_if(c"interval") {
            self.pen.interval = interval;
        }
    }
    /// The next lines are written from here on. As parts of the screen, -1 to 1 from its left to its right and from its top to its bottom
    pub fn go_to(&mut self, x: f32, y: f32) {
        // SAFETY: as above
        let [w, h] = unsafe { (*crate::engine_device::data()).size };
        self.pen.at = Vec2::new(((x + 1.0) * w as f32 * 0.5).floor(), ((y + 1.0) * h as f32 * 0.5).floor());
    }
    pub fn line_height(&self) -> f32 {
        self.pen.height * self.pen.interval.y
    }
    pub fn font(&self) -> Font<'_> {
        Font {
            letters: &self.letters,
            space: if self.wide { (self.height / 2.0).ceil() } else { 0.0 },
            scale: if self.height > 0.0 { self.pen.height / self.height } else { 1.0 },
            interval: self.pen.interval.x,
            wide: self.wide,
        }
    }
    /// `OutSkip`
    pub fn skip(&mut self, lines: f32) {
        self.pen.at.y += lines * (self.pen.height * self.pen.interval.y);
    }
    /// A text with the pen, at another place. An empty one is nothing.
    pub fn write_at(&mut self, text: &[u8], at: Vec2) {
        if text.is_empty() {
            return;
        }
        let from = self.written.len();
        self.written.extend_from_slice(text);
        let Pen { height, color, align, .. } = self.pen;
        self.waiting.push(Waiting { from, to: self.written.len(), x: at.x, y: at.y, height, color, align });
    }
    /// `OutNext`: and goes on to the next line
    pub fn write(&mut self, text: &[u8]) {
        self.write_at(text, self.pen.at);
        self.skip(1.0);
    }
    /// The lines of a text that is as wide as this at most
    pub fn write_lines(&mut self, width: f32, text: &[u8]) {
        for line in self.font().tip(width, text) {
            self.write(line);
        }
    }
    /// Texts that wait are not drawn.
    pub fn clear(&mut self) {
        self.waiting.clear();
        self.written.clear();
    }
    /// `OnRender`: draws the texts that wait.
    /// # Safety
    /// Only the thread that draws
    pub unsafe fn draw(&mut self) {
        let shader = self.shader.as_ref().map_or(core::ptr::null_mut(), ShaderRef::address);
        let texture = match self.picture {
            Some(texture) => {
                picture_list::choose(shader);
                texture
            }
            None => {
                // The size is that of what is drawn with now.
                picture_list::draw_waiting();
                painter::shader(shader);
                *self.picture.insert(painter::size(painter::picture_now()).map(|n| n as i32 as f32))
            }
        };
        if self.waiting.is_empty() {
            return;
        }
        let line = |w: &Waiting| Line { text: &self.written[w.from..w.to], x: w.x, y: w.y, height: w.height, color: w.color, align: w.align };
        let lines: Vec<Line> = self.waiting.iter().map(line).collect();
        let style = FontStyle {
            font: self.font(),
            height: self.height,
            height_uv: self.height / texture[1],
            current_height: self.pen.height,
            texture,
            scale: scale(),
            shaded: self.shaded,
        };
        picture_list::texts(&style, &lines);
        self.clear();
    }
}

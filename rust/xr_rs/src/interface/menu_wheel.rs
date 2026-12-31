//! The buttons of the main menu with the wheel beside them (`CUIMMShniaga` for scripts, which make and call it): its pages, where the wheel
//! rolls, which button is chosen, its sounds and the menu's music. The sums are in [`super::screens`].

#![allow(clippy::missing_safety_doc)]

use super::game_host::is_player_dead;
use super::own::{button, key, mouse, Base, Held, Own, What};
use super::page::{clock, cursor, translated, Control, Element, Kind, Layout, Owned};
use super::{native, open_dialogs};
use super::screens::{menu_key, roll, wheel_at, MenuKey, Roll};
use super::shared::{OnceCell, Rc, RefCell};
use super::window_tree::Face;
use super::xml::Node;
use crate::file_system::game::files;
use crate::game_commands::xr_rs_last_save;
use crate::handles::{Sound, INTRO, LOOPED};
use crate::math::random::Random;
use crate::math::Vec2;
use crate::scripts::saved_games::xr_rs_saved_game_fits;
use core::cell::Cell;
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, Ordering};
use std::ffi::CString;

/// `WINDOW_FOCUS_RECEIVED` of `EUIMessages`
const FOCUSED: i32 = 15;
/// Where the magnifier is out of sight
const OUT_OF_SIGHT: f32 = 1025.0;

/// Whether the main menu's picture is seen through the magnifier. It begins anew with every main menu.
pub static HAS_MAGNIFIER: AtomicBool = AtomicBool::new(true);

/// Where the wheel is
pub struct Wheel {
    from: f32,
    to: f32,
    start: u32,
    time: u32,
    /// How far below the magnifier's upper edge a button comes to rest
    offset: f32,
    /// -1: no button yet.
    chosen: i32,
    has_clicked: bool,
}

const FIRST_PAGE: usize = 0;
const NEW_GAME: usize = 1;
/// `epi_none`
const PAGES: usize = 3;

impl Default for Wheel {
    fn default() -> Self {
        Wheel { from: 0.0, to: 0.0, start: 0, time: 0, offset: 0.0, chosen: -1, has_clicked: false }
    }
}

impl Wheel {
    /// The wheel is at `at` now and begins to roll to a button.
    pub fn choose(&mut self, chosen: i32, at: f32, button: f32, magnifier: f32, height: f32, now: u32) {
        let Roll { to, time } = roll(at, button, magnifier, self.offset, height);
        *self = Wheel { from: at, to, start: now, time, chosen, has_clicked: false, ..*self };
    }

    /// Where the wheel is while it rolls
    fn rolls(&self, now: u32) -> Option<f32> {
        wheel_at(self.from, self.to, self.start, self.time, now)
    }

    /// Whether the click is heard: once for each button that is chosen.
    pub fn click(&mut self) -> bool {
        !core::mem::replace(&mut self.has_clicked, true)
    }

    pub fn key(&self, key: i32, buttons: i32, page: usize) -> MenuKey {
        menu_key(key, self.chosen, buttons, page == FIRST_PAGE)
    }
}

#[derive(Clone, Copy)]
enum Noise {
    Music,
    Wheel,
    Click,
}

struct Button {
    window: Owned,
    name: CString,
}

/// `CUIMMShniaga`
#[derive(Default)]
struct Whole(OnceCell<Menu>);

impl Whole {
    fn menu(&self) -> &Menu {
        self.0.get().expect("made with the window")
    }
}

impl Own for Whole {
    fn what(&self) -> What {
        What::Wheel
    }
    unsafe fn update(&self, base: Base) {
        if self.menu().update() {
            base.update();
        }
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        let menu = self.menu();
        if action == mouse::LEFT_DOWN && menu.magnifier.0.face().on_screen().contains(cursor()) {
            menu.press();
        }
        base.mouse(at, action)
    }
    unsafe fn key(&self, base: Base, key: i32, action: i32) -> bool {
        action == key::PRESSED && self.menu().key(key) || base.key(key, action)
    }
    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        base.hear(from, what, data);
        if what == FOCUSED {
            self.menu().focused(from);
        }
    }
}

struct Menu {
    window: Face,
    sounds: RefCell<[Option<Sound>; 3]>,
    random: Cell<Random>,
    magnifier: Owned,
    /// The wheel's picture
    shaft: Owned,
    list: Owned,
    pages: RefCell<[Vec<Button>; PAGES]>,
    page: Cell<usize>,
    wheel: RefCell<Wheel>,
    /// Where the magnifier belongs while it is seen
    magnifier_at: Cell<f32>,
    music: RefCell<Vec<CString>>,
    is_music_mixed: Cell<bool>,
}

impl Menu {
    unsafe fn new(window: Face) -> Menu {
        let own = Control::of(Kind::Window, window);
        let list = Owned::new(Kind::List);
        own.attach(list.0);
        let shaft = Owned::new(Kind::Static);
        own.attach(shaft.0);
        let magnifier = Owned::new(Kind::Static);
        shaft.0.attach(magnifier.0);
        native::face::xr_rs_window_after_effects(magnifier.0.face(), true);
        Menu {
            window,
            sounds: RefCell::default(),
            // Another music every time
            random: Cell::new(Random::new(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos() as i32))),
            magnifier,
            shaft,
            list,
            pages: RefCell::default(),
            page: Cell::new(PAGES),
            wheel: RefCell::default(),
            magnifier_at: Cell::new(0.0),
            music: RefCell::default(),
            is_music_mixed: Cell::new(false),
        }
    }

    unsafe fn read(&self, l: &Layout, path: &CStr) {
        let part = |name: &str| joined_path(path, name);
        Control::of(Kind::Window, self.window).read(l, path);
        self.magnifier.0.read(l, &part("shniaga:magnifire"));
        self.magnifier_at.set(self.magnifier.0.pos().x);
        self.shaft.0.read(l, &part("shniaga"));
        self.list.0.read(l, &part("buttons_region"));
        self.wheel.borrow_mut().offset = l.words(&part("shniaga:magnifire:y_offset")).map_or(0.0, |w| crate::num::atof(w.to_bytes()) as f32);

        let has_level = has_level();
        if has_level {
            self.fill(l, FIRST_PAGE, if is_player_dead() { c"menu_main_single_dead" } else { c"menu_main_single" });
        } else {
            self.fill(l, FIRST_PAGE, if has_last_game() { c"menu_main_last_save" } else { c"menu_main" });
            self.fill(l, NEW_GAME, c"menu_new_game");
        }
        self.fill(l, PAGES - 1, c"menu_network_game");
        self.show_page(FIRST_PAGE);

        self.read_sounds(l);
        if !has_level {
            self.play_music();
        }
    }

    unsafe fn read_sounds(&self, l: &Layout) {
        const PATH: &CStr = c"menu_sound";
        let element = l.element(PATH);
        self.is_music_mixed.set(element.int(c"random", 0) != 0);
        let words = |e: Element| l.words_of(e).unwrap_or_default().to_owned();
        *self.music.borrow_mut() = l.all_in(element, c"menu_music").into_iter().map(words).collect();
        for (path, sound) in [(c"menu_sound:whell_sound", Noise::Wheel), (c"menu_sound:whell_click", Noise::Click)] {
            let file = words(l.element(path));
            if files().exists(Some(c"$game_sounds$"), &[file.to_bytes(), b".ogg"].concat()) {
                self.sounds.borrow_mut()[sound as usize] = Some(Sound::new(&file));
            }
        }
    }

    /// `CreateList`: adds the buttons of a layout to a page.
    unsafe fn fill(&self, l: &Layout, page: usize, path: &CStr) {
        let height = l.element(c"button").float(c"h", 0.0);
        if height == 0.0 {
            crate::configs::stop(b"the main menu's buttons have no height");
        }
        let (font, color) = l.font(path);
        if font.is_null() {
            crate::configs::stop(b"the main menu's buttons have no font");
        }
        let size = Vec2::new(self.list.0.list_child_width(), height);
        for e in l.all_in(l.element(path), c"btn") {
            let window = Owned::new(Kind::Text);
            let w = window.0;
            let text = |attribute| CString::new(e.text(attribute)).unwrap_or_default();
            w.place(Vec2::ZERO);
            w.resize(size);
            w.text_font(font);
            w.text_is_complex(false);
            w.text(translated(&text(c"caption")));
            w.text_color(color);
            let name = text(c"name");
            let block = &mut *native::face::xr_rs_words_block(&mut *native::face::xr_rs_window_words(w.face()));
            (block.align, block.align_vertically) = (native::face::CENTER, native::face::MIDDLE);
            w.set_name(&name);
            w.set_target(Control::of(Kind::Window, self.window));
            self.pages.borrow_mut()[page].push(Button { window, name });
        }
    }

    unsafe fn set_page(&self, page: usize, file: &CStr, path: &CStr) {
        if page < PAGES {
            let old = core::mem::take(&mut self.pages.borrow_mut()[page]);
            drop(old);
            self.fill(&Layout::open(file), page, path);
        }
    }

    unsafe fn show_page(&self, page: usize) {
        if page >= PAGES {
            return;
        }
        self.page.set(page);
        self.list.0.list_clear();
        let buttons: Vec<Control> = self.pages.borrow()[page].iter().map(|b| b.window.0).collect();
        for button in buttons {
            self.list.0.list_add(button);
        }
        self.choose(0);
    }

    fn buttons(&self) -> i32 {
        self.pages.borrow().get(self.page.get()).map_or(0, Vec::len) as i32
    }

    /// The chosen button and its name
    fn chosen(&self) -> Option<(Control, CString)> {
        let pages = self.pages.borrow();
        pages.get(self.page.get())?.get(self.wheel.borrow().chosen as usize).map(|b| (b.window.0, b.name.clone()))
    }

    /// The wheel begins to roll to a button.
    unsafe fn choose(&self, place: i32) {
        self.list.0.update();
        if place < 0 || place >= self.buttons() {
            crate::configs::stop(b"a page of the main menu has no buttons");
            return;
        }
        let button = self.pages.borrow()[self.page.get()][place as usize].window.0;
        if !self.plays(Noise::Wheel) {
            self.play(Noise::Wheel, INTRO | LOOPED);
        }
        let (at, height, now) = (self.shaft.0.pos().y, self.window.size().y, clock().real);
        self.wheel.borrow_mut().choose(place, at, button.pos().y, self.magnifier.0.pos().y, height, now);
    }

    /// Returns whether the windows are updated too.
    unsafe fn update(&self) -> bool {
        let (rolls, to) = {
            let wheel = self.wheel.borrow();
            (wheel.rolls(clock().real), wheel.to)
        };
        if rolls.is_none() {
            if let Some(sound) = self.sounds.borrow()[Noise::Wheel as usize].as_ref().filter(|sound| sound.plays()) {
                sound.stop();
            }
        }
        self.shaft.0.place(Vec2::new(self.shaft.0.pos().x, rolls.unwrap_or(to)));
        if !has_level() && !crate::engine_device::is_paused() && !self.plays(Noise::Music) {
            self.play_music();
        }
        // Another dialog over the one that it is in
        let mut top = self.window;
        while !top.parent().is_none() {
            top = top.parent();
        }
        !(native::is_kind(top, Kind::Dialog) && open_dialogs::is_covered(top))
    }

    fn plays(&self, which: Noise) -> bool {
        self.sounds.borrow()[which as usize].as_ref().is_some_and(Sound::plays)
    }
    fn play(&self, which: Noise, how: u32) {
        if let Some(sound) = self.sounds.borrow()[which as usize].as_ref().filter(|sound| sound.exists()) {
            // SAFETY: it belongs to nobody
            unsafe { sound.play_by(null_mut(), how) };
        }
    }

    unsafe fn play_music(&self) {
        let count = self.music.borrow().len();
        if count == 0 {
            return;
        }
        let which = if self.is_music_mixed.get() { self.draw(count) } else { 0 };
        let file = self.music.borrow()[which].clone();
        let file = CString::new([file.to_bytes(), b".ogg"].concat()).expect("it was a text");
        self.sounds.borrow_mut()[Noise::Music as usize] = Some(Sound::music(&file));
        self.play(Noise::Music, INTRO);
    }
    fn draw(&self, count: usize) -> usize {
        let mut random = self.random.get();
        let drawn = random.rand_i_max(count as i32);
        self.random.set(random);
        drawn as usize
    }

    unsafe fn press(&self) {
        let Some((button, name)) = self.chosen() else { return };
        match name.to_bytes() {
            b"btn_new_game" => self.show_page(NEW_GAME),
            b"btn_new_back" => self.show_page(FIRST_PAGE),
            _ => {
                Control::of(Kind::Window, self.window).target().tell(button, button::CLICKED, null_mut());
                let is_heard = self.wheel.borrow_mut().click();
                if is_heard {
                    self.play(Noise::Click, INTRO);
                }
            }
        }
    }

    /// Returns whether the key was for the menu.
    unsafe fn key(&self, pressed: i32) -> bool {
        let does = self.wheel.borrow().key(pressed, self.buttons(), self.page.get());
        let chosen = self.wheel.borrow().chosen;
        match does {
            MenuKey::NotMine => return false,
            MenuKey::Nothing => {}
            MenuKey::Previous => self.choose(chosen - 1),
            MenuKey::Next => self.choose(chosen + 1),
            MenuKey::Press => self.press(),
            MenuKey::Back => self.show_page(FIRST_PAGE),
        }
        true
    }

    /// The cursor came to a button.
    unsafe fn focused(&self, from: Face) {
        let place = self.pages.borrow().get(self.page.get()).and_then(|p| p.iter().position(|b| b.window.0.face() == from));
        if let Some(place) = place {
            self.choose(place as i32);
        }
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        self.sounds.borrow().iter().flatten().for_each(Sound::stop);
    }
}

fn has_level() -> bool {
    crate::engine_device::is_level_ready()
}
/// Whether the last game that was saved can be loaded
unsafe fn has_last_game() -> bool {
    let name = xr_rs_last_save();
    *name != 0 && xr_rs_saved_game_fits(name)
}

fn joined_path(path: &CStr, name: &str) -> CString {
    CString::new([path.to_bytes(), b":", name.as_bytes()].concat()).expect("no zero inside")
}

// ---- for scripts ----

/// With a menu in it that has no buttons yet
pub unsafe fn make() -> Face {
    let own = Rc::new(Whole::default());
    let w = native::make_with(Kind::Window, Held::new(Kind::Window, own.clone()), 0.0);
    _ = own.0.set(Menu::new(w));
    w
}
pub unsafe fn read(menu: Face, layout: &Layout, path: &CStr) {
    whole(menu).menu().read(layout, path);
}
unsafe fn whole(menu: Face) -> Rc<Whole> {
    Control::of(Kind::Window, menu).own()
}

/// Fills a page with the buttons of a layout file.
pub unsafe fn set_page(menu: Face, page: u32, file: &CStr, path: &CStr) {
    whole(menu).menu().set_page(page as usize, file, path);
}
pub unsafe fn show_page(menu: Face, page: u32) {
    whole(menu).menu().show_page(page as usize);
}
pub unsafe fn show_magnifier(menu: Face, shown: bool) {
    HAS_MAGNIFIER.store(shown, Ordering::Relaxed);
    let whole = whole(menu);
    let menu = whole.menu();
    let x = if shown { menu.magnifier_at.get() } else { OUT_OF_SIGHT };
    menu.magnifier.0.place(Vec2::new(x, menu.magnifier.0.pos().y));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolls_and_arrives() {
        let mut wheel = Wheel { offset: 5.0, ..Wheel::default() };
        wheel.choose(2, 0.0, 300.0, 100.0, 768.0, 1000);
        assert_eq!((wheel.rolls(1000), wheel.rolls(2000), wheel.to), (Some(0.0), None, 205.0));
        assert!(wheel.click() && !wheel.click());
        assert_eq!((wheel.key(0xD0, 3, 0), wheel.key(0xC8, 3, 0)), (MenuKey::Nothing, MenuKey::Previous));
        wheel.choose(0, 205.0, 0.0, 100.0, 768.0, 2000);
        assert!(wheel.click());
        assert_eq!((wheel.rolls(5000), wheel.to), (None, -95.0));
    }
}

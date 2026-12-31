//! Tutorials as a whole (`CUISequencer`): films at the start of the game, and pictures and texts with sounds that explain something.
//! A tutorial is an element of `game_tutorials.xml` with steps that follow each other. It lies over the game, takes the keys first
//! and passes on what it does not want. When a step begins and ends is in [`super::tutorial`].
//!
//! Scripts are called in many places. They may start another tutorial, which then lies above this one, or stop this one. Nothing is
//! borrowed while the engine is called, and after a call to a script a step looks whether it is still there. The C++ went on
//! with a step that was deleted then.

#![allow(clippy::missing_safety_doc)]

use super::layout::xr_rs_layout_set_color;
use super::own::key::PRESSED;
use super::page::{said, Control, Element, File, Kind, Layout, Owned};
use super::screen::{table, xr_rs_cursor_is_shown, xr_rs_cursor_place, xr_rs_cursor_show, Told, LOW};
use super::screens::{film_size, is_pressed_again, mouse_key, pda_page, word, Pause, PdaPage, Word, ANY_KEY};
use super::shared::{OnceCell, Rc, RefCell};
use super::tutorial::{Clock, Film, FilmStep, Timing, Windows, NO_KEY};
use super::window_tree::Face;
use super::xml::Node as _;
use super::{game_windows, main_menu, native};
use crate::engine_cpp::the;
use crate::engine_device::{self as device, List};
use crate::graphics::picture_list::{
    xr_rs_pictures_shader, xr_rs_ui_film_now, xr_rs_ui_film_play, xr_rs_ui_film_plays, xr_rs_ui_film_stop, xr_rs_ui_film_sync,
};
use crate::graphics::textures::Texture as Picture;
use crate::handles;
use crate::input::owner;
use crate::input::receivers::{self, Listener, Receiver};
use crate::input::Kind as Event;
use crate::key_bindings::{action_named, action_of, bound, has};
use crate::math::{Vec2, Vec3};
use crate::num;
use crate::scripts::ask::{self, Function};
use core::cell::Cell;
use core::ffi::{c_char, c_void, CStr};
use core::mem::ManuallyDrop;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use std::collections::VecDeque;
use std::ffi::CString;

/// `kQUIT`
const QUIT: u32 = 45;
type Name = *const c_char;

// ---- what tutorials need of the game ----

/// What lies over the game besides
#[derive(Clone, Copy, PartialEq, Eq)]
enum Covered {
    /// There is no game.
    NoGame,
    No,
    /// The PDA, the bag, talk, the question before another level or the main menu is open.
    Yes,
}

const KEYS: i32 = 256;
const BACK: &CStr = c"back";

/// `game_tutorials.xml`, which stays open. While the game starts it is read each time.
unsafe fn file() -> File {
    static OPEN: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
    if *the().is_complete == 0 || OPEN.load(Relaxed).is_null() {
        let old = OPEN.swap(ManuallyDrop::new(Layout::open(c"game_tutorials.xml")).file().cast(), Relaxed);
        if !old.is_null() {
            drop(Layout::taken(old.cast()));
        }
    }
    let file: File = OPEN.load(Relaxed).cast();
    Layout::lent(file).set_root(Element::none());
    file
}
/// In milliseconds. It goes on while the game is paused.
fn now() -> u32 {
    // SAFETY: the engine keeps it
    unsafe { (*device::data()).time_continual }
}
unsafe fn covered(with_main_menu: bool) -> Covered {
    match game_windows::now().filter(|_| device::has_level()) {
        None => Covered::NoGame,
        Some(windows) if windows.covers() || with_main_menu && main_menu::now().is_some_and(|m| m.is_active()) => Covered::Yes,
        Some(_) => Covered::No,
    }
}
/// The function must be there. The release of the engine goes on without it.
unsafe fn run(function: &CStr) {
    ask::tell(function, ());
}
fn key_of(action: u32) -> i32 {
    bound(action, -1).map_or(0, |key| key.number())
}
fn is_first(t: &Tutorial) -> bool {
    owner::xr_rs_input_top() == t.receiver.address()
}
/// The tutorial that this one took the place of, until the next frame
fn replaced() -> Receiver {
    ALL.before.borrow().as_ref().map_or(null_mut(), |t| t.receiver.address())
}

/// The sound of a step, if it has one
struct Sound(Option<handles::Sound>);

impl Sound {
    unsafe fn read(layout: &Layout) -> Sound {
        let name = layout.words(c"sound").filter(|name| !name.is_empty());
        Sound(name.map(|name| handles::Sound::of_kind(name, 0)).filter(|sound| sound.exists()))
    }
    fn play_flat(&self) {
        if let Some(sound) = &self.0 {
            // SAFETY: nobody's
            unsafe { sound.play_by(null_mut(), handles::TWO_D) }
        }
    }
    /// The one of a film
    fn play_film(&self) {
        if let Some(sound) = &self.0 {
            sound.play_at(&Vec3::ZERO, handles::INTRO);
        }
    }
    fn stop(&self) {
        if let Some(sound) = &self.0 {
            sound.stop();
        }
    }
    /// Its time in milliseconds, none if it is silent
    fn time(&self) -> Option<u32> {
        self.0.as_ref().filter(|sound| sound.plays()).map(|sound| sound.time())
    }
}

/// The film that a window shows. It belongs to the renderer.
struct Texture(Cell<*mut Picture>);

impl Texture {
    unsafe fn now<'a>(&self) -> Option<&'a mut Picture> {
        self.0.get().as_mut()
    }
    /// Takes the film from the window's texture, once there is one, and stops it.
    unsafe fn take(&self, from: Face) {
        let shader = native::shader_of(from);
        if !self.0.get().is_null() || shader.is_null() {
            return;
        }
        xr_rs_pictures_shader(shader.cast());
        self.0.set(xr_rs_ui_film_now());
        if let Some(film) = self.now() {
            xr_rs_ui_film_stop(film);
        }
    }
}

/// Stops the clock or lets it go on. `sounds`: whether the sounds do the same when it stops and when it goes on
unsafe fn apply(pause: Pause, sounds: [bool; 2], is_start: bool) {
    match pause {
        Pause::AsItIs => {}
        Pause::Stop => {
            crate::engine_device::pause_now(true, true, sounds[0]);
            if is_start {
                device::show_pause_text(false);
            }
        }
        Pause::GoOn => crate::engine_device::pause_now(false, true, sounds[1]),
    }
}

/// Something that happens when a key of an action is pressed
struct Action {
    action: u32,
    script: CString,
    ends_step: bool,
}

/// Texts and pictures. `CUISequenceSimpleItem`
struct Page {
    /// Until the step is over
    window: RefCell<Option<Owned>>,
    pictures: Vec<Option<Control>>,
    pda_section: CString,
    cursor: Vec2,
    actions: Vec<Action>,
}

/// A film. `CUISequenceVideoItem`
struct FilmPage {
    state: RefCell<Film>,
    window: RefCell<Option<Owned>>,
    behind: RefCell<Option<Owned>>,
    texture: Texture,
}

enum Shows {
    Page(Page),
    Film(FilmPage),
}

/// `CUISequenceItem`
struct Step {
    timing: RefCell<Timing>,
    /// Functions of scripts
    at_start: Vec<CString>,
    at_end: RefCell<Vec<CString>>,
    /// Says whether the step comes at all.
    check: CString,
    in_frame: CString,
    in_frame_found: RefCell<Option<Rc<Function>>>,
    sound: Sound,
    shows: Shows,
    is_ending: Cell<bool>,
    is_gone: Cell<bool>,
}

fn control(owned: &RefCell<Option<Owned>>) -> Option<Control> {
    owned.borrow().as_ref().map(|w| w.0)
}

unsafe fn text(layout: &Layout, path: &CStr) -> CString {
    layout.words(path).unwrap_or_default().to_owned()
}

unsafe fn texts(layout: &Layout, step: Element, name: &CStr) -> Vec<CString> {
    layout.all_in(step, name).into_iter().map(|e| layout.words_of(e).unwrap_or_default().to_owned()).collect()
}

unsafe fn word_or(layout: &Layout, path: &CStr, missing: &CStr) -> Vec<u8> {
    layout.words(path).unwrap_or(missing).to_bytes().to_vec()
}

unsafe fn number(layout: &Layout, path: &CStr) -> f32 {
    layout.words(path).map_or(0.0, |t| num::atof(t.to_bytes()) as f32)
}

impl Page {
    unsafe fn read(layout: &Layout, step: Element, timing: &mut Timing) -> Page {
        let cursor = layout.element(c"cursor_pos").point(c"x", c"y");
        let pda_section = text(layout, c"pda_section");
        let guard = match layout.words(c"guard_key") {
            None => NO_KEY,
            Some(name) if word(name.to_bytes()) == Word::Any => ANY_KEY,
            Some(name) => key_of(action_named(name)),
        };
        timing.load(&word_or(layout, c"pause_state", c"ignore"), &word_or(layout, c"grab_input", c"on"), number(layout, c"length_sec"), guard);

        let actions = layout.all_in(step, c"action").into_iter().map(|e| {
            let id = CString::new(e.text(c"id")).expect("texts of files have no zero inside");
            let script = layout.words_of(e).unwrap_or_default().to_owned();
            Action { action: action_named(&id), script, ends_step: e.int(c"finalize", 0) != 0 }
        });
        let actions = actions.collect();

        let window = Owned::from(layout, c"main_wnd", Kind::Window);
        let pictures = layout.all_in(layout.element(c"main_wnd"), c"auto_static").into_iter().enumerate();
        let pictures = pictures.map(|(i, e)| Page::read_picture(layout, window.0, i, e, timing)).collect();
        Page { window: RefCell::new(Some(window)), pictures, pda_section, cursor, actions }
    }

    unsafe fn read_picture(layout: &Layout, window: Control, i: usize, element: Element, timing: &mut Timing) -> Option<Control> {
        timing.add_picture(element.float(c"start_time", 0.0), element.float(c"length_sec", 0.0));
        let name = CString::new(format!("auto_static_{i}")).expect("no zero inside");
        let face = window.face().children().iter().copied().find(|&child| said(native::name_of(child)) == name.as_c_str() && native::has_picture(child))?;
        let picture = Control::of(Kind::Static, face);
        picture.text_is_complex(true);
        picture.show(false);
        picture.set_width(picture.size().x * super::page::narrow());
        if super::page::is_wide() {
            let wide = layout.within(element, || layout.element(c"widescreen_rect"));
            if !wide.is_none() {
                picture.place(wide.point(c"x", c"y"));
                picture.resize(wide.point(c"width", c"height"));
            }
        }
        Some(picture)
    }

    unsafe fn put_cursor(&self) {
        if self.cursor.x != 0.0 && self.cursor.y != 0.0 {
            xr_rs_cursor_place(&self.cursor);
        }
    }

    unsafe fn start(&self, step: &Step, tutorial: &Tutorial) {
        let is_paused = device::is_paused();
        let pause = step.timing.borrow_mut().begin(is_paused);
        apply(pause, [false, false], true);
        if step.timing.borrow().pauses_sound {
            crate::engine_device::pause_now(true, false, true);
        }
        self.put_cursor();
        if let (Some(all), Some(window)) = (tutorial.window(), control(&self.window)) {
            all.attach(window);
        }
        step.sound.play_flat();
        let page = pda_page(self.pda_section.to_bytes());
        if let Some(windows) = game_windows::now().filter(|_| device::has_level()) {
            match page {
                PdaPage::Nothing => {}
                PdaPage::Tasks => windows.pda_page(c"eptTasks"),
                PdaPage::Ranking => windows.pda_page(c"eptRanking"),
                PdaPage::Logs => windows.pda_page(c"eptLogs"),
                PdaPage::SecondTask => windows.pda_list_tasks(),
            }
        }
    }

    unsafe fn update(&self, step: &Step, tutorial: &Tutorial) {
        let now = now();
        loop {
            let change = step.timing.borrow_mut().next_change(now);
            let Some((i, comes)) = change else { break };
            if let Some(picture) = self.pictures[i] {
                picture.show(comes);
                if comes {
                    picture.blink_again();
                }
            }
        }
        if self.pda_section.is_empty() {
            let covered = covered(!tutorial.is_over_main_menu.get());
            if let (Some(window), true) = (control(&self.window), covered != Covered::NoGame) {
                window.show(covered == Covered::No);
            }
        }
        self.put_cursor();
    }

    unsafe fn stop(&self, step: &Step, tutorial: &Tutorial) {
        if let Some(window) = control(&self.window) {
            tutorial.detach(window);
        }
        step.sound.stop();
        let pause = step.timing.borrow().end();
        apply(pause, [false, false], false);
        if step.timing.borrow().pauses_sound {
            crate::engine_device::pause_now(false, false, true);
        }
    }

    unsafe fn press(&self, step: &Step, tutorial: &Tutorial, key: i32) {
        step.timing.borrow_mut().press(key);
        for action in &self.actions {
            if !has(action.action, key) {
                continue;
            }
            run(&action.script);
            if step.is_gone.get() {
                return;
            }
            if action.ends_step {
                step.timing.borrow_mut().can_end = true;
                step.at_end.borrow_mut().clear();
                step.stop(tutorial, false);
            }
        }
    }
}

impl FilmPage {
    unsafe fn read(layout: &Layout, timing: &mut Timing) -> FilmPage {
        timing.load_film(&word_or(layout, c"pause_state", c"ignore"), &word_or(layout, c"can_be_stopped", c"on"));
        let mut state = Film::default();
        state.load(&word_or(layout, c"back_show", c"on"), number(layout, c"delay"));

        let behind = if layout.has(c"background") { Some(Owned::from(layout, c"background", Kind::Static)) } else { None };
        let window = Owned::from(layout, c"video_wnd", Kind::Static);
        if layout.element(c"video_wnd").int(c"fullscreen", 0) != 1 {
            window.0.place(Vec2::new(512.0, 384.0));
            window.0.center();
            let part = native::picture_part(window.0.face());
            window.0.resize(film_size(part.x2 - part.x1, part.y2 - part.y1, super::page::is_wide()));
        }
        let texture = Texture(Cell::new(null_mut()));
        FilmPage { state: RefCell::new(state), window: RefCell::new(Some(window)), behind: RefCell::new(behind), texture }
    }

    unsafe fn start(&self, step: &Step, tutorial: &Tutorial) {
        let is_paused = device::is_paused();
        let pause = step.timing.borrow_mut().begin(is_paused);
        apply(pause, [true, true], true);
        if step.timing.borrow().pauses_sound {
            crate::engine_device::pause_now(true, false, true);
        }
        self.state.borrow_mut().begin(now());
        if self.state.borrow().shows_back {
            tutorial.show_back(true);
        }
    }

    unsafe fn update(&self, step: &Step, tutorial: &Tutorial) {
        if xr_rs_cursor_is_shown() {
            self.state.borrow_mut().has_hidden_cursor = true;
            xr_rs_cursor_show(false);
        }
        let now = now();
        let windows = self.state.borrow_mut().windows(now);
        match windows {
            Windows::Wait => return,
            Windows::Appear => {
                for window in [&self.behind, &self.window].into_iter().filter_map(control) {
                    if let Some(all) = tutorial.window() {
                        all.attach(window);
                    }
                    window.show(true);
                }
            }
            Windows::AreThere => {}
        }

        let time = match (&step.sound.0, step.sound.time()) {
            (None, _) => now,
            (Some(_), Some(time)) => time,
            (Some(_), None) => self.state.borrow().sync,
        };
        self.state.borrow_mut().sync = time;

        let Some(film) = self.texture.now() else { return };
        let runs = if step.sound.0.is_none() { xr_rs_ui_film_plays(film) } else { step.sound.time().is_some() };
        let next = self.state.borrow_mut().update(runs);
        match next {
            FilmStep::GoesOn => xr_rs_ui_film_sync(film, time),
            FilmStep::Begins => {
                step.sound.play_film();
                xr_rs_ui_film_play(film, time);
                tutorial.show_back(self.state.borrow().shows_back);
            }
            FilmStep::Ends => {}
        }
    }

    unsafe fn stop(&self, step: &Step, tutorial: &Tutorial) {
        self.state.borrow_mut().is_playing = false;
        if let Some(window) = control(&self.window) {
            window.show(false);
            if self.state.borrow().has_begun(now()) {
                tutorial.detach(window);
            }
        }
        step.sound.stop();
        self.texture.0.set(null_mut());
        let pause = step.timing.borrow().end();
        apply(pause, [true, true], false);
        if step.timing.borrow().pauses_sound {
            crate::engine_device::pause_now(false, false, true);
        }
    }
}

impl Step {
    unsafe fn read(layout: &Layout, element: Element) -> Step {
        let is_film = word(element.text(c"type")) == Word::Video;
        layout.within(element, || {
            let mut timing = Timing::default();
            for name in texts(layout, element, c"disabled_key") {
                timing.disable(action_named(&name) as i32);
            }
            let at_start = texts(layout, element, c"function_on_start");
            let at_end = RefCell::new(texts(layout, element, c"function_on_stop"));
            let check = text(layout, c"function_check_start");
            let in_frame = text(layout, c"function_on_frame");
            let sound = Sound::read(layout);
            let shows = if is_film {
                Shows::Film(FilmPage::read(layout, &mut timing))
            } else {
                Shows::Page(Page::read(layout, element, &mut timing))
            };
            Step {
                timing: RefCell::new(timing),
                at_start,
                at_end,
                check,
                in_frame,
                in_frame_found: RefCell::new(None),
                sound,
                shows,
                is_ending: Cell::new(false),
                is_gone: Cell::new(false),
            }
        })
    }

    unsafe fn start(&self, tutorial: &Tutorial) {
        if let Shows::Page(_) = self.shows {
            self.timing.borrow_mut().wait_for_drawing();
        }
        for script in &self.at_start {
            run(&script);
            if self.is_gone.get() {
                return;
            }
        }
        if !self.in_frame.is_empty() {
            self.in_frame_found.replace(Function::named(&self.in_frame).map(Rc::new));
        }
        match &self.shows {
            Shows::Page(page) => page.start(self, tutorial),
            Shows::Film(film) => film.start(self, tutorial),
        }
    }

    unsafe fn update(&self, tutorial: &Tutorial) {
        let script = self.in_frame_found.borrow().clone();
        if let Some(script) = script {
            let part = match self.shows {
                Shows::Page(_) => self.timing.borrow().part(now()),
                Shows::Film(_) => 1.0,
            };
            script.tell((part,));
            if self.is_gone.get() {
                return;
            }
        }
        match &self.shows {
            Shows::Page(page) => page.update(self, tutorial),
            Shows::Film(film) => film.update(self, tutorial),
        }
    }

    unsafe fn draw(&self) {
        match &self.shows {
            Shows::Page(_) => self.timing.borrow_mut().draw(now()),
            Shows::Film(film) => {
                if let Some(window) = control(&film.window) {
                    film.texture.take(window.face());
                }
            }
        }
    }

    unsafe fn is_playing(&self) -> bool {
        match &self.shows {
            Shows::Page(_) => self.timing.borrow().is_playing(now()),
            Shows::Film(film) => film.state.borrow().is_playing,
        }
    }

    /// Returns whether it is over. `at_once`: also if it waits for something
    unsafe fn stop(&self, tutorial: &Tutorial, at_once: bool) -> bool {
        // A function that is called at its end wants to stop it.
        if self.is_ending.get() {
            return false;
        }
        let can_end = at_once || self.timing.borrow().can_end;
        match &self.shows {
            Shows::Page(page) => {
                if !can_end {
                    return false;
                }
                page.stop(self, tutorial);
            }
            Shows::Film(film) => {
                if film.state.borrow().has_hidden_cursor {
                    xr_rs_cursor_show(true);
                }
                if !can_end && self.is_playing() {
                    return false;
                }
                film.stop(self, tutorial);
            }
        }
        self.is_ending.set(true);
        let scripts = self.at_end.borrow().clone();
        for script in scripts {
            run(&script);
        }
        self.is_ending.set(false);
        true
    }

    unsafe fn press(&self, tutorial: &Tutorial, key: i32) {
        if let Shows::Page(page) = &self.shows {
            page.press(self, tutorial, key);
        }
    }

    unsafe fn allows(&self, key: i32) -> bool {
        let action = action_of(key) as i32;
        self.timing.borrow().allows(action)
    }

    /// It is over. Somebody may still be busy with it, but its windows go.
    unsafe fn close(&self) {
        self.is_gone.set(true);
        self.sound.stop();
        match &self.shows {
            Shows::Page(page) => drop(page.window.take()),
            Shows::Film(film) => {
                drop(film.window.take());
                drop(film.behind.take());
            }
        }
    }
}

/// `CUISequencer`
#[repr(C)]
pub struct Tutorial {
    receiver: Listener,
    in_frame: OnceCell<Told>,
    in_picture: OnceCell<Told>,
    /// Itself, while it is among those that hear of frames
    kept: RefCell<Option<Rc<Tutorial>>>,
    name: RefCell<CString>,
    /// The game waits for its end.
    ended: Cell<Option<unsafe extern "C-unwind" fn()>>,
    clock: Cell<Clock>,
    /// The number of the latest time that held keys were pressed again
    replay: Cell<u32>,
    persistent: Cell<bool>,
    /// Stopping it goes on to the next step.
    plays_each_step: Cell<bool>,
    is_active: Cell<bool>,
    is_over_main_menu: Cell<bool>,
    /// `start` has returned.
    has_started: Cell<bool>,
    has_ended: Cell<bool>,
    window: RefCell<Option<Owned>>,
    sound: RefCell<Option<Rc<Sound>>>,
    /// The first one is what is seen now.
    steps: RefCell<VecDeque<Rc<Step>>>,
    at_end: RefCell<CString>,
}

impl Tutorial {
    #[allow(clippy::arc_with_non_send_sync)] // Only the main thread has tutorials.
    fn new() -> Rc<Tutorial> {
        let tutorial = Rc::new(Tutorial {
            receiver: Listener::new(hear, released_below),
            in_frame: OnceCell::new(),
            in_picture: OnceCell::new(),
            kept: RefCell::default(),
            name: RefCell::new(c"invalid".to_owned()),
            ended: Cell::new(None),
            clock: Cell::default(),
            replay: Cell::new(0),
            persistent: Cell::new(false),
            plays_each_step: Cell::new(false),
            is_active: Cell::new(false),
            is_over_main_menu: Cell::new(false),
            has_started: Cell::new(false),
            has_ended: Cell::new(false),
            window: RefCell::default(),
            sound: RefCell::default(),
            steps: RefCell::default(),
            at_end: RefCell::default(),
        });
        let about = Rc::as_ptr(&tutorial).cast_mut().cast();
        _ = tutorial.in_frame.set(Told::of(table!(frame), about));
        _ = tutorial.in_picture.set(Told::of(table!(draw), about));
        tutorial
    }
    fn told(cell: &OnceCell<Told>) -> *const c_void {
        core::ptr::from_ref(cell.get().expect("it is made with them")).cast()
    }
    /// The one that somebody was told about. It stays until the call is over, even if it is forgotten meanwhile.
    unsafe fn of(place: *const c_void) -> Rc<Tutorial> {
        Rc::clone(&ManuallyDrop::new(Rc::from_raw(place.cast::<Tutorial>())))
    }

    fn window(&self) -> Option<Control> {
        control(&self.window)
    }

    fn step(&self) -> Option<Rc<Step>> {
        self.steps.borrow().front().cloned()
    }

    unsafe fn detach(&self, window: Control) {
        if let Some(all) = self.window() {
            if window.face().parent() == all.face() {
                all.detach(window);
            }
        }
    }

    unsafe fn show_back(&self, shown: bool) {
        if let Some(all) = self.window() {
            if let Some(back) = native::find(all.face(), Some(BACK)) {
                Control::of(Kind::Window, back).show(shown);
            }
        }
    }

    unsafe fn start(self: &Rc<Self>, name: &CStr) {
        self.name.replace(name.to_owned());
        self.has_ended.set(false);
        self.kept.replace(Some(self.clone()));
        device::tell_too(List::Frame, Self::told(&self.in_frame), LOW - 10000);
        let window = Owned::new(Kind::Window);
        let layout = Layout::lent(file());
        let (priority, at_start) = layout.within(layout.element(name), || self.read(&layout, window));
        device::tell_too(List::Render, Self::told(&self.in_picture), priority);

        match self.next_step() {
            Some(step) => step.start(self),
            None if self.has_ended.get() => {}
            None => panic!("no item(s) to start: {}", name.to_string_lossy()),
        }
        if self.has_ended.get() {
            return;
        }
        owner::capture(self.receiver.address());
        if self.has_ended.get() {
            return;
        }
        let is_paused = device::is_paused();
        self.is_active.set(true);
        apply(self.begin_clock(is_paused), [true, false], true);
        let sound = self.sound.borrow().clone();
        if let Some(sound) = sound {
            sound.play_flat();
        }
        if !at_start.is_empty() {
            run(&at_start);
        }
        self.has_started.set(true);
    }

    /// Everything about the tutorial and its steps. Returns where among all others it is drawn, and what is called at the start.
    unsafe fn read(&self, layout: &Layout, window: Owned) -> (i32, CString) {
        self.plays_each_step.set(layout.words(c"play_each_item").is_some_and(|t| num::atoi(t.to_bytes()) != 0));
        self.persistent.set(layout.words(c"persistent").is_some());
        self.is_over_main_menu.set(layout.words(c"over_main_menu").is_some());
        let priority = layout.words(c"render_prio").map_or(-2, |t| num::atoi(t.to_bytes()));

        const WIDE: &CStr = c"global_wnd_16";
        let is_wide = super::page::is_wide() && layout.has(WIDE);
        xr_rs_layout_set_color(c"tut_gray".as_ptr(), if is_wide { 0xffff_ffff } else { 0xff64_6464 });
        window.0.read(layout, if is_wide { WIDE } else { c"global_wnd" });
        self.window.replace(Some(window));

        let at_start = layout.within(layout.element(c"global_wnd"), || {
            self.clock.set(Clock::new(&word_or(layout, c"pause_state", c"ignore")));
            self.sound.replace(Some(Rc::new(Sound::read(layout))));
            self.at_end.replace(text(layout, c"function_on_stop"));
            text(layout, c"function_on_start")
        });

        let mut i = 0;
        while layout.has_at(c"item", i) {
            let step = Rc::new(Step::read(layout, layout.element_at(c"item", i)));
            self.steps.borrow_mut().push_back(step);
            i += 1;
        }
        (priority, at_start)
    }

    fn begin_clock(&self, is_paused: bool) -> Pause {
        let mut clock = self.clock.get();
        let pause = clock.begin(is_paused);
        self.clock.set(clock);
        pause
    }

    /// The first step that wants to come. Those before it are left out.
    unsafe fn next_step(&self) -> Option<Rc<Step>> {
        loop {
            let step = self.step()?;
            if step.check.is_empty() || ask::ask(&step.check, ()).unwrap_or(true) {
                return (!step.is_gone.get()).then_some(step);
            }
            self.forget(&step);
        }
    }

    /// Takes the step away if it is still the first one.
    fn forget(&self, step: &Rc<Step>) -> bool {
        let mut steps = self.steps.borrow_mut();
        let is_first = steps.front().is_some_and(|s| Rc::ptr_eq(s, step));
        if is_first {
            steps.pop_front();
        }
        is_first
    }

    unsafe fn next(&self) {
        let Some(step) = self.step() else { return };
        if !step.stop(self, false) {
            return;
        }
        if !self.forget(&step) {
            return;
        }
        step.close();
        drop(step);
        if let Some(step) = self.next_step() {
            step.start(self);
        }
    }

    unsafe fn stop(&self) {
        if self.has_ended.get() {
            return;
        }
        if let Some(step) = self.step() {
            if self.plays_each_step.get() {
                self.next();
                return;
            }
            if !step.stop(self, true) || self.has_ended.get() {
                return;
            }
        }
        apply(self.clock.get().end(), [false, true], false);
        self.destroy();
    }

    unsafe fn destroy(&self) {
        // The function at the end may want to stop it as well.
        if self.has_ended.replace(true) {
            return;
        }
        let at_end = self.at_end.borrow().clone();
        if !at_end.is_empty() {
            run(&at_end);
        }
        let sound = self.sound.take();
        if let Some(sound) = sound {
            sound.stop();
        }
        device::tell_no_more(List::Frame, Self::told(&self.in_frame));
        device::tell_no_more(List::Render, Self::told(&self.in_picture));
        let steps = self.steps.take();
        for step in &steps {
            step.close();
        }
        drop(steps);
        drop(self.window.take());
        owner::release(self.receiver.address());
        self.is_active.set(false);
        if let Some(ended) = self.ended.get() {
            ended();
        }
        for place in [&ALL.now, &ALL.before] {
            let is_it = place.borrow().as_ref().is_some_and(|t| core::ptr::eq(Rc::as_ptr(t), self));
            if is_it {
                place.take();
            }
        }
        // Who called this has it, too.
        self.kept.take();
    }

    unsafe fn frame(&self) {
        if (*device::data()).is_active == 0 || !self.is_active.get() {
            return;
        }
        if let Some(step) = self.step() {
            if !step.is_playing() {
                self.next();
            }
        }
        let Some(step) = self.step() else { return self.stop() };
        step.update(self);
        if let Some(window) = self.window() {
            window.update();
        }
    }

    unsafe fn draw(&self) {
        if let Some(window) = self.window() {
            if window.is_shown() {
                window.draw();
            }
        }
        if let Some(step) = self.step() {
            step.draw();
        }
    }

    // ---- keys and the mouse ----

    /// Who gets what this tutorial does not keep, asked anew each time: who was below may be gone.
    unsafe fn receiver(&self) -> Option<Receiver> {
        if self.step().is_some_and(|s| s.timing.borrow().grabs_input) {
            return None;
        }
        let mut below = owner::xr_rs_input_below(self.receiver.address());
        // The tutorial that this one replaced is still there until the next frame. It is left out, but only once `start` has
        // returned: what start functions and held keys cause meanwhile still goes through it.
        if self.has_started.get() && !below.is_null() && below == replaced() {
            below = owner::xr_rs_input_below(below);
        }
        (!below.is_null()).then_some(below)
    }

    unsafe fn pass(&self, what: Event, a: i32, b: i32) {
        if let Some(to) = self.receiver() {
            receivers::tell(to, what, a, b);
        }
    }

    unsafe fn press_mouse(&self, button: i32) {
        let had_ended = self.has_ended.get();
        let key = mouse_key(button);
        if let (Some(step), true) = (self.step(), key != 0) {
            step.press(self, key);
            if !had_ended && self.has_ended.get() {
                return;
            }
        }
        self.pass(Event::ButtonPress, button, 0);
    }

    unsafe fn press_key(&self, key: i32) {
        let had_ended = self.has_ended.get();
        if let Some(step) = self.step() {
            step.press(self, key);
            if !had_ended && self.has_ended.get() {
                return;
            }
        }
        let is_allowed = match self.step() {
            Some(step) => step.allows(key),
            None => true,
        };
        let quits = has(QUIT, key);
        if is_allowed && quits {
            self.stop();
            return;
        }
        if quits && quit_game_window(key) {
            return;
        }
        if is_allowed {
            self.pass(Event::KeyPress, key, 0);
        }
    }

    /// Presses the held keys for walking and the like again. `press` gets each one. It ends when what one of them did took the keys
    /// away from this tutorial, or began to press them again itself.
    unsafe fn press_held(&self, mut wants: impl FnMut(i32) -> bool, mut press: impl FnMut(i32)) {
        let replay = self.replay.get().wrapping_add(1);
        self.replay.set(replay);
        for key in 0..KEYS {
            if !owner::held(key) || !is_pressed_again(action_of(key) as i32) || !wants(key) {
                continue;
            }
            if !is_first(self) || self.replay.get() != replay {
                return;
            }
            press(key);
        }
    }

    /// It gets the keys from now on.
    unsafe fn on_activate(&self) {
        self.press_held(|_| true, |key| self.press_key(key));
    }

    /// Who got what this tutorial passed on is gone. The next one below has not heard of the held keys yet.
    unsafe fn on_released_below(&self, who: Receiver) {
        if self.has_started.get() && who == replaced() {
            return;
        }
        let wants = |key| self.step().is_none_or(|step| step.allows(key));
        self.press_held(wants, |key| self.pass(Event::KeyPress, key, 0));
    }
}

/// Closes the bag, or else gives the key to the dialog on top, or opens the main menu. `false` if there is no game.
unsafe fn quit_game_window(key: i32) -> bool {
    let Some(windows) = game_windows::now() else { return false };
    let top = windows.dialogs().top();
    if windows.is_menu_shown() {
        windows.hide_menu();
    } else if !top.is_none() && top.is_shown() {
        native::key(top, key, PRESSED);
    } else {
        crate::text_and_console::console_ffi::execute(b"main_menu");
    }
    true
}

// ---- how the engine reaches one ----

unsafe extern "C-unwind" fn frame(told: *mut Told) {
    Tutorial::of((*told).about()).frame();
}
unsafe extern "C-unwind" fn draw(told: *mut Told) {
    Tutorial::of((*told).about()).draw();
}
unsafe extern "C-unwind" fn hear(receiver: &Listener, what: Event, a: i32, b: i32) {
    let t = Tutorial::of(core::ptr::from_ref(receiver).cast());
    match what {
        Event::ButtonPress => t.press_mouse(a),
        Event::KeyPress => t.press_key(a),
        Event::Activate => t.on_activate(),
        Event::Deactivate => {}
        _ => t.pass(what, a, b),
    }
}
unsafe extern "C-unwind" fn released_below(receiver: &Listener, who: Receiver) {
    Tutorial::of(core::ptr::from_ref(receiver).cast()).on_released_below(who);
}

// ---- all that there are ----

struct All {
    /// `g_tutorial`
    now: RefCell<Option<Rc<Tutorial>>>,
    /// The one before it, until the next frame (`g_tutorial2`)
    before: RefCell<Option<Rc<Tutorial>>>,
    /// What the engine shows by itself: logos, and the film before a new game
    intro: RefCell<Option<Rc<Tutorial>>>,
}
// SAFETY: only the main thread has tutorials.
unsafe impl Sync for All {}
static ALL: All = All { now: RefCell::new(None), before: RefCell::new(None), intro: RefCell::new(None) };

impl All {
    fn both(&self) -> impl Iterator<Item = Rc<Tutorial>> {
        [self.now.borrow().clone(), self.before.borrow().clone()].into_iter().flatten()
    }
}

/// The name of the one that runs, for scripts
pub fn running() -> Option<CString> {
    ALL.now.borrow().as_ref().map(|t| t.name.borrow().clone())
}
pub fn is_there() -> bool {
    ALL.now.borrow().is_some()
}
/// `game.start_tutorial`
pub unsafe fn start(name: &CStr) {
    let old = ALL.now.borrow().clone();
    if old.is_some() {
        ALL.before.replace(old);
    }
    let new = Tutorial::new();
    ALL.now.replace(Some(new.clone()));
    new.start(name);
}
pub unsafe fn stop() {
    let now = ALL.now.borrow().clone();
    if let Some(now) = now {
        now.stop();
    }
}

// ---- for C++, declared in src/xrGame/xr_rs_tutorial.h ----

/// `all`: also those that stay while the level changes
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_tutorials_stop(all: bool) {
    for t in ALL.both() {
        if all || !t.persistent.get() {
            t.stop();
        }
    }
}
/// Those that are over go.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_tutorials_clean() {
    let before = ALL.before.borrow().clone();
    if let Some(before) = before {
        before.destroy();
        ALL.before.take();
    }
    let is_over = ALL.now.borrow().as_ref().is_some_and(|t| !t.is_active.get());
    if is_over {
        ALL.now.take();
    }
}
#[no_mangle]
pub extern "C" fn xr_rs_intro_is_there() -> bool {
    ALL.intro.borrow().is_some()
}
#[no_mangle]
pub extern "C" fn xr_rs_intro_is_active() -> bool {
    ALL.intro.borrow().as_ref().is_some_and(|t| t.is_active.get())
}
#[no_mangle]
pub extern "C" fn xr_rs_intro_make() {
    ALL.intro.replace(Some(Tutorial::new()));
}
/// `ended`: who waits for its end, or null
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_intro_start(name: Name, ended: Option<unsafe extern "C-unwind" fn()>) {
    let intro = ALL.intro.borrow().clone().expect("there is no intro to start");
    intro.start(said(name));
    intro.ended.set(ended);
}
#[no_mangle]
pub extern "C" fn xr_rs_intro_drop() {
    ALL.intro.take();
}

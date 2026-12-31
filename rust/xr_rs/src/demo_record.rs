//! The free camera of `demo_record`: what its keys do, how it flies, and the pictures it takes: one, the six sides of
//! a cube, the map of the level. Port of `src/xrEngine/FDemoRecord.cpp`. How it moves is in [`crate::paths`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::interface::map_doors;
use crate::level_space;
use crate::core_math::start::is_given;
use crate::player::Player;
use crate::the_level;
use crate::things;
use crate::camera_lists::Seen;
use crate::engine_cpp;
use crate::level_input;
use crate::engine_device::{self, card, data};
use crate::engine_settings::{flags, psDeviceFlags, psMouseInvert};
use crate::game_settings::psHUD_Flags;
use crate::graphics::fill::Align;
use crate::input::{owner, FIRST_BUTTON};
use crate::input::receivers::{table, Receiver, Table};
use crate::interface::screen::xr_rs_cursor_show;
use crate::math::{Box3, Matrix, Vec3};
use crate::paths::{button, from_above, key, mouse, quarter, Forced, FreeCamera};
use crate::text_and_console::console_ffi::execute;
use crate::text_and_console::console_window;
use crate::weather_config::Section;
use core::cell::Cell;
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The numbers of dinput.h
mod dik {
    pub const ESCAPE: i32 = 0x01;
    pub const BACK: i32 = 0x0e;
    pub const TAB: i32 = 0x0f;
    pub const RETURN: i32 = 0x1c;
    pub const LCONTROL: i32 = 0x1d;
    pub const GRAVE: i32 = 0x29;
    pub const LSHIFT: i32 = 0x2a;
    pub const MULTIPLY: i32 = 0x37;
    pub const LALT: i32 = 0x38;
    pub const SPACE: i32 = 0x39;
    pub const F1: i32 = 0x3b;
    pub const F11: i32 = 0x57;
    pub const F12: i32 = 0x58;
    pub const RCONTROL: i32 = 0x9d;
    pub const PAUSE: i32 = 0xc5;
}

/// Puts the player where the camera is. False if that is not allowed or there is none
fn put_player(at: &Matrix) -> bool {
    let is_allowed = ["dbg", "dbgdev", "dbgact", "dbgbullet"].into_iter().any(is_given);
    let player = is_allowed.then(things::controlled).flatten().and_then(Player::of);
    // SAFETY: whoever is played is there.
    player.map(|player| unsafe { player.is_put_as(at) }).is_some()
}

/// What scripts and the console want the next camera to do: its place, and where it looks
static WANTED: Mutex<[Forced; 2]> = Mutex::new([Forced { set: 0, to: Vec3::ZERO }; 2]);
fn wanted() -> MutexGuard<'static, [Forced; 2]> {
    WANTED.lock().unwrap_or_else(PoisonError::into_inner)
}
pub(crate) fn place_or_look(is_look: bool) -> [f32; 3] {
    let Vec3 { x, y, z } = wanted()[is_look as usize].to;
    [x, y, z]
}
pub(crate) fn want(is_look: bool, [x, y, z]: [f32; 3]) {
    wanted()[is_look as usize] = Forced { set: 1, to: Vec3::new(x, y, z) };
}

/// The cameras that record, until they are told to end
static RECORDING: Mutex<Vec<usize>> = Mutex::new(vec![]);
fn recording() -> MutexGuard<'static, Vec<usize>> {
    RECORDING.lock().unwrap_or_else(PoisonError::into_inner)
}
/// `demo_record_stop`
pub(crate) fn stop_all() {
    let all: Vec<usize> = recording().drain(..).collect();
    for one in all {
        // SAFETY: only the main thread makes, tells and deletes them, and they leave the list before they go.
        unsafe { (*(one as *const Recorder)).is_over.set(true) };
    }
}
pub(crate) fn is_recording() -> bool {
    !recording().is_empty()
}

/// How many frames the map waits for what it shows
const MAP_AFTER: u32 = 10 + 30;
/// And the next quarter of it
const NEXT_QUARTER: u32 = 20;

const fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// The direction and what is up there: +X, -X, +Y, -Y, +Z, -Z
const SIDES: [(Vec3, Vec3); 6] = [
    (v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0)),
    (v(-1.0, 0.0, 0.0), v(0.0, 1.0, 0.0)),
    (v(0.0, 1.0, 0.0), v(0.0, 0.0, -1.0)),
    (v(0.0, -1.0, 0.0), v(0.0, 0.0, 1.0)),
    (v(0.0, 0.0, 1.0), v(0.0, 1.0, 0.0)),
    (v(0.0, 0.0, -1.0), v(0.0, 1.0, 0.0)),
];

/// What it does with keys and the mouse
static KEYS: Table = Table {
    button_press,
    button_release,
    button_hold,
    wheel,
    moves,
    key_press,
    key_release,
    key_hold,
    ..Table::USUAL
};
unsafe extern "C-unwind" fn button_press(me: Receiver, which: i32) {
    unsafe { recorder(me) }.press(FIRST_BUTTON + which);
}
unsafe extern "C-unwind" fn button_release(me: Receiver, which: i32) {
    unsafe { recorder(me) }.release(FIRST_BUTTON + which);
}
unsafe extern "C-unwind" fn button_hold(me: Receiver, which: i32) {
    unsafe { recorder(me) }.steer(|t| t.button_hold, which, |c, share| c.push = c.push.mad(button(which), share));
}
unsafe extern "C-unwind" fn wheel(me: Receiver, direction: i32) {
    if unsafe { recorder(me) }.for_level {
        to_level(|t| t.wheel, direction);
    }
}
unsafe extern "C-unwind" fn moves(me: Receiver, dx: i32, dy: i32) {
    let inverted = psMouseInvert.get() & 1 != 0;
    unsafe { recorder(me) }.steer_two(dx, dy, |c, share| c.turn = c.turn.mad(mouse(dx, dy, inverted), share));
}
unsafe extern "C-unwind" fn key_press(me: Receiver, which: i32) {
    unsafe { recorder(me) }.press(which);
}
unsafe extern "C-unwind" fn key_release(me: Receiver, which: i32) {
    unsafe { recorder(me) }.release(which);
}
unsafe extern "C-unwind" fn key_hold(me: Receiver, which: i32) {
    unsafe { recorder(me) }.steer(|t| t.key_hold, which, |c, share| {
        let (push, turn) = key(which);
        c.push = c.push.mad(push, share);
        c.turn = c.turn.mad(turn, share);
    });
}
/// SAFETY: `me` is one of these, and only the main thread tells it something.
unsafe fn recorder<'a>(me: Receiver) -> &'a mut Recorder {
    unsafe { &mut *me.cast() }
}
type OfTable = unsafe extern "C-unwind" fn(Receiver, i32);
/// Something for the level, with the number of the key or button
fn to_level(what: fn(&Table) -> OfTable, which: i32) {
    // SAFETY: there is a level as long as its camera has effects.
    unsafe {
        let level = level_input::receiver();
        what(table(level))(level, which);
    }
}

#[repr(C)]
pub struct Recorder {
    /// It begins like every receiver.
    keys: &'static Table,
    is_over: Cell<bool>,
    file: Vec<u8>,
    /// What the file will hold
    written: Vec<u8>,
    /// `psHUD_Flags` and `psDeviceFlags`, which a picture changes for some frames
    interface_before: u32,
    drawn_before: u32,
    camera: FreeCamera,
    /// Of flying and turning: with shift, as it is, with alt and with control
    speeds: [[f32; 2]; 4],
    /// The keys are not for the camera.
    is_blocked: bool,
    /// Who began it gets some of the keys too.
    is_shared: bool,
    /// All keys are for the level.
    for_level: bool,
    boundary: Option<f32>,
    views: i32,
    picture: bool,
    map: bool,
    cube: bool,
    /// Of the picture, the map or the cube
    stage: u32,
    /// -1: the whole level in one picture
    map_part: i32,
    map_box: Box3,
}

impl Recorder {
    /// `takes_keys`: the keys are not for the camera. `boundary`: how far from the player it may go. It starts behind the player then,
    /// and who began it gets some of the keys.
    pub(crate) fn new(file: &[u8], takes_keys: bool, boundary: Option<f32>) -> Box<Self> {
        // SAFETY: the settings of the game stay.
        let lines = unsafe { &*engine_cpp::settings() }.lines();
        let s = Section::new(&lines, c"demo_record");
        let speeds = [(c"speed0", c"ang_speed0"), (c"speed1", c"ang_speed1"), (c"speed2", c"ang_speed2"), (c"speed3", c"ang_speed3")]
            .map(|(fly, turn)| [s.float(fly), s.float(turn)]);
        // SAFETY: the device stays.
        let view = unsafe { (*data()).numbers.view };
        wanted()[0].set = 0;
        let new = Box::new(Recorder {
            keys: &KEYS,
            is_over: Cell::new(false),
            file: file.to_vec(),
            written: vec![],
            interface_before: 0,
            drawn_before: 0,
            camera: FreeCamera::new(&view, boundary.is_some()),
            speeds,
            is_blocked: takes_keys,
            is_shared: boundary.is_some(),
            for_level: false,
            boundary,
            views: 0,
            picture: false,
            map: false,
            cube: false,
            stage: 0,
            map_part: -1,
            map_box: Box3::default(),
        });
        recording().push(&raw const *new as usize);
        owner::capture(new.receiver());
        xr_rs_cursor_show(false); // The mouse moves the camera.
        new
    }
    fn receiver(&self) -> Receiver {
        core::ptr::from_ref(self).cast_mut().cast()
    }
    pub(crate) fn is_over(&self) -> bool {
        self.is_over.get()
    }
    pub(crate) fn stop(&self) {
        self.is_over.set(true);
        let me = &raw const *self as usize;
        recording().retain(|&one| one != me);
    }

    fn hide_interface(&mut self) {
        self.interface_before = psHUD_Flags.get();
        psHUD_Flags.set(0);
    }
    fn show_interface(&self) {
        psHUD_Flags.set(self.interface_before);
    }
    /// 1 a side of a cube, 3 the map
    fn named(kind: u32, name: String) {
        let name = CString::new(name).unwrap_or_default();
        unsafe { card::picture_named(kind, name.as_ptr()) }
    }
    fn press(&mut self, key: i32) {
        if self.is_blocked {
            match key {
                dik::PAUSE => pause_or_go_on(),
                dik::GRAVE => console_window::show(),
                dik::ESCAPE => execute("main_menu on"),
                _ => {}
            }
            return;
        }
        // Control on the right for keyboards without a number pad
        let is_switch = matches!(key, dik::MULTIPLY | dik::RCONTROL) || (key == dik::TAB && self.is_shared);
        self.for_level ^= is_switch;
        if self.for_level {
            if self.is_shared {
                xr_rs_cursor_show(true);
            }
            return to_level(|t| t.key_press, key);
        }
        xr_rs_cursor_show(false);
        if key == dik::TAB && self.is_shared {
            return to_level(|t| t.key_press, key); // so that it knows
        }
        match key {
            dik::GRAVE => console_window::show(),
            dik::ESCAPE => {
                self.stop();
                if self.is_shared {
                    xr_rs_cursor_show(true);
                    to_level(|t| t.key_press, key);
                }
            }
            dik::RETURN => {
                if put_player(&self.camera.camera) {
                    self.stop();
                }
            }
            dik::PAUSE => pause_or_go_on(),
            _ => {}
        }
        if crate::editor::is_shown() {
            return;
        }
        match key {
            dik::SPACE => {
                let view = self.camera.camera.invert();
                self.written.extend(view.rows().iter().flatten().flat_map(|v| v.to_le_bytes()));
                self.views += 1;
            }
            dik::BACK => {
                self.cube = true;
                self.stage = 0;
            }
            dik::F11 => {
                self.map_part = if owner::held(dik::LCONTROL) { 0 } else { -1 };
                self.bound_map();
                self.map = true;
                self.stage = 0;
            }
            dik::F12 => {
                self.picture = true;
                self.stage = 0;
            }
            _ => {}
        }
    }

    fn release(&self, key: i32) {
        if !self.is_blocked && (self.for_level || (key == dik::F12 && self.is_shared)) {
            to_level(|t| t.key_release, key);
        }
    }

    /// Something for the level or for the camera. The latter moves by real time however fast the game's goes.
    fn steer(&mut self, for_level: fn(&Table) -> OfTable, which: i32, by: impl FnOnce(&mut FreeCamera, f32)) {
        if self.is_blocked {
            return;
        }
        if self.for_level {
            return to_level(for_level, which);
        }
        by(&mut self.camera, 1.0 / speed_of_game());
    }
    fn steer_two(&mut self, dx: i32, dy: i32, by: impl FnOnce(&mut FreeCamera, f32)) {
        if self.is_blocked {
            return;
        }
        if self.for_level {
            // SAFETY: as [`to_level`]
            return unsafe {
                let level = level_input::receiver();
                (table(level).moves)(level, dx, dy)
            };
        }
        by(&mut self.camera, 1.0 / speed_of_game());
    }

    /// The part of the level that the next picture shows. Returns the level's name.
    fn bound_map(&mut self) -> String {
        self.map_box = level_space::bounds();
        if let Some(map) = the_level::config().map(|config| map_doors::Section(config, c"level_map")).filter(|map| map.is_there()) {
            let bounds = map.rect(c"bound_rect");
            (self.map_box.min.x, self.map_box.min.z) = (bounds.x1, bounds.y1);
            (self.map_box.max.x, self.map_box.max.z) = (bounds.x2, bounds.y2);
        }
        self.map_box = quarter(&self.map_box, self.map_part);
        the_level::name_of_now()
    }

    /// `MakeScreenshotFace`
    fn take_picture(&mut self) {
        match self.stage {
            0 => self.hide_interface(),
            1 => {
                unsafe { card::screenshot_now() };
                self.show_interface();
                self.picture = false;
            }
            _ => {}
        }
        self.stage += 1;
    }

    /// `MakeLevelMapProcess`
    fn take_map(&mut self) {
        self.stage += 1;
        if self.stage == 1 {
            self.hide_interface();
            self.drawn_before = psDeviceFlags.get();
            return psDeviceFlags.set(flags::rsClearBB | flags::rsDrawStatic);
        }
        let (at, view, project) = from_above(&self.map_box);
        psHUD_Flags.set(0);
        // SAFETY: the device stays, and this is the main thread.
        unsafe {
            let n = &raw mut (*data()).numbers;
            ((*n).direction, (*n).top, (*n).right) = (v(0.0, -1.0, 0.0), v(0.0, 0.0, 1.0), v(1.0, 0.0, 0.0));
            ((*n).position, (*n).view, (*n).project) = (at, view, project);
        }
        if self.stage != MAP_AFTER + 1 {
            return;
        }
        let level = the_level::name_of_now();
        let name = match self.map_part {
            -1 => format!("map_{level}"),
            part => format!("map_{level}#{part}"),
        };
        if self.map_part != -1 {
            self.map_part += 1;
            if self.map_part != 4 {
                self.bound_map();
                self.stage -= NEXT_QUARTER;
            }
        }
        Self::named(3, name);
        if matches!(self.map_part, -1 | 4) {
            self.show_interface();
            psDeviceFlags.set(self.drawn_before);
            self.map = false;
            self.map_part = -1;
        }
    }

    /// `MakeCubeMapFace`. Each side is seen one frame before its picture is taken.
    fn take_cube(&mut self, frame: &mut Seen) {
        let stage = self.stage as usize;
        if (1..=SIDES.len()).contains(&stage) {
            Self::named(1, stage.to_string());
        }
        if let Some(&(direction, up)) = SIDES.get(stage) {
            (frame.camera.dir, frame.camera.up) = (direction, up);
        } else if stage == SIDES.len() {
            (frame.camera.dir, frame.camera.up) = (self.camera.camera.k, self.camera.camera.j);
        }
        if stage == 0 {
            self.hide_interface();
        } else if stage == SIDES.len() {
            self.show_interface();
            self.cube = false;
        }
        self.stage += 1;
    }

    /// `ProcessCam`. True if it flew.
    pub(crate) fn frame(&mut self, dt: f32, frame: &mut Seen) -> bool {
        frame.is_apart = false;
        if self.map && !self.picture {
            self.take_map();
            frame.is_apart = true;
            return false;
        }
        if self.cube && !self.picture {
            self.take_cube(frame);
            frame.camera.at = self.camera.camera.c;
            frame.camera.aspect = 1.0;
            return false;
        }
        let flies = !self.picture;
        if flies {
            if owner::held(dik::F1) {
                show_help(self.views);
            }
            let keys = [(dik::LSHIFT, 0), (dik::LALT, 2), (dik::LCONTROL, 3)];
            let speed = keys.into_iter().find(|&(key, _)| owner::held(key)).map_or(1, |(_, speed)| speed);
            let [speed, turn_speed] = self.speeds[speed];
            let [place, look] = &mut *wanted();
            self.camera.fly(dt, speed, turn_speed, self.boundary, place, look);
        } else {
            self.take_picture();
        }
        let camera = &self.camera.camera;
        (frame.camera.at, frame.camera.dir, frame.camera.up) = (camera.c, camera.k, camera.j);
        flies
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop();
        owner::release(self.receiver());
        #[cfg(windows)]
        crate::engine_core::files::write_whole(&self.file, false, &self.written);
    }
}

fn pause_or_go_on() {
    // SAFETY: this is the main thread.
    unsafe { engine_device::pause_now(!engine_device::is_paused(), true, true) };
}
fn speed_of_game() -> f32 {
    engine_cpp::clock_of(engine_cpp::Which::Game).speed
}

/// The keys, on the screen, and how many views there are
fn show_help(views: i32) {
    // SAFETY: this is the main thread, and the font stays.
    let font = unsafe { &mut *crate::loading_screen::font() };
    font.pen.color = 0xffff_0000;
    font.pen.align = Align::Center;
    font.go_to(0.0, -0.05);
    font.write(b"RECORDING");
    font.write(format!("Key frames count: {views}").as_bytes());
    font.pen.align = Align::Left;
    font.go_to(-0.2, 0.05);
    for key in ["SPACE", "BACK", "ESC", "F11", "LCONTROL+F11", "F12"] {
        font.write(key.as_bytes());
    }
    font.go_to(0.0, 0.05);
    for what in ["= Append Key", "= Cube Map", "= Quit", "= Level Map ScreenShot", "= Level Map ScreenShot(High Quality)", "= ScreenShot"] {
        font.write(what.as_bytes());
    }
}

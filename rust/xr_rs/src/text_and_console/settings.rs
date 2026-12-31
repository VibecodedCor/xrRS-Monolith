//! Tables of what the player can set: a value that C++ and Rust share, how it starts, and the console commands that
//! set it. [`settings!`] makes them, for `graphics/settings.rs` and others.

use std::cell::UnsafeCell;
use std::ffi::{c_char, c_void, CStr};
use std::ptr::{null, null_mut};

/// A value that C++ reads and writes as a variable of its own, in any thread and without a lock.
#[repr(transparent)]
pub struct Setting<T>(UnsafeCell<T>);
unsafe impl<T: Copy + Send> Sync for Setting<T> {}

impl<T: Copy> Setting<T> {
    pub const fn new(value: T) -> Self {
        Self(UnsafeCell::new(value))
    }
    pub fn get(&self) -> T {
        unsafe { self.0.get().read_volatile() }
    }
    pub const fn as_ptr(&self) -> *mut T {
        self.0.get()
    }
    pub fn set(&self, value: T) {
        unsafe { self.0.get().write_volatile(value) }
    }
    const fn command(&self, name: &'static CStr, takes: Takes) -> Command {
        Command::new(name, self.0.get().cast(), takes)
    }
}

/// `xr_token`: a word for a number. The last one of a list has none.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Choice {
    pub name: *const c_char,
    pub id: i32,
}
unsafe impl Sync for Choice {}
unsafe impl Send for Choice {}

/// With the last one, so `N` is one more than there are
pub const fn choices<const N: usize, const M: usize>(all: [(&'static CStr, i32); M]) -> [Choice; N] {
    assert!(N == M + 1);
    let mut list = [Choice { name: null(), id: 0 }; N];
    let mut i = 0;
    while i < M {
        list[i] = Choice { name: all[i].0.as_ptr(), id: all[i].1 };
        i += 1;
    }
    list
}

/// What a command lets its value be
#[derive(Clone, Copy)]
pub enum Takes {
    /// It has none
    Nothing,
    Float([f32; 1], [f32; 1]),
    Three([f32; 3], [f32; 3]),
    Four([f32; 4], [f32; 4]),
    Int([i32; 1], [i32; 1]),
    /// These bits on or off
    Switch(u32),
    Choice(&'static [Choice]),
    /// A choice of what there is on this computer. It must not use the console, which waits for it.
    Found(fn() -> *const Choice),
    /// Red, green, blue and opacity, from 0 to 255
    Color,
    /// With its end it has this many bytes. Large letters stay.
    Text(u32),
}

/// What is suggested for a command, and whether what the player gave it lately comes after that
pub struct Tips(pub Vec<Vec<u8>>, pub bool);

/// A command, which has a value, does something, or both
pub struct Command {
    pub name: &'static CStr,
    pub value: *mut c_void,
    pub takes: Takes,
    /// In place of giving the value what was typed
    pub run: Option<fn(&'static Command, &[u8])>,
    /// After its value was told, also for the file of settings
    pub told: Option<fn()>,
    /// Its value, if not as others
    pub text: Option<fn() -> Vec<u8>>,
    /// What may be typed, if not what the value says
    pub about: Option<&'static str>,
    /// What can be had of the choices, for menus and suggestions; the others are understood too. It must not use the
    /// console, which waits for it.
    pub list: Option<fn() -> *const Choice>,
    /// The lines that go to the file of settings, if not its name and value
    pub saved: Option<fn() -> Vec<u8>>,
    /// Suggestions, if not those of its value. True: two spaces are behind its name.
    pub tips: Option<fn(bool) -> Tips>,
    /// Runs without arguments too. Then it does not remember any.
    pub alone: bool,
    /// Its arguments keep their large letters.
    pub as_typed: bool,
}
unsafe impl Sync for Command {}

impl Command {
    pub const fn new(name: &'static CStr, value: *mut c_void, takes: Takes) -> Self {
        let as_typed = matches!(takes, Takes::Text(_));
        Self { name, value, takes, run: None, told: None, text: None, about: None, list: None, saved: None, tips: None, alone: false, as_typed }
    }
    /// One without a value
    pub const fn does(name: &'static CStr, run: fn(&'static Command, &[u8])) -> Self {
        Self { run: Some(run), alone: true, ..Self::new(name, null_mut(), Takes::Nothing) }
    }
    pub const fn runs(self, run: fn(&'static Command, &[u8])) -> Self {
        Self { run: Some(run), ..self }
    }
    pub const fn when_told(self, told: fn()) -> Self {
        Self { told: Some(told), ..self }
    }
    pub const fn about(self, about: &'static str) -> Self {
        Self { about: Some(about), ..self }
    }
    pub const fn not_saved(self) -> Self {
        self.saved(Vec::new)
    }
    pub const fn saved(self, saved: fn() -> Vec<u8>) -> Self {
        Self { saved: Some(saved), ..self }
    }
    pub const fn text(self, text: fn() -> Vec<u8>) -> Self {
        Self { text: Some(text), ..self }
    }
    pub const fn tips(self, tips: fn(bool) -> Tips) -> Self {
        Self { tips: Some(tips), ..self }
    }
    pub const fn as_typed(self) -> Self {
        Self { as_typed: true, ..self }
    }
    pub const fn not_alone(self) -> Self {
        Self { alone: false, ..self }
    }
}

/// A line for the log
pub fn say(line: impl Into<Vec<u8>>) {
    crate::configs::log(&line.into());
}
/// Closes the console.
pub use super::console_window::hide;
pub use super::console_ffi::execute;

// So that a command fits its value
impl Setting<f32> {
    pub const fn float(&self, name: &'static CStr, min: f32, max: f32) -> Command {
        self.command(name, Takes::Float([min], [max]))
    }
}
impl Setting<[f32; 3]> {
    /// One of the three
    pub const fn at(&'static self, i: usize) -> &'static Setting<f32> {
        assert!(i < 3);
        // SAFETY: a setting is as its value is.
        unsafe { &*self.0.get().cast::<Setting<f32>>().add(i) }
    }
    pub const fn three(&self, name: &'static CStr, min: [f32; 3], max: [f32; 3]) -> Command {
        self.command(name, Takes::Three(min, max))
    }
}
impl Setting<[f32; 4]> {
    pub const fn four(&self, name: &'static CStr, min: [f32; 4], max: [f32; 4]) -> Command {
        self.command(name, Takes::Four(min, max))
    }
}
impl Setting<i32> {
    pub const fn int(&self, name: &'static CStr, min: i32, max: i32) -> Command {
        self.command(name, Takes::Int([min], [max]))
    }
}
impl Setting<u32> {
    pub const fn int(&self, name: &'static CStr, min: i32, max: i32) -> Command {
        self.command(name, Takes::Int([min], [max]))
    }
    pub const fn color(&self, name: &'static CStr) -> Command {
        self.command(name, Takes::Color)
    }
    pub const fn switch(&self, name: &'static CStr, bits: u32) -> Command {
        self.command(name, Takes::Switch(bits))
    }
    pub const fn choice(&self, name: &'static CStr, list: &'static [Choice]) -> Command {
        self.command(name, Takes::Choice(list))
    }
}

impl<const N: usize> Setting<[u8; N]> {
    pub const fn text(&self, name: &'static CStr) -> Command {
        self.command(name, Takes::Text(N as u32))
    }
}

/// A variable of a table, by name, for the programs that compare it with the C++ of before
#[cfg(not(windows))]
pub struct Named(pub &'static str, pub *mut c_void, pub usize);
#[cfg(not(windows))]
unsafe impl Sync for Named {}

/// Number `at` of all in a table: 0 the renderer's, 1 the main engine's, 2 the game's. Null behind the last one
#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_setting(table: usize, at: usize, name: &mut [u8; 64], size: &mut usize) -> *mut c_void {
    let table = [crate::graphics::settings::ALL, crate::engine_settings::ALL, crate::game_settings::ALL][table];
    let Some(Named(called, value, bytes)) = table.get(at) else { return null_mut() };
    name[..called.len()].copy_from_slice(called.as_bytes());
    name[called.len()] = 0;
    *size = *bytes;
    *value
}

/// ```text
/// settings! {
///     COMMANDS;                                             // the name of the table
///     name_in_cpp: f32 = 1.0 => c"command" float(0.0, 2.0); // any number of commands
/// }
/// ```
/// The variables have their names for C++ only where the game runs. On the other system test programs have variables of
/// the same names.
macro_rules! settings {
    ($(#[$about:meta])* $table:ident; $($name:ident: $t:ty = $first:expr $(=> $command:literal $kind:ident($($limits:tt)*))*;)*) => {
        $(#[cfg_attr(windows, no_mangle)]
        #[allow(non_upper_case_globals)]
        pub static $name: $crate::text_and_console::settings::Setting<$t> = $crate::text_and_console::settings::Setting::new($first);)*
        #[cfg(not(windows))]
        pub static ALL: &[$crate::text_and_console::settings::Named] =
            &[$($crate::text_and_console::settings::Named(stringify!($name), (&raw const $name).cast_mut().cast(), size_of::<$t>()),)*];
        $(#[$about])*
        pub static $table: &[$crate::text_and_console::settings::Command] = &[$($($name.$kind($command, $($limits)*),)*)*];
    };
}
pub(crate) use settings;

//! What shaders and all they are made of ask of the engine while they are made: the graphics card, the compiler, the lanes of the
//! shader bus, the Lua of the `.s` scripts and the log. There is one of it, which C++ gives before anything is made.

use super::constant_table::Name;
use super::options::Options;
use super::shader_code::Code;
use super::shader_compile::Macro;
use super::textures;
use super::values::{Lane, World};
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::objects::{Answer, Device1};
use crate::gpu::dx11::reflection::Reflection;
use crate::gpu::dx11::screen::Screen;
use crate::scripts::lua::State;
use core::cell::Cell;
use core::ffi::{c_char, c_void, CStr};
use core::sync::atomic::{AtomicPtr, Ordering};
use std::ffi::CString;

/// `XrRsShaderJobText`: a text to compile
#[repr(C)]
pub struct Job {
    /// Of the shader, for the log and the files that are kept
    pub name: *const c_char,
    pub text: *const u8,
    pub size: u32,
    pub option_count: u32,
    pub entry: *const c_char,
    pub target: *const c_char,
    pub options: *const Macro,
    /// Gets what is made
    pub code: *mut Code,
}

/// `XrRsShaderEngine`
#[repr(C)]
pub struct Engine {
    pub(crate) screen: *const Screen,
    pub(crate) options: *const Options,
    /// What is made now is for the hands of the player. [`Engine::in_hands`] knows better.
    pub(crate) hands: unsafe extern "C" fn() -> bool,
    pub textures: extern "C" fn() -> &'static textures::Host,
    /// In an entry of the store of names, in bytes: a pointer to its text
    pub text_at: usize,
    /// The entry of a text
    pub entry: unsafe extern "C" fn(text: *const c_char) -> *const u8,
    /// A `shared_str` with this text, which is counted there from then on
    pub name: unsafe extern "C" fn(text: *const c_char, to: *mut Name),
    pub reflect: unsafe extern "C" fn(code: *const c_void, size: usize, to: *mut Reflection) -> Answer,
    /// An `ID3DBlob`: how the vertices lie that a vertex shader reads
    pub signature: unsafe extern "C-unwind" fn(code: *const c_void, size: usize) -> Object,
    pub compile: unsafe extern "C-unwind" fn(job: &Job) -> Answer,
    /// Writes a shader into a file that people can read, if the player wants that
    pub show: unsafe extern "C-unwind" fn(kind: u32, name: *const c_char, code: *const c_void, size: usize),
    /// Tells once why the shader bus does not take a constant
    pub refuse: unsafe extern "C" fn(name: *const c_char, why: *const c_char),
    pub declare: unsafe extern "C" fn(name: *const c_char, rows: u32, whole: u32, to: *mut Lane) -> u32,
    /// A pass that reads this picture of the shader bus is there now, or is gone: its target is kept for that long
    pub count_picture: unsafe extern "C" fn(name: *const c_char, there: bool),
    /// Where the values for shaders are, as they are now
    pub world: unsafe extern "C-unwind" fn() -> *mut World,
    /// A new Lua with its libraries, or null
    pub open_lua: unsafe extern "C-unwind" fn() -> *mut State,
    pub close_lua: unsafe extern "C-unwind" fn(*mut State),
    /// Of the level that is played, or null
    pub level: unsafe extern "C" fn() -> *const c_char,
    pub log: unsafe extern "C-unwind" fn(text: *const c_char),
    /// Something that cannot be. Does not come back.
    pub fatal: unsafe extern "C-unwind" fn(what: *const c_char, answer: Answer),
    /// Ends the game with a text for the player.
    pub quit: unsafe extern "C-unwind" fn(why: *const c_char),
}
const _: () = assert!(size_of::<Engine>() == 168 && size_of::<Job>() == 56);
// SAFETY: C++ made it for all threads.
unsafe impl Sync for Engine {}

pub(super) const FAIL: Answer = 0x8000_4005_u32 as i32; // E_FAIL

static ENGINE: AtomicPtr<Engine> = AtomicPtr::new(core::ptr::null_mut());

/// # Safety
/// It stays as it is until the game ends.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_shader_engine(engine: *const Engine) {
    ENGINE.store(engine.cast_mut(), Ordering::Release);
}
/// Only after C++ gave it
pub(crate) fn engine() -> &'static Engine {
    // SAFETY: as `xr_rs_shader_engine` says
    unsafe { ENGINE.load(Ordering::Acquire).as_ref() }.expect("the engine comes first")
}

thread_local! {
    /// What this thread makes a shader for, if a model said so
    static MODEL: Cell<Option<(i32, bool)>> = const { Cell::new(None) };
}
/// Makes shaders for a model: how many bones a vertex has, less than 0: none, and whether it is for the hands of the player.
pub(super) fn for_model<R>(bones: i32, in_hands: bool, work: impl FnOnce() -> R) -> R {
    struct Before(Option<(i32, bool)>);
    impl Drop for Before {
        fn drop(&mut self) {
            MODEL.set(self.0);
        }
    }
    let _before = Before(MODEL.replace(Some((bones, in_hands))));
    work()
}

impl Engine {
    /// How many bones a vertex has of what is made now, less than 0: none
    pub(super) fn bones(&self) -> i32 {
        MODEL.get().map_or(-1, |model| model.0)
    }
    /// Whether what is made now is for the hands of the player
    pub(super) fn in_hands(&self) -> bool {
        // SAFETY: it only looks.
        MODEL.get().map_or_else(|| unsafe { (self.hands)() }, |model| model.1)
    }
    pub(super) fn device(&self) -> Device1 {
        // SAFETY: shaders are made only while there is a graphics card.
        unsafe { (*self.screen).device }
    }
    pub(crate) fn options(&self) -> &Options {
        // SAFETY: it stays, and changes only with the renderer.
        unsafe { &*self.options }
    }
    /// Who made the graphics card, and its level (`D3D_FEATURE_LEVEL_`)
    pub(super) fn card(&self) -> [u32; 2] {
        // SAFETY: as above
        unsafe { [(*self.screen).vendor, (*self.screen).feature_level] }
    }
    pub(crate) fn say(&self, text: impl Into<Vec<u8>>) {
        let text = CString::new(text).unwrap_or_default();
        // SAFETY: a text
        unsafe { (self.log)(text.as_ptr()) }
    }
    pub(crate) fn stop(&self, what: impl Into<Vec<u8>>) {
        let what = CString::new(what).unwrap_or_default();
        // SAFETY: a text
        unsafe { (self.fatal)(what.as_ptr(), FAIL) }
    }
    /// Of an entry in the store of names
    pub(super) unsafe fn text<'a>(&self, entry: *const u8) -> &'a CStr {
        if entry.is_null() { c"" } else { CStr::from_ptr(*entry.add(self.text_at).cast()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_within_a_model() {
        for_model(3, true, || {
            for_model(-1, false, || assert_eq!(MODEL.get(), Some((-1, false))));
            assert_eq!(MODEL.get(), Some((3, true)));
        });
        assert_eq!(MODEL.get(), None);
    }
}

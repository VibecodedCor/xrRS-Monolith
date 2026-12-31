//! What stands for [`program`](super::program) in a test program, which has none of the game's files, threads and logs

use core::ffi::c_char;

pub struct Core {
    pub frame: u32,
    pub line: *mut c_char,
}
pub static mut CORE: Core = Core { frame: 0, line: c"".as_ptr().cast_mut() };

impl Core {
    pub(crate) fn hide_names(&mut self) {}
}
pub(crate) fn begin(_name: &[u8], _folders: Option<&[u8]>) {
    unimplemented!()
}
pub unsafe fn core_destroy(_me: *mut Core) {}
pub fn random() -> &'static crate::math::random::Shared {
    static RANDOM: crate::math::random::Shared = crate::math::random::Shared::new(1);
    &RANDOM
}
pub unsafe extern "C-unwind" fn modded_exes_name() -> *const c_char {
    c"".as_ptr()
}
pub unsafe extern "C-unwind" fn modded_exes_date() -> *const c_char {
    c"".as_ptr()
}
pub fn user_name() -> *const c_char {
    c"".as_ptr()
}

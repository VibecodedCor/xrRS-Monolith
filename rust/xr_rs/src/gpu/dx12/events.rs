//! Names of parts of a frame for tools: none yet. And what is said to the player.

use super::objects::Object;

/// # Safety
/// For all of these: a name ends with a zero.
pub unsafe fn is_heard(_annotation: Object) -> bool {
    false
}
/// Whether somebody was told of it
/// # Safety
/// See [`is_heard`]
pub unsafe fn begin(_annotation: Object, _name: *const u16) -> bool {
    false
}
/// # Safety
/// See [`is_heard`]
pub unsafe fn end(_annotation: Object) {}

pub fn say(what: &str) {
    #[cfg(test)]
    eprintln!("{what}");
    #[cfg(not(test))]
    crate::engine_core::say::say(what);
}
pub fn stop(why: &str) -> ! {
    #[cfg(test)]
    panic!("{why}");
    #[cfg(not(test))]
    crate::crash::fatal(why);
}

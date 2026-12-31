//! Names that the engine has once and keeps until the program ends (`shared_str`), in objects of scripts.

use super::bind::offer::Text;
use crate::configs::{shared, SharedStr};
use core::ffi::CStr;

/// `shared_str`
#[derive(Clone)]
#[repr(C)]
pub struct Name(SharedStr);

impl Default for Name {
    fn default() -> Self {
        Self::NONE
    }
}

impl Name {
    pub const NONE: Self = Self(SharedStr::NULL);

    pub unsafe fn of(text: Text) -> Self {
        let mut name = Self::NONE;
        name.set(text);
        name
    }

    pub unsafe fn set(&mut self, text: Text) {
        let name = if text.0.is_null() { SharedStr::NULL } else { shared(CStr::from_ptr(text.0).to_bytes()) };
        self.0 = name;
    }

    /// Without a letter
    pub unsafe fn no_letters() -> Self {
        Self::of(Text(c"".as_ptr()))
    }

    pub fn text(&self) -> Text {
        Text(self.0.c_text())
    }
}

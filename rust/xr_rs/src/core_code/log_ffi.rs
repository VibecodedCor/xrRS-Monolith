//! C interface of [`super::log`], for `src/xrCore/log.cpp`. The game has one
//! log. All of it can be called from every thread and at any time.

use super::log::{File, Listener, Log};
use core::ffi::{c_char, CStr};

pub(crate) static LOG: Log = Log::new();


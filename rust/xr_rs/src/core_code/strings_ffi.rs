//! C interface of [`super::strings`], for `src/xrCore/xrstring.cpp`.

use super::strings::{Make, Strings};

/// # Safety
/// `make` writes to its node only (`node_size` bytes), and does not call the store.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_strings_new(node_size: u32, make: Make) -> *mut Strings {
    Box::into_raw(Box::new(Strings::new(node_size as usize, make)))
}


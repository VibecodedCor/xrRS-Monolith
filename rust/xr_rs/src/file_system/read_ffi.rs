//! What is read from the data of an `IReader` with its fields: [`crate::engine_core::streams`] and the scripts
//!
//! Damaged data does not stop the readers in memory: see the `any_` functions of [`crate::core_code::stream::Reader`].

use core::ffi::c_char;
use core::{ptr, slice};

use crate::core_code::stream::Reader;

/// The reader with the fields of an `IReader`; puts the position back where `f` leaves it.
///
/// # Safety
/// `data` has `size` bytes, or is null. `last_pos` may be null.
pub(crate) unsafe fn with_reader<'a, R>(data: *const u8, size: i32, pos: *mut i32, last_pos: *mut u32, f: impl FnOnce(&mut Reader<'a>) -> R) -> R {
    let data = match usize::try_from(size) {
        Ok(len) if len != 0 && !data.is_null() => slice::from_raw_parts(data, len),
        _ => &[],
    };
    let last = if last_pos.is_null() { 0 } else { *last_pos };
    let Ok(mut reader) = Reader::at(data, *pos, last) else { unreachable!("an int is never too large") };
    let result = f(&mut reader);
    *pos = reader.tell();
    if !last_pos.is_null() {
        *last_pos = reader.last_pos();
    }
    result
}

unsafe fn hand_out(text: &[u8], start: *mut *const c_char, len: *mut u32) {
    *start = text.as_ptr().cast();
    *len = text.len() as u32;
}

/// `IReader::r_stringZ`. `start` points into the data. If the data ends before a zero comes, the
/// position is behind the end.
///
/// # Safety
/// `data` must point to `size` bytes; the other pointers must be valid.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_read_text(data: *const u8, size: i32, pos: *mut i32, start: *mut *const c_char, len: *mut u32) {
    hand_out(with_reader(data, size, pos, ptr::null_mut(), |r| r.any_string_z()), start, len);
}

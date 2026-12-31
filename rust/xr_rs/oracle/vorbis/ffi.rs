//! The C interface of the decoder, for this rig alone. The engine calls the Rust from Rust.

#![allow(clippy::missing_safety_doc)]

use crate::vorbis::chain::Sound;
use crate::vorbis::{file::File, Fault, Odd};

#[repr(C)]
pub struct XrRsVorbisInfo {
    channels: i32,
    rate: i32,
    samples: i64,
    comments: u32,
    comment_len: u32,
    /// The first comment, as long as the file is open. Null without any.
    comment: *const u8,
}

/// Opens a file that is in memory and stays there until `xr_rs_vorbis_close`. Null if it cannot be
/// opened: then `bad` is 1 if the C++ cannot open it either, and 0 if the C++ has to do it. If it was opened, `bad` is 1 for
/// several sounds in one file.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_vorbis_open(data: *const u8, len: u32, info: *mut XrRsVorbisInfo, bad: *mut i32) -> *mut Sound<'static> {
    let data = if len == 0 { &[] } else { core::slice::from_raw_parts(data, len as usize) };
    match Sound::open(data) {
        Ok(file) => {
            *bad = (File::open(data).err() == Some(Fault::Unknown(Odd::SeveralSounds))) as i32;
            let file = Box::new(file);
            let comments = file.comments();
            *info = XrRsVorbisInfo {
                channels: file.info().channels as i32,
                rate: file.info().rate,
                samples: file.total(),
                comments: comments.count as u32,
                comment_len: comments.first.len() as u32,
                comment: if comments.count == 0 { core::ptr::null() } else { comments.first.as_ptr() },
            };
            Box::into_raw(file)
        }
        Err(fault) => {
            *bad = (fault == Fault::Bad) as i32;
            core::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_vorbis_close(file: *mut Sound<'static>) {
    if !file.is_null() {
        drop(Box::from_raw(file));
    }
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_vorbis_tell(file: *const Sound<'static>) -> i64 {
    (*file).position()
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_vorbis_seek(file: *mut Sound<'static>, sample: i64) -> i32 {
    (*file).seek(sample)
}

/// Writes at most `len` bytes. Returns how many, 0 at the end, or the number of an error.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_vorbis_read(file: *mut Sound<'static>, out: *mut u8, len: u32) -> i32 {
    (*file).read(core::slice::from_raw_parts_mut(out, len as usize))
}

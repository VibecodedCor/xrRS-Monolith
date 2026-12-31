//! The textures that the game reads before a level needs them, from `gamedata\configs\prefetch\textures.ltx`. Port of a part of
//! `IGame_Persistent::Prefetch` (`src/xrEngine/IGame_Persistent.cpp`).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::textures::{xr_rs_texture_prefetch, Host};
use crate::configs::Config;
use crate::file_system::game::{self, GameFiles};
use std::ffi::CString;

/// Calls `each` for every texture. A folder has those in its folders too: its mask fits a backslash as well.
fn wanted(config: &Config, files: &dyn GameFiles, mut each: impl FnMut(&[u8])) {
    let names = |section: &[u8]| config.section(section).map_or(&[][..], |s| s.lines()).iter().map(|line| line.first.text());
    for folder in names(b"prefetch_folders") {
        for file in files.list(b"$game_textures$", &[folder, b"\\*.dds"].concat()) {
            each(&file);
        }
    }
    names(b"prefetch_textures").for_each(each);
}

/// Another thread than that of the game may do it.
///
/// # Safety
/// See [`xr_rs_texture_prefetch`].
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_textures_read_ahead(host: &Host) {
    let files = game::files();
    let config = Config::of_file(&files.path_in(c"$game_config$", b"prefetch\\textures.ltx"));
    wanted(&config, files, |name| {
        if let Ok(name) = CString::new(name) {
            unsafe { xr_rs_texture_prefetch(host, name.as_ptr()) };
        }
    });
}

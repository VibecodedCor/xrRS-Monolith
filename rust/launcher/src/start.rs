//! Starting a game, and deleting the shaders that it has compiled.

use crate::games::{self, Engine, Game};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// Starts the engine, by itself or through Mod Organizer. What is returned ends with the game.
pub fn start(game: &Game, engine: &Engine, profile: &str) -> io::Result<Child> {
    let mut command = match &game.modpack {
        None => {
            let mut command = Command::new(&engine.program);
            command.args(engine.folders.iter().flat_map(|name| ["-fsltx", name])).current_dir(&game.folder);
            command
        }
        Some(pack) => {
            let mut command = Command::new(&pack.organizer);
            command.args(pack.arguments(profile, engine, &game.folder));
            command.current_dir(pack.organizer.parent().unwrap_or(&game.folder));
            command
        }
    };
    command.spawn()
}

/// The folder of settings, saves and compiled shaders: `$app_data_root$` of `fsgame.ltx`, or of the file that an `.fsltx`
/// beside the engine names
fn data_folder(game: &Path, engine: &Engine) -> Option<PathBuf> {
    let beside = engine.program.parent()?;
    let named = games::own_folders(&engine.program).or_else(|| engine.folders.clone());
    let ltx = named.map_or_else(|| game.join("fsgame.ltx"), |name| beside.join(name));
    let text = std::fs::read(&ltx).ok()?;
    let text = String::from_utf8_lossy(&text);
    let line = text.lines().find(|l| l.trim_start().starts_with("$app_data_root$"))?;
    let fields: Vec<&str> = line.split_once('=')?.1.split('|').map(str::trim).collect();
    let folder = match *fields.get(2)? {
        "$fs_root$" => ltx.parent()?.join(fields.get(3)?),
        whole => ltx.parent()?.join(whole).join(fields.get(3).copied().unwrap_or("")),
    };
    Some(folder)
}

/// Deletes the compiled shaders. The game makes them again. Gives the number of files.
pub fn clear_shaders(game: &Path, engine: &Engine) -> io::Result<usize> {
    let data = data_folder(game, engine).ok_or_else(|| io::Error::other("can't tell from fsgame.ltx where they are"))?;
    let cache = data.join("shaders_cache");
    // A link could lead to other files.
    match std::fs::symlink_metadata(&cache) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
        Ok(about) if !about.is_dir() => return Err(io::Error::other("shaders_cache is a link, so it was left alone")),
        Ok(_) => {}
    }
    fn count(folder: &Path) -> io::Result<usize> {
        let mut all = 0;
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            all += if entry.file_type()?.is_dir() { count(&entry.path())? } else { 1 };
        }
        Ok(all)
    }
    let files = count(&cache)?;
    std::fs::remove_dir_all(&cache)?;
    std::fs::create_dir(&cache)?;
    Ok(files)
}

/// Whether a program of this name runs
#[cfg(windows)]
pub fn is_running(name: &str) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    // SAFETY: the list is ours until it is closed, and `size` says how large an entry is.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if list == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry: PROCESSENTRY32W = core::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(list, &mut entry);
        let mut found = false;
        while more != 0 && !found {
            let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            found = String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case(name);
            more = Process32NextW(list, &mut entry);
        }
        CloseHandle(list);
        found
    }
}
#[cfg(not(windows))]
pub fn is_running(_: &str) -> bool {
    false
}

/// The drives that are built in or plugged in, without those of a network
#[cfg(windows)]
pub fn drives() -> Vec<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const FIXED: u32 = 3;
    // SAFETY: the name ends with a zero.
    let bits = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|n| bits >> n & 1 != 0)
        .map(|n| format!("{}:\\", (b'A' + n) as char))
        .filter(|d| unsafe { GetDriveTypeW(d.encode_utf16().chain([0]).collect::<Vec<u16>>().as_ptr()) } == FIXED)
        .map(PathBuf::from)
        .collect()
}
#[cfg(not(windows))]
pub fn drives() -> Vec<PathBuf> {
    std::env::var_os("XRRS_DRIVE").map(PathBuf::from).into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_shaders_go() {
        let game = crate::games::tests::folder("shaders");
        let engine = Engine { program: game.join("bin_rust/AnomalyDX11AVX.exe"), title: None, ours: true, folders: None };
        for folder in ["bin_rust", "appdata/shaders_cache/r4", "other/shaders_cache/r4/a.ps", "other/savedgames"] {
            std::fs::create_dir_all(game.join(folder)).unwrap();
        }
        std::fs::write(game.join("fsgame.ltx"), ";x\n$app_data_root$ = true | false | $fs_root$ | appdata/\n").unwrap();
        for file in ["appdata/shaders_cache/r4/1", "other/shaders_cache/r4/a.ps/1", "other/shaders_cache/2", "other/savedgames/s"] {
            std::fs::write(game.join(file), "").unwrap();
        }
        assert_eq!(clear_shaders(&game, &engine).unwrap(), 1);
        // An engine with an .fsltx has its own folder.
        let other = format!("$app_data_root$ = true | false | {}/other/\n", game.display());
        std::fs::write(game.join("fsgame_rust.ltx"), other).unwrap();
        std::fs::write(engine.program.with_extension("fsltx"), "../fsgame_rust.ltx\r\n").unwrap();
        assert_eq!(clear_shaders(&game, &engine).unwrap(), 2);
        assert_eq!(clear_shaders(&game, &engine).unwrap(), 0);
        // Another renderer beside it is told the same folder.
        let other = Engine { program: game.join("bin_rust/AnomalyDX12.exe"), folders: Some("../fsgame_rust.ltx".into()), ..engine };
        std::fs::write(game.join("other/shaders_cache/3"), "").unwrap();
        assert_eq!(clear_shaders(&game, &other).unwrap(), 1);
        assert!(game.join("other/savedgames/s").is_file());
    }
}

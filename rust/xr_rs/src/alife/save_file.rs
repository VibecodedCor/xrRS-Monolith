//! The file of a saved game: whether it can be written, and how a new one takes the place of the old one, which stays as long as the new
//! one is not whole on the disk. `can_save` and the end of `save` of `CALifeStorageManager`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

/// Programs that keep copies of files hold one for a moment.
const TRIES: u32 = 10;
const PAUSE: Duration = Duration::from_millis(30);
/// Room for a save that has grown since the old one
const SPARE: u64 = 8 * 1024 * 1024;
/// `ERROR_SHARING_VIOLATION`
const IN_USE: i32 = 32;

/// Until it works, but not for long
fn try_often<T>(mut act: impl FnMut() -> io::Result<T>, is_worth_it: impl Fn(&io::Error) -> bool) -> io::Result<T> {
    for _ in 1..TRIES {
        match act() {
            Err(error) if is_worth_it(&error) => sleep(PAUSE),
            done => return done,
        }
    }
    act()
}

/// `can_write`: how large it is now. One that is not there yet can be written.
fn size_if_writable(file: &Path) -> io::Result<u64> {
    let size = || OpenOptions::new().write(true).open(file)?.metadata().map(|about| about.len());
    match try_often(size, |error| cfg!(windows) && error.raw_os_error() == Some(IN_USE)) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(0),
        done => done,
    }
}

/// Why a game cannot be saved
#[derive(Debug, PartialEq)]
pub(super) enum Problem {
    /// The number of the file
    CannotWrite(usize),
    NoRoom,
}

/// `can_save`. `free`: how much room there is, if one knows
pub(super) fn check(files: &[&Path], free: Option<u64>) -> Result<(), Problem> {
    let mut needed = SPARE;
    for (i, file) in files.iter().enumerate() {
        needed += size_if_writable(file).map_err(|_| Problem::CannotWrite(i))?;
    }
    if free.is_some_and(|free| free < needed) { Err(Problem::NoRoom) } else { Ok(()) }
}

/// One that is not on the disk itself has failed.
fn write(file: &Path, data: &[u8]) -> io::Result<()> {
    let mut to = File::create(file)?;
    to.write_all(data)?;
    to.sync_all()
}

/// What became of the new save
#[derive(Debug, PartialEq)]
pub(super) enum Written {
    Yes,
    No,
    /// It is whole, but the old one could not be replaced.
    Beside(PathBuf),
}

/// Writes it beside the old one, which it then replaces. The path becomes no longer.
pub(super) fn replace(file: &Path, data: &[u8]) -> Written {
    let new = file.with_extension("new");
    if write(&new, data).is_err() {
        let _ = std::fs::remove_file(&new); // half a save helps nobody
        return Written::No;
    }
    if try_often(|| std::fs::rename(&new, file), |_| true).is_ok() {
        return Written::Yes;
    }
    // Whoever keeps the old one open may still let others write into it.
    if write(file, data).is_ok() {
        let _ = std::fs::remove_file(&new);
        return Written::Yes;
    }
    Written::Beside(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("xr_rs_save_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_new_save_replaces_the_old_one() {
        let folder = folder("new");
        let file = folder.join("a - quicksave.scop");
        assert_eq!(replace(&file, b"first"), Written::Yes);
        assert_eq!(replace(&file, b"2nd"), Written::Yes);
        assert_eq!(std::fs::read(&file).unwrap(), b"2nd");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_cannot_be_written_is_known_before() {
        let folder = folder("check");
        let (file, taken) = (folder.join("b.scop"), folder.join("c.scop"));
        std::fs::create_dir(&taken).unwrap(); // nobody can write into a folder
        assert_eq!(check(&[&file], None), Ok(()));
        assert_eq!(check(&[&file, &taken], None), Err(Problem::CannotWrite(1)));
        std::fs::write(&file, [0; 100]).unwrap();
        assert_eq!(check(&[&file], Some(SPARE + 99)), Err(Problem::NoRoom));
        assert_eq!(check(&[&file], Some(SPARE + 100)), Ok(()));
        // A save that fails leaves what is there.
        assert_eq!(replace(&taken, b"x"), Written::Beside(folder.join("c.new")));
        std::fs::remove_dir_all(folder).unwrap();
    }
}

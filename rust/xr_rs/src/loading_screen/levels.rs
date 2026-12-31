//! Which folders are levels, which one a name means, and which picture is shown while one loads. Port of a part of
//! `src/xrEngine/x_ray.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::engine;
use crate::file_system::game;
use crate::math::random::Random;
use std::sync::Mutex;

/// The files without which a folder is no level
const LEVEL_FILES: [&str; 4] = ["level", "level.ltx", "level.geom", "level.cform"];

/// `Level_Append`. `folder` ends with a backslash.
pub fn is_level(folder: &[u8], mut exists: impl FnMut(&[u8]) -> bool) -> bool {
    LEVEL_FILES.iter().all(|file| exists(&[folder, file.as_bytes()].concat()))
}

/// `gen_logo_name`: the picture of a level, counted from 0
pub fn logo_name(level: &[u8], number: i32) -> Vec<u8> {
    let mut name = [b"intro\\intro_", level].concat();
    if name.ends_with(b"\\") {
        name.pop();
    }
    name.push(b'_');
    name.extend(number.wrapping_add(1).to_string().bytes());
    name
}

/// How many pictures a level has
pub fn count_logos(level: &[u8], mut exists: impl FnMut(&[u8]) -> bool) -> i32 {
    (0..).take_while(|&i| exists(&logo_name(level, i))).count() as i32
}

/// A level's name as a folder
pub fn folder_of(level: &[u8]) -> Vec<u8> {
    let mut folder = level.to_vec();
    if !folder.ends_with(b"\\") {
        folder.push(b'\\');
    }
    folder
}

/// How many pictures a level has. `in_level`: those in the folder of the level that was entered count too.
fn count_pictures(folder: &[u8], in_level: bool) -> i32 {
    let files = game::files();
    count_logos(folder, |name| {
        let name = [name, b".dds"].concat();
        files.exists(Some(c"$game_textures$"), &name) || (in_level && files.exists(Some(c"$level$"), &name))
    })
}

struct List {
    folders: Vec<Vec<u8>>,
    entered: Option<usize>,
    /// Of the level that was entered
    picture: Vec<u8>,
    /// Chosen before a level is entered: its folder and the picture
    early: (Vec<u8>, Vec<u8>),
}

/// The levels, and which picture the loading screen shows. A thread that loads a level uses it too.
pub struct Levels {
    list: Mutex<List>,
}

impl Levels {
    pub(super) const fn new() -> Self {
        Levels { list: Mutex::new(List { folders: Vec::new(), entered: None, picture: Vec::new(), early: (Vec::new(), Vec::new()) }) }
    }

    fn list(&self) -> std::sync::MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(|broken| broken.into_inner())
    }

    /// `Level_Scan`. The folders end with a backslash.
    pub(super) fn scan(&self) {
        let exists = |file: &[u8]| game::files().exists(Some(c"$game_levels$"), file);
        let mut found = engine::folders();
        found.retain(|folder| is_level(folder, exists));
        self.list().folders = found;
    }

    /// `Level_ID`
    pub(super) fn find(&self, name: &[u8]) -> Option<usize> {
        let folder = [name, b"\\"].concat();
        self.list().folders.iter().position(|f| f.eq_ignore_ascii_case(&folder))
    }

    /// `Level_Set`. If pictures are shown early, the one that is there already stays.
    /// Returns the picture that is to be shown from now on.
    pub(super) fn enter(&self, number: usize, early: bool) -> Option<Vec<u8>> {
        let picture = {
            let mut list = self.list();
            let Some(folder) = list.folders.get(number).cloned() else { return None };
            if list.entered != Some(number) {
                engine::enter(&folder);
                list.entered = Some(number);
                let count = count_pictures(&folder, true);
                list.picture = match count {
                    0 if early => Vec::new(),
                    0 => logo_name(&folder, 0), // there is none with this name
                    _ => logo_name(&folder, engine::random().rand_i_range(0, count)),
                };
            }
            let is_there = early && list.early.0.eq_ignore_ascii_case(&folder) && !list.early.1.is_empty();
            if is_there { list.early.1.clone() } else { list.picture.clone() }
        };
        (early || !picture.is_empty()).then_some(picture)
    }

    /// `LoadScreenSetLevelLogo`: a picture for a level that will be entered. Entering it draws the same number, so
    /// none is drawn here. `None`: nothing changes.
    pub(super) fn choose_early(&self, level: &[u8]) -> Option<Vec<u8>> {
        let mut random = Random::new(engine::random().state());
        let folder = folder_of(level);
        let mut list = self.list();
        if folder.eq_ignore_ascii_case(&list.early.0) {
            return None;
        }
        let picture = match count_pictures(&folder, false) {
            0 => Vec::new(),
            count => logo_name(&folder, random.rand_i_max(count)),
        };
        list.early = (folder, picture.clone());
        Some(picture)
    }

    pub(super) fn early(&self) -> Vec<u8> {
        self.list().early.1.clone()
    }

    /// What was chosen before a level is entered counts no more.
    pub(super) fn forget_early(&self) {
        self.list().early = Default::default();
    }

    /// As at the start
    pub(super) fn clear(&self) {
        *self.list() = List { folders: Vec::new(), entered: None, picture: Vec::new(), early: Default::default() };
    }

    /// Another game begins: no level is entered.
    pub(super) fn leave(&self) {
        self.list().entered = None;
    }
}

/// `GameType() == 1` is the single player game.
pub fn stages(game_type: i32, alife: &[u8]) -> i32 {
    if game_type == 1 && alife == b"alife" { 17 } else { 14 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_their_pictures() {
        let mut asked = vec![];
        assert!(!is_level(b"zaton\\", |f| {
            asked.push(f.to_vec());
            f != b"zaton\\level.geom"
        }));
        assert_eq!(asked.len(), 3);
        assert_eq!(logo_name(b"zaton\\", 0), b"intro\\intro_zaton_1");
        assert_eq!(count_logos(b"zaton", |f| !f.ends_with(b"_4")), 3);
        assert_eq!(folder_of(b"zaton"), folder_of(b"zaton\\"));
        assert_eq!((stages(1, b"alife"), stages(1, b""), stages(2, b"alife")), (17, 14, 14));
    }
}

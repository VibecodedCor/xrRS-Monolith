//! What the launcher remembers: the games and modpacks of the player, their names, and what was played last.

use crate::games::{self, Game};
use std::io;
use std::path::{Path, PathBuf};

/// A game or modpack in the list
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub place: PathBuf,
    pub global: Option<String>,
    /// What the player calls it
    pub name: String,
    pub profile: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Library {
    pub all: Vec<Kept>,
    pub last: usize,
    /// The renderer that was chosen last, a place in [`games::Api::ALL`]
    pub api: usize,
}

/// A name without what parts the fields of a line
pub fn plain(name: &str) -> String {
    name.replace(['\t', '\r', '\n'], " ")
}

impl Library {
    fn of(text: &str) -> Self {
        let mut library = Library::default();
        for line in text.lines() {
            match line.split('\t').collect::<Vec<_>>()[..] {
                ["game", place, global, name, profile] => library.all.push(Kept {
                    place: place.into(),
                    global: (!global.is_empty()).then(|| global.to_owned()),
                    name: name.to_owned(),
                    profile: profile.to_owned(),
                }),
                ["last", n] => library.last = n.parse().unwrap_or(0),
                ["renderer", n] => library.api = n.parse().unwrap_or(0),
                _ => {}
            }
        }
        library
    }

    fn text(&self) -> String {
        let line = |k: &Kept| {
            let global = k.global.as_deref().unwrap_or("");
            format!("game\t{}\t{global}\t{}\t{}\n", k.place.display(), plain(&k.name), plain(&k.profile))
        };
        self.all.iter().map(line).chain([format!("last\t{}\nrenderer\t{}\n", self.last, self.api)]).collect()
    }

    fn file() -> Option<PathBuf> {
        let folder = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("XRRS_DATA"))?;
        Some(Path::new(&folder).join("xrRS-Launcher").join("library.txt"))
    }

    /// None if there is none yet
    pub fn read() -> Option<Self> {
        Some(Self::of(&std::fs::read_to_string(Self::file()?).ok()?))
    }

    pub fn write(&self) -> io::Result<()> {
        let Some(file) = Self::file() else { return Ok(()) };
        std::fs::create_dir_all(file.parent().unwrap())?;
        let new = file.with_extension("new");
        std::fs::write(&new, self.text())?;
        std::fs::rename(new, file)
    }

    /// Looks at a game again. None if it is gone, or its drive isn't plugged in
    pub fn look(kept: &Kept) -> Option<Game> {
        let mut game = games::in_folder(&kept.place).into_iter().find(|g| g.is_same(&kept.place, kept.global.as_deref()))?;
        game.name = kept.name.clone();
        Some(game)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let kept = |place: &str, global: Option<&str>| Kept {
            place: place.into(),
            global: global.map(str::to_owned),
            name: "My pack, Зона".into(),
            profile: "Rust Engine".into(),
        };
        let all = Library { all: vec![kept(r"D:\S.T.A.L.K.E.R. G.A.M.M.A\GAMMA", None), kept("E:/MO2", Some("Anthology"))], last: 1, api: 2 };
        assert_eq!(Library::of(&all.text()), all);
        assert_eq!(Library::of("nonsense\ngame\tx\n"), Library::default());
    }
}

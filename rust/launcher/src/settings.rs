//! The settings that the engine is started with. They are in `commandline.txt` in the game's folder, where the original
//! launcher keeps them too. What we don't know in that file stays as it is.

use std::io;
use std::path::Path;

pub const SHADOWS: [&str; 5] = ["1536", "2048", "2560", "3072", "4096"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// Size of the shadow maps, a place in [`SHADOWS`]. None: what the engine takes by itself
    pub shadows: Option<usize>,
    pub sounds_early: bool,
    pub debug: bool,
}

const SOUNDS: &str = "-prefetch_sounds";
const DEBUG: &str = "-dbg";

fn shadows(word: &str) -> Option<usize> {
    let size = word.strip_prefix("-smap")?;
    SHADOWS.iter().position(|&s| s == size)
}

impl Settings {
    pub fn of(text: &str) -> Self {
        let words = || text.split_whitespace();
        Settings {
            shadows: words().find_map(shadows),
            sounds_early: words().any(|w| w == SOUNDS),
            debug: words().any(|w| w == DEBUG),
        }
    }

    /// The text with these settings. Lines without one of ours stay letter for letter.
    pub fn put_into(&self, text: &str) -> String {
        let ours = |w: &str| w == SOUNDS || w == DEBUG || shadows(w).is_some();
        let mut lines: Vec<String> = Vec::new();
        for line in text.lines() {
            if !line.split_whitespace().any(ours) {
                lines.push(line.to_owned());
                continue;
            }
            let rest: Vec<&str> = line.split(' ').filter(|w| !ours(w.trim())).collect();
            if rest.iter().any(|w| !w.trim().is_empty()) {
                lines.push(rest.join(" "));
            }
        }
        lines.extend(self.shadows.map(|s| format!("-smap{}", SHADOWS[s])));
        lines.extend(self.sounds_early.then(|| SOUNDS.to_owned()));
        lines.extend(self.debug.then(|| DEBUG.to_owned()));
        lines.iter().map(|l| format!("{l}\r\n")).collect()
    }

    pub fn read(game: &Path) -> Self {
        std::fs::read(game.join(FILE)).map(|t| Self::of(&String::from_utf8_lossy(&t))).unwrap_or_default()
    }

    /// Writes the file only if a setting changed. The first time the old file is kept as `commandline.txt.before-xrrs`.
    pub fn write(&self, game: &Path) -> io::Result<()> {
        let file = game.join(FILE);
        let old = match std::fs::read(&file) {
            Ok(old) => old,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        let text = String::from_utf8(old).map_err(|_| io::Error::other("commandline.txt has letters that can't be read"))?;
        if Self::of(&text) == *self {
            return Ok(());
        }
        let kept = game.join("commandline.txt.before-xrrs");
        if !text.is_empty() && !kept.exists() {
            std::fs::write(kept, &text)?;
        }
        let new = game.join("commandline.txt.new");
        std::fs::write(&new, self.put_into(&text))?;
        std::fs::rename(new, file)
    }
}

const FILE: &str = "commandline.txt";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn others_stay() {
        let text = "-smap2048\r\n-nolog  -dbg -Keep Me\r\n\r\n-skiplogo\r\n";
        let read = Settings::of(text);
        assert_eq!(read, Settings { shadows: Some(1), sounds_early: false, debug: true });
        let new = Settings { shadows: Some(4), sounds_early: true, debug: false };
        assert_eq!(new.put_into(text), "-nolog  -Keep Me\r\n\r\n-skiplogo\r\n-smap4096\r\n-prefetch_sounds\r\n");
        assert_eq!(Settings::of(&new.put_into(text)), new);
        assert_eq!(Settings::default().put_into("-smap2048\r\n"), "");
    }

    #[test]
    fn the_file() {
        let game = crate::games::tests::folder("settings");
        let new = Settings { shadows: Some(2), ..Default::default() };
        std::fs::write(game.join(FILE), "-smap2048\r\n").unwrap();
        new.write(&game).unwrap();
        assert_eq!(Settings::read(&game), new);
        assert_eq!(std::fs::read_to_string(game.join("commandline.txt.before-xrrs")).unwrap(), "-smap2048\r\n");
        // Without a change the file is left alone, whatever it looks like.
        std::fs::write(game.join(FILE), "-nolog -smap2560").unwrap();
        new.write(&game).unwrap();
        assert_eq!(std::fs::read_to_string(game.join(FILE)).unwrap(), "-nolog -smap2560");
    }
}

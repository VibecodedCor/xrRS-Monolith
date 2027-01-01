//! Mod Organizer 2: what its `ModOrganizer.ini` says about a modpack, and how it is asked to start a program with the mods
//! of a profile, without its main window.

use crate::games::Engine;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A program that Mod Organizer can run
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub title: String,
    pub program: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    /// How many mods are switched on in it
    pub mods: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    /// `ModOrganizer.exe`
    pub organizer: PathBuf,
    /// The name of an instance that is not beside the program
    pub global: Option<String>,
    /// Whether `portable.txt` binds the program to the instance beside it
    pub locked: bool,
    pub game: PathBuf,
    pub profiles: Vec<Profile>,
    /// The profile that Mod Organizer would open with
    pub selected: String,
    pub entries: Vec<Entry>,
}

/// A value as Qt writes it: quotes, `\\`, `\x41` and `@ByteArray(...)`
fn value(raw: &str) -> String {
    let raw = raw.trim();
    let raw = raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')).unwrap_or(raw);
    let mut bytes: Vec<u8> = Vec::new();
    let is_bytes = raw.starts_with("@ByteArray(");
    let mut left = raw.chars().peekable();
    while let Some(c) = left.next() {
        let mut put = |c: char| bytes.extend(c.encode_utf8(&mut [0; 4]).as_bytes());
        if c != '\\' {
            put(c);
            continue;
        }
        match left.next() {
            Some('x') => {
                let mut code = 0u32;
                // In a byte array a code is one byte. In a text it goes on for as long as there are digits.
                let most = if is_bytes { 2 } else { 4 };
                for _ in 0..most {
                    let Some(digit) = left.peek().and_then(|c| c.to_digit(16)) else { break };
                    code = code * 16 + digit;
                    left.next();
                }
                if is_bytes { bytes.push(code as u8) } else { put(char::from_u32(code).unwrap_or('\u{fffd}')) }
            }
            Some('n') => put('\n'),
            Some('r') => put('\r'),
            Some('t') => put('\t'),
            Some('0') => put('\0'),
            Some(c) => put(c),
            None => {}
        }
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    text.strip_prefix("@ByteArray(").and_then(|t| t.strip_suffix(')')).map(str::to_owned).unwrap_or(text)
}

/// `section/key` of each line
fn read(text: &str) -> BTreeMap<String, String> {
    let mut section = String::new();
    let mut all = BTreeMap::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.to_owned();
        } else if let Some((key, raw)) = line.split_once('=') {
            all.insert(format!("{section}/{}", key.trim()), value(raw));
        }
    }
    all
}

/// The mods that are switched on in a `modlist.txt`. Separators are headings in the list, not mods.
fn mods_on(list: &str) -> usize {
    list.lines().filter_map(|l| l.trim_end().strip_prefix('+')).filter(|name| !name.ends_with("_separator")).count()
}

/// The instance whose `ModOrganizer.ini` is in `folder`, if it is one of Anomaly
pub fn instance(organizer: &Path, folder: &Path, global: Option<String>) -> Option<Instance> {
    let all = read(&String::from_utf8_lossy(&std::fs::read(folder.join("ModOrganizer.ini")).ok()?));
    let get = |key: &str| all.get(key).map(String::as_str).unwrap_or("");
    if !get("General/gameName").to_lowercase().contains("anomaly") {
        return None;
    }
    let base = match get("Settings/base_directory") {
        "" => folder.to_owned(),
        other => PathBuf::from(other),
    };
    let profiles = match get("Settings/profiles_directory") {
        "" => base.join("profiles"),
        other => PathBuf::from(other.replace("%BASE_DIR%", &base.to_string_lossy())),
    };
    let mut names: Vec<Profile> = std::fs::read_dir(profiles)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let list = std::fs::read(e.path().join("modlist.txt")).ok()?;
            Some(Profile { name: e.file_name().to_string_lossy().into_owned(), mods: mods_on(&String::from_utf8_lossy(&list)) })
        })
        .collect();
    names.sort_by_key(|p| p.name.to_lowercase());
    let count = get("customExecutables/size").parse().unwrap_or(0).min(1000);
    let entries = (1..=count)
        .map(|n: u32| Entry {
            title: get(&format!("customExecutables/{n}\\title")).to_owned(),
            program: PathBuf::from(get(&format!("customExecutables/{n}\\binary"))),
        })
        .filter(|e| !e.title.is_empty())
        .collect();
    Some(Instance {
        organizer: organizer.to_owned(),
        locked: global.is_none() && organizer.with_file_name("portable.txt").is_file(),
        global,
        game: PathBuf::from(get("General/gamePath")),
        profiles: names,
        selected: get("General/selected_profile").to_owned(),
        entries,
    })
}

impl Instance {
    /// What `ModOrganizer.exe` is started with. It loads the mods, runs the program and ends with it. It opens its main window
    /// only when it is started without a command. An engine without an entry is run by its path, from the folder `game`.
    pub fn arguments(&self, profile: &str, engine: &Engine, game: &Path) -> Vec<String> {
        let mut all = Vec::new();
        let mut add = |words: &[&str]| all.extend(words.iter().map(|&w| w.to_owned()));
        match &self.global {
            Some(name) => add(&["-i", name]),
            // An empty name is the instance beside the program.
            None if !self.locked => add(&["-i", ""]),
            None => {}
        }
        if !profile.is_empty() {
            add(&["-p", profile]);
        }
        match &engine.title {
            Some(title) => add(&["run", "-e", title]),
            None => {
                add(&["run", "-c", &game.to_string_lossy()]);
                if let Some(name) = &engine.folders {
                    // In one word, as what follows `-a` must not look like an option itself
                    add(&[&format!("--arguments=-fsltx {name}")]);
                }
                add(&[&engine.program.to_string_lossy()]);
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_of_qt() {
        assert_eq!(value(r"@ByteArray(D:\\S.T.A.L.K.E.R. G.A.M.M.A\\ANOMALY)"), r"D:\S.T.A.L.K.E.R. G.A.M.M.A\ANOMALY");
        assert_eq!(value(r#""a, b; c""#), "a, b; c");
        assert_eq!(value(r#"\"D:\\x\""#), r#""D:\x""#);
        assert_eq!(value(r"\x417\x43e\x43d\x430"), "Зона");
        assert_eq!(value(r"@ByteArray(\xd0\x97)"), "З");
        assert_eq!(value(""), "");
    }

    #[test]
    fn a_modpack() {
        let folder = crate::games::tests::folder("mo2");
        let ini = "[General]\r\ngameName=STALKER Anomaly\r\ngamePath=@ByteArray(D:\\\\GAMMA\\\\ANOMALY)\r\n\
            selected_profile=@ByteArray(G.A.M.M.A)\r\n\r\n[customExecutables]\r\nsize=2\r\n\
            1\\binary=D:/GAMMA/ANOMALY/bin/AnomalyDX11AVX.exe\r\n1\\title=Anomaly (DX11-AVX)\r\n\
            2\\binary=D:/GAMMA/ANOMALY/bin_rust/AnomalyDX11AVX.exe\r\n2\\title=Anomaly Rust Engine (DX11-AVX)\r\n";
        std::fs::write(folder.join("ModOrganizer.ini"), ini).unwrap();
        for name in ["Rust Engine", "G.A.M.M.A"] {
            std::fs::create_dir_all(folder.join("profiles").join(name)).unwrap();
            std::fs::write(folder.join("profiles").join(name).join("modlist.txt"), "# By MO\r\n+A mod\r\n-Off\r\n+Guns_separator\r\n+B\r\n*DLC\r\n").unwrap();
        }
        std::fs::create_dir_all(folder.join("profiles/no profile")).unwrap();
        std::fs::write(folder.join("portable.txt"), "").unwrap();
        let program = folder.join("ModOrganizer.exe");
        let found = instance(&program, &folder, None).unwrap();
        assert_eq!(found.game, PathBuf::from(r"D:\GAMMA\ANOMALY"));
        assert_eq!(found.profiles, ["G.A.M.M.A", "Rust Engine"].map(|name| Profile { name: name.into(), mods: 2 }));
        assert_eq!(found.selected, "G.A.M.M.A");
        assert_eq!(found.entries[1].title, "Anomaly Rust Engine (DX11-AVX)");
        let entry = found.entries[1].clone();
        let mut engine = Engine { program: entry.program, title: Some(entry.title), ours: true, folders: None };
        let words = found.arguments("Rust Engine", &engine, &found.game);
        assert_eq!(words, ["-p", "Rust Engine", "run", "-e", "Anomaly Rust Engine (DX11-AVX)"]);
        // Without an entry
        engine = Engine { program: "D:/G/bin_rust/AnomalyDX12.exe".into(), title: None, ours: true, folders: Some("../r.ltx".into()) };
        let words = found.arguments("Rust Engine", &engine, Path::new("D:/G"));
        assert_eq!(words, ["-p", "Rust Engine", "run", "-c", "D:/G", "--arguments=-fsltx ../r.ltx", "D:/G/bin_rust/AnomalyDX12.exe"]);
        std::fs::write(folder.join("ModOrganizer.ini"), ini.replace("STALKER Anomaly", "Skyrim")).unwrap();
        assert!(instance(&program, &folder, None).is_none());
    }
}

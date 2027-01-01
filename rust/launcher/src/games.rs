//! The games on this computer: folders of Anomaly, and modpacks in Mod Organizer. And the engines in them.

use crate::mo2::{self, Instance};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The renderers, each a program of its own
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Api {
    Dx11,
    Dx12,
    Vulkan,
}

impl Api {
    pub const ALL: [Api; 3] = [Api::Dx11, Api::Dx12, Api::Vulkan];
    pub fn name(self) -> &'static str {
        ["DirectX 11", "DirectX 12", "Vulkan"][self as usize]
    }
    pub fn file(self) -> &'static str {
        ["AnomalyDX11AVX.exe", "AnomalyDX12.exe", "AnomalyVulkan.exe"][self as usize]
    }
}

/// An engine that is there
#[derive(Clone, Debug, PartialEq)]
pub struct Engine {
    pub program: PathBuf,
    /// Its name in Mod Organizer, if it has one there
    pub title: Option<String>,
    /// Ours, in Rust. Otherwise it is the one that came with the game.
    pub ours: bool,
    /// The list of folders that it has to be told, because it has none of its own but our other renderer beside it has:
    /// without it, it would take the settings and saves of the original game.
    pub folders: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub name: String,
    /// The folder that the player adds: Mod Organizer's, or the game's
    pub place: PathBuf,
    /// The folder with `fsgame.ltx`
    pub folder: PathBuf,
    pub modpack: Option<Instance>,
    /// For each of [`Api::ALL`]
    pub engines: [Option<Engine>; 3],
}

impl Game {
    /// Whether both are the same entry of the library, whatever it is called
    pub fn is_same(&self, place: &Path, global: Option<&str>) -> bool {
        key(&self.place) == key(place) && self.global() == global
    }
    pub fn global(&self) -> Option<&str> {
        self.modpack.as_ref()?.global.as_deref()
    }
    /// What to choose at first: a profile made for our engine if that is what runs, or else the last one of Mod Organizer
    pub fn first_profile(&self) -> String {
        let Some(pack) = &self.modpack else { return String::new() };
        let ours = self.engines.iter().flatten().any(|e| e.ours);
        let made_for_us = pack.profiles.iter().find(|p| ours && p.name.to_lowercase().contains("rust"));
        let profile = made_for_us.or(pack.profiles.iter().find(|p| p.name == pack.selected)).or(pack.profiles.first());
        profile.map(|p| p.name.clone()).unwrap_or_default()
    }
}

/// Whether a program is our engine: names of its Rust modules are in it, for messages.
fn is_ours(program: &Path) -> bool {
    const MARK: &[u8] = b"xr_rs::";
    let Ok(mut file) = std::fs::File::open(program) else { return false };
    let mut part = vec![0; 1 << 20];
    let mut kept = 0;
    loop {
        let Ok(count) = file.read(&mut part[kept..]) else { return false };
        if count == 0 {
            return false;
        }
        let end = kept + count;
        if part[..end].windows(MARK.len()).any(|w| w == MARK) {
            return true;
        }
        kept = end.min(MARK.len() - 1);
        part.copy_within(end - kept..end, 0);
    }
}

fn is_file_name(path: &Path, name: &str) -> bool {
    // Mod Organizer has forward slashes, but a path may come from anywhere.
    path.to_string_lossy().rsplit(['/', '\\']).next().is_some_and(|n| n.eq_ignore_ascii_case(name))
}

/// The folders beside the game's data where an engine may be, ours first
const PROGRAMS: [&str; 2] = ["bin_rust", "bin"];

/// The first line of the file beside a program that names its list of folders, as the engine reads it
pub fn own_folders(program: &Path) -> Option<String> {
    let text = std::fs::read_to_string(program.with_extension("fsltx")).ok()?;
    let name = text.lines().next()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn folders_to_tell(program: &Path) -> Option<String> {
    if own_folders(program).is_some() {
        return None;
    }
    // An option ends at a space.
    own_folders(&program.with_file_name(Api::Dx11.file())).filter(|name| !name.contains(char::is_whitespace))
}

fn engines(folder: &Path, modpack: Option<&Instance>) -> [Option<Engine>; 3] {
    let entries = modpack.map_or(&[][..], |m| &m.entries);
    Api::ALL.map(|api| {
        let file = api.file();
        let listed = entries.iter().filter(|e| is_file_name(&e.program, file)).map(|e| (e.program.clone(), Some(e.title.clone())));
        // A new renderer may lie beside one that Mod Organizer knows.
        let beside = entries.iter().filter(|e| Api::ALL.iter().any(|a| is_file_name(&e.program, a.file())));
        let beside = beside.map(|e| e.program.with_file_name(file));
        let usual = PROGRAMS.iter().map(|p| folder.join(p).join(file));
        let mut seen = BTreeSet::new();
        let mut first = None;
        for (program, title) in listed.chain(beside.chain(usual).map(|p| (p, None))) {
            if !seen.insert(key(&program)) || !program.is_file() {
                continue;
            }
            let ours = is_ours(&program);
            let engine = Engine { folders: title.is_none().then(|| folders_to_tell(&program)).flatten(), program, title, ours };
            if ours {
                return Some(engine);
            }
            first.get_or_insert(engine);
        }
        first
    })
}

fn last_name(folder: &Path) -> String {
    folder.file_name().map_or_else(|| folder.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned())
}

fn is_game(folder: &Path) -> bool {
    folder.join("fsgame.ltx").is_file() && folder.join("bin").is_dir()
}

fn plain(folder: &Path) -> Game {
    Game { name: last_name(folder), place: folder.to_owned(), folder: folder.to_owned(), modpack: None, engines: engines(folder, None) }
}

fn of_modpack(pack: Instance) -> Game {
    let name = match &pack.global {
        Some(name) => name.clone(),
        None => pack.organizer.parent().map(last_name).unwrap_or_default(),
    };
    let place = pack.organizer.parent().map(Path::to_owned).unwrap_or_default();
    Game { name, place, folder: pack.game.clone(), engines: engines(&pack.game, Some(&pack)), modpack: Some(pack) }
}

/// How a folder is compared with another: Windows doesn't tell large letters from small ones.
fn key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// What is in one folder, which is Mod Organizer's or the game's
pub fn in_folder(folder: &Path) -> Vec<Game> {
    let organizer = folder.join("ModOrganizer.exe");
    if organizer.is_file() {
        let beside = mo2::instance(&organizer, folder, None);
        let global = std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("ModOrganizer"));
        let others = folders_in(&global.unwrap_or_default());
        let others = others.iter().filter_map(|f| mo2::instance(&organizer, f, Some(last_name(f))));
        // `portable.txt` keeps the program to its own instance.
        let locked = folder.join("portable.txt").is_file();
        return beside.into_iter().chain(others.filter(|_| !locked)).map(of_modpack).collect();
    }
    if is_game(folder) {
        return vec![plain(folder)];
    }
    Vec::new()
}

/// What the player means by a folder: that folder, or what lies directly in it, such as `GAMMA` beside `ANOMALY`
pub fn meant_by(folder: &Path) -> Vec<Game> {
    let here = in_folder(folder);
    if here.is_empty() { tidy(folders_in(folder)) } else { here }
}

fn folders_in(folder: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    all.filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect()
}

/// Folders where no game is, but many files
const SKIPPED: [&str; 7] = ["windows", "programdata", "$recycle.bin", "system volume information", "recovery", "perflogs", "$winreagent"];

/// Looks through the top of each drive, two folders deep. The launcher's own folder comes first, for a launcher that lies
/// in the game.
pub fn find(drives: &[PathBuf], own: Option<&Path>) -> Vec<Game> {
    let mut places: Vec<PathBuf> = own.into_iter().flat_map(|o| o.ancestors().take(2)).map(Path::to_owned).collect();
    for drive in drives {
        for folder in folders_in(drive) {
            if SKIPPED.contains(&last_name(&folder).to_lowercase().as_str()) {
                continue;
            }
            places.extend(folders_in(&folder));
            places.push(folder);
        }
    }
    tidy(places)
}

fn tidy(places: Vec<PathBuf>) -> Vec<Game> {
    let mut seen = BTreeSet::new();
    let places = places.into_iter().filter(|p| seen.insert(key(p)));
    let mut all: Vec<Game> = places.flat_map(|p| in_folder(&p)).collect();
    // The folder that a modpack plays from is not a game of its own.
    let inside: BTreeSet<String> = all.iter().filter(|g| g.modpack.is_some()).map(|g| key(&g.folder)).collect();
    all.retain(|g| g.modpack.is_some() || !inside.contains(&key(&g.folder)));
    let mut seen = BTreeSet::new();
    all.retain(|g| seen.insert((key(&g.folder), g.name.clone())));
    // Those with our engine first
    all.sort_by_key(|g| (!g.engines.iter().flatten().any(|e| e.ours), g.name.to_lowercase()));
    all
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A new empty folder
    pub fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("xrrs-launcher-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn new_renderers_beside_ours() {
        let at = folder("renderers");
        game(&at, b"original");
        let ours = at.join("bin_rust");
        std::fs::create_dir_all(&ours).unwrap();
        for api in Api::ALL {
            std::fs::write(ours.join(api.file()), b"xr_rs::").unwrap();
        }
        let all = plain(&at).engines;
        assert!(all.iter().flatten().all(|e| e.ours && e.program.starts_with(&ours) && e.folders.is_none()));
        assert_eq!(all.iter().flatten().count(), 3);
        // They share the settings and saves of the one that has a list of folders.
        std::fs::write(ours.join("AnomalyDX11AVX.fsltx"), "../fsgame_rust.ltx\r\n").unwrap();
        std::fs::write(ours.join("AnomalyVulkan.fsltx"), "../other.ltx").unwrap();
        let told = plain(&at).engines.map(|e| e.unwrap().folders);
        assert_eq!(told, [None, Some("../fsgame_rust.ltx".to_owned()), None]);
        std::fs::remove_file(ours.join("AnomalyVulkan.exe")).unwrap();
        assert_eq!(plain(&at).engines[2], None);
    }

    fn game(folder: &Path, engine: &[u8]) {
        std::fs::create_dir_all(folder.join("bin")).unwrap();
        std::fs::write(folder.join("fsgame.ltx"), "").unwrap();
        std::fs::write(folder.join("bin/AnomalyDX11AVX.exe"), engine).unwrap();
    }

    #[test]
    fn ours_across_two_parts() {
        let file = folder("mark").join("a.exe");
        for before in [0, (1 << 20) - 3, 1 << 20] {
            let mut all = vec![b'.'; before];
            all.extend(b"xr_rs::graphics");
            std::fs::write(&file, &all).unwrap();
            assert!(is_ours(&file), "{before}");
        }
        std::fs::write(&file, vec![b'x'; 3 << 20]).unwrap();
        assert!(!is_ours(&file));
    }

    #[test]
    fn a_drive() {
        let drive = folder("drive");
        game(&drive.join("Anomaly"), b"original");
        game(&drive.join("Games/Anomaly Rust"), b"xr_rs::");
        let pack = drive.join("Pack");
        game(&pack.join("ANOMALY"), b"original");
        std::fs::create_dir_all(pack.join("ANOMALY/bin_rust")).unwrap();
        std::fs::write(pack.join("ANOMALY/bin_rust/AnomalyDX11AVX.exe"), b"xr_rs::").unwrap();
        for name in ["GAMMA/profiles/G.A.M.M.A", "GAMMA/profiles/Rust Engine"] {
            std::fs::create_dir_all(pack.join(name)).unwrap();
            std::fs::write(pack.join(name).join("modlist.txt"), "").unwrap();
        }
        std::fs::write(pack.join("GAMMA/ModOrganizer.exe"), "").unwrap();
        std::fs::write(pack.join("GAMMA/portable.txt"), "").unwrap();
        let at = pack.join("ANOMALY").to_string_lossy().replace('\\', "/");
        let ini = format!(
            "[General]\ngameName=STALKER Anomaly\ngamePath={at}\nselected_profile=G.A.M.M.A\n[customExecutables]\nsize=2\n\
             1\\title=Normal\n1\\binary={at}/bin/AnomalyDX11AVX.exe\n2\\title=Rust\n2\\binary={at}/bin_rust/AnomalyDX11AVX.exe\n"
        );
        std::fs::write(pack.join("GAMMA/ModOrganizer.ini"), ini).unwrap();

        let all = find(std::slice::from_ref(&drive), Some(&drive.join("Anomaly")));
        let names: Vec<&str> = all.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Anomaly Rust", "GAMMA", "Anomaly"]);
        let engine = all[1].engines[0].as_ref().unwrap();
        assert_eq!((engine.title.as_deref(), engine.ours), (Some("Rust"), true));
        assert_eq!(all[1].first_profile(), "Rust Engine");
        assert_eq!(all[1].modpack.as_ref().unwrap().profiles[1].mods, 0);
        // The folder around both means the modpack.
        let meant = meant_by(&pack);
        assert_eq!((meant.len(), meant[0].name.as_str()), (1, "GAMMA"));
        assert!(all[1].is_same(&pack.join("gamma"), None));
        assert!(!all[2].engines[0].as_ref().unwrap().ours);
        assert_eq!(all[2].engines[1], None);
    }
}

//! Descriptions of textures: their bump map, material and close-up detail. Ported from
//! `LoadTHM`, `LoadLTX` and `fix_texture_thm_name` in `src/Layers/xrRender/TextureDescrManager.cpp`
//! and `STextureParams::Load` in `ETextureParams.cpp`.
//!
//! Next to a texture lies a `.thm` file from the editor, or an `.ltx` file, which wins. The
//! descriptions are here, for all threads.

use super::blenders::recorder;
use super::values::{xr_rs_values_scale as scale, Setup};
use crate::configs::{self, Config};
use crate::core_code::stream::Reader;
use crate::file_system::game;
use crate::num::atof;
use crate::text_and_console::settings::say;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{LazyLock, PoisonError, RwLock, RwLockReadGuard};

// THM_CHUNK_*
const PARAMS: u32 = 0x812;
const TYPE: u32 = 0x813;
const TEXTURE_TYPE: u32 = 0x814;
const DETAIL: u32 = 0x815;
const MATERIAL: u32 = 0x816;
const BUMP: u32 = 0x817;
const NORMAL_MAP_NAME: u32 = 0x818;
const FADE_DELAY: u32 = 0x819;

// STextureParams::ETType
const IMAGE: u32 = 0;
const NORMAL_MAP: u32 = 3;
const TERRAIN: u32 = 4;

// STextureParams::flags
const DIFFUSE_DETAIL: u32 = 1 << 23;
const BUMP_DETAIL: u32 = 1 << 26;

// STextureParams::ETBumpMode
const USE: u32 = 2;
const USE_PARALLAX: u32 = 3;

/// What the renderer needs from a `.thm` file.
#[derive(Debug, Default, PartialEq)]
struct Description<'a> {
    detail: Option<Detail<'a>>,
    bump: Option<&'a [u8]>,
    steep: bool,
    /// The material, a number up to 4, and how far it is on the way to the next one.
    material: f32,
}

#[derive(Debug, PartialEq)]
struct Detail<'a> {
    name: &'a [u8],
    scale: f32,
    /// Bit 0: for the colour. Bit 1: for the bumps.
    usage: u32,
}

/// Goes to the chunk. One that says it is empty counts as missing.
fn chunk(r: &mut Reader, id: u32) -> bool {
    r.find_chunk(id).is_some_and(|found| found.size != 0)
}

#[derive(Debug, PartialEq)]
enum Read<'a> {
    /// Without the two chunks that every file has
    Damaged,
    /// Of a kind that is not described, such as a bump map
    Other,
    Described(Description<'a>),
}

/// A file that ends too early is read as if zeros followed.
fn read_thm<'a>(r: &mut Reader<'a>) -> Read<'a> {
    if !chunk(r, TYPE) || !chunk(r, PARAMS) {
        return Read::Damaged;
    }
    r.any_u32(); // the format
    let flags = r.any_u32();

    let kind = if chunk(r, TEXTURE_TYPE) { r.any_u32() } else { IMAGE };
    let mut detail = None;
    if chunk(r, DETAIL) {
        let name = r.any_string_z();
        let scale = r.any_float();
        let usage = (flags & DIFFUSE_DETAIL != 0) as u32 | ((flags & BUMP_DETAIL != 0) as u32) << 1;
        detail = (!name.is_empty() && usage != 0).then_some(Detail { name, scale, usage });
    }
    let (mut material, mut weight) = (1, 0.0);
    if chunk(r, MATERIAL) {
        material = r.any_u32();
        weight = r.any_float();
    }
    let (mut mode, mut bump) = (0, None);
    if chunk(r, BUMP) {
        r.any_float(); // the height, for the editor
        mode = r.any_u32();
        bump = Some(r.any_string_z());
    }
    // For the editor. Looked for all the same: that notes wrong sizes in the log.
    chunk(r, NORMAL_MAP_NAME);
    chunk(r, FADE_DELAY);

    if ![IMAGE, TERRAIN, NORMAL_MAP].contains(&kind) {
        return Read::Other;
    }
    Read::Described(Description {
        detail,
        bump: bump.filter(|_| mode == USE || mode == USE_PARALLAX),
        steep: mode == USE_PARALLAX,
        material: material as f32 + if material < 4 { weight } else { 0.0 },
    })
}

/// `fix_texture_thm_name`: the name without the ending of a texture or description.
fn without_ending(name: &[u8]) -> &[u8] {
    const ENDINGS: [&[u8]; 7] = [b"tga", b"thm", b"ltx", b"dds", b"bmp", b"ogm", b"gif"];
    match name.iter().rposition(|&c| c == b'.') {
        Some(dot) if ENDINGS.iter().any(|e| name[dot + 1..].eq_ignore_ascii_case(e)) => &name[..dot],
        _ => name,
    }
}

/// `bump_mode` in an `.ltx` file
#[derive(Debug, Clone, Copy, PartialEq)]
enum BumpMode {
    None,
    Use,
    Parallax,
}

fn bump_mode(text: &[u8]) -> Option<BumpMode> {
    [(&b"none"[..], BumpMode::None), (b"use", BumpMode::Use), (b"parallax", BumpMode::Parallax)]
        .into_iter()
        .find_map(|(name, mode)| text.eq_ignore_ascii_case(name).then_some(mode))
}

/// The bumps of a texture described by an `.ltx` file, and whether they are steep. Without a name of the bump map it is made
/// from the texture's own.
fn ltx_bumps(mode: BumpMode, configured: Option<&[u8]>, name: &[u8]) -> (Vec<u8>, bool) {
    let bump = match configured {
        _ if mode == BumpMode::None => Vec::new(),
        None | Some([]) => [name, b"_bump"].concat(),
        Some(configured) => without_ending(configured).to_vec(),
    };
    (bump, mode == BumpMode::Parallax)
}

/// What is known about a texture
#[derive(Default, Clone, Copy)]
struct Entry {
    detail: Option<Close>,
    surface: Option<Surface>,
}
/// Its close-up detail
#[derive(Clone, Copy)]
struct Close {
    name: &'static CStr,
    usage: u32,
    scale: Scale,
}
#[derive(Clone, Copy)]
struct Surface {
    bump: Option<&'static CStr>,
    material: f32,
    steep: bool,
}
/// How often a detail repeats. Shaders keep it, so it stays for good, and gets a new number when the files are read again.
#[derive(Clone, Copy)]
struct Scale(*const Setup);
// SAFETY: it is one number, which only `describe` changes
unsafe impl Send for Scale {}
unsafe impl Sync for Scale {}

/// All textures by name. Texts and scales are never given back: the same ones come again with the next level.
#[derive(Default)]
struct Table {
    textures: HashMap<Box<[u8]>, Entry>,
    texts: HashMap<Box<[u8]>, &'static CStr>,
    scales: HashMap<Box<[u8]>, Scale>,
}
static TABLE: LazyLock<RwLock<Table>> = LazyLock::new(Default::default);

/// Reads all descriptions of one kind in a folder, which is one of the names that the file system has for them.
struct Folder(&'static CStr);
impl Folder {
    /// The files with this ending, and the names of the textures
    fn all(&self, mask: &[u8]) -> impl Iterator<Item = (Vec<u8>, Vec<u8>)> + use<'_> {
        let files = game::files();
        files.list(self.0.to_bytes(), mask).into_iter().map(move |file| (files.path_in(self.0, &file), without_ending(&file).to_vec()))
    }

    /// `LoadLTX`
    fn read_all_ltx(&self, new: &mut New) {
        /// `string_path`
        const LONGEST: usize = 519;
        for (path, name) in self.all(b"*.ltx") {
            let config = Config::of_file(&path);
            let Some(texture) = config.section(b"texture") else { continue };
            let text = |key: &[u8]| texture.line(key).map(|line| line.second.text());
            let Some(mode) = bump_mode(text(b"bump_mode").unwrap_or(b"none")) else {
                say([b"! Invalid texture bump_mode in '", &path[..], b"': expected none, use or parallax"].concat());
                continue;
            };
            let (bump, steep) = ltx_bumps(mode, text(b"bump_name"), &name);
            if bump.len() > LONGEST {
                fatal("the name of the bump map is too long", &path);
            }
            new.at(&name).surface = Some(New::surface(Some(&bump), text(b"material").map_or(1.0, |m| atof(m) as f32), steep));
        }
    }
    /// `LoadTHM`: only of textures that have no description yet
    fn read_all_thm(&self, new: &mut New) {
        for (path, name) in self.all(b"*.thm") {
            if new.0.contains_key(&name) {
                continue;
            }
            let Some(data) = game::files().open(&path) else { continue };
            let Ok(mut reader) = Reader::new(&data) else {
                fatal(DAMAGED, &path);
                continue;
            };
            let read = read_thm(&mut reader);
            if read == Read::Damaged {
                fatal(DAMAGED, &path);
            }
            for fix in reader.thm_fixes() {
                say(format!("THM chunk {} fixed, wrong size = {}, correct size = {}", fix.id as i32, fix.wrong as i32, fix.correct as i32));
            }
            if let Read::Described(d) = read {
                *new.at(&name) = NewEntry { detail: d.detail.map(|d| (d.name.to_vec(), d.scale, d.usage)), surface: Some(New::surface(d.bump, d.material, d.steep)) };
            }
        }
    }
}
const DAMAGED: &str = "damaged description of a texture";
/// Ends the game.
fn fatal(what: &str, path: &[u8]) {
    configs::stop(&[what.as_bytes(), b": ", path].concat());
}

/// Descriptions before they come into the table
#[derive(Default)]
struct New(HashMap<Vec<u8>, NewEntry>);
#[derive(Default)]
struct NewEntry {
    /// Name, scale and usage
    detail: Option<(Vec<u8>, f32, u32)>,
    /// Name of the bump map, material, steep
    surface: Option<(Option<Vec<u8>>, f32, bool)>,
}
impl New {
    fn at(&mut self, name: &[u8]) -> &mut NewEntry {
        self.0.entry(name.to_vec()).or_default()
    }
    fn surface(bump: Option<&[u8]>, material: f32, steep: bool) -> (Option<Vec<u8>>, f32, bool) {
        (bump.map(<[u8]>::to_vec), material, steep)
    }
}

impl Table {
    /// All that was described before is forgotten.
    fn describe(&mut self, new: New) {
        self.textures.clear();
        for (name, e) in new.0 {
            let detail = e.detail.map(|(detail, by, usage)| {
                let old = self.scales.get(&name[..]).map_or(null(), |s| s.0);
                // SAFETY: from here
                let scale = Scale(unsafe { scale(old, by) });
                self.scales.insert(name.clone().into(), scale);
                Close { name: self.text(&detail), usage, scale }
            });
            let surface = e.surface.map(|(bump, material, steep)| Surface { bump: bump.map(|b| self.text(&b)), material, steep });
            self.textures.insert(name.into(), Entry { detail, surface });
        }
    }
    fn text(&mut self, text: &[u8]) -> &'static CStr {
        if let Some(known) = self.texts.get(text) {
            return known;
        }
        let new = Box::leak(CString::new(text).unwrap_or_default().into_boxed_c_str());
        self.texts.insert(text.into(), new);
        new
    }
}
fn table() -> RwLockReadGuard<'static, Table> {
    TABLE.read().unwrap_or_else(PoisonError::into_inner)
}
/// # Safety
/// `name` is a text or null
unsafe fn find(name: *const c_char) -> Entry {
    if name.is_null() { Entry::default() } else { table().textures.get(CStr::from_ptr(name).to_bytes()).copied().unwrap_or_default() }
}

// ---- C interface, only for rigs: xr_rs_texture.h of oracle/common/last_layers.sh ----
// The first argument of some is not used: a shader asks them through `XrRsRecorderHost`. A name may be null.

/// Reads the descriptions of the game and of the level. Those of before stay in use until all are read.
#[no_mangle]
pub extern "C" fn xr_rs_textures_describe() {
    let folders = [c"$game_textures$", c"$level$"].map(Folder);
    let mut new = New::default();
    folders.iter().for_each(|f| f.read_all_ltx(&mut new));
    folders.iter().for_each(|f| f.read_all_thm(&mut new));
    TABLE.write().unwrap_or_else(PoisonError::into_inner).describe(new);
}
#[no_mangle]
pub extern "C" fn xr_rs_textures_forget() {
    TABLE.write().unwrap_or_else(PoisonError::into_inner).textures.clear();
}
/// The close-up detail of a texture. Returns 0 if it has none.
///
/// # Safety
/// `name` is a text or null, as for all of these.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_texture_detail(_: *mut c_void, name: *const c_char, to: *mut recorder::Detail) -> u32 {
    let Some(detail) = find(name).detail else { return 0 };
    *to = recorder::Detail { picture: detail.name.as_ptr(), scale: detail.scale.0 };
    1
}
/// What the detail is for: bit 0 colours, bit 1 bumps
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_texture_usage(_: *mut c_void, name: *const c_char) -> u32 {
    find(name).detail.map_or(0, |d| d.usage)
}
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_texture_steep(_: *mut c_void, name: *const c_char) -> u32 {
    find(name).surface.is_some_and(|s| s.steep).into()
}
/// The name of its bump map: null without bumps, empty if nothing is known about the texture. It stays for good.
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_texture_bump(_: *mut c_void, name: *const c_char) -> *const c_char {
    find(name).surface.map_or(c"".as_ptr(), |s| s.bump.map_or(null(), CStr::as_ptr))
}
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_texture_material(name: *const c_char) -> f32 {
    find(name).surface.map_or(1.0, |s| s.material)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for (name, left) in [("a\\b.THM", 3), ("a.b.dds", 3), ("a.b", 3), (".tga", 0), ("a.thm2", 6), ("", 0), ("a.", 2), ("a.tga.x", 7)] {
            assert_eq!(without_ending(name.as_bytes()).len(), left, "{name}");
        }
    }

    #[test]
    fn damaged_file() {
        assert_eq!(read_thm(&mut Reader::new(&[]).unwrap()), Read::Damaged);
        let kind = [0x13, 8, 0, 0, 4, 0, 0, 0, 1, 0, 0, 0];
        assert_eq!(read_thm(&mut Reader::new(&kind).unwrap()), Read::Damaged);
        // It ends in the middle of the parameters.
        let short = [&kind[..], &[0x12, 8, 0, 0, 32, 0, 0, 0, 1, 0]].concat();
        assert!(matches!(read_thm(&mut Reader::new(&short).unwrap()), Read::Described(_)));
    }
}

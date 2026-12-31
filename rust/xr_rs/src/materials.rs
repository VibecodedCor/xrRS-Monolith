//! The game's materials: `gamemtl.xr` with the changes from `materials.ltx` and `material_pairs.ltx`,
//! materials by number and by name, and what is heard and seen where two of them meet. The C++
//! (`src/xrEngine/GameMtlLib.h`) reads all of it where it is.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::cdb::Tri;
use crate::configs::{self, Config, SharedStr};
use crate::core_code::stream::{Error, Reader};
use crate::file_system::game;
use crate::game_sound::{item, item_count};
use crate::graphics::hands::{self, Look};
use crate::graphics::kept_shaders::{self, Marks};
use crate::level_mesh;
use crate::num;
use crate::sound::held::{Held, AS_THE_FILE_SAYS};
use core::ffi::{c_char, CStr};
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering::{AcqRel, Acquire, Release}};
use std::ffi::CString;
use std::ptr;

const VERSION: u16 = 1;
/// Neither a material nor a pair
const NONE: u32 = u32::MAX;

const CHUNK_VERSION: u32 = 0x1000;
const CHUNK_AUTOINC: u32 = 0x1001;
const CHUNK_MATERIALS: u32 = 0x1002;
const CHUNK_PAIRS: u32 = 0x1003;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Numbers {
    pub flags: u32,
    pub friction: f32,
    pub damping: f32,
    pub spring: f32,
    pub bounce_start_velocity: f32,
    pub bouncing: f32,
    pub flotation: f32,
    pub shoot: f32,
    pub shoot_mp: f32,
    pub bounce_damage: f32,
    pub injurious: f32,
    pub transparency: f32,
    pub occlusion: f32,
    pub density: f32,
    pub collision_sound_velocity: f32,
}

impl Default for Numbers {
    fn default() -> Self {
        Numbers {
            flags: 0,
            friction: 1.0,
            damping: 1.0,
            spring: 1.0,
            bounce_start_velocity: 0.0,
            bouncing: 0.1,
            flotation: 1.0,
            shoot: 0.0,
            shoot_mp: 0.0,
            bounce_damage: 1.0,
            injurious: 0.0,
            transparency: 0.0,
            occlusion: 0.0,
            density: 0.0,
            collision_sound_velocity: 10.0,
        }
    }
}

/// A text that C++ can read where it is: null, or with a zero behind its end
#[repr(C)]
struct Text {
    at: *mut c_char,
    len: usize,
}

// SAFETY: it owns the text, and nothing changes that.
unsafe impl Send for Text {}
unsafe impl Sync for Text {}

impl From<Option<CString>> for Text {
    fn from(text: Option<CString>) -> Text {
        let len = text.as_ref().map_or(0, |t| t.as_bytes().len());
        Text { at: text.map_or(ptr::null_mut(), CString::into_raw), len }
    }
}

impl Drop for Text {
    fn drop(&mut self) {
        if !self.at.is_null() {
            // SAFETY: from `into_raw`
            drop(unsafe { CString::from_raw(self.at) });
        }
    }
}

impl Text {
    fn bytes(&self) -> &[u8] {
        if self.at.is_null() {
            return &[];
        }
        // SAFETY: so many bytes are there.
        unsafe { core::slice::from_raw_parts(self.at.cast(), self.len) }
    }
}

/// `SGameMtl` of the C++. The physics reads it as well, see `physics/contacts.rs`.
#[repr(C)]
pub struct Material {
    id: i32,
    name: Text,
    /// Null if there is none
    description: Text,
    n: Numbers,
}

impl Material {
    /// `flPassable`
    pub(crate) fn is_passable(&self) -> bool {
        self.n.flags & 1 << 7 != 0
    }
    /// `flBloodmark`: blood leaves pictures on it.
    pub(crate) fn takes_blood(&self) -> bool {
        self.n.flags & 1 << 4 != 0
    }
}

const _: () = assert!(core::mem::offset_of!(Material, n) == 40 && size_of::<Material>() == 104);

/// What happens where two materials meet. The texts are the sounds of breaking, steps and collisions,
/// the particles and the marks.
struct Pair {
    first: i32,
    second: i32,
    id: i32,
    texts: [CString; 5],
}

/// The lines of `materials.ltx` that are flags
const FLAGS: [(&CStr, u32); 16] = [
    (c"flag_breakable", 0),
    (c"flag_bounceable", 2),
    (c"flag_skidmark", 3),
    (c"flag_bloodmark", 4),
    (c"flag_climable", 5),
    (c"flag_passable", 7),
    (c"flag_dynamic", 8),
    (c"flag_liquid", 9),
    (c"flag_suppress_shadows", 10),
    (c"flag_suppress_wallmarks", 11),
    (c"flag_actor_obstacle", 12),
    (c"flag_bullet_no_ricochet", 13),
    (c"flag_injurious", 28),
    (c"flag_shootable", 29),
    (c"flag_transparent", 30),
    (c"flag_slowdown", 31),
];

type Place = fn(&mut Numbers) -> &mut f32;

/// The lines of `materials.ltx` that are numbers
const NUMBERS: [(&CStr, Place); 14] = [
    (c"friction", |n| &mut n.friction),
    (c"damping", |n| &mut n.damping),
    (c"spring", |n| &mut n.spring),
    (c"bounce_start_velocity", |n| &mut n.bounce_start_velocity),
    (c"bouncing", |n| &mut n.bouncing),
    (c"shoot_factor", |n| &mut n.shoot),
    (c"shoot_factor_mp", |n| &mut n.shoot_mp),
    (c"bounce_damage_factor", |n| &mut n.bounce_damage),
    (c"vis_transparency_factor", |n| &mut n.transparency),
    (c"sound_occlusion_factor", |n| &mut n.occlusion),
    (c"flotation_factor", |n| &mut n.flotation),
    (c"injurious_factor", |n| &mut n.injurious),
    (c"density_factor", |n| &mut n.density),
    (c"collision_sound_vel", |n| &mut n.collision_sound_velocity),
];

/// The lines of `material_pairs.ltx`, in the order of [`Pair::texts`]
const TEXTS: [&CStr; 5] = [c"breaking_sounds", c"step_sounds", c"collide_sounds", c"collide_particles", c"collide_marks"];

/// The two text files with changes
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Changes {
    Materials = 0,
    Pairs = 1,
}

/// What the library asks the engine for while it loads
pub trait Host {
    /// Opens one of the text files. Returns how many sections it has, 0 if there is no such file.
    fn open(&mut self, which: Changes) -> u32;
    fn section(&mut self, index: u32) -> CString;
    /// The value of a line, `Some(None)` if the line has none
    fn line(&mut self, section: u32, key: &CStr) -> Option<Option<CString>>;
    fn log(&mut self, text: &CStr);
}

#[derive(Default)]
pub struct Library {
    materials: Vec<Material>,
    pairs: Vec<Pair>,
    /// For each two materials the number of their pair, or [`NONE`]
    table: Vec<u32>,
}

fn wanted(r: &mut Reader<'_>, chunk: u32) -> Result<bool, Error> {
    Ok(r.find_chunk(chunk).is_some_and(|c| c.size != 0))
}

/// A chunk without which the engine stops
fn needed(r: &mut Reader<'_>, chunk: u32) -> Result<(), Error> {
    if wanted(r, chunk)? { Ok(()) } else { Err(Error::OutOfBounds) }
}

fn text(r: &mut Reader<'_>) -> Result<CString, Error> {
    CString::new(r.r_string_z()?).map_err(|_| Error::OutOfBounds)
}

/// The chunks inside a chunk
fn each(r: &mut Reader<'_>, chunk: u32, mut f: impl FnMut(&mut Reader<'_>) -> Result<(), Error>) -> Result<(), Error> {
    let Some(list) = r.open_chunk(chunk)? else { return Ok(()) };
    let mut list = list.reader();
    let mut end = None;
    while let Some((_, chunk)) = list.open_chunk_iterator(end)? {
        f(&mut chunk.reader())?;
        end = Some(chunk.end);
    }
    Ok(())
}

/// Flags of `SGameMtl`
pub(crate) mod flag {
    pub const TAKES_BLOOD: u32 = 1 << 4;
    pub const PASSABLE: u32 = 1 << 7;
}

impl Material {
    pub(crate) fn is(&self, flag: u32) -> bool {
        self.n.flags & flag != 0
    }
    /// It ends with a zero.
    pub fn name(&self) -> *const c_char {
        self.name.at
    }
    pub fn numbers(&self) -> &Numbers {
        &self.n
    }
    fn load(r: &mut Reader<'_>) -> Result<Material, Error> {
        needed(r, 0x1000)?;
        let id = r.any_u32() as i32;
        let name = Some(text(r)?).into();
        let description = if wanted(r, 0x1005)? { Some(text(r)?) } else { None }.into();
        let mut m = Material { id, name, description, n: Numbers::default() };
        let n = &mut m.n;
        needed(r, 0x1001)?;
        n.flags = r.any_u32();
        needed(r, 0x1002)?;
        n.friction = r.any_float();
        n.damping = r.any_float();
        n.spring = r.any_float();
        n.bounce_start_velocity = r.any_float();
        n.bouncing = r.any_float();
        needed(r, 0x1003)?;
        n.shoot = r.any_float();
        n.bounce_damage = r.any_float();
        n.transparency = r.any_float();
        n.occlusion = r.any_float();
        n.shoot_mp = if wanted(r, 0x1008)? { r.any_float() } else { n.shoot };
        if wanted(r, 0x1004)? {
            n.flotation = r.any_float();
        }
        if wanted(r, 0x1006)? {
            n.injurious = r.any_float();
        }
        if wanted(r, 0x1007)? {
            n.density = r.any_float();
        }
        Ok(m)
    }
}

impl Pair {
    fn load(r: &mut Reader<'_>) -> Result<Pair, Error> {
        needed(r, 0x1000)?;
        let (first, second, id) = (r.any_u32() as i32, r.any_u32() as i32, r.any_u32() as i32);
        needed(r, 0x1002)?;
        let breaking = text(r)?;
        needed(r, 0x1003)?;
        let steps = text(r)?;
        needed(r, 0x1005)?;
        let texts = [breaking, steps, text(r)?, text(r)?, text(r)?];
        Ok(Pair { first, second, id, texts })
    }
}

/// `CInifile::r_bool`
pub(crate) fn is_true(value: &[u8]) -> bool {
    [&b"on"[..], b"yes", b"true", b"1"].iter().any(|t| value.eq_ignore_ascii_case(t))
}

/// `xr_string::Trim`
fn trimmed(word: &[u8]) -> &[u8] {
    let blank = |c: &u8| b" \t\n\r\x0c\x0b".contains(c);
    let start = word.iter().position(|c| !blank(c)).unwrap_or(word.len());
    let end = word.iter().rposition(|c| !blank(c)).map_or(start, |i| i + 1);
    &word[start..end]
}

/// Numbers new entries of a list behind those it has when the first is added
fn next_id(biggest: &mut i32, ids: impl Iterator<Item = i32>) -> i32 {
    if *biggest == -1 {
        *biggest = ids.fold(-1, i32::max);
    }
    *biggest = biggest.wrapping_add(1);
    *biggest
}

fn say(host: &mut dyn Host, parts: &[&[u8]]) {
    host.log(&CString::new(parts.concat()).unwrap_or_default());
}

impl Library {
    /// An error means that the file is damaged.
    pub fn load(data: &[u8], host: &mut dyn Host) -> Result<Library, Error> {
        let mut lib = Library::default();
        let r = &mut Reader::new(data)?;
        needed(r, CHUNK_VERSION)?;
        if r.r_u16()? != VERSION {
            host.log(c"CGameMtlLibrary: invalid version. Library can't load.");
            return Ok(lib);
        }
        needed(r, CHUNK_AUTOINC)?;
        each(r, CHUNK_MATERIALS, |r| Ok(lib.materials.push(Material::load(r)?)))?;
        lib.change_materials(host);
        each(r, CHUNK_PAIRS, |r| Ok(lib.pairs.push(Pair::load(r)?)))?;
        lib.change_pairs(host);
        lib.make_table();
        Ok(lib)
    }

    fn change_materials(&mut self, host: &mut dyn Host) {
        let mut biggest = -1;
        for section in 0..host.open(Changes::Materials) {
            let name = host.section(section);
            let (i, what) = match self.materials.iter().position(|m| m.name.bytes() == name.as_bytes()) {
                Some(i) => (i, &b"[materials.ltx] Changing existing material "[..]),
                None => {
                    let id = next_id(&mut biggest, self.materials.iter().map(|m| m.id));
                    self.materials.push(Material { id, name: Some(name).into(), description: None.into(), n: Numbers::default() });
                    (self.materials.len() - 1, &b"[materials.ltx] Adding new material "[..])
                }
            };
            let m = &mut self.materials[i];
            say(host, &[what, m.name.bytes(), b", id ", m.id.to_string().as_bytes()]);

            if let Some(value) = host.line(section, c"desc") {
                m.description = value.into();
            }
            for (key, bit) in FLAGS {
                if let Some(value) = host.line(section, key) {
                    let on = is_true(value.unwrap_or_default().as_bytes());
                    m.n.flags = m.n.flags & !(1 << bit) | (on as u32) << bit;
                }
            }
            for (key, place) in NUMBERS {
                if let Some(value) = host.line(section, key) {
                    *place(&mut m.n) = num::atof(value.unwrap_or_default().as_bytes()) as f32;
                }
            }
        }
    }

    fn change_pairs(&mut self, host: &mut dyn Host) {
        let mut biggest = -1;
        for section in 0..host.open(Changes::Pairs) {
            let name = host.section(section);
            // the words between the signs, of every line of the text
            let mut words = name.as_bytes().split(|c| matches!(c, b'@' | b'\n')).filter(|w| !w.is_empty()).map(trimmed);
            let (Some(first), Some(second)) = (words.next(), words.next()) else {
                say(host, &[b"![material_pairs.ltx] encountered wrongly defined pair ", name.as_bytes(), b", two materials are required"]);
                continue;
            };
            let ids = [self.id_of(first), self.id_of(second)];
            if let Some(unknown) = ids.iter().position(|&id| id == NONE) {
                let word = [first, second][unknown];
                say(host, &[b"![material_pairs.ltx] encountered unknown material ", word, b" in string ", name.as_bytes(), b", skip"]);
                continue;
            }
            let [first, second] = ids.map(|id| id as i32);
            let (i, what) = match self.pairs.iter().position(|p| p.first == first && p.second == second) {
                Some(i) => (i, &b"[material_pairs.ltx] Changing existing material pair "[..]),
                None => {
                    let id = next_id(&mut biggest, self.pairs.iter().map(|p| p.id));
                    self.pairs.push(Pair { first, second, id, texts: Default::default() });
                    (self.pairs.len() - 1, &b"[material_pairs.ltx] Adding new material pair "[..])
                }
            };
            let names = [first, second].map(|id| self.materials.get(self.index_of_id(id) as usize).map_or(&b""[..], |m| m.name.bytes()));
            say(host, &[what, names[0], b" | ", names[1], b", id ", self.pairs[i].id.to_string().as_bytes()]);

            let pair = &mut self.pairs[i];
            for (key, text) in TEXTS.into_iter().zip(&mut pair.texts) {
                if let Some(value) = host.line(section, key) {
                    *text = value.unwrap_or_default();
                }
            }
        }
    }

    fn make_table(&mut self) {
        let count = self.materials.len() as u32;
        self.table = vec![NONE; self.materials.len() * self.materials.len()];
        for i in 0..self.pairs.len() {
            let [a, b] = [self.pairs[i].first, self.pairs[i].second].map(|id| self.index_of_id(id) as u32);
            for place in [a.wrapping_mul(count).wrapping_add(b), b.wrapping_mul(count).wrapping_add(a)] {
                // the C++ writes behind the table for a pair of unknown materials
                if let Some(entry) = self.table.get_mut(place as usize) {
                    *entry = i as u32;
                }
            }
        }
    }

    /// The first material with that number, or how many there are
    pub fn index_of_id(&self, id: i32) -> u16 {
        self.materials.iter().position(|m| m.id == id).unwrap_or(self.materials.len()) as u16
    }

    /// The materials in the triangles of a level get their numbers. The first triangle whose material is not there
    pub fn translate(&self, tris: &mut [Tri]) -> Result<(), usize> {
        let all: Vec<_> = self.materials.iter().map(|m| level_mesh::Material { id: m.id, flags: m.n.flags }).collect();
        level_mesh::translate_materials(&all, tris)
    }

    fn position(&self, name: &[u8]) -> Option<usize> {
        self.materials.iter().position(|m| m.name.bytes().eq_ignore_ascii_case(name))
    }

    /// The first material with that name, or how many there are
    pub fn index_of(&self, name: &[u8]) -> u16 {
        self.position(name).unwrap_or(self.materials.len()) as u16
    }

    /// The number of the material with that name, or [`NONE`]
    pub fn id_of(&self, name: &[u8]) -> u32 {
        self.position(name).map_or(NONE, |i| self.materials[i].id as u32)
    }
}

// ---- the text files ----

/// `materials.ltx` or `material_pairs.ltx`, as far as the game has them
struct Texts(Option<Config>);

impl Host for Texts {
    fn open(&mut self, which: Changes) -> u32 {
        let name: &[u8] = if which == Changes::Pairs { b"materials\\material_pairs.ltx" } else { b"materials\\materials.ltx" };
        let files = game::files();
        let path = files.path_in(c"$game_data$", name);
        self.0 = files.exists(None, &path).then(|| Config::of_file(&path));
        self.0.as_ref().map_or(0, |config| config.sections().len() as u32)
    }
    fn section(&mut self, index: u32) -> CString {
        self.at(index).map(|section| c_text(section.name.text())).unwrap_or_default()
    }
    fn line(&mut self, section: u32, key: &CStr) -> Option<Option<CString>> {
        let line = self.at(section)?.line(key.to_bytes())?;
        Some((!line.second.c_text().is_null()).then(|| c_text(line.second.text())))
    }
    fn log(&mut self, text: &CStr) {
        configs::log(text.to_bytes());
    }
}
impl Texts {
    fn at(&self, index: u32) -> Option<&configs::Sect> {
        self.0.as_ref()?.sections().get(index as usize)
    }
}

/// The items of a list with commas. Of sounds, one with a star stands for all files of sounds that fit, without their endings.
fn items(list: &[u8], are_sounds: bool) -> impl Iterator<Item = Vec<u8>> + '_ {
    let size = if are_sounds { 128 } else { 256 };
    (0..item_count(list)).flat_map(move |i| {
        let one = item(list, i, size);
        if !are_sounds || !one.contains(&b'*') {
            return vec![one.to_vec()];
        }
        let mut found = game::files().list(b"$game_sounds$", &[one, b".ogg"].concat());
        for name in &mut found {
            name.truncate(name.iter().rposition(|&c| c == b'.').unwrap_or(name.len()));
        }
        found
    })
}

// ---- C interface, see src/xrEngine/GameMtlLib.h ----

fn c_text(text: &[u8]) -> CString {
    CString::new(text).unwrap_or_default()
}

/// `XrRsSpan`: things in a row that stay
#[repr(C)]
struct Span<T> {
    first: *const T,
    count: usize,
}
impl<T> Span<T> {
    fn all(&self) -> &[T] {
        // SAFETY: they stay as long as this.
        unsafe { core::slice::from_raw_parts(self.first, self.count) }
    }
    /// They are not dropped before the game ends its library, and then with [`Span::end`].
    fn of(things: Vec<T>) -> Self {
        let things = Box::leak(things.into_boxed_slice());
        Span { first: things.as_ptr(), count: things.len() }
    }
    fn end(&mut self) {
        // SAFETY: from `of`, and not used again.
        drop(unsafe { Box::from_raw(ptr::slice_from_raw_parts_mut(self.first.cast_mut(), self.count)) });
        *self = Span::of(Vec::new());
    }
}

/// `SGameMtlPair`: the sounds, particles and marks where two materials meet
#[repr(C)]
pub struct Meeting {
    /// Of breaking, steps and collisions
    sounds: [Span<Held>; 3],
    particles: Span<SharedStr>,
    marks: Marks,
    first: i32,
    second: i32,
}
const _: () = assert!(size_of::<Meeting>() == 96 && core::mem::offset_of!(Meeting, marks) == 64);

const MOST_ITEMS: usize = 20;

impl Meeting {
    /// What it sounds like when one runs into the other
    pub(crate) fn collision_sounds(&self) -> &[Held] {
        self.sounds[2].all()
    }
    /// The names of particles
    pub(crate) fn dust(&self) -> &[SharedStr] {
        self.particles.all()
    }
    /// What it leaves on the wall
    pub(crate) fn marks(&self) -> &[*mut crate::graphics::shaders::Shader] {
        &self.marks
    }

    /// `GetMtl1`: the number in the file of the second material
    pub(crate) fn second(&self) -> i32 {
        self.second
    }
    pub(crate) fn step_sounds(&self) -> &[Held] {
        self.sounds[1].all()
    }

    fn of(pair: &Pair) -> Meeting {
        let list = |i: usize, most: usize| {
            let text = pair.texts[i].as_bytes();
            if item_count(text) > most {
                configs::stop(&[b"too many items for two materials: ", text].concat());
            }
            items(text, i < 3)
        };
        let sounds = [0, 1, 2].map(|i| Span::of(list(i, MOST_ITEMS + 2).map(|name| Held::new(&c_text(&name), AS_THE_FILE_SAYS)).collect()));
        let particles = Span::of(list(3, MOST_ITEMS).map(|name| configs::shared(&name)).collect());
        let mut marks = Marks::default();
        for name in list(4, MOST_ITEMS) {
            // SAFETY: a text
            unsafe { kept_shaders::xr_rs_marks_add(&mut marks, c_text(&name).as_ptr()) };
        }
        Meeting { sounds, particles, marks, first: pair.first, second: pair.second }
    }
}
impl Drop for Meeting {
    fn drop(&mut self) {
        self.sounds.iter_mut().for_each(Span::end);
        self.particles.end();
        // SAFETY: its own
        unsafe { kept_shaders::xr_rs_marks_free(&mut self.marks) };
    }
}

/// What the game has loaded
struct Loaded {
    library: Library,
    meetings: Vec<Meeting>,
}
static LOADED: AtomicPtr<Loaded> = AtomicPtr::new(ptr::null_mut());

fn loaded() -> Option<&'static Loaded> {
    // SAFETY: it goes when the game does, and nobody asks then.
    unsafe { LOADED.load(Acquire).as_ref() }
}

/// `XrRsMaterialList`: C++ reads the materials where they are.
#[repr(C)]
pub struct List {
    first: AtomicPtr<Material>,
    count: AtomicU32,
}
#[allow(non_upper_case_globals)]
#[unsafe(no_mangle)]
pub static xr_rs_material_list: List = List { first: AtomicPtr::new(ptr::null_mut()), count: AtomicU32::new(0) };

/// The material with that place in the list
pub fn at(index: u16) -> Option<&'static Material> {
    loaded()?.library.materials.get(usize::from(index))
}
/// `GMLib.GetMaterialIdx`: [`Library::index_of`] of the game's
pub fn index_of(name: &[u8]) -> u16 {
    loaded().map_or(u16::MAX, |all| all.library.index_of(name))
}
/// `MtlTransparent`: how much light comes through
pub fn transparency(index: u16) -> f32 {
    at(index).map_or(0.0, |material| material.n.transparency)
}

/// Reads `gamemtl.xr`. Without that file, which goes to the log, there are no materials. The game stops if it is damaged.
pub(crate) fn load() {
    let files = game::files();
    let path = files.path_in(c"$game_data$", b"gamemtl.xr");
    let Some(file) = files.open(&path) else { return configs::log(&[b"! Can't find game material file: ", &path[..]].concat()) };
    let Ok(library) = Library::load(&file, &mut Texts(None)) else { return configs::stop(b"gamemtl.xr is damaged") };
    let meetings = library.pairs.iter().map(Meeting::of).collect();
    let new = Box::into_raw(Box::new(Loaded { library, meetings }));
    // SAFETY: it stays in its box.
    let materials = unsafe { &(*new).library.materials };
    xr_rs_material_list.first.store(materials.as_ptr().cast_mut(), Release);
    xr_rs_material_list.count.store(materials.len() as u32, Release);
    end(LOADED.swap(new, AcqRel));
}

fn end(old: *mut Loaded) {
    if !old.is_null() {
        // SAFETY: from `load`. The game has said that nobody uses it.
        drop(unsafe { Box::from_raw(old) });
    }
}

/// The materials in the triangles of a level get their numbers. How many are done: all, or up to the first whose material is not there
///
/// # Safety
/// There are so many triangles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_materials_translate(tris: *mut Tri, count: u32) -> u32 {
    let tris = if count == 0 { &mut [] } else { unsafe { core::slice::from_raw_parts_mut(tris, count as usize) } };
    let Some(Loaded { library: lib, .. }) = loaded() else { return 0 };
    lib.translate(tris).map_or_else(|at| at as u32, |()| count)
}

/// `RegisterModel`: the bones of a model get the numbers of their materials.
///
/// # Safety
/// It is a model.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_materials_know_model(model: Look) {
    let Some(Loaded { library: lib, .. }) = loaded() else { return };
    let bones = unsafe { hands::bones(model) };
    if bones.is_null() {
        return;
    }
    let dynamic = |index: u16, why: &[u8]| {
        const DYNAMIC: u32 = 1 << 8;
        if lib.materials.get(index as usize).is_none_or(|m| m.n.flags & DYNAMIC == 0) {
            configs::stop(why);
        }
        index
    };
    let usual = dynamic(lib.index_of(b"default_object"), b"'default_object' - must be dynamic");
    for bone in 0..unsafe { hands::bone_count(bones) } {
        let name = unsafe { CStr::from_ptr(hands::material_name(bones, bone)) }.to_bytes();
        let number = if name.is_empty() { usual } else { dynamic(lib.index_of(name), b"Required dynamic game material") };
        unsafe { hands::set_material(bones, bone, number) };
    }
}

pub(crate) fn unload() {
    xr_rs_material_list.count.store(0, Release);
    xr_rs_material_list.first.store(ptr::null_mut(), Release);
    end(LOADED.swap(ptr::null_mut(), AcqRel));
}

/// Null if nothing is known about these two. The game stops if there are no such materials.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn xr_rs_materials_meet(a: u16, b: u16) -> *const Meeting {
    let there = loaded().and_then(|all| {
        let count = all.library.materials.len();
        let [a, b] = [a, b].map(usize::from);
        (a < count && b < count).then(|| all.meetings.get(all.library.table[b * count + a] as usize))
    });
    match there {
        Some(meeting) => meeting.map_or(ptr::null(), ptr::from_ref),
        None => {
            configs::stop(b"(idx0 < material_count) && (idx1 < material_count)");
            ptr::null()
        }
    }
}

/// The first with that number, or how many there are. 0 before they are loaded
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_materials_index_of_id(id: i32) -> u16 {
    loaded().map_or(0, |all| all.library.index_of_id(id))
}

pub(crate) fn index_of_name(name: &[u8]) -> u16 {
    loaded().map_or(0, |all| all.library.index_of(name))
}

/// # Safety
/// `name` must be a text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_materials_index_of(name: *const c_char) -> u16 {
    loaded().map_or(0, |all| all.library.index_of(unsafe { CStr::from_ptr(name) }.to_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_code::stream::Writer;

    #[derive(Default)]
    struct Files {
        now: usize,
        files: [Vec<(&'static str, Vec<(&'static str, &'static str)>)>; 2],
        log: Vec<String>,
    }

    impl Host for Files {
        fn open(&mut self, which: Changes) -> u32 {
            self.now = which as usize;
            self.files[self.now].len() as u32
        }
        fn section(&mut self, index: u32) -> CString {
            CString::new(self.files[self.now][index as usize].0).unwrap()
        }
        fn line(&mut self, section: u32, key: &CStr) -> Option<Option<CString>> {
            let lines = &self.files[self.now][section as usize].1;
            lines.iter().find(|l| l.0.as_bytes() == key.to_bytes()).map(|l| (!l.1.is_empty()).then(|| CString::new(l.1).unwrap()))
        }
        fn log(&mut self, text: &CStr) {
            self.log.push(text.to_str().unwrap().into());
        }
    }

    fn file(names: &[(&str, i32)]) -> Vec<u8> {
        let mut w = Writer::new();
        w.w_chunk(CHUNK_VERSION, &1u16.to_le_bytes()).unwrap();
        w.w_chunk(CHUNK_AUTOINC, &[0; 8]).unwrap();
        w.open_chunk(CHUNK_MATERIALS).unwrap();
        for (i, (name, id)) in names.iter().enumerate() {
            w.open_chunk(i as u32).unwrap();
            w.w_chunk(0x1000, &[&id.to_le_bytes()[..], name.as_bytes(), b"\0"].concat()).unwrap();
            w.w_chunk(0x1001, &[0; 4]).unwrap();
            w.w_chunk(0x1002, &[0; 20]).unwrap();
            w.w_chunk(0x1003, &[0.5f32.to_le_bytes(); 4].concat()).unwrap();
            w.close_chunk().unwrap();
        }
        w.close_chunk().unwrap();
        w.into_data()
    }

    #[test]
    fn text_files_change_and_add() {
        let mut host = Files::default();
        host.files[0] = vec![("metal", vec![("flag_passable", "on"), ("friction", "2.5"), ("desc", "")]), ("mud", vec![])];
        host.files[1] = vec![("metal@", vec![]), ("metal@air", vec![]), ("MUD @ metal", vec![("step_sounds", "a,b")])];
        let lib = Library::load(&file(&[("wood", 7), ("metal", 3)]), &mut host).unwrap();
        assert_eq!(lib.materials[1].n.flags, 1 << 7);
        assert_eq!(lib.materials[1].n.friction, 2.5);
        assert_eq!((lib.materials[1].n.shoot_mp, lib.materials[1].n.flotation), (0.5, 1.0));
        assert_eq!((lib.id_of(b"Mud"), lib.index_of(b"mud"), lib.index_of_id(3), lib.index_of_id(4)), (8, 2, 1, 3));
        assert_eq!(lib.table, [NONE, NONE, NONE, NONE, NONE, 0, NONE, 0, NONE]);
        assert_eq!(lib.pairs[0].texts[1].as_c_str(), c"a,b");
        assert_eq!(
            host.log,
            [
                "[materials.ltx] Changing existing material metal, id 3",
                "[materials.ltx] Adding new material mud, id 8",
                "![material_pairs.ltx] encountered wrongly defined pair metal@, two materials are required",
                "![material_pairs.ltx] encountered unknown material air in string metal@air, skip",
                "[material_pairs.ltx] Adding new material pair mud | metal, id 0",
            ]
        );
    }

    #[test]
    fn damaged_files() {
        let data = file(&[("wood", 7)]);
        // Zeros follow the end of the file.
        let cut = Library::load(&data[..data.len() - 3], &mut Files::default()).unwrap();
        assert_eq!(cut.materials[0].name.bytes(), b"wood");
        assert!(Library::load(&data[..data.len() - 30], &mut Files::default()).is_err());
        assert!(Library::load(&[], &mut Files::default()).is_err());
    }
}

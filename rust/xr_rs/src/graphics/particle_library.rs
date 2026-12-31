//! All effects and groups of the game, with their shaders. Ported from `PSLibrary.cpp` and `ParticleEffectDef.cpp`; what is in
//! the files is read in [`crate::particles::def`].

use super::model::{host, Shared, Visual};
use super::particle_model::particle_host;
use super::shaders::Shader;
use crate::configs::{Config, NotWritten};
use crate::file_system::game::files;
use crate::particles::def::{self, ConfigSink, Library, Name};
use crate::text_and_console::settings::say;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use std::ffi::CString;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const FOLDER: &CStr = c"$game_particles$";

/// What still runs keeps this, but without shaders.
pub(super) struct Loaded {
    pub(super) all: Arc<Library>,
    look: Mutex<Option<Look>>,
}
/// What the graphics card needs
struct Look {
    /// Of each effect, counted. Null if it has none
    shaders: Vec<*mut Shader>,
    /// Its corners are written anew in every picture.
    sprites: Arc<Shared>,
}
// SAFETY: shaders do not care which thread counts them.
unsafe impl Send for Look {}
impl Drop for Look {
    fn drop(&mut self) {
        for &shader in self.shaders.iter().filter(|shader| !shader.is_null()) {
            // SAFETY: it was counted for this.
            unsafe { (host().drop_shader)(shader) };
        }
    }
}

static LIBRARY: Mutex<Option<Arc<Loaded>>> = Mutex::new(None);
fn library() -> MutexGuard<'static, Option<Arc<Loaded>>> {
    LIBRARY.lock().unwrap_or_else(PoisonError::into_inner)
}
pub(super) fn loaded() -> Arc<Loaded> {
    library().clone().expect("the particles are not loaded")
}

impl Loaded {
    fn look(&self) -> MutexGuard<'_, Option<Look>> {
        self.look.lock().unwrap_or_else(PoisonError::into_inner)
    }
    pub(super) fn has_shaders(&self) -> bool {
        self.look().is_some()
    }
    /// Gives a new model what effect `number` is drawn with.
    ///
    /// # Safety
    /// Nobody else uses it yet.
    pub(super) unsafe fn dress(&self, v: *mut Visual, number: usize) {
        if let Some(look) = &*self.look() {
            Visual::dress_as_sprites(v, look.shaders[number], look.sprites.clone());
        }
    }
}

fn archive_path() -> Vec<u8> {
    files().path_in(c"$game_data$", b"particles.xr")
}

/// The loose files, and what the archive has besides
///
/// # Safety
/// The renderer is there.
unsafe fn load(archive: Option<Vec<u8>>) {
    unload();
    let mut all = Library::default();
    let archive = archive.unwrap_or_default();
    let place = String::from_utf8_lossy(&archive).into_owned();
    // The game stops where it did with C++: something is missing that has to be there.
    let stop = |all: &Library, file: &str| -> ! { panic!("Can't read particles from {file}\n{}", all.problems.last().map_or("".into(), |p| p.to_string_lossy())) };
    let folder = files().path_in(FOLDER, b"");
    for name in files().list(&folder, b"*.pe,*.pg") {
        let path = files().path_in(FOLDER, &name);
        if all.read_file(&name, &Config::of_file(&path)).is_err() {
            stop(&all, &String::from_utf8_lossy(&path));
        }
    }
    let loose_problems = all.problems.len();
    let file = Some(&archive).filter(|path| !path.is_empty()).and_then(|path| files().open(path));
    match all.read_archive(file.as_deref()) {
        Ok(true) => {}
        Ok(false) => say(format!("! {place} holds particles of another version")),
        Err(_) => stop(&all, &place),
    }
    drop(file);
    for (i, problem) in all.problems.iter().enumerate() {
        let from = if i < loose_problems { String::new() } else { format!("{place}, ") };
        say(format!("! particles left out: {from}{}", problem.to_string_lossy()));
    }
    let shaders = all.effects.iter().map(|e| match (&e.shader, &e.texture) {
        (Some(shader), Some(texture)) => (host().shader)(shader.as_ptr(), texture.as_ptr(), -1, false),
        _ => null_mut(),
    });
    let look = Look { shaders: shaders.collect(), sprites: Shared::of_sprites() };
    say(format!("* xr_rs: {} effects and {} groups of particles, {} left out", all.effects.len(), all.groups.len(), all.problems.len()));
    *library() = Some(Arc::new(Loaded { all: Arc::new(all), look: Mutex::new(Some(look)) }));
}
fn unload() {
    let gone = library().take();
    if let Some(gone) = gone {
        // What still runs from it does not need them: the parts that are there have their own.
        gone.look().take();
    }
}

// ---- writing, for who makes particles

struct Sink(Config);
impl ConfigSink for Sink {
    fn write(&mut self, section: &str, key: &str, value: Option<&[u8]>) {
        match self.0.set_line(section.as_bytes(), key.as_bytes(), value.unwrap_or_default(), false) {
            Ok(()) => {}
            Err(NotWritten::TooLong) => say(format!("! A line for section [{section:.64}] is too long for a config and is not written: {key:.64}")),
            Err(NotWritten::NoSection) => panic!("Empty section passed into CInifile::w_string()"),
            Err(NotWritten::Exists) => panic!("name[{key}] already exist in section[{section}]"),
        }
    }
}
/// # Safety
/// The renderer is there.
unsafe fn write(path: &[u8], data: &[u8]) {
    let path = CString::new(path).unwrap_or_default();
    (particle_host().write)(path.as_ptr(), data.as_ptr(), data.len() as u32);
}
/// As loose files, instead of those that are there
unsafe fn write_loose(all: &Library) {
    (particle_host().delete_files)();
    let write = |name: &Name, extension: &[u8], save: &dyn Fn(&mut dyn ConfigSink)| {
        let mut sink = Sink(Config::empty());
        save(&mut sink);
        let mut path = files().path_in(FOLDER, name.as_ref().map_or(b"", |n| n.as_bytes()));
        path.extend_from_slice(extension);
        let text = sink.0.text(|section, line| {
            say(format!("! The line '{:.64}' in [{}] is too long for a config and is not saved", String::from_utf8_lossy(line), String::from_utf8_lossy(section)));
        });
        Config::forget(&path);
        write(&path, &text);
    };
    for e in &all.effects {
        write(&e.name, b".pe", &|sink| e.save_config(sink));
    }
    for g in &all.groups {
        write(&g.name, b".pg", &|sink| g.save_config(sink));
    }
}

// ---- C interface, declared for C++ in src/Include/xrRender/ParticleCustom.h ----

/// `particles.xr` and the loose files
///
/// # Safety
/// The renderer is there, for all of these.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_particle_library_load() {
    load(Some(archive_path()));
}
/// The renderer goes.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_particle_library_unload() {
    unload();
}
/// Writes all as loose files.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_particle_library_export() {
    load(Some(archive_path()));
    write_loose(&loaded().all);
}
/// Writes all loose files into `particles.xr`.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_particle_library_import() {
    load(None);
    let all = loaded().all.clone();
    say(format!("Loaded particles: {}", all.loose_names.len()));
    write(&archive_path(), &all.save());
    load(Some(archive_path()));
}
/// The names of all loose files, for the console
///
/// # Safety
/// `take` gets back `to`.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_particle_library_names(to: *mut c_void, take: unsafe extern "C" fn(to: *mut c_void, name: *const c_char)) {
    let library = library().clone();
    for name in library.iter().flat_map(|library| &library.all.loose_names) {
        take(to, name.as_ref().map_or(c"".as_ptr(), |n| n.as_ptr()));
    }
}

impl def::Config for Config {
    fn value(&self, section: &[u8], key: &[u8]) -> Option<Option<&[u8]>> {
        let second = &self.section(section)?.line(key)?.second;
        Some((!second.c_text().is_null()).then(|| second.text()))
    }
}

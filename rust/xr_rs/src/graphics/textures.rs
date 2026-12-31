//! Textures: made and found by their names, loaded on other threads, shown to shaders, unloaded and freed. Also films, animated
//! pictures and sequences, whose picture changes while they are shown. Ported from `dx10SH_Texture.cpp`, `gifPlayer.cpp`,
//! `xrTheora_Surface.cpp`, `tntQAVI.cpp` and what `ResourceManager*.cpp` had of textures.
//!
//! C++ reads these objects as `CTexture` (`SH_Texture.h`) and counts them up itself. What a texture has on the graphics card is in
//! `gpu/dx11/card_texture.rs`, how its picture is made from a file in `gpu/dx11/texture_load.rs`, which file that is in
//! `texture_files.rs`, and which ones go when memory is needed in `texture_upkeep.rs`.

use super::gif;
use super::made_pictures::picture_ending;
use super::resources::Names;
use super::texture::{xr_rs_texture_bump, xr_rs_texture_material};
use super::shared::Held;
use super::texture_budget as budget;
use super::texture_files::{self as files, Kind};
use crate::file_system::game::{self, GameFile};
use crate::films::{avi, Film as Theora};
use crate::gpu::dx11::binding::{view, Binding};
use crate::gpu::dx11::buffers::unmap;
use crate::gpu::dx11::card_pictures::{self as pictures, xr_rs_card_picture, AnimatedTime, Frame};
use crate::gpu::dx11::card_texture as card;
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::objects::{Any, Device1};
use crate::gpu::dx11::texture_load::{self as load, D3dx};
use crate::gpu::dx11::texture_queue::QUEUE;
use core::ffi::{c_char, CStr};
use core::cell::Cell;
use core::marker::PhantomPinned;
use core::ptr::{null, null_mut};
use std::ffi::CString;
use std::io::Write;
use std::sync::atomic::{
    AtomicBool, AtomicU32,
    Ordering::{AcqRel, Acquire, Relaxed, Release},
};
use std::sync::{Mutex, MutexGuard};

/// `XrRsTextureHost`: the engine around textures. There is one, and it stays.
#[repr(C)]
pub struct Host {
    pub(crate) device: *const Device1,
    pub(crate) context: *const Object,
    pub(crate) binding: *mut Binding,
    /// `Device.dwFrame` and `dwTimeContinual`
    pub(crate) frame: *const u32,
    pub(crate) clock: *const u32,
    /// The graphics card is there: new textures are loaded at once
    pub(crate) ready: *const u32,
    /// Pictures go to the graphics card without a copy in memory first
    pub(crate) no_copies: *const bool,
    /// Bumps are not looked up; the sharp ones are not wanted; none are
    pub(crate) unknown_bumps: bool,
    pub(crate) no_sharp: bool,
    pub(crate) no_bumps: bool,
    /// How many of the largest sizes are left out for the quality that the player wants
    pub(crate) skipped: extern "C-unwind" fn(path: *const c_char) -> i32,
    pub(crate) look: load::Look,
    pub(crate) make: load::Make,
    /// Has another thread call `xr_rs_texture_load_queued`
    pub(crate) queue: extern "C-unwind" fn(*mut Texture),
    /// Calls `xr_rs_texture_load_now` for all of them, with as many threads as there are, and comes back when they are done
    pub(crate) all_at_once: extern "C-unwind" fn(*const *mut Texture, count: u32),
    pub(crate) log: unsafe extern "C" fn(*const c_char),
    /// Stops the game. It may come back all the same, if the player wants to go on.
    pub(crate) stop: extern "C-unwind" fn(what: *const c_char, which: *const c_char),
}
// SAFETY: C++ made it to be used on all threads.
unsafe impl Sync for Host {}

impl Host {
    unsafe fn device(&self) -> Device1 {
        *self.device
    }
    unsafe fn context(&self) -> Object {
        *self.context
    }
    unsafe fn clock(&self) -> u32 {
        *self.clock
    }
    fn log(&self, line: &[&[u8]]) {
        let mut line = line.concat();
        line.push(0);
        // SAFETY: a text
        unsafe { (self.log)(line.as_ptr().cast()) };
    }
    fn stop(&self, what: &CStr, which: &CStr) {
        (self.stop)(what.as_ptr(), which.as_ptr());
    }
}
/// The whole path of a file of the game, if it is there
fn find(folder: &CStr, name: &CStr, ending: &CStr) -> Option<CString> {
    let files = game::files();
    let path = files.path_in(folder, &[name.to_bytes(), ending.to_bytes()].concat());
    files.exists(None, &path).then(|| CString::new(path).unwrap_or_default())
}
fn open(path: &CStr) -> Option<GameFile> {
    game::files().open(path.to_bytes())
}

/// What is done when a shader gets a texture. The numbers are those of `CTexture::Shows`.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shows {
    /// That is seen at the first time after it was loaded
    Unknown,
    /// Its picture, always the same one
    Picture,
    Theora,
    Avi,
    Sequence,
    Gif,
}

/// What plays in a texture
enum Player {
    Theora { film: *mut Theora<'static>, size: [u32; 2] },
    Avi { film: *mut avi::Avi, size: [u32; 2] },
    Gif { frames: Vec<Frame>, time: AnimatedTime },
}

// `CTexture::flags`
const LOADED: u32 = 1;
/// A thread is at it: nobody else may touch the rest
const LOADING: u32 = 1 << 1;
/// Somebody else fills it, and its picture does not come from a file
const OF_SOMEONE: u32 = 1 << 2;
/// Forth and back
const CYCLED: u32 = 1 << 3;
const MEMORY_AT: u32 = 4;
const MEMORY: u32 = (1 << 27) - 1;
/// In memory only, and goes to the graphics card when it is shown
const STAGING: u32 = 1 << 31;

/// `CTexture`
#[repr(C)]
pub struct Texture {
    references: AtomicU32,
    flags: AtomicU32,
    /// The picture of the game in which it was shown last
    last_used: AtomicU32,
    /// How it shines, from its description
    pub material: f32,
    /// With its zero
    pub name: *const c_char,
    /// The texture with its bumps, or null. The text stays for good.
    pub bump: *const c_char,
    /// Its owner copies the picture and does not show the texture: it stays loaded
    kept: bool,
    /// For the view through a heat camera
    pub hot: bool,
    pub glowing: bool,
    shows: Shows,
    /// `video_Sync`: where the film is to be. `u32::MAX`: it goes by itself
    time: u32,
    pub card: card::Texture,
    // The rest is only for Rust.
    /// Milliseconds for a picture of a sequence
    ms: u32,
    player: Option<Player>,
    /// Somebody took its picture or asked for its size, without showing it
    touched: AtomicBool,
    /// It is from a file, and nothing that plays
    is_plain: AtomicBool,
    /// Nobody saw it in the whole last level, nor asked for it since. Only under the lock of the table
    pub(super) cold: Cell<bool>,
    /// The table has one of its counts, as somebody will ask for it later. Only under the lock of the table
    pub(super) is_awaited: Cell<bool>,
    /// `last_used` when the level before that ended
    pub(super) used_before: Cell<u32>,
    owned_name: CString,
    /// Other threads look at the flags while one has it for loading, so the compiler must not take it for its own.
    _shared: PhantomPinned,
}
const GOES_BY_ITSELF: u32 = u32::MAX;
const _: () = assert!(size_of::<Host>() == 120 && core::mem::offset_of!(Texture, name) == 16 && core::mem::offset_of!(Texture, card) == 40 && core::mem::offset_of!(Texture, ms) == 120);

impl Texture {
    pub fn loaded(&self) -> bool {
        self.flags.load(Acquire) & LOADED != 0
    }
    fn new(name: CString) -> Self {
        Self {
            references: 0.into(),
            flags: 0.into(),
            last_used: 0.into(),
            material: 1.0,
            name: name.as_ptr(),
            bump: null(),
            kept: false,
            hot: false,
            glowing: false,
            shows: Shows::Unknown,
            time: 0,
            card: Default::default(),
            ms: 0,
            player: None,
            touched: false.into(),
            is_plain: false.into(),
            cold: false.into(),
            is_awaited: false.into(),
            used_before: u32::MAX.into(),
            owned_name: name,
            _shared: PhantomPinned,
        }
    }
    fn has(&self, flag: u32) -> bool {
        self.flags.load(Acquire) & flag != 0
    }
    fn set(&self, flag: u32, on: bool) {
        if on {
            self.flags.fetch_or(flag, Release);
        } else {
            self.flags.fetch_and(!flag, Release);
        }
    }
    fn set_memory(&self, bytes: u32) {
        let _ = self.flags.fetch_update(AcqRel, Relaxed, |f| Some(f & !(MEMORY << MEMORY_AT) | (bytes & MEMORY) << MEMORY_AT));
    }
    /// Until no thread loads it
    fn wait(&self) {
        while self.has(LOADING) {
            std::thread::yield_now();
        }
    }

    // ---- For `texture_upkeep.rs`

    /// It is there, and always shows the same.
    pub fn is_plain_picture(&self) -> bool {
        self.loaded() && self.shows == Shows::Picture
    }
    /// `video_Sync`: a film shows what it has at this time.
    pub fn show_at(&mut self, time: u32) {
        self.time = time;
    }
    /// It stays loaded also when nobody shows it.
    pub fn keep(&mut self) {
        self.kept = true;
    }
    pub(super) fn hold(&self) {
        self.references.fetch_add(1, Relaxed);
    }
    pub(super) fn count(&self) -> &AtomicU32 {
        &self.references
    }
    pub(super) fn text(&self) -> &[u8] {
        self.owned_name.as_bytes()
    }
    pub(super) fn memory(&self) -> u32 {
        self.flags.load(Relaxed) >> MEMORY_AT & MEMORY
    }
    pub(super) fn references(&self) -> u32 {
        self.references.load(Relaxed)
    }
    /// Without the count of the table
    pub(super) fn holders(&self) -> u32 {
        self.references().saturating_sub(self.is_awaited.get().into())
    }
    pub(super) fn is_kept(&self) -> bool {
        self.kept
    }
    pub(super) fn is_of_someone(&self) -> bool {
        self.has(OF_SOMEONE)
    }
    pub(super) fn is_loaded(&self) -> bool {
        self.has(LOADED)
    }
    /// It comes back by itself when somebody shows it, so it may be missing until then.
    pub(super) fn can_wait(&self) -> bool {
        self.is_plain.load(Relaxed) && !self.kept && !self.touched.load(Relaxed)
    }
    pub(super) fn last_used(&self) -> u32 {
        self.last_used.load(Relaxed)
    }
    /// Somebody shows it in this frame without a shader that asks for it.
    pub(super) fn used_in(&self, frame: u32) {
        self.last_used.store(frame, Relaxed);
    }
    /// How shaders see it now
    pub(super) fn seen(&self) -> Object {
        self.card.seen
    }

    // ---- Loading

    /// What its description says: written only if it is something else, as others read it meanwhile
    unsafe fn describe(&mut self, host: &Host) {
        if !host.unknown_bumps {
            let bump = xr_rs_texture_bump(null_mut(), self.name);
            if bump != self.bump {
                self.bump = bump;
            }
        }
        self.material = xr_rs_texture_material(self.name);
    }
    /// `Load`: nothing if it is loaded or a thread is at it
    unsafe fn load(&mut self, host: &Host) {
        if self.flags.fetch_update(AcqRel, Acquire, |f| (f & (LOADED | LOADING) == 0).then_some(f | LOADING)).is_err() {
            return;
        }
        self.card.forget_size();
        // Somebody may have given it a picture already.
        if self.card.surface.is_null() {
            self.set(OF_SOMEONE, false);
            self.set_memory(0);
            self.is_plain.store(false, Relaxed);
            self.read(host);
        }
        // In this order: who waits for the first must find the second.
        self.set(LOADED, true);
        self.set(LOADING, false);
    }
    unsafe fn read(&mut self, host: &Host) {
        let mut path = CString::default();
        let name = self.owned_name.clone();
        let kind = files::kind(name.as_bytes(), |kind| match find(c"$game_textures$", &name, kind.ending()) {
            Some(found) => {
                path = found;
                true
            }
            None => false,
        });
        match kind {
            Kind::Nothing => return,
            Kind::User => return self.set(OF_SOMEONE, true),
            _ => self.describe(host),
        }
        match kind {
            Kind::Ogm => self.open_theora(host, &path),
            Kind::Avi => self.open_avi(host, &path),
            Kind::Sequence => self.open_sequence(host, &path),
            Kind::Gif => self.open_gif(host, &path),
            _ => {
                let mut memory = 0;
                let picture = picture_of_file(host, &name, true, &mut memory);
                if !picture.is_null() {
                    self.set_memory(memory);
                    self.is_plain.store(true, Relaxed);
                }
                let is_staging = card::loaded(&mut self.card, host.device(), picture);
                self.set(STAGING, is_staging);
            }
        }
        self.look();
    }
    /// `PostLoad`
    fn look(&mut self) {
        self.shows = match self.player {
            Some(Player::Theora { .. }) => Shows::Theora,
            Some(Player::Avi { .. }) => Shows::Avi,
            Some(Player::Gif { .. }) => Shows::Gif,
            None if self.card.is_sequence() => Shows::Sequence,
            None => Shows::Picture,
        };
    }
    /// The picture that a film is written to
    unsafe fn make_screen(&mut self, host: &Host, [width, height]: [u32; 2], path: &CStr) -> bool {
        let made = xr_rs_card_picture(host.device(), pictures::Kind::Film, width, height, null(), &mut self.card.surface, Some(&mut self.card.seen)) >= 0;
        if !made {
            host.stop(c"Invalid video stream", path);
            (self.card.surface, self.card.seen) = (null_mut(), null_mut());
        }
        made
    }
    unsafe fn open_theora(&mut self, host: &Host, path: &CStr) {
        self.time = GOES_BY_ITSELF;
        let mut fault = null();
        let film = crate::films::xr_rs_film_open(path.as_ptr(), &mut fault);
        let Some(played) = film.as_mut() else {
            host.log(&[b"! Can't play film '", path.to_bytes(), b"' (", CStr::from_ptr(fault).to_bytes(), b")"]);
            return host.stop(c"Can't open video stream", path);
        };
        let mut real = [0u32; 2];
        let [width, height] = &mut real;
        crate::films::xr_rs_film_size(played, width, height);
        self.set_memory(real[0].wrapping_mul(real[1]).wrapping_mul(4));
        crate::films::xr_rs_film_play(played, true, host.clock());
        let size = real.map(u32::next_power_of_two);
        self.player = Some(Player::Theora { film, size });
        if !self.make_screen(host, size, path) {
            self.stop_player();
        }
    }
    unsafe fn open_avi(&mut self, host: &Host, path: &CStr) {
        let film = avi::xr_rs_avi_open(path.as_ptr(), host.log);
        if film.is_null() {
            return host.stop(c"Can't open video stream", path);
        }
        let mut size = [0u32; 2];
        let [width, height] = &mut size;
        avi::xr_rs_avi_size(&*film, width, height);
        self.set_memory(size[0].wrapping_mul(size[1]).wrapping_mul(4));
        self.player = Some(Player::Avi { film, size });
        if !self.make_screen(host, size, path) {
            self.stop_player();
        }
    }
    unsafe fn open_sequence(&mut self, host: &Host, path: &CStr) {
        let Some(file) = open(path) else { return host.stop(c"a sequence of pictures is gone", path) };
        let mut load = |name: &CStr, memory: &mut u32| picture_of_file(host, name, false, memory);
        let Some(all) = card::sequence(&mut self.card, host.device(), &file, &mut load) else {
            return host.stop(c"a sequence of pictures is damaged: no pictures a second, or a line is too long", path);
        };
        self.set(CYCLED, all.cycled);
        self.set_memory(all.memory);
        self.ms = all.ms;
    }
    unsafe fn open_gif(&mut self, host: &Host, path: &CStr) {
        let read = open(path).ok_or(c"there is no such file").and_then(|file| gif::read(&file));
        let gif = match read {
            Ok(gif) => gif,
            Err(why) => return host.log(&[b"! [ERROR]: Can't load gif '", path.to_bytes(), b"' (", why.to_bytes(), b")"]),
        };
        let mut frames = Vec::with_capacity(gif.pictures.len());
        for picture in &gif.pictures {
            let mut frame = Frame { surface: null_mut(), seen: null_mut(), delay: picture.delay };
            let data = picture.pixels.as_ptr().cast();
            if xr_rs_card_picture(host.device(), pictures::Kind::Animated, gif.width, gif.height, data, &mut frame.surface, Some(&mut frame.seen)) < 0 {
                drop_frames(frames);
                return host.stop(c"Can't create gif texture", path);
            }
            frames.push(frame);
        }
        let Some(first) = frames.first() else { return };
        (self.card.surface, self.card.seen) = (first.surface, first.seen);
        self.set_memory((frames.len() as u32).wrapping_mul(gif.width * gif.height * 4));
        self.player = Some(Player::Gif { frames, time: AnimatedTime { frame: 0, shown: 0, last: host.clock() } });
    }
    unsafe fn stop_player(&mut self) {
        match self.player.take() {
            Some(Player::Theora { film, .. }) => crate::films::xr_rs_film_free(film),
            Some(Player::Avi { film, .. }) => avi::xr_rs_avi_free(film),
            Some(Player::Gif { frames, .. }) => {
                // The texture shows one of them.
                (self.card.surface, self.card.seen) = (null_mut(), null_mut());
                drop_frames(frames);
            }
            None => {}
        }
    }
    /// `Unload`: it is loaded again when somebody shows it.
    pub(super) unsafe fn unload(&mut self) {
        self.wait();
        if self.has(LOADED) {
            self.set(LOADED | STAGING, false);
            self.give_up();
            self.shows = Shows::Unknown;
        }
    }
    unsafe fn give_up(&mut self) {
        self.stop_player();
        card::drop_all(&mut self.card);
    }

    // ---- Showing

    /// Somebody gives it a picture.
    fn given(&mut self) {
        self.wait();
        if self.text().windows(6).any(|w| w == b"$user$") {
            self.set(OF_SOMEONE, true);
        }
    }
    /// From memory to the graphics card, if it is not there yet
    unsafe fn settle(&mut self, host: &Host) {
        self.wait();
        if self.has(STAGING) {
            self.set(STAGING, false);
            card::settle(&mut self.card, host.device(), host.context());
        }
    }
    /// Writes a picture of a film, if there is another one
    unsafe fn play(&mut self, host: &Host) {
        let clock = host.clock();
        match &mut self.player {
            Some(Player::Theora { film, size, .. }) => {
                let time = if self.time == GOES_BY_ITSELF { clock } else { self.time };
                if crate::films::xr_rs_film_update(&mut **film, time) {
                    let film: &Theora = &**film;
                    write_picture(host, self.card.surface, *size, |to| crate::films::xr_rs_film_picture(film, to, size[0], size[1]));
                }
            }
            Some(Player::Avi { film, size }) => {
                if avi::xr_rs_avi_is_due(&mut **film, clock) {
                    let picture = avi::xr_rs_avi_picture(&mut **film, clock);
                    write_picture(host, self.card.surface, *size, |to| core::ptr::copy_nonoverlapping(picture, to, size[0] as usize * size[1] as usize));
                }
            }
            Some(Player::Gif { frames, time }) => {
                if pictures::xr_rs_card_animate(frames.as_ptr(), frames.len() as u32, clock, time) {
                    let frame = &frames[time.frame as usize];
                    (self.card.surface, self.card.seen) = (frame.surface, frame.seen);
                }
            }
            None => {
                let is_cycled = self.has(CYCLED);
                card::play(&mut self.card, clock, self.ms, is_cycled);
            }
        }
    }
    /// Whether nothing has to be done but to bind the view. Then it counts as shown in this picture of the game.
    #[inline]
    pub(crate) fn plain(&self, frame: u32) -> Option<Object> {
        // The thread that loads it clears its flag at the end.
        if self.flags.load(Acquire) & (LOADING | STAGING) != 0 || self.shows != Shows::Picture {
            return None;
        }
        self.last_used.store(frame, Relaxed);
        Some(self.card.seen)
    }
    /// Gives it to the shaders at `stage`: with the picture of now, or nothing as long as it is not loaded
    pub(crate) unsafe fn bind(&mut self, host: &Host, stage: u32) {
        if self.shows == Shows::Unknown {
            if self.has(LOADED) {
                self.look();
            } else if !self.has(LOADING) {
                // Direct3D makes pictures on other threads only: on this one it would get in their way.
                queue(host, self);
            }
        }
        self.wait();
        if !matches!(self.shows, Shows::Unknown | Shows::Picture) {
            self.play(host);
        }
        self.last_used.store(*host.frame, Relaxed);
        self.settle(host);
        view(host.binding, stage, self.card.seen);
    }
}

unsafe fn drop_frames(frames: Vec<Frame>) {
    for frame in frames {
        for object in [frame.surface, frame.seen] {
            if !object.is_null() {
                Any(object).Release();
            }
        }
    }
}
/// `write` gets room for all pixels, one row after the other.
unsafe fn write_picture(host: &Host, surface: Object, [width, height]: [u32; 2], write: impl FnOnce(*mut u32)) {
    let (to, row) = match crate::gpu::dx11::buffers::map_picture(host.context(), surface) {
        Ok(mapped) => mapped,
        Err(_) => return host.stop(c"Can't write to the texture of a film", c""),
    };
    let (row, width) = (row as usize, width as usize);
    if row == width * 4 {
        write(to.cast());
    } else {
        // The rows of some graphics cards are longer.
        let mut picture = vec![0u32; width * height as usize];
        write(picture.as_mut_ptr());
        for (number, from) in picture.chunks_exact(width.max(1)).enumerate() {
            core::ptr::copy_nonoverlapping(from.as_ptr().cast(), to.add(number * row), width * 4);
        }
    }
    unmap(host.context(), surface);
}

/// `CRender::texture_load`: the picture of a file, held for the caller. `may_copy`: in memory first, if the player wants that
unsafe fn picture_of_file(host: &Host, name: &CStr, may_copy: bool, memory: &mut u32) -> Object {
    let bytes = name.to_bytes();
    let name = CString::new(&bytes[..picture_ending(bytes).unwrap_or(bytes.len())]).unwrap_or_default();
    let mut path = CString::default();
    let mut find = |folder: &CStr, name: &CStr| match find(folder, name, c".dds") {
        Some(found) => {
            path = found;
            true
        }
        None => false,
    };
    let from = files::choose(name.as_bytes(), host.no_sharp, host.no_bumps, |from| find(from.folder(), &name));
    if from.is_fallback {
        host.log(&[b"! Fallback to default bump map: ", name.as_bytes()]);
    }
    if from.of == files::From::Missing {
        host.log(&[b"! Can't find texture '", name.as_bytes(), b"'"]);
    }
    if let Some(stand_in) = from.of.stand_in() {
        if !find(from.of.folder(), stand_in) {
            host.stop(c"a texture that stands in for others is missing", stand_in);
        }
    }
    let Some(file) = open(&path) else {
        host.stop(c"Can't open a texture", &path);
        return null_mut();
    };
    let path = CString::new(path.into_bytes().to_ascii_lowercase()).unwrap_or_default();
    let is_flat = matches!(from.of, files::From::Flat | files::From::FlatSharp);
    let is_staging = may_copy && !*host.no_copies;
    let mut through = load::ThroughD3dx { path: path.as_ptr(), is_staging, info: [0; 9] };
    let d3dx = D3dx { context: (&raw mut through).cast(), look: host.look, make: host.make };
    let asked = (host.skipped)(path.as_ptr()) as u32;
    // Only if all smaller sizes are in the file
    let skipped = files::layout(&file).map_or(asked, |of| budget::skipped(name.as_bytes(), [of.width, of.height], of.levels, asked));
    let skipped = if skipped > asked && files::smaller_layout(&file, skipped as usize).is_some() {
        budget::count_reduced();
        skipped
    } else {
        asked
    };
    load::load(host.device(), &file, &load::How { skipped, is_staging, is_flat_bump: is_flat }, &d3dx, memory)
}

// ---- All there are ------------------------------------------------------------------------------

/// By their names. Nothing that waits for a load is done under this lock but `unload`, and loads don't take it.
#[derive(Default)]
struct All(Option<Names>);
// SAFETY: what the table points to is counted, and only goes when it was taken out under the lock.
unsafe impl Send for All {}
static ALL: Mutex<All> = Mutex::new(All(None));

fn all() -> MutexGuard<'static, All> {
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}
/// Does something with the table while nobody else can
pub(super) fn with_all<R>(what: impl FnOnce(&mut Names) -> R) -> R {
    what(all().0.get_or_insert_default())
}

/// `null` and an empty name are none.
unsafe fn known_name(name: *const c_char) -> Option<CString> {
    if name.is_null() {
        return None;
    }
    let name = CStr::from_ptr(name).to_bytes();
    let name = if name == b"null" { b"" } else { name };
    let name = &name[..picture_ending(name).unwrap_or(name.len())];
    (!name.is_empty()).then(|| CString::new(name).unwrap_or_default())
}
unsafe fn queue(host: &Host, texture: *mut Texture) {
    if QUEUE.add(texture as usize) {
        (host.queue)(texture);
    }
}

// ---- C interface, only for rigs: xr_rs_textures.h of oracle/common/last_layers.sh ----
// The textures must be living ones, and `host` the one of the engine.

/// The one with this name, or a new one, which is loaded beside. Counted for the caller. Null for the name `null`.
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_texture_get(host: &Host, name: *const c_char) -> *mut Texture {
    let Some(name) = known_name(name) else { return null_mut() };
    let (texture, is_new) = with_all(|all| {
        if let Some(same) = all.thing(&name) {
            let same = same as *mut Texture;
            (*same).hold();
            (*same).cold.set(false);
            return (same, false);
        }
        let mut new = Box::new(Texture::new(name));
        *new.references.get_mut() = 1;
        new.describe(host);
        let new = Box::into_raw(new);
        all.add((*new).name, new as usize);
        (new, true)
    });
    if is_new && *host.ready != 0 {
        queue(host, texture);
    }
    texture
}
/// `AcquireTextureForSurface`: for somebody who takes its picture and never shows it. It is loaded when this comes back, also if it
/// was unloaded with the last level.
/// # Safety
/// See above.
pub(super) unsafe fn acquire(host: &Host, name: &CStr) -> Held<Texture> {
    let texture = xr_rs_texture_get(host, name.as_ptr());
    if let Some(texture) = texture.as_mut() {
        texture.keep();
        texture.touched.store(true, Relaxed);
        if *host.ready != 0 && !texture.is_loaded() {
            (host.all_at_once)(&(&raw mut *texture), 1);
            texture.wait();
        }
    }
    Held::over(texture)
}
/// `_PrefetchTexture`: has it loaded, for somebody who will ask for it later. It stays in the table until then, also if nobody has it.
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_texture_prefetch(host: &Host, name: *const c_char) {
    let texture = xr_rs_texture_get(host, name);
    if !texture.is_null() && with_all(|_| (*texture).is_awaited.replace(true)) {
        xr_rs_texture_drop(texture);
    }
}
/// The one with this name if there is one, not counted
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_texture_known(name: *const c_char) -> *mut Texture {
    known_name(name).and_then(|name| with_all(|all| all.thing(&name))).map_or(null_mut(), |t| t as *mut Texture)
}
/// Takes a count back. Who has the last one waits for a load that runs; one that did not begin never does.
/// # Safety
/// See above. It may be null.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_texture_drop(texture: *mut Texture) {
    if texture.is_null() {
        return;
    }
    let count = &(*texture).references;
    if count.fetch_update(AcqRel, Relaxed, |n| (n > 1).then(|| n - 1)).is_ok() {
        return;
    }
    let is_last = with_all(|all| {
        let is_last = count.fetch_sub(1, AcqRel) == 1;
        if is_last {
            all.take(&(*texture).owned_name);
        }
        is_last
    });
    if is_last {
        QUEUE.forget(texture as usize);
        Box::from_raw(texture).give_up();
    }
}
/// Loads it beside, if it is neither loaded nor waits for that
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_texture_load_beside(host: &Host, texture: *mut Texture) {
    if (*texture).flags.load(Acquire) & (LOADED | LOADING) == 0 {
        queue(host, texture);
    }
}
/// What `Host::queue` has another thread do. Nothing if the texture is gone by now
/// # Safety
/// See above, but it need not live any more.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_texture_load_queued(host: &Host, texture: *mut Texture) {
    if QUEUE.begin(texture as usize) {
        (*texture).load(host);
        QUEUE.end(texture as usize);
    }
}
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_texture_load_now(host: &Host, texture: *mut Texture) {
    (*texture).load(host);
}
/// `DeferredUpload`: loads all that are not loaded, and waits for that. Says how many textures there are.
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_textures_load_all(host: &Host) -> u32 {
    // They are held meanwhile: other threads may give theirs back.
    let load = |all: &[Held<Texture>]| {
        let all: Vec<_> = all.iter().map(Held::at).collect();
        (host.all_at_once)(all.as_ptr(), all.len() as u32);
    };
    let hold = |texture: *mut Texture| Held::of(texture);
    // A few hold it: the model that waits for its next use, and the list of what every level needs.
    let is_cold = |t: *mut Texture, ours: u32| (*t).cold.get() && (*t).can_wait() && (*t).holders() <= 3 + ours;
    let (all, cold): (Vec<_>, Vec<_>) = with_all(|all| {
        let (cold, all): (Vec<_>, Vec<_>) = all.all().map(|e| e.thing() as *mut Texture).partition(|&t| budget::is_on() && is_cold(t, 0));
        (all.into_iter().map(hold).collect(), cold.into_iter().map(hold).collect())
    });
    let count = (all.len() + cold.len()) as u32;
    load(&all);
    if budget::is_on() {
        // How much is left shows only when the new level is there.
        let is_short = !cold.is_empty() && budget::is_short();
        let (wait, now): (Vec<_>, Vec<_>) = with_all(|_| cold.into_iter().partition(|t| is_short && is_cold(t.at(), 1)));
        load(&now);
        host.log(&[budget::report(wait.len() as u32).as_bytes()]);
    }
    count
}
/// `ReloadTextureFile`: another picture is in this file now, a path in small letters or not. What shows it reads it anew.
/// # Safety
/// Only the thread that draws
pub(super) unsafe fn file_changed(path: &[u8]) {
    for folder in [c"$game_saves$", c"$game_textures$"] {
        let folder = game::files().path_in(folder, b"");
        let Some((start, name)) = path.split_at_checked(folder.len()) else { continue };
        if !start.eq_ignore_ascii_case(&folder) {
            continue;
        }
        let name = &name[..picture_ending(name).unwrap_or(name.len())];
        let same: Vec<_> = with_all(|all| all.all().map(|e| e.thing() as *mut Texture).filter(|&t| (*t).text().eq_ignore_ascii_case(name)).map(|t| Held::of(t)).collect());
        // Not under the lock, as this can wait for a load
        for texture in same {
            (*texture.at()).unload();
        }
    }
}
/// `surface_set`: it shows this picture from now on, or none. It holds it itself.
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_texture_show(host: &Host, texture: &mut Texture, surface: Object) {
    texture.given();
    card::set(&mut texture.card, host.device(), surface);
}
/// `view_set`: the same with a view that is made already, for buffers which the usual one cannot describe
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_texture_show_view(texture: &mut Texture, surface: Object, seen: Object) {
    texture.given();
    card::see(&mut texture.card, surface, seen);
}
/// `surface_get`: its picture, held for the caller, or null
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_texture_picture(host: &Host, texture: &mut Texture) -> Object {
    texture.touched.store(true, Relaxed);
    texture.settle(host);
    if !texture.card.surface.is_null() {
        Any(texture.card.surface).AddRef();
    }
    texture.card.surface
}
/// Width and height, once it is loaded. Only of a flat picture
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_texture_size(texture: &mut Texture, size: &mut [u32; 2]) {
    texture.touched.store(true, Relaxed);
    texture.wait();
    *size = texture.card.size();
}
/// # Safety
/// See above. Only the thread that draws may do this.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_texture_bind(host: &Host, texture: &mut Texture, stage: u32) {
    texture.bind(host, stage);
}
/// `video_Play`. `time`: where the film is, `u32::MAX` if it goes by itself
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_texture_play(host: &Host, texture: &mut Texture, looped: bool, time: u32) {
    texture.wait();
    if let Some(Player::Theora { film, .. }) = &texture.player {
        let from = if time == GOES_BY_ITSELF {
            host.clock()
        } else {
            texture.time = time;
            time
        };
        crate::films::xr_rs_film_play(&mut **film, looped, from);
    }
}
/// `video_Stop`
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_texture_stop(texture: &mut Texture) {
    texture.wait();
    if let Some(Player::Theora { film, .. }) = &texture.player {
        crate::films::xr_rs_film_stop(&mut **film);
    }
}
/// `video_IsPlaying`
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_texture_plays(texture: &Texture) -> bool {
    texture.wait();
    matches!(&texture.player, Some(Player::Theora { film, .. }) if crate::films::xr_rs_film_plays(&**film))
}
/// How many there are. `tell` gets each with how often it is held, in the order of the names. It may be null.
/// # Safety
/// `tell` must not ask for textures.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_textures_count(tell: Option<extern "C-unwind" fn(references: u32, name: *const c_char)>) -> u32 {
    with_all(|all| {
        let mut count = 0;
        for entry in all.all() {
            count += 1;
            if let Some(tell) = tell {
                tell((*(entry.thing() as *const Texture)).references(), entry.text());
            }
        }
        count
    })
}
/// Says how much each takes, the smallest first.
/// # Safety
/// As `xr_rs_textures_count`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_textures_list(say: extern "C-unwind" fn(*const c_char)) {
    with_all(|all| {
        let mut all: Vec<_> = all.all().map(|e| &*(e.thing() as *const Texture)).map(|t| (t.memory(), t)).collect();
        all.sort_by_key(|t| t.0);
        let mut line = Vec::new();
        for (memory, t) in all {
            line.clear();
            let _ = write!(line, "* {:4.1} : [{:4}] ", memory as f32 / 1024.0, t.references());
            line.extend_from_slice(t.text());
            line.push(0);
            say(line.as_ptr().cast());
        }
    });
}

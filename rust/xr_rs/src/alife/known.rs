//! What a game knows besides its objects, and saves behind them: who knows which infos, who likes whom, the news, which characters are
//! somebody already, the marks on the maps, the tasks and the player's statistics. Was in `src/xrGame/alife_registry_container.cpp`,
//! `alife_abstract_registry.h`, `game_news.cpp` and `actor_statistic_mgr.cpp`.
//!
//! Without a simulation the same things are kept for as long as there is none, and nobody saves them.
//!
//! Original code by GSC Game World (Dmitriy Iassenev), used under the terms in `License.txt` (keep the notice, no commercial use).

use super::game::life;
use super::world::Bytes;
use crate::configs::stop;
use crate::core_code::stream::{Reader, Writer};
use crate::interface::map_marks;
use crate::player_news::News;
use crate::quests;
use crate::rules::relations;
use crate::save_game::{need_chunk, GameNews, Result, Saved, StatDetail, StatSection, Text, REGISTRY_CHUNK_DATA};
use core::ffi::{c_char, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};
use std::collections::{BTreeMap, HashSet};
use std::ffi::CString;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

fn owned(text: Text) -> CString {
    CString::new(text).unwrap_or_default()
}

// ---- infos ----

/// What somebody knows of the story, in the order in which he learned it
#[derive(Default)]
pub struct Infos {
    order: Vec<Arc<CStr>>,
    all: HashSet<Arc<CStr>>,
}

impl Infos {
    pub fn has(&self, info: &CStr) -> bool {
        self.all.contains(info)
    }
    pub fn at(&self, at: usize) -> Option<&CStr> {
        self.order.get(at).map(|info| &**info)
    }
    /// False: he knows it already.
    pub fn add(&mut self, info: &CStr) -> bool {
        let is_new = !self.has(info);
        if is_new {
            self.push(info);
        }
        is_new
    }
    /// Also if he knows it already, as it may be in a saved game
    fn push(&mut self, info: &CStr) {
        let info: Arc<CStr> = info.into();
        self.all.insert(info.clone());
        self.order.push(info);
    }
    fn place(&self, info: &CStr) -> Option<usize> {
        if self.has(info) {
            self.order.iter().position(|known| **known == *info)
        } else {
            None
        }
    }
    pub fn forget(&mut self, info: &CStr) {
        if let Some(at) = self.place(info) {
            self.order.remove(at);
            if !self.order.iter().any(|known| **known == *info) {
                self.all.remove(info);
            }
        }
    }
    /// This one and all that came later
    pub fn forget_from(&mut self, info: &CStr) {
        if let Some(at) = self.place(info) {
            self.order.truncate(at);
            self.all = self.order.iter().cloned().collect();
        }
    }
}

// ---- statistics ----

struct Detail {
    key: CString,
    count: i32,
    points: i32,
    text: CString,
}

/// A page of statistics
struct Section {
    key: CString,
    details: Vec<Detail>,
}

impl Section {
    fn detail(&mut self, key: CString) -> &mut Detail {
        let at = self.details.iter().position(|detail| detail.key == key).unwrap_or_else(|| {
            self.details.push(Detail { key, count: 0, points: 0, text: CString::default() });
            self.details.len() - 1
        });
        &mut self.details[at]
    }
    /// -1 if there is a text in it
    fn total(&self) -> i32 {
        if self.details.iter().any(|detail| !detail.text.is_empty()) {
            return -1;
        }
        self.details.iter().fold(0, |sum, detail| sum.wrapping_add(detail.count.wrapping_mul(detail.points)))
    }
}

/// The page, which is there from now on
fn section(all: &mut Vec<Section>, key: CString) -> &mut Section {
    let at = all.iter().position(|section| section.key == key).unwrap_or_else(|| {
        all.push(Section { key, details: Vec::new() });
        all.len() - 1
    });
    &mut all[at]
}

/// The points of a page, or of all together, which may be none: -1
fn points(all: &mut Vec<Section>, key: CString) -> i32 {
    if key.as_bytes() != b"total" {
        return section(all, key).total();
    }
    all.iter().map(Section::total).filter(|&points| points != -1).reduce(i32::wrapping_add).unwrap_or(-1)
}

// ---- all of it ----

/// By the numbers of those whom it belongs to
#[derive(Default)]
struct Known {
    infos: BTreeMap<u16, Infos>,
    news: BTreeMap<u16, Vec<Arc<News>>>,
    characters: BTreeMap<CString, i32>,
    statistics: BTreeMap<u16, Vec<Section>>,
}

static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
/// These have locks of their own, or are for the main thread. Null without a simulation
static MARKS: AtomicPtr<map_marks::Registry> = AtomicPtr::new(null_mut());
static TASKS: AtomicPtr<quests::Registry> = AtomicPtr::new(null_mut());

/// The player's statistics
const PLAYER: u16 = 0;

struct Now(MutexGuard<'static, Option<Known>>);

/// Not to be held while anybody else is asked something
fn now() -> Now {
    Now(KNOWN.lock().unwrap_or_else(PoisonError::into_inner))
}

impl Now {
    fn known(&mut self) -> &mut Known {
        self.0.get_or_insert_default()
    }
}

pub fn marks() -> *const map_marks::Registry {
    MARKS.load(Ordering::Acquire)
}
pub fn tasks() -> *const quests::Registry {
    TASKS.load(Ordering::Acquire)
}

/// The infos of somebody, if there is a list for him
pub fn with_infos<R>(id: u16, act: impl FnOnce(&mut Infos) -> R) -> Option<R> {
    now().known().infos.get_mut(&id).map(act)
}

/// All of them. They are forgotten.
pub fn take_infos(id: u16) -> Vec<Arc<CStr>> {
    core::mem::take(now().known().infos.entry(id).or_default()).order
}
/// The news of somebody. Nothing else is to be asked in `act`.
pub fn with_news<R>(id: u16, act: impl FnOnce(&mut Vec<Arc<News>>) -> R) -> R {
    act(now().known().news.entry(id).or_default())
}

pub fn is_somebody(character: &CStr) -> bool {
    now().known().characters.contains_key(character)
}
pub fn becomes_somebody(character: &CStr) {
    now().known().characters.entry(character.to_owned()).or_insert(1);
}

/// The player's statistics. Also a look at a page makes it, and it is saved from then on.
pub fn add_points(page: &[u8], key: &[u8], count: i32, points: i32) {
    let mut now = now();
    let detail = section(now.known().statistics.entry(PLAYER).or_default(), owned(page)).detail(owned(key));
    detail.count = detail.count.wrapping_add(count);
    detail.points = detail.points.wrapping_add(count.wrapping_mul(points));
}
pub fn set_points_text(page: &[u8], key: &[u8], text: &[u8]) {
    section(now().known().statistics.entry(PLAYER).or_default(), owned(page)).detail(owned(key)).text = owned(text);
}
/// Of a page, or of all of them (`total`). -1 if there is a text on it
pub fn points_of(page: &[u8]) -> i32 {
    points(now().known().statistics.entry(PLAYER).or_default(), owned(page))
}

/// A simulation begins, and nothing is known yet.
pub(super) fn begin() {
    now().0.take();
    relations::set_life(true);
    MARKS.store(Box::into_raw(Box::default()), Ordering::Release);
    TASKS.store(Box::into_raw(Box::default()), Ordering::Release);
}

/// It ends.
pub(super) unsafe fn end() {
    let tasks = TASKS.swap(null_mut(), Ordering::AcqRel);
    let marks = MARKS.swap(null_mut(), Ordering::AcqRel);
    if !tasks.is_null() {
        drop(Box::from_raw(tasks));
    }
    if !marks.is_null() {
        drop(Box::from_raw(marks));
    }
    relations::set_life(false);
    now().0.take();
}

// ---- in saved games ----

unsafe fn read(data: &[u8], version: u32) -> Result<()> {
    let mut r = Reader::new(data)?;
    need_chunk(&mut r, REGISTRY_CHUNK_DATA)?;
    let infos: BTreeMap<u16, Vec<Text>> = Saved::load(&mut r, version)?;
    relations::load(&mut r)?;
    let news: BTreeMap<u16, Vec<GameNews>> = Saved::load(&mut r, version)?;
    let characters: Vec<(Text, i32)> = Saved::load(&mut r, version)?;
    {
        let mut now = now();
        let known = now.known();
        known.infos = infos
            .into_iter()
            .map(|(id, texts)| {
                let mut infos = Infos::default();
                texts.into_iter().for_each(|text| infos.push(&owned(text)));
                (id, infos)
            })
            .collect();
        let piece = |news: GameNews| {
            let it = News::new(news.kind, owned(news.caption), owned(news.text), owned(news.texture_name));
            Arc::new(News { time: news.receive_time, ..it })
        };
        known.news = news.into_iter().map(|(id, all)| (id, all.into_iter().map(piece).collect())).collect();
        known.characters.clear();
        for (name, number) in characters {
            known.characters.entry(owned(name)).or_insert(number);
        }
    }
    map_marks::load(&*marks(), &mut r)?;
    quests::load(&*tasks(), &mut r)?;
    let statistics: BTreeMap<u16, Vec<StatSection>> = Saved::load(&mut r, version)?;
    let detail = |d: StatDetail| Detail { key: owned(d.key), count: d.int_count, points: d.int_points, text: owned(d.str_value) };
    let page = |s: StatSection| Section { key: owned(s.key), details: s.data.into_iter().map(detail).collect() };
    now().known().statistics = statistics.into_iter().map(|(id, all)| (id, all.into_iter().map(page).collect())).collect();
    Ok(())
}

unsafe fn write(w: &mut Writer) -> Result<()> {
    w.open_chunk(REGISTRY_CHUNK_DATA)?;
    let mut lock = now();
    let known = lock.known();
    let infos: BTreeMap<u16, Vec<Text>> =
        known.infos.iter().map(|(&id, infos)| (id, infos.order.iter().map(|info| info.to_bytes()).collect())).collect();
    infos.save(w)?;
    relations::save(w)?;
    fn piece(news: &Arc<News>) -> GameNews<'_> {
        let [caption, text, texture_name] = [&news.caption, &news.text, &news.picture].map(|text| text.as_bytes());
        GameNews { kind: news.kind, caption, text, receive_time: news.time, texture_name }
    }
    let news: BTreeMap<u16, Vec<GameNews>> = known.news.iter().map(|(&id, all)| (id, all.iter().map(piece).collect())).collect();
    news.save(w)?;
    let characters: Vec<(Text, i32)> = known.characters.iter().map(|(name, &number)| (name.as_bytes(), number)).collect();
    characters.save(w)?;
    drop(lock);
    map_marks::save(&*marks(), w)?;
    quests::save(&*tasks(), w)?;
    let mut lock = now();
    fn detail(d: &Detail) -> StatDetail<'_> {
        StatDetail { key: d.key.as_bytes(), int_count: d.count, int_points: d.points, str_value: d.text.as_bytes() }
    }
    fn page(s: &Section) -> StatSection<'_> {
        StatSection { key: s.key.as_bytes(), data: s.details.iter().map(detail).collect() }
    }
    let statistics: BTreeMap<u16, Vec<StatSection>> = lock.known().statistics.iter().map(|(&id, all)| (id, all.iter().map(page).collect())).collect();
    statistics.save(w)?;
    Ok(w.close_chunk()?)
}

/// Those of a saved game take the place of all that was there.
///
/// # Safety
/// There is a world, and the objects are in it. Scripts may be looked for.
pub(super) unsafe fn load(from: &Bytes) {
    if let Err(why) = read(core::slice::from_raw_parts(from.data, from.size), (*life()).world.version) {
        stop(format!("The saved game is damaged, in what it knows besides its objects: {why:?}").as_bytes());
    }
}

/// # Safety
/// There is a world.
pub(super) unsafe fn save(to: &Bytes) {
    let mut w = Writer::new();
    match write(&mut w) {
        Ok(()) => (to.add)(to.to, w.data().as_ptr(), w.data().len()),
        Err(why) => stop(format!("This part of the game cannot be saved: {why:?}").as_bytes()),
    }
}

/// What a save of ours has of all this, once it has been read from one: for the rig `oracle/save_game`
#[cfg(not(windows))]
#[doc(hidden)]
pub fn read_and_write(save: &[u8], version: u32) -> Result<Vec<u8>> {
    // SAFETY: all that is asked for is there from the beginning to the end.
    unsafe {
        // The tasks look for their marks in the list that is there now. In the game that is the player's own, which this makes if it is missing.
        map_marks::all();
        begin();
        let mut w = Writer::new();
        let result = read(save, version).and_then(|()| write(&mut w));
        end();
        result.map(|()| w.data().to_vec())
    }
}

// ---- C interface, declared in src/xrGame/xr_rs_known.h ----

macro_rules! for_cpp {
    ($($(#[$doc:meta])* $name:ident($($arg:ident: $type:ty),*) $(-> $out:ty)? = $body:expr;)*) => {$(
        $(#[$doc])*
        ///
        /// # Safety
        /// The texts end with a zero, and the pointers are valid.
        #[no_mangle]
        pub unsafe extern "C" fn $name($($arg: $type),*) $(-> $out)? {
            $body
        }
    )*};
}

for_cpp! {
    xr_rs_infos_has(id: u16, info: *const c_char) -> bool = with_infos(id, |infos| infos.has(CStr::from_ptr(info))).unwrap_or(false);
    /// False: he knows it already.
    xr_rs_infos_add(id: u16, info: *const c_char) -> bool = now().known().infos.entry(id).or_default().add(CStr::from_ptr(info));
    xr_rs_infos_remove(id: u16, info: *const c_char) = now().known().infos.entry(id).or_default().forget(CStr::from_ptr(info));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infos_stay_in_order() {
        let mut infos = Infos::default();
        assert_eq!([c"a", c"b", c"a", c"c", c"d"].map(|info| infos.add(info)), [true, true, false, true, true]);
        infos.forget(c"b");
        assert_eq!((infos.at(1), infos.has(c"b"), infos.at(3)), (Some(c"c"), false, None));
        infos.forget_from(c"c");
        assert_eq!((infos.at(0), infos.at(1), infos.has(c"d")), (Some(c"a"), None, false));
        infos.forget_from(c"nobody knows it");
        assert!(infos.has(c"a"));
    }

    #[test]
    fn statistics_add_up() {
        let mut all = Vec::new();
        let text = |t: &CStr| t.to_owned();
        assert_eq!(points(&mut all, text(c"total")), -1);
        for (page, count, value) in [(c"kills", 2, 6), (c"quests", 1, 5)] {
            let detail = section(&mut all, text(page)).detail(text(c"x"));
            (detail.count, detail.points) = (count, value);
        }
        assert_eq!((points(&mut all, text(c"kills")), points(&mut all, text(c"total"))), (12, 17));
        section(&mut all, text(c"best")).detail(text(c"weapon")).text = text(c"wpn_ak74");
        assert_eq!((points(&mut all, text(c"best")), points(&mut all, text(c"total")), points(&mut all, text(c"new"))), (-1, 17, 0));
        assert_eq!(all.len(), 4);
    }
}

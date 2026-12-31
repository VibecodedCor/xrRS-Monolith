//! The player's tasks, from `GameTask.cpp`, `GameTaskManager.cpp` and `GameTaskDefs.h`: what they are about, when one is done or has
//! failed, what happens then, which one is active, how they are sorted, and saving them.
//!
//! Scripts make them (`CGameTask`, [`crate::scripts::quests`]) and give them to the player. The page in the PDA is
//! [`crate::interface::task_page`], the marks are [`crate::interface::map_marks`].
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

#![allow(clippy::missing_safety_doc)]

use crate::game_settings::flags::rsDiscord;
use crate::graphics::settings::psDeviceFlags2;
use crate::interface::game_windows;
use crate::alife::known;
use crate::core_code::stream::{Reader, Writer};
use crate::interface::map_doors::MarkFace;
use crate::interface::map_marks::{self, word, Word};
use crate::interface::native::game_time;
use crate::interface::page::joined;
use crate::interface::shared::{Rc, RefCell};
use crate::save_game::{self, GameTask, Saved};
use crate::scripts::ask;
use crate::scripts::bind::offer::{Pointer, Text};
use crate::scripts::listeners::Event;
use crate::scripts::owners::Carrier;
use crate::text_and_console::settings::say;
use crate::{creatures, discord_of_player, engine_device};
use core::cell::Cell;
use core::ffi::CStr;
use core::ptr::null;
use std::collections::BTreeMap;
use std::ffi::CString;

/// None: there is no such function.
type Function = Option<Rc<ask::Function>>;

const NO_OBJECT: u16 = 0xffff;
/// `eTaskStateDummy` and `eTaskTypeDummy`
const NONE: u32 = u16::MAX as u32;

const FAILED: u32 = 0;
const IN_PROGRESS: u32 = 1;
const COMPLETED: u32 = 2;

/// Which list of infos or functions of a task: what makes it fail or complete, and what follows
#[derive(Clone, Copy)]
pub enum List {
    Fail = 0,
    Complete = 1,
    OnFail = 2,
    OnComplete = 3,
}

/// In the order of saved games
const SAVED: [List; 4] = [List::Complete, List::Fail, List::OnComplete, List::OnFail];

/// A task of the player. It lives until the game is over.
pub type Task = *const Quest;

/// A text that scripts may not have given yet, which they see as nil
#[derive(Default)]
pub struct Line(RefCell<Option<CString>>);

impl Line {
    pub fn given(&self) -> Option<CString> {
        self.0.borrow().clone()
    }
    /// Empty if there is none
    pub fn get(&self) -> CString {
        self.given().unwrap_or_default()
    }
    pub fn set(&self, to: Option<CString>) {
        *self.0.borrow_mut() = to;
    }
}

/// `CGameTask`. Scripts, saved games and the PDA read and write it. The times are milliseconds of the game's clock.
#[derive(Default)]
pub struct Quest {
    pub state: Cell<u32>,
    /// 0: of the story, 1: another one
    pub kind: Cell<u32>,
    pub received: Cell<u64>,
    finished: Cell<u64>,
    /// The same as `received` if there is no hurry
    pub deadline: Cell<u64>,
    /// What the clock beside the mark on the map counts down to
    timer: Cell<u64>,
    /// Its mark on the map, or null
    mark: Cell<MarkFace>,
    pub priority: Cell<u32>,
    /// What the mark stands on, or 65535
    pub object: Cell<u16>,
    pub is_read: Cell<bool>,

    pub id: Line,
    pub title: Line,
    pub story: Line,
    pub icon: Line,
    /// What the mark says, and its kind
    pub hint: Line,
    pub place: Line,
    /// By [`List`]
    pub infos: [RefCell<Vec<CString>>; 4],
    /// Names of functions of scripts, and those that were found
    pub functions: [RefCell<Vec<CString>>; 4],
    found: [RefCell<Vec<Function>>; 4],
}
// SAFETY: as scripts, which make and change them, the threads take turns.
unsafe impl Send for Quest {}
unsafe impl Sync for Quest {}

/// `SGameTaskKey`
#[derive(Clone, Copy)]
struct Entry {
    /// The id that the task had when it was given
    id: Word,
    task: Task,
}
unsafe impl Send for Entry {}
unsafe impl Sync for Entry {}

impl Entry {
    fn quest(&self) -> &Quest {
        // SAFETY: what is in the list has its task.
        unsafe { &*self.task }
    }
    fn goes_on(&self) -> bool {
        self.quest().state.get() == IN_PROGRESS
    }
}

type Tasks = Rc<RefCell<Vec<Entry>>>;

/// `CGameTaskRegistry`: the tasks of a game, for saved games by a number that is always 0
#[derive(Default)]
pub struct Registry(RefCell<BTreeMap<u16, Tasks>>);

const PLAYER: u16 = 0;

impl Registry {
    fn list(&self, of: u16) -> Tasks {
        self.0.borrow_mut().entry(of).or_default().clone()
    }
}

impl Drop for Registry {
    /// Somebody may still know a list. The tasks go with the game.
    fn drop(&mut self) {
        for list in self.0.take().into_values() {
            for entry in list.take() {
                // SAFETY: the script gave it away, or it was read from a saved game.
                drop(unsafe { Box::from_raw(entry.task.cast_mut()) });
            }
        }
    }
}

/// `CGameTaskManager`. There is one, as there is one level.
struct Manager {
    list: RefCell<Option<Tasks>>,
    /// For a level without a simulation
    own: Registry,
    has_changed: Cell<bool>,
    /// When the list was last put in order. The PDA looks for that.
    frame: Cell<u32>,
}

/// What both threads use, with nothing in it that would mind
struct Shared<T>(T);
unsafe impl<T> Send for Shared<T> {}
unsafe impl<T> Sync for Shared<T> {}

static MANAGER: Shared<RefCell<Option<Rc<Manager>>>> = Shared(RefCell::new(None));
/// The id of the task that the player follows, or empty. A saved game has it too.
static ACTIVE: Shared<Cell<Word>> = Shared(Cell::new(c""));

fn manager() -> Rc<Manager> {
    MANAGER.0.borrow().clone().expect("there are tasks while there is a level")
}

unsafe fn list() -> Tasks {
    let manager = manager();
    let known = manager.list.borrow().clone();
    known.unwrap_or_else(|| {
        let of_game = known::tasks().as_ref();
        let list = of_game.unwrap_or(&manager.own).list(PLAYER);
        *manager.list.borrow_mut() = Some(list.clone());
        list
    })
}

unsafe fn find_entry(is_sought: impl Fn(&Entry) -> bool) -> Option<Task> {
    list().borrow().iter().find(|entry| is_sought(entry)).map(|entry| entry.task)
}

/// `HasGameTask`
pub unsafe fn find(id: &CStr, only_in_progress: bool) -> Option<Task> {
    find_entry(|entry| entry.id == id && (!only_in_progress || entry.goes_on()))
}

/// The one that a mark on the map belongs to. Every spot on the map asks this in every frame.
pub unsafe fn of_mark(mark: MarkFace, only_in_progress: bool) -> Option<Task> {
    find_entry(|entry| entry.quest().mark.get() == mark && (!only_in_progress || entry.goes_on()))
}

/// `ActiveTask`
pub unsafe fn active() -> Option<Task> {
    let id = ACTIVE.0.get();
    if id.is_empty() { None } else { find(id, true) }
}

/// Those that are still to be done
pub unsafe fn in_progress() -> Vec<Task> {
    list().borrow().iter().filter(|entry| entry.goes_on()).map(|entry| entry.task).collect()
}

/// When the list of tasks was last changed
pub fn changes() -> u32 {
    manager().frame.get()
}

/// The time so many seconds from now. The milliseconds have 32 bits, so 50 days are too long.
fn later(now: u64, seconds: u32) -> u64 {
    now.wrapping_add(seconds.wrapping_mul(1000) as u64)
}

/// The highest priority first, and otherwise the oldest
unsafe fn sort() {
    list().borrow_mut().sort_by_key(|entry| core::cmp::Reverse(entry.quest().priority.get()));
}

/// `SetActiveTask`
pub unsafe fn activate(task: Task) {
    let quest = &*task;
    ACTIVE.0.set(word(&quest.id.get()));
    manager().has_changed.set(true);
    quest.is_read.set(true);
}

/// `GiveGameTaskToActor`. Nothing happens if the player has that task already.
pub unsafe fn give(task: Task, seconds: u32, timer_seconds: u32) {
    let quest = &*task;
    let now = game_time();
    quest.find_functions();
    let id = word(&quest.id.get());
    if find(id, true).is_some() {
        return say([b"! task [", id.to_bytes(), b"] already inprocess"].concat());
    }
    list().borrow_mut().push(Entry { id, task });
    quest.received.set(now);
    quest.deadline.set(later(now, seconds));
    quest.timer.set(later(now, timer_seconds));
    sort();
    quest.is_read.set(false);
    quest.begin();
    activate(task);
    game_windows::update_pda();
    quest.tell();
}

/// `SetTaskState`
unsafe fn change_state(task: Task, state: u32) {
    manager().has_changed.set(true);
    (*task).set_state(state);
    if active() == Some(task) {
        ACTIVE.0.set(c"");
    }
    game_windows::update_pda();
}

/// The same for a script
pub unsafe fn change_state_of(id: &CStr, state: u32) {
    match find(id, true) {
        Some(task) => change_state(task, state),
        None => say([b"actor does not has task [", id.to_bytes(), b"] or it is completed"].concat()),
    }
}

/// `UpdateTasks`, in every frame
/// Every frame
pub(crate) unsafe fn update() {
    if engine_device::is_paused() {
        return;
    }
    map_marks::point_to_none();
    // Scripts change the list meanwhile, so these are the tasks that are in it now.
    let tasks = list().borrow().clone();
    if tasks.is_empty() {
        return;
    }
    let now = game_time();
    for entry in tasks.iter().filter(|entry| entry.goes_on()) {
        let state = entry.quest().judge(now);
        if state == FAILED || state == COMPLETED {
            change_state(entry.task, state);
        }
    }
    let mark = active().map_or(null(), |task| (*task).mark());
    if !mark.is_null() {
        map_marks::of(mark).point(true);
    }
    if manager().has_changed.get() {
        update_active();
    }
}

/// `UpdateActiveTask`
unsafe fn update_active() {
    sort();
    if active().is_none() {
        if let Some(first) = find_entry(Entry::goes_on) {
            activate(first);
        }
    }
    show_active();
    let manager = manager();
    manager.has_changed.set(false);
    manager.frame.set((*engine_device::data()).frame);
}

unsafe fn show_active() {
    if psDeviceFlags2.get() & rsDiscord != 0 {
        discord_of_player::tell(discord_of_player::TASK);
    }
}

unsafe fn player() -> Carrier {
    Carrier::of(creatures::actor()).expect("the player carries things")
}

/// `MapLocationRelcase`: the mark is gone, and its task forgets the place.
pub unsafe fn forget_mark(mark: MarkFace) {
    if let Some(task) = of_mark(mark, false) {
        (*task).leave_map(true);
    }
}

impl Quest {
    pub fn new() -> Quest {
        let quest = Quest::default();
        quest.state.set(NONE);
        quest.kind.set(NONE);
        quest
    }

    pub fn mark(&self) -> MarkFace {
        self.mark.get()
    }

    /// Scripts hear that the task has changed.
    unsafe fn tell(&self) {
        if let Some(player) = creatures::player() {
            player.tell(Event::TaskChanged, (Pointer((&raw const *self).cast_mut()), f64::from(self.state.get() as i32)));
        }
    }

    /// The names of a list. Scripts may change them while it is walked through.
    fn infos(&self, list: List) -> impl Iterator<Item = CString> + '_ {
        (0..).map_while(move |place| self.infos[list as usize].borrow().get(place).cloned())
    }

    /// The functions of a list, with those that were not found
    fn functions(&self, list: List) -> impl Iterator<Item = Function> + '_ {
        (0..).map_while(move |place| self.found[list as usize].borrow().get(place).cloned())
    }

    /// `CheckInfo`: does the player know all of the list? Not if it is empty.
    unsafe fn knows(&self, list: List) -> bool {
        !self.infos[list as usize].borrow().is_empty() && self.infos(list).all(|info| player().has_info(&info))
    }

    /// `CheckFunctions`: do all functions say yes? Those that are not there do not count, but the first one has to be.
    unsafe fn agree(&self, list: List) -> bool {
        let mut agreed = false;
        for function in self.functions(list) {
            if let Some(function) = function {
                let id = self.id.get();
                agreed = function.ask((Text(id.as_ptr()),));
            }
            if !agreed {
                return false;
            }
        }
        agreed
    }

    /// `UpdateState`: what the state is to be now. The functions may have changed it themselves.
    unsafe fn judge(&self, now: u64) -> u32 {
        let (received, deadline) = (self.received.get(), self.deadline.get());
        let is_late = received != deadline && now > deadline;
        if is_late || self.knows(List::Fail) || self.agree(List::Fail) {
            FAILED
        } else if self.knows(List::Complete) || self.agree(List::Complete) {
            COMPLETED
        } else {
            self.state.get()
        }
    }

    unsafe fn set_state(&self, state: u32) {
        self.state.set(state);
        let list = match state {
            FAILED => Some(List::OnFail),
            COMPLETED => Some(List::OnComplete),
            _ => None,
        };
        if let Some(list) = list {
            self.leave_map(false);
            self.finished.set(game_time());
            self.infos(list).for_each(|info| player().tell_info(&info, true));
            for function in self.functions(list).flatten() {
                let id = self.id.get();
                function.tell((Text(id.as_ptr()),));
            }
        }
        self.tell();
    }

    /// `CreateMapLocation`: marks the task on the map, or finds its mark in a saved game.
    pub unsafe fn put_on_map(&self, is_loading: bool) {
        let (object, kind) = (self.object.get(), self.place.get());
        if object == NO_OBJECT || kind.is_empty() {
            return;
        }
        let id = self.id.get();
        if is_loading {
            let own = map_marks::all().into_iter().find(|mark| mark.object == object && mark.kind == &*kind && mark.task() == &*id);
            if let Some(own) = own {
                self.mark.set(own.face());
            }
        } else {
            let mark = map_marks::add(&kind, object);
            let hint = self.hint.get();
            if !hint.is_empty() {
                mark.set_hint(&hint);
            }
            mark.give_to(&id);
            self.mark.set(mark.face());
        }
        // A saved game can have a task without its mark.
        if !self.mark.get().is_null() {
            if let Some(spot) = map_marks::of(self.mark.get()).task_spot() {
                spot.set_timer(self.timer.get());
            }
        }
    }

    /// `RemoveMapLocations`. `is_gone`: there is no mark any more.
    pub unsafe fn leave_map(&self, is_gone: bool) {
        if !self.mark.get().is_null() && !is_gone {
            map_marks::remove_mark(self.mark.get());
        }
        self.place.set(None);
        self.mark.set(null());
        self.object.set(NO_OBJECT);
    }

    /// `ChangeMapLocation`: goes on with it at another place.
    pub unsafe fn move_to(&self, kind: Option<CString>, object: u16) {
        self.leave_map(false);
        self.place.set(kind);
        self.object.set(object);
        self.begin();
    }

    unsafe fn begin(&self) {
        self.state.set(IN_PROGRESS);
        self.put_on_map(false);
    }

    /// `CommitScriptHelperContents`
    unsafe fn find_functions(&self) {
        for list in SAVED {
            let names = self.functions[list as usize].borrow().clone();
            let find = |name: &CString| {
                let found = ask::Function::named(name);
                if found.is_none() {
                    say([b"Cannot find script function described in task objective  ", name.to_bytes()].concat());
                }
                found.map(Rc::new)
            };
            let found = names.iter().map(find).collect();
            let old = self.found[list as usize].replace(found);
            drop(old);
        }
    }

    fn read(t: &GameTask) -> Quest {
        let text = |t: save_game::Text| joined(&[t], t.len() + 1);
        let line = |t| Line(RefCell::new(Some(text(t))));
        let quest = Quest {
            state: Cell::new(t.state),
            kind: Cell::new(t.kind),
            received: Cell::new(t.receive_time),
            finished: Cell::new(t.finish_time),
            deadline: Cell::new(t.time_to_complete),
            timer: Cell::new(t.timer_finish),
            priority: Cell::new(t.priority),
            object: Cell::new(t.map_object_id),
            id: line(t.id),
            title: line(t.title),
            story: line(t.description),
            icon: line(t.icon_texture_name),
            hint: line(t.map_hint),
            place: line(t.map_location),
            ..Quest::default()
        };
        for (list, names) in SAVED.into_iter().zip(&t.functions) {
            *quest.functions[list as usize].borrow_mut() = names.iter().map(|name| text(name)).collect();
        }
        quest
    }
}

impl Entry {
    /// Gives it to `f` as it is in saved games.
    fn saved<T>(&self, f: impl FnOnce(&GameTask) -> T) -> T {
        let quest = self.quest();
        let [title, story, icon, hint, place] = [&quest.title, &quest.story, &quest.icon, &quest.hint, &quest.place].map(Line::get);
        let functions = SAVED.map(|list| quest.functions[list as usize].borrow().clone());
        f(&GameTask {
            id: self.id.to_bytes(),
            state: quest.state.get(),
            kind: quest.kind.get(),
            receive_time: quest.received.get(),
            finish_time: quest.finished.get(),
            time_to_complete: quest.deadline.get(),
            timer_finish: quest.timer.get(),
            title: title.as_bytes(),
            description: story.as_bytes(),
            functions: [0, 1, 2, 3].map(|list: usize| functions[list].iter().map(|name| name.as_bytes()).collect()),
            icon_texture_name: icon.as_bytes(),
            map_hint: hint.as_bytes(),
            map_location: place.as_bytes(),
            map_object_id: quest.object.get(),
            priority: quest.priority.get(),
        })
    }
}

/// A level begins.
pub(crate) unsafe fn start() {
    let manager = Manager { list: RefCell::default(), own: Registry::default(), has_changed: Cell::new(true), frame: Cell::new(0) };
    *MANAGER.0.borrow_mut() = Some(Rc::new(manager));
    if let Some(task) = active() {
        activate(task);
    }
}
pub(crate) unsafe fn end() {
    let gone = MANAGER.0.take();
    drop(gone);
    ACTIVE.0.set(c"");
}
/// Another game begins, whose tasks are others.
pub(crate) unsafe fn forget_list() {
    manager().list.take();
}
// ---- in saved games ----

pub unsafe fn save(all: &Registry, w: &mut Writer) -> save_game::Result<()> {
    let lists: Vec<(u16, Vec<Entry>)> = all.0.borrow().iter().map(|(id, list)| (*id, list.borrow().clone())).collect();
    w.w_u32(lists.len() as u32)?;
    for (id, tasks) in &lists {
        id.save(w)?;
        w.w_u32(tasks.len() as u32)?;
        for entry in tasks {
            entry.saved(|task| task.save(w))?;
        }
    }
    ACTIVE.0.get().to_bytes().save(w)
}
/// The tasks that there were go away.
pub unsafe fn load(all: &Registry, r: &mut Reader) -> save_game::Result<()> {
    let read: BTreeMap<u16, Vec<GameTask>> = Saved::load(r, 0)?;
    let active: save_game::Text = Saved::load(r, 0)?;
    drop(Registry(RefCell::new(all.0.take())));
    for (id, saved) in &read {
        let list = all.list(*id);
        for task in saved {
            let quest = Box::new(Quest::read(task));
            quest.find_functions();
            quest.put_on_map(true);
            let id = word(&quest.id.get());
            list.borrow_mut().push(Entry { id, task: Box::into_raw(quest) });
        }
    }
    ACTIVE.0.set(word(&joined(&[active], active.len() + 1)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_times_go_round() {
        assert_eq!(later(5, 2), 2005);
        assert_eq!(later(5, 4_294_968), 5 + 704);
    }

    #[test]
    fn saved_and_read() {
        let quest = Quest::new();
        quest.title.set(Some(c"a title".into()));
        *quest.functions[List::OnFail as usize].borrow_mut() = vec![c"a.b".into(), c"a.c".into()];
        *quest.functions[List::Complete as usize].borrow_mut() = vec![c"a.d".into()];
        quest.object.set(7);
        let again = Entry { id: word(c"an_id"), task: &quest }.saved(Quest::read);
        assert_eq!(again.id.get(), CString::from(c"an_id"));
        assert_eq!(again.title.get(), CString::from(c"a title"));
        assert_eq!(again.functions[List::OnFail as usize].borrow().len(), 2);
        assert_eq!(again.functions[List::Complete as usize].borrow().len(), 1);
        assert_eq!((again.object.get(), again.state.get(), again.kind.get()), (7, NONE, NONE));
    }
}

//! All that one NPC knows: `CMemoryManager`. The player has one too, for what is in view.
//!
//! C++ reads what is in [`Mind::shown`] and [`Shared::shown`] by itself, and writes the numbers that scripts and
//! configs set. Everything else belongs to this side.
//!
//! The game is asked a lot, and scripts take part in some of its answers: they may ask the NPC something
//! meanwhile, or teach it something. So nothing is borrowed while the game is asked, and places in lists are
//! looked up again afterwards.

use super::dangers::Danger;
use super::sight::{Glimpse, Vision};
use super::sounds::{Hearing, Heard};
use super::watcher::Watcher;
use super::{find_linked, game, recall, share_among, drop_member, Bytes, Fields, Hit, Object, Remembered, Saved, Seen};
use crate::rules::enemies::{self, Ask as EnemiesAsk};
use crate::rules::voices::{self, Ask as Friends};
use crate::rules::Game;
use crate::stalkers::squads::Squad;
use crate::scripts::calls::{Callback, Given};
use crate::senses::Seeing;
use crate::stop::if_thrown;
use core::cell::{Cell, RefCell, UnsafeCell};
use core::ffi::c_void;
use core::ptr::null;
use std::collections::HashMap;

/// What the game is asked, or has to do. "Object" is the address of one, "NPC" the one whose mind it is.
/// A place to write the answer to is an address too.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    // ---- the NPC ----
    IsSelfAlive,
    /// Is it alert, so that it sees as [`Mind::danger_vision`] says?
    IsAlert,

    // ---- somebody or something ----
    /// (object)
    IsEntity,
    /// (entity)
    IsAlive,
    /// (object)
    IsStalker,
    /// (object)
    IsActor,
    /// (entity)
    IsEnemy,
    /// (entity) `ALife::ERelationType`
    Relation,
    /// (entity) Of another team than the NPC?
    IsOtherTeam,
    /// (entity)
    HasKiller,
    /// (object, `Vec3`)
    Position,
    /// (object or none, [`Memory`]) Where both are now, and the time.
    Fill,

    // ---- what it sees ----
    /// (object) Is it a mutant that hides?
    IsIgnored,
    /// (object, [`Eye`](super::eyes::Eye))
    Look,
    /// (object, [`Steps`](super::eyes::Steps))
    Steps,
    /// (object) The bits of a float.
    Light,
    /// (object, `[f32; 8]`: time, quantum, brightness, factor of the speed, speed, distance, that of the object, always visible) How fast it is noticed, if a script has a say in it: then the bits of a float, and one
    /// more bit above them.
    ScriptedImpression,
    /// What the console says about it, the bits of a float.
    VisionSpeed,
    /// Looks for what is in view. How many things?
    LookAround,
    /// (place) One of them.
    InView,
    /// The player, if he is an enemy.
    ActorToWarn,
    /// (bits of a float) How much this one sees of him.
    WarnActor,

    // ---- what it hears ----
    /// (object) Does the NPC carry it?
    IsOwnItem,
    /// (object) Does somebody carry it?
    IsCarriedByEntity,
    /// (object) The relation to that one.
    CarrierRelation,
    /// It is in danger now. Answers how long the last frame was, the bits of a float.
    BeAlarmed,
    /// (entity) It shoots: counts as a hit.
    FeelShot,

    // ---- enemies ----
    /// (entity) Is this one worth a fight? Kinds of NPCs and scripts differ in that.
    IsUsefulEnemy,
    /// (entity, a question of [`EnemiesAsk`]) About somebody who may be one.
    AboutEnemy,
    /// ([`Patience`](enemies::Patience))
    Patience,
    /// For how long an answer of a script about an enemy counts.
    TrustScriptFor,
    /// (entity) Who is an enemy is used by estimates now.
    PrepareEstimates,
    /// (previous enemy)
    TellEnemyChanged,
    /// (enemy now)
    TellScriptEnemyChanged,
    /// (id) Is it an enemy, and there?
    IsEnemyWithId,
    /// (object) What this stalker knows, a [`Mind`], or null if it is no stalker or an enemy.
    FriendMind,
    /// (1 or -1) Whether the game can be saved now depends on one fight more or less.
    /// The squad shares out its enemies.
    ShareEnemies,

    // ---- things ----
    /// (object)
    IsUsefulItem,
    /// (object) The bits of a float. The lowest is chosen.
    RateItem,
    /// (object) Is it where the NPC may go?
    IsItemAllowed,

    // ---- dangers ----
    /// (`[f32; 8]`)
    DangerFactors,

    // ---- saved games ----
    /// (object) Is it worth keeping that it was seen?
    IsWorthSaving,
    /// (id, needs to be an entity) The object, if it is there.
    Find,
    /// (object) The same one if it is an entity.
    AsEntity,
    /// (id) Tells the NPC when it is there.
    WaitFor,
    /// (id) Not any more, if it still does.
    StopWaiting,
}

/// The game as a rig plays it, for one call.
#[repr(C)]
pub struct CHost {
    ctx: *mut c_void,
    ask: unsafe extern "C" fn(ctx: *mut c_void, what: u32, a: u64, b: u64) -> u64,
    /// `Device.dwTimeGlobal`
    now: u32,
    /// Something was thrown, and nothing more is to be asked.
    thrown: Cell<i32>,
}

/// The game, for one who asks. A rig stands for it with a host of its own.
#[derive(Clone, Copy)]
pub struct World<'a> {
    host: Option<&'a CHost>,
    mind: &'a Mind,
    now: u32,
}

impl<'a> World<'a> {
    /// The real game
    pub fn of(mind: &'a Mind) -> Self {
        World { host: None, mind, now: game::now() }
    }

    /// # Safety
    /// The host is one of a rig that answers all this, or null: then the real game answers.
    pub unsafe fn new(host: *const CHost, mind: &'a Mind) -> Self {
        match host.as_ref() {
            Some(host) => World { host: Some(host), mind, now: host.now },
            None => World::of(mind),
        }
    }

    pub fn now(self) -> u32 {
        self.now
    }

    pub fn ask(self, what: Ask, a: u64, b: u64) -> u64 {
        match self.host {
            // SAFETY: objects that somebody knows are there, and places to write to are those of who asks.
            None => unsafe { game::answer(self.mind, what, a, b) },
            Some(host) => {
                // SAFETY: as promised to new()
                let answer = unsafe { (host.ask)(host.ctx, what as u32, a, b) };
                if_thrown(host.thrown.get() != 0);
                answer
            }
        }
    }

    pub fn is(self, what: Ask, object: Object) -> bool {
        self.ask(what, object as u64, 0) != 0
    }

    pub fn number(self, what: Ask) -> u64 {
        self.ask(what, 0, 0)
    }

    pub fn float(self, what: Ask, object: Object) -> f32 {
        f32::from_bits(self.ask(what, object as u64, 0) as u32)
    }

    /// Something larger that is asked about an object.
    pub fn fill<T: Default>(self, what: Ask, object: Object) -> T {
        let mut out = T::default();
        self.ask(what, object as u64, &raw mut out as u64);
        out
    }
}

/// A list that C++ reads.
#[repr(C)]
pub struct List<T> {
    data: Cell<*const T>,
    count: Cell<u32>,
}

impl<T> List<T> {
    const fn new() -> Self {
        List { data: Cell::new(null()), count: Cell::new(0) }
    }
    /// Where it is, and how many there are
    pub(crate) fn shown(&self) -> (*const T, usize) {
        (self.data.get(), self.count.get() as usize)
    }
    fn show(&self, list: &[T]) {
        self.data.set(list.as_ptr());
        self.count.set(list.len() as u32);
    }
}

// ---- what a squad knows ----

#[derive(Default)]
pub struct Lists {
    pub seen: Vec<Seen>,
    pub heard: Vec<Heard>,
    pub hits: Vec<Hit>,
}

impl Lists {
    pub fn recall(&self, id: u16, fields: &Fields) -> super::Recalled<'_> {
        recall(&self.seen, &self.heard, &self.hits, id, fields)
    }

    fn masks(&mut self, change: impl Fn(&mut u64)) {
        self.seen.iter_mut().for_each(|m| change(&mut m.memory.squad));
        self.heard.iter_mut().for_each(|m| change(&mut m.memory.squad));
        self.hits.iter_mut().for_each(|m| change(&mut m.memory.squad));
    }

    /// `reset_memory_masks`
    pub fn share(&mut self, in_combat: u64) {
        self.masks(|squad| share_among(squad, in_combat));
    }

    /// `CAgentEnemyManager::setup_mask`: those in `mask` know of somebody whom the squad knows.
    pub fn tell(&mut self, id: u16, mask: u64, fields: &Fields) {
        fn tell<T: Remembered>(list: &mut [T], id: u16, mask: u64, fields: &Fields) {
            if let Some(i) = super::find(list, id, fields) {
                list[i].memory_mut().squad |= mask;
            }
        }
        tell(&mut self.seen, id, mask, fields);
        tell(&mut self.heard, id, mask, fields);
        tell(&mut self.hits, id, mask, fields);
    }

    /// `update_memory_masks`
    pub fn drop_member(&mut self, gone: u64) {
        self.masks(|squad| drop_member(squad, gone));
        self.seen.iter_mut().for_each(|m| drop_member(&mut m.visible, gone));
    }
}

/// `xr_rs_npc_squad`: what C++ reads.
#[repr(C)]
pub struct ShownLists {
    seen: List<Seen>,
    heard: List<Heard>,
    hits: List<Hit>,
}

/// What the members of a squad share.
#[repr(C)]
pub struct Shared {
    shown: ShownLists,
    lists: RefCell<Lists>,
    pub fields: Fields,
    /// What the stalkers among them do together, or null
    pub(crate) squad: Cell<*const Squad>,
}

impl Shared {
    fn squad(&self) -> Option<&Squad> {
        // SAFETY: a squad takes itself out when it goes.
        unsafe { self.squad.get().as_ref() }
    }

    pub fn new(fields: Fields) -> Self {
        Shared { shown: ShownLists { seen: List::new(), heard: List::new(), hits: List::new() }, lists: RefCell::default(), fields, squad: Cell::new(null()) }
    }

    pub fn change<R>(&self, change: impl FnOnce(&mut Lists) -> R) -> R {
        let mut lists = self.lists.borrow_mut();
        let result = change(&mut lists);
        self.shown.seen.show(&lists.seen);
        self.shown.heard.show(&lists.heard);
        self.shown.hits.show(&lists.hits);
        result
    }

    pub fn look<R>(&self, look: impl FnOnce(&Lists) -> R) -> R {
        look(peek(&self.lists))
    }
}

/// To read something, on the thread of the NPCs only. Threads of the picture get what was noted for them, such as
/// `CAI_Stalker::m_sees_actor`: a [`RefCell`] keeps nobody else out.
pub(crate) fn peek<T>(cell: &RefCell<T>) -> &T {
    // SAFETY: nothing changes while somebody reads: whoever changes it is on the same thread, and reads to the end first.
    unsafe { cell.try_borrow_unguarded() }.expect("nobody changes it now")
}

/// One of the three kinds of memory, for what they have in common.
pub trait Kind: Remembered + Saved {
    /// Must the object be an entity?
    const IS_ENTITY: bool;
    /// Is there a memory of nobody, such as a sound of the world?
    const MAY_BE_NOBODY: bool;
    fn list(lists: &mut Lists) -> &mut Vec<Self>;
    fn known(lists: &Lists) -> &[Self];
    fn waiting(inner: &mut Inner) -> &mut Vec<(u16, Self)>;
    fn max_count(mind: &Mind) -> u32;
    /// Knows again what was in a saved game.
    fn restore(self, mind: &Mind, w: World);
}

macro_rules! kinds {
    ($($what:ty: $list:ident $waiting:ident $is_entity:literal $may_be_nobody:literal $max:expr, $restore:ident;)*) => {
        $(impl Kind for $what {
            const IS_ENTITY: bool = $is_entity;
            const MAY_BE_NOBODY: bool = $may_be_nobody;
            fn list(lists: &mut Lists) -> &mut Vec<Self> {
                &mut lists.$list
            }
            fn known(lists: &Lists) -> &[Self] {
                &lists.$list
            }
            fn waiting(inner: &mut Inner) -> &mut Vec<(u16, Self)> {
                &mut inner.$waiting
            }
            fn max_count(mind: &Mind) -> u32 {
                let max: fn(&Mind) -> u32 = $max;
                max(mind)
            }
            fn restore(self, mind: &Mind, w: World) {
                mind.$restore(self, w);
            }
        })*
    };
}
kinds! {
    Seen: seen waiting_seen false false |_| 128, restore_seen;
    Heard: heard waiting_heard false true |mind| mind.shown.max_sounds.get(), restore_heard;
    Hit: hits waiting_hits true false |mind| mind.shown.max_hits.get(), restore_hit;
}

// ---- what one NPC knows ----

/// `xr_rs_npc_mind`: what C++ reads.
#[repr(C)]
pub struct Shown {
    /// Null for a dead NPC.
    pub shared: Cell<*const Shared>,
    pub(crate) glimpses: List<Glimpse>,
    pub(crate) enemies: List<Object>,
    items: List<Object>,
    dangers: List<Danger>,

    /// The worst of the dangers, or null.
    pub(crate) danger: Cell<*const Danger>,
    /// Whom it has chosen to fight, but see [`Mind::enemy`].
    pub enemy: Cell<Object>,
    pub given_enemy: Cell<Object>,
    pub last_enemy: Cell<Object>,
    pub item: Cell<Object>,
    pub last_enemy_time: Cell<u32>,
    /// When it last changed whom it fights.
    pub last_enemy_change: Cell<u32>,
    /// Dangers from before that do not count.
    pub time_line: Cell<u32>,
    pub last_look: Cell<u32>,
    pub last_hit_time: Cell<u32>,
    pub last_hit_by: Cell<u16>,
    pub is_looking: Cell<bool>,
    pub may_change_enemy: Cell<bool>,

    // ---- numbers from configs and scripts, which C++ writes ----
    pub calm_vision: Cell<Vision>,
    pub danger_vision: Cell<Vision>,
    pub hearing: Cell<Hearing>,
    pub vision_speed: Cell<f32>,
    pub view_distance_factor: Cell<f32>,
    pub max_sounds: Cell<u32>,
    pub max_hits: Cell<u32>,
    /// `ignore_monster_threshold`, `max_ignore_distance`
    pub ignored_rating: Cell<f32>,
    pub ignored_distance: Cell<f32>,
    /// [`Bias`](enemies::Bias): `hit`, `hit_distance`, `actor_sees`, `npc_sees`
    pub bias: Cell<[f32; 4]>,
}

/// What nobody else sees.
#[derive(Default)]
pub struct Inner {
    pub glimpses: Vec<Glimpse>,
    pub enemies: Vec<Object>,
    pub items: Vec<Object>,
    pub dangers: Vec<Danger>,
    /// Which of the dangers is the worst.
    pub danger: Option<usize>,
    /// Ids of objects that are no danger any more.
    pub ignored: Vec<u16>,
    /// What scripts said about somebody as an enemy, and until when that counts.
    pub known_answers: HashMap<u16, (bool, u32)>,
    /// What it sees while it looks around
    view: Vec<Object>,
    /// From a saved game, about objects that are not there yet, by their ids.
    waiting_seen: Vec<(u16, Seen)>,
    waiting_heard: Vec<(u16, Heard)>,
    waiting_hits: Vec<(u16, Hit)>,
}

const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Shown>() == 304 && offset_of!(Shown, danger) == 72 && offset_of!(Shown, last_enemy_time) == 112);
    assert!(offset_of!(Shown, last_hit_by) == 132 && offset_of!(Shown, calm_vision) == 136 && offset_of!(Shown, hearing) == 216);
    assert!(offset_of!(Shown, bias) == 284 && size_of::<Heard>() == 72 && size_of::<Seen>() == 72 && size_of::<Hit>() == 88);
};

#[repr(C)]
pub struct Mind {
    pub shown: Shown,
    inner: RefCell<Inner>,
    /// 0 for the player.
    pub own: Object,
    pub is_stalker: bool,
    pub fields: Fields,
    /// Of `CDangerObject`. Null in the game, whose dangers have no functions
    pub danger_table: usize,
    /// What sees for him
    pub(super) vision: *const Seeing,
    /// The player or a car, whose memory it is
    pub(super) client: *const Watcher,
    /// The player and a car share nothing.
    alone: Option<Box<Shared>>,
    /// Asked whether somebody is worth a fight: `set_enemy_callback`
    script: UnsafeCell<Callback>,
}

impl Mind {
    pub fn new(own: Object, is_stalker: bool, danger_table: usize, fields: Fields) -> Self {
        let none = Vision::default();
        Mind {
            shown: Shown {
                shared: Cell::new(null()),
                glimpses: List::new(),
                enemies: List::new(),
                items: List::new(),
                dangers: List::new(),
                danger: Cell::new(null()),
                enemy: Cell::new(0),
                given_enemy: Cell::new(0),
                last_enemy: Cell::new(0),
                item: Cell::new(0),
                last_enemy_time: Cell::new(0),
                last_enemy_change: Cell::new(0),
                time_line: Cell::new(0),
                last_look: Cell::new(u32::MAX),
                last_hit_time: Cell::new(0),
                last_hit_by: Cell::new(super::NO_ID),
                is_looking: Cell::new(true),
                may_change_enemy: Cell::new(true),
                calm_vision: Cell::new(none),
                danger_vision: Cell::new(none),
                hearing: Cell::default(),
                vision_speed: Cell::new(1.0),
                view_distance_factor: Cell::new(1.0),
                max_sounds: Cell::new(0),
                max_hits: Cell::new(0),
                ignored_rating: Cell::new(1.0),
                ignored_distance: Cell::new(0.0),
                bias: Cell::new([-1.0, 60.0, -1.0, -1.0]),
            },
            inner: RefCell::default(),
            own,
            is_stalker,
            fields,
            danger_table,
            vision: null(),
            client: null(),
            alone: None,
            script: UnsafeCell::default(),
        }
    }

    /// Of the real game
    pub(super) fn of_game(own: Object, is_stalker: bool, vision: *const Seeing) -> Self {
        Mind { vision, ..Mind::new(own, is_stalker, 0, *Fields::of_game()) }
    }

    /// The same for the player or a car, who share with nobody what they see
    pub(super) fn of_client(client: *const Watcher, vision: *const Seeing) -> Self {
        let alone = Box::new(Shared::new(*Fields::of_game()));
        let mind = Mind { client, ..Mind::of_game(0, false, vision) };
        mind.shown.shared.set(&*alone);
        Mind { alone: Some(alone), ..mind }
    }

    /// What was in view when it looked. How many
    pub(super) fn take_view(&self, view: Vec<Object>) -> usize {
        self.change(|inner| {
            inner.view = view;
            inner.view.len()
        })
    }

    pub(super) fn in_view(&self, i: usize) -> Object {
        self.look(|inner| inner.view.get(i).copied().unwrap_or(0))
    }

    pub(super) fn set_script(&self, script: Callback) {
        // SAFETY: only the thread of the scripts sets and asks it, and whoever asks has a share of his own.
        unsafe { *self.script.get() = script }
    }

    /// Yes if there is no script to ask. `given`: he and the enemy
    pub(super) unsafe fn ask_script_of<G: Given>(&self, given: impl FnOnce() -> G) -> bool {
        if !(*self.script.get()).is_set() {
            return true;
        }
        Callback::ask(self.script.get(), given()).unwrap_or(true)
    }

    pub fn change<R>(&self, change: impl FnOnce(&mut Inner) -> R) -> R {
        let mut inner = self.inner.borrow_mut();
        let result = change(&mut inner);
        self.shown.glimpses.show(&inner.glimpses);
        self.shown.enemies.show(&inner.enemies);
        self.shown.items.show(&inner.items);
        self.shown.dangers.show(&inner.dangers);
        self.shown.danger.set(inner.danger.map_or(null(), |i| &inner.dangers[i]));
        result
    }

    pub fn look<R>(&self, look: impl FnOnce(&Inner) -> R) -> R {
        look(peek(&self.inner))
    }

    pub(crate) fn fields(&self) -> &Fields {
        &self.fields
    }

    /// The worst danger
    pub fn danger(&self) -> Option<Danger> {
        self.look(|inner| inner.danger.map(|i| inner.dangers[i]))
    }

    /// What its squad knows, if it still belongs to one.
    pub fn shared(&self) -> Option<&Shared> {
        // SAFETY: C++ sets it to null before it drops the lists of a squad.
        unsafe { self.shown.shared.get().as_ref() }
    }

    pub(super) fn squad(&self) -> Option<&Squad> {
        self.shared().filter(|_| self.is_stalker)?.squad()
    }

    /// The bit of the NPC in its squad, and `otherwise` for those who are no stalkers.
    pub fn squad_bit(&self, otherwise: u64) -> u64 {
        self.squad().map_or(otherwise, |squad| squad.mask(self.own as _))
    }

    /// The lists of the squad that it joins, or null if it leaves one.
    pub fn join(&self, shared: *const Shared) {
        self.shown.shared.set(shared);
        if shared.is_null() {
            self.change(|inner| inner.glimpses.clear());
        }
    }

    /// `reinit`
    pub fn forget(&self) {
        if self.own != 0 {
            self.shown.shared.set(null());
        } else if let Some(shared) = self.shared() {
            shared.change(|lists| *lists = Lists::default());
        }
        self.change(|inner| {
            inner.glimpses.clear();
            inner.enemies.clear();
            inner.items.clear();
            inner.dangers.clear();
            inner.danger = None;
            inner.ignored.clear();
        });
        let shown = &self.shown;
        shown.last_look.set(u32::MAX);
        shown.enemy.set(0);
        shown.item.set(0);
        shown.time_line.set(0);
        shown.last_hit_by.set(super::NO_ID);
        shown.last_hit_time.set(0);
        let hearing = shown.hearing.get();
        shown.hearing.set(Hearing { last_sound_time: 0, threshold: hearing.min_threshold, ..hearing });
    }

    /// `CMemoryManager::update`
    pub fn update(&self, time_delta: f32, w: World) {
        self.look_around(time_delta, w);
        self.tidy_sounds(w);
        self.tidy_hits(w);

        let is_in_fight = self.squad().is_some_and(|squad| squad.is_fighting(self.own as _));
        self.change(|inner| {
            inner.enemies.clear();
            inner.items.clear();
        });
        self.go_through_all([true, is_in_fight, is_in_fight], w);
        self.update_enemies(is_in_fight, w);
        self.choose_item(w);
        self.choose_danger(w);
    }

    /// For what it saw, heard and felt: are there enemies among those?
    fn go_through_all(&self, with_enemies: [bool; 3], w: World) {
        if self.shown.is_looking.get() {
            self.go_through::<Seen>(with_enemies[0], |mind, seen| mind.fear_seen(seen, w), w);
        }
        self.go_through::<Heard>(with_enemies[1], |mind, heard| mind.fear_heard(heard, w), w);
        self.go_through::<Hit>(with_enemies[2], |mind, hit| mind.fear_hit(hit, w), w);
    }

    /// `CMemoryManager::update` for one kind of memory. What it knows may change while it thinks about it.
    fn go_through<T: Kind>(&self, with_enemies: bool, fear: impl Fn(&Self, &T), w: World) {
        let Some(shared) = self.shared() else { return };
        let mask = self.squad_bit(0);
        let at = |i: u32| shared.look(|lists| T::known(lists).get(i as usize).copied());
        let object = |i| at(i).map_or(0, |known| known.object());
        let answer = |what, i: u32, _| match what {
            EnemiesAsk::MemoryCount => shared.look(|lists| T::known(lists).len() as u32),
            EnemiesAsk::IsSelfStalker => self.is_stalker as u32,
            EnemiesAsk::Look => at(i).map_or(0, |known| {
                let m = known.memory();
                let is_ours = !self.is_stalker || m.squad & mask != 0;
                let is_there = m.object != 0;
                (m.enabled as u32)
                    | (is_ours as u32) << 1
                    | (is_there as u32) << 2
                    | ((is_there && self.fields.is_destroyed(m.object)) as u32) << 3
            }),
            EnemiesAsk::AddDanger => {
                if let Some(known) = at(i) {
                    fear(self, &known);
                }
                0
            }
            EnemiesAsk::AddEnemy => (w.is(Ask::IsEntity, object(i)) && self.add_enemy(object(i), w)) as u32,
            EnemiesAsk::IsStalker => w.is(Ask::IsStalker, object(i)) as u32,
            EnemiesAsk::AddItem => self.add_item(object(i), w) as u32,
            _ => 0,
        };
        enemies::go_through(with_enemies, Game(&answer));
    }

    /// `CMemoryManager::update_enemies`
    fn update_enemies(&self, is_in_fight: bool, w: World) {
        let answer = |what, _, _| match what {
            EnemiesAsk::ChooseEnemy => {
                self.choose_enemy(w);
                0
            }
            EnemiesAsk::IsSelfStalker => self.is_stalker as u32,
            EnemiesAsk::HasSelected => (self.enemy(w) != 0) as u32,
            EnemiesAsk::SelectedKind => self.kind_of(self.enemy(w), w),
            EnemiesAsk::ShareEnemies => {
                w.number(Ask::ShareEnemies);
                self.go_through_all([true; 3], w);
                0
            }
            _ => 0,
        };
        enemies::update(is_in_fight, Game(&answer));
    }

    /// What it knew of an object that is destroyed. C++ knows whether the NPC is alive: the dead have no lists.
    pub fn remove_object(&self, object: Object, is_alive: bool) {
        if is_alive {
            if let Some(shared) = self.shared() {
                shared.change(|lists| {
                    remove(&mut lists.seen, object, &self.fields);
                    remove(&mut lists.heard, object, &self.fields);
                    remove(&mut lists.hits, object, &self.fields);
                });
            }
            self.change(|inner| remove(&mut inner.glimpses, object, &self.fields));
            if self.shown.last_hit_by.get() == self.fields.id(object) {
                self.shown.last_hit_by.set(super::NO_ID);
                self.shown.last_hit_time.set(0);
            }
        }
        self.remove_danger(object);
        self.remove_enemy(object);
        self.remove_item(object);
    }

    /// `enable`
    pub fn enable(&self, object: Object, enabled: bool) {
        let id = self.fields.id(object);
        let Some(shared) = self.shared() else { return };
        fn set<T: Remembered>(list: &mut [T], id: u16, enabled: bool, fields: &Fields) {
            if let Some(i) = super::find(list, id, fields) {
                list[i].memory_mut().enabled = enabled;
            }
        }
        shared.change(|lists| {
            set(&mut lists.seen, id, enabled, &self.fields);
            set(&mut lists.heard, id, enabled, &self.fields);
            set(&mut lists.hits, id, enabled, &self.fields);
        });
    }

    /// `make_object_visible_somewhen`: somebody told it of an enemy, which it does not see for that.
    pub fn be_told_of(&self, enemy: Object, w: World) -> bool {
        // One that is just being destroyed is nothing to talk about
        if enemy == 0 || self.fields.is_destroyed(enemy) {
            return true;
        }
        let Some(shared) = self.shared() else { return false };
        let mask = self.squad_bit(u64::MAX);
        let place = |lists: &Lists| find_linked(&lists.seen, enemy, &self.fields);
        let was_visible = shared.look(|lists| place(lists).is_some_and(|i| lists.seen[i].visible & mask != 0));
        self.see(enemy, None, w);
        shared.change(|lists| {
            let Some(i) = place(lists) else { return false };
            let visible = &mut lists.seen[i].visible;
            *visible = if was_visible { *visible | mask } else { *visible & !mask };
            true
        })
    }

    /// The same for what another one knows: its memory of where the enemy was and when, never where it is now.
    pub fn be_told_by(&self, other: &Mind, enemy: Object, w: World) -> bool {
        // The dead tell nothing
        let known = other.shared().filter(|_| w.is(Ask::IsAlive, other.own)).and_then(|shared| {
            shared.look(|lists| lists.recall(self.fields.id(enemy), &self.fields).last.copied())
        });
        let Some(known) = known.filter(|known| known.object != 0) else { return true };
        let seen_by = |mind: &Mind| {
            let shared = mind.shared()?;
            shared.look(|lists| find_linked(&lists.seen, enemy, &self.fields).map(|i| lists.seen[i].memory))
        };
        let taken = match (seen_by(self), seen_by(other)) {
            (None, _) => Some(known),
            (Some(own), Some(seen)) if own.time < seen.time => Some(seen),
            _ => None,
        };
        let is_told = self.be_told_of(enemy, w);
        if let (Some(taken), Some(shared)) = (taken, self.shared()) {
            shared.change(|lists| {
                if let Some(i) = find_linked(&lists.seen, enemy, &self.fields) {
                    let own = &mut lists.seen[i].memory;
                    own.object_place = taken.object_place;
                    own.time = taken.time;
                    own.previous_time = taken.previous_time;
                }
            });
        }
        is_told
    }

    /// `CAI_Stalker::process_enemies`: whoever fights nobody learns from the friends whom he sees.
    pub fn learn_from_friends(&self, w: World) -> bool {
        let Some(shared) = self.shared().filter(|_| self.enemy(w) == 0) else { return true };
        let mask = self.squad_bit(u64::MAX);
        let friend: Cell<Option<&Mind>> = Cell::new(None); // the one that was asked about last
        let is_told = Cell::new(true);
        let game = |what: Friends, i: u32, _: u32| -> u32 {
            let friends = |is: &dyn Fn(&Mind) -> bool| friend.get().is_some_and(is);
            match what {
                Friends::IsVisible => shared.look(|lists| lists.seen.get(i as usize).is_some_and(|seen| seen.visible & mask != 0)),
                Friends::IsFriend => {
                    let object = shared.look(|lists| lists.seen.get(i as usize).map_or(0, |seen| seen.memory.object));
                    // SAFETY: it belongs to somebody who is there
                    friend.set(unsafe { (w.ask(Ask::FriendMind, object as u64, 0) as *const Mind).as_ref() });
                    friend.get().is_some()
                }
                Friends::IsFriendAlive => friends(&|friend| w.is(Ask::IsAlive, friend.own)),
                Friends::HasFriendEnemy => friends(&|friend| friend.enemy(w) != 0),
                Friends::HasDanger => self.danger().is_some(),
                Friends::HasFriendDanger => friends(&|friend| friend.danger().is_some()),
                Friends::IsFriendVisible => friends(&|friend| self.sees(friend.own, false, w)),
                Friends::TakeDanger => {
                    if let Some(danger) = friend.get().and_then(Mind::danger) {
                        self.add_danger(&danger, w);
                    }
                    true
                }
                Friends::TakeEnemy => {
                    if let Some(friend) = friend.get() {
                        is_told.set(self.be_told_by(friend, friend.enemy(w), w));
                    }
                    true
                }
                _ => false,
            }
            .into()
        };
        voices::look_at_friends(shared.look(|lists| lists.seen.len()) as u32, Game(&game));
        is_told.get()
    }

    // ---- saved games ----

    pub fn save(&self, w: World) -> Vec<u8> {
        let mut out = vec![];
        if w.number(Ask::IsSelfAlive) != 0 {
            let (seen, heard, hits) = self.shared().map_or_else(Default::default, |shared| {
                shared.look(|lists| (lists.seen.clone(), lists.heard.clone(), lists.hits.clone()))
            });
            let seen: Vec<Seen> = seen.into_iter().filter(|s| w.is(Ask::IsWorthSaving, s.memory.object)).collect();
            save_all(&mut out, &seen, w.now(), &self.fields);
            save_all(&mut out, &heard, w.now(), &self.fields);
            save_all(&mut out, &hits, w.now(), &self.fields);
        }
        self.change(|inner| {
            out.extend((inner.ignored.len() as u32).to_le_bytes());
            inner.ignored.iter().for_each(|id| out.extend(id.to_le_bytes()));
        });
        out
    }

    /// Returns how much of the data it was.
    pub fn load(&self, data: &[u8], w: World) -> usize {
        let mut bytes = Bytes(data);
        if w.number(Ask::IsSelfAlive) != 0 {
            self.load_all::<Seen>(&mut bytes, w);
            self.load_all::<Heard>(&mut bytes, w);
            self.load_all::<Hit>(&mut bytes, w);
        }
        let count = bytes.word() as usize;
        let ids: Vec<u16> = (0..count.min(bytes.0.len() / 2)).map(|_| u16::from_le_bytes(bytes.take())).collect();
        self.change(|inner| inner.ignored = ids);
        data.len() - bytes.0.len()
    }

    fn load_all<T: Kind>(&self, data: &mut Bytes, w: World) {
        let [count] = data.take();
        for _ in 0..count {
            let (id, mut known) = T::load(data, w.now());
            let is_nobody = T::MAY_BE_NOBODY && id == super::NO_ID;
            let object = if is_nobody { 0 } else { w.ask(Ask::Find, id as u64, T::IS_ENTITY as u64) as Object };
            if object == 0 && !is_nobody {
                self.change(|inner| T::waiting(inner).push((id, known)));
                w.ask(Ask::WaitFor, id as u64, 0);
                continue;
            }
            known.memory_mut().object = object;
            known.restore(self, w);
        }
    }

    /// An object is there now.
    pub fn arrived(&self, object: Object, w: World) {
        self.arrived_for::<Seen>(object, w);
        self.arrived_for::<Heard>(object, w);
        self.arrived_for::<Hit>(object, w);
    }

    fn arrived_for<T: Kind>(&self, object: Object, w: World) {
        let id = self.fields.id(object);
        let place = |inner: &mut Inner| T::waiting(inner).iter().position(|(waiting, _)| *waiting == id);
        let Some((_, mut known)) = self.change(|inner| place(inner).map(|i| T::waiting(inner)[i])) else { return };
        if w.number(Ask::IsSelfAlive) != 0 {
            known.memory_mut().object = if T::IS_ENTITY { w.ask(Ask::AsEntity, object as u64, 0) as Object } else { object };
            known.restore(self, w);
        }
        self.change(|inner| place(inner).map(|i| T::waiting(inner).remove(i)));
    }

    /// Nobody arrives any more.
    pub fn stop_waiting<T: Kind>(&self, w: World) {
        let waiting = self.change(|inner| std::mem::take(T::waiting(inner)));
        for (id, _) in waiting {
            w.ask(Ask::StopWaiting, id as u64, 0);
        }
    }
}

fn remove<T: super::About>(list: &mut Vec<T>, object: Object, fields: &Fields) {
    if let Some(i) = find_linked(list, object, fields) {
        list.remove(i);
    }
}

fn save_all<T: Saved>(out: &mut Vec<u8>, list: &[T], now: u32, fields: &Fields) {
    out.push(list.len() as u8);
    list.iter().for_each(|known| known.save(out, now, fields));
}

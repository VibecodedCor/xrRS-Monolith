//! The windows over the game and what opens and closes them (`CUIGameCustom` and `CUIGameSP`): the inventory, the PDA, the display, the
//! messages, the talk, the question at the edge of a level, captions, and a window that scripts fill. `src/xrGame/UIGameCustom.h` is what the
//! engine knows of it.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)]

use crate::mutants::fight::Claws;
use super::captions::{Caption, Captions};
use super::game_host::{draw_things, may_open, played, step_back, viewer};
use super::things;
use super::hud_page::Display;
use super::open_dialogs::Dialogs;
use super::message_box::xr_rs_message_box_set_text;
use super::message_box::xr_rs_message_box_build;
use super::native::{self, message_box_in, settings};
use crate::configs::xr_rs_config_is_on;
use crate::level_input::Input;
use super::own::{key, window, Base, Own};
use super::page::{said, Control, Kind, Name, Owned};
use super::pda_window::PdaWindow;
pub(crate) use super::player_menu::Mode;
use super::player_menu::{menu_in, Chest, Person, Thing};
use super::screen::{table, Told, LOW};
use super::shared::{Rc, RefCell};
use super::window_tree::Face;
use crate::game_settings::flags::{AF_3D_PDA, HUD_DRAW, HUD_DRAW_RT, HUD_WEAPON, HUD_WEAPON_RT, HUD_WEAPON_RT2};
use super::{hud_page, messages, pda_window, player_menu, talk_page};
use crate::game_settings::{psActorFlags, psHUD_Flags};
use crate::engine_device::{self as device, List};
use crate::graphics::picture_list::{xr_rs_pictures_begin, xr_rs_pictures_end};
use crate::input::owner;
use crate::game_settings::flags::HUD_CROSSHAIR_RT;
use crate::key_bindings;
use crate::quests;
use crate::math::{Vec2, Vec3};
use crate::scripts::ask;
use crate::net_packet::NetPacket;
use crate::object;
use crate::scripts::owners::Carrier;
use crate::{creatures, whole};
use core::cell::Cell;
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed};
use std::ffi::CString;

/// Of `EGameActions`, compared in `xr_rs_interface.cpp`
mod action {
    pub const TASK: u32 = 41;
    pub const QUIT: u32 = 45;
    pub const INVENTORY: u32 = 47;
    pub const PDA: u32 = 51;
}

/// `XrRsJourney`: to another level, and where the player goes back to who does not want to
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Journey {
    pub level_vertex: u32,
    pub game_vertex: u16,
    pub steps_back: bool,
    pub is_allowed: bool,
    pub at: Vec3,
    pub angles: Vec3,
    pub back_at: Vec3,
    pub back_angles: Vec3,
}
impl Journey {
    unsafe fn begin(&self) {
        const M_CHANGE_LEVEL: u16 = 13;
        let mut packet = NetPacket::new();
        creatures::put(packet.w_begin(M_CHANGE_LEVEL).and_then(|()| packet.w_u16(self.game_vertex)).and_then(|()| packet.w_u32(self.level_vertex)));
        for v in [self.at, self.angles] {
            creatures::put(packet.w_vec3([v.x, v.y, v.z]));
        }
        creatures::send(packet);
    }
}
impl Default for Journey {
    fn default() -> Journey {
        let zero = Vec3::new(0.0, 0.0, 0.0);
        Journey { level_vertex: 0, game_vertex: 0, steps_back: false, is_allowed: false, at: zero, angles: zero, back_at: zero, back_angles: zero }
    }
}

/// A level has begun, so captions of the one before go.
static BEGINS_ANEW: AtomicBool = AtomicBool::new(false);
/// The question at the edge of a level holds the game, and nobody ends that pause.
static HOLDS_GAME: AtomicBool = AtomicBool::new(false);

/// `CUIGameCustom`. C++ reads the first part.
#[repr(C)]
pub struct GameWindows {
    /// Null while no level is loaded
    window: Cell<Face>,
    menu: Cell<Face>,
    pda: Cell<Face>,
    display: Cell<Face>,
    messages: Cell<Face>,
    /// An empty window where the display was and will be again: scripts keep its address.
    empty: Cell<Face>,
    talk: Cell<Face>,
    question: Cell<Face>,
    /// Whether what the player always sees is shown
    shows_display: Cell<bool>,

    journey: Rc<Edge>,
    edge: Owned,
    captions: Captions,
    /// The task is shown while its key is held.
    shows_task: Cell<bool>,
    /// The last to go: the windows above ask for it when they are deleted.
    dialogs: Dialogs,
}

unsafe fn control(face: &Cell<Face>) -> Control {
    Control::of(Kind::Window, face.get())
}
fn is_shown(face: &Cell<Face>) -> bool {
    // SAFETY: the windows are there while a game runs.
    unsafe { face.get().is_shown() }
}
/// All of these are on.
fn draws(what: u32) -> bool {
    psHUD_Flags.get() & what == what
}

static NOW: AtomicPtr<GameWindows> = AtomicPtr::new(null_mut());
/// `UpdatePda`: there are other tasks or news.
pub unsafe fn update_pda() {
    if let Some(windows) = now() {
        super::pda_window::changed(windows.pda());
    }
}
/// Those of the game that runs
pub fn now() -> Option<&'static GameWindows> {
    // SAFETY: they are there until `close`, which comes with the end of the level.
    unsafe { NOW.load(Relaxed).as_ref() }
}
fn seconds() -> f32 {
    // SAFETY: the engine keeps it
    unsafe { (*device::data()).time.global }
}

impl GameWindows {
    /// Where scripts find the [`Dialogs`] in it
    pub const DIALOGS_AT: usize = core::mem::offset_of!(GameWindows, dialogs);

    pub fn dialogs(&self) -> &Dialogs {
        &self.dialogs
    }
    pub(super) fn shows_display(&self) -> bool {
        self.shows_display.get()
    }
    pub(crate) fn show_display(&self, shown: bool) {
        self.shows_display.set(shown);
    }

    // ---- a level begins and ends ----

    unsafe fn load(&self) {
        if !device::has_level() {
            return;
        }
        self.captions.load(true);
        assert!(self.menu.get().is_none(), "the windows of the game are there already");
        self.menu.set(player_menu::make());
        self.pda.set(pda_window::make());
        assert!(self.window.get().is_none(), "the windows of the game are there already");
        self.window.set(Owned::new(Kind::Window).to_owner().face());
        let place = self.empty.replace(Face::NONE);
        self.display.set(hud_page::make_at((!place.is_none()).then_some(place)));
        self.messages.set(messages::make());
    }
    unsafe fn unload(&self) {
        self.captions.load(false);
        // Each is there until it is gone, because windows ask for others meanwhile.
        let drop_it = |place: &Cell<Face>| {
            if !place.get().is_none() {
                drop(Owned(control(place)));
                place.set(Face::NONE);
            }
        };
        drop_it(&self.menu);
        drop_it(&self.pda);
        drop_it(&self.window);
        if !self.display.get().is_none() {
            native::begin_anew(self.display.get(), Kind::Window, null_mut());
            self.empty.set(self.display.replace(Face::NONE));
        }
        drop_it(&self.messages);
    }
    unsafe fn connected(&self) {
        if !device::has_level() {
            return;
        }
        if self.display.get().is_none() {
            self.load();
        }
        control(&self.display).own::<Display>().connected();
    }

    // ---- every frame ----

    unsafe fn update(&self) {
        self.dialogs().update();
        self.captions.update(seconds(), BEGINS_ANEW.swap(false, Relaxed));
        control(&self.window).update();
        if self.shows_display.get() && draws(HUD_DRAW | HUD_DRAW_RT) {
            control(&self.display).update();
        }
        control(&self.messages).update();

        if self.shows_task.get() && !device::is_paused() {
            // There may be a second key for it.
            let is_held = |which| key_bindings::bound(action::TASK, which).is_some_and(|key| owner::held(key.number()));
            if !is_held(0) && !is_held(1) {
                self.shows_task.set(false);
                self.captions.hide_task();
            }
        }
    }
    unsafe fn draw(&self) {
        xr_rs_pictures_begin();
        self.captions.draw();
        control(&self.window).draw();
        if crate::things::owner().is_some_and(|who| who.is(object::Kind::Entity)) {
            if draws(HUD_WEAPON | HUD_WEAPON_RT | HUD_WEAPON_RT2) {
                draw_things();
            }
            if self.shows_display.get() && draws(HUD_DRAW | HUD_DRAW_RT) {
                control(&self.display).draw();
            }
        }
        control(&self.messages).draw();
        self.dialogs().draw(Face::NONE);
        xr_rs_pictures_end();
    }

    // ---- what opens and closes ----

    unsafe fn agrees(&self, function: &CStr, person: Person, chest: Chest) -> bool {
        let about = if !chest.is_null() {
            whole::game().find_any(Carrier::chest(chest).0)
        } else if !person.is_null() {
            Some(things::body(person))
        } else {
            None
        };
        let answer = match about {
            Some(object) => ask::ask(function, (object.for_scripts(),)),
            None => ask::ask(function, ()),
        };
        answer.unwrap_or(false)
    }
    /// `player`: asked for once a script has nothing against it
    unsafe fn open_menu(&self, mode: Mode, player: impl FnOnce() -> Person, person: Person, chest: Chest) {
        const SCRIPTS: [&CStr; 4] = [
            c"actor_menu_inventory.CUIActorMenu_OnMode_Inventory",
            c"actor_menu_inventory.CUIActorMenu_OnMode_Trade",
            c"actor_menu_inventory.CUIActorMenu_OnMode_Upgrade",
            c"actor_menu_inventory.CUIActorMenu_OnMode_DeadBodySearch",
        ];
        // It may open something else instead.
        if self.agrees(SCRIPTS[mode as usize - 1], person, chest) {
            return;
        }
        assert!(!is_shown(&self.menu), "the menu is open already");
        menu_in(control(&self.menu)).prepare(mode, player(), person, chest);
        control(&self.menu).open_dialog(true);
    }
    /// The bag. Closes it if it is open.
    unsafe fn switch_menu(&self) {
        if is_shown(&self.menu) {
            control(&self.menu).close_dialog();
        } else {
            self.open_menu(Mode::Inventory, || viewer(), null_mut(), null_mut());
        }
    }
    /// Something covers the picture of the game.
    pub(super) unsafe fn covers(&self) -> bool {
        [&self.pda, &self.menu, &self.talk, &self.question].into_iter().any(is_shown)
    }
    pub(super) unsafe fn is_menu_shown(&self) -> bool {
        is_shown(&self.menu)
    }
    pub(super) unsafe fn pda_page(&self, name: &CStr) {
        control(&self.pda).own::<PdaWindow>().open(name);
    }
    /// The tasks with the list beside them
    pub(super) unsafe fn pda_list_tasks(&self) {
        control(&self.pda).own::<PdaWindow>().list_tasks(true);
    }
    pub(super) unsafe fn hide_menu(&self) {
        if is_shown(&self.menu) {
            control(&self.menu).close_dialog();
        }
        ask::tell(c"actor_menu_inventory.CUIActorMenu_OnHideActorMenu", ());
    }
    unsafe fn show_pda(&self) {
        self.hide_menu();
        if !is_shown(&self.pda) {
            control(&self.pda).open_dialog(false);
        }
    }
    unsafe fn show_messages(&self, shown: bool) {
        if is_shown(&self.messages) != shown {
            control(&self.messages).show(shown);
        }
    }
    pub(crate) unsafe fn hide_dialogs(&self) {
        self.hide_menu();
        let top = self.dialogs().top();
        if !top.is_none() && top == self.talk.get() {
            Control::of(Kind::Window, top).close_dialog();
        }
    }
    pub(crate) unsafe fn start_with(&self, mode: Mode, player: Person, person: Person, chest: Chest) {
        if mode == Mode::Search && !self.dialogs().top().is_none() {
            return;
        }
        self.open_menu(mode, || player, person, chest);
    }
    /// The PDA is on the screen.
    pub(crate) fn shows_pda(&self) -> bool {
        is_shown(&self.pda)
    }
    pub(crate) unsafe fn start_talk(&self, cannot_end: bool) {
        self.captions.hide_task();
        talk_page::hold(self.talk.get(), cannot_end);
        control(&self.talk).open_dialog(true);
    }
    pub unsafe fn ask_to_travel(&self, journey: &Journey, text: &CStr) {
        let edge = self.edge.0.face();
        if self.dialogs().top() != edge {
            self.journey.journey.set(*journey);
            self.journey.text.replace(text.into());
            self.edge.0.open_dialog(true);
        }
    }

    /// A key that no dialog wanted goes on to others, whatever it opens. True: a dialog wanted it.
    unsafe fn press(&self, pressed: i32) -> bool {
        if self.dialogs().press(pressed) {
            return true;
        }
        if device::is_paused() || !may_open() {
            return false;
        }
        let has_3d_pda = psActorFlags.get() & AF_3D_PDA != 0;
        match key_bindings::action_of(pressed) {
            action::PDA => {
                if !has_3d_pda && self.agrees(c"pda.pda_use", null_mut(), null_mut()) {
                    self.show_pda();
                }
            }
            action::INVENTORY => {
                if has_3d_pda && is_shown(&self.pda) {
                    if let Some(who) = played().and_then(|who| Carrier::of(who)) {
                        who.bag().activate(0, false);
                    }
                }
                self.switch_menu();
            }
            action::TASK => {
                let texts = quests::active().map(|task| ((*task).title.get(), (*task).story.get()));
                let (title, story) = texts.as_ref().map(|(title, story)| (&**title, &**story)).unzip();
                self.captions.show_task(title, story, seconds());
                self.shows_task.set(true);
            }
            _ => {}
        }
        false
    }
}

unsafe fn hold_game(on: bool) {
    HOLDS_GAME.store(on, Relaxed);
    crate::engine_device::pause_now(on, true, true);
    if on {
        device::show_pause_text(false);
    }
}

/// The question at the edge of a level (`CChangeLevelWnd`). As long as it is open, the game stands still.
struct Edge {
    question: Cell<Face>,
    journey: Cell<Journey>,
    text: RefCell<CString>,
}

impl Edge {
    unsafe fn cancel(&self, me: Control) {
        me.close_dialog();
        let journey = self.journey.get();
        if journey.steps_back {
            step_back(&journey);
        }
    }
}

impl Own for Edge {
    unsafe fn show(&self, base: Base, shown: bool) {
        let me = base.control();
        let was_shown = base.face().is_shown();
        if shown && !was_shown {
            let template = if self.journey.get().is_allowed { c"message_box_change_level" } else { c"message_box_change_level_disabled" };
            let text = self.text.borrow().clone();
            let question = control(&self.question);
            let inside = &*message_box_in(question.face());
            assert!(xr_rs_message_box_build(inside, question.face(), template.as_ptr()), "message_box.xml does not say what kind of box {template:?} is");
            xr_rs_message_box_set_text(inside, text.as_ptr());
            me.place(question.pos());
            question.place(Vec2::ZERO);
            me.resize(question.size());
            hold_game(true);
        } else if !shown && was_shown {
            hold_game(false);
        }
        base.show(shown);
    }
    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        // Of `EUIMessages`
        const OK: i32 = 39;
        const YES: i32 = 40;
        const NO: i32 = 43;
        if from != self.question.get() {
            return base.hear(from, what, data);
        }
        match what {
            YES => {
                base.control().close_dialog();
                self.journey.get().begin();
            }
            NO | OK => self.cancel(base.control()),
            _ => {}
        }
    }
    unsafe fn key(&self, base: Base, pressed: i32, action: i32) -> bool {
        if action != key::PRESSED {
            return base.key(pressed, action);
        }
        if key_bindings::has(action::QUIT, pressed) {
            self.cancel(base.control());
        }
        true
    }
}

// ---- for C++, declared in src/xrGame/UIGameCustom.h ----

unsafe fn new() -> *mut GameWindows {
    let talk = talk_page::make();
    let journey = Rc::new(Edge { question: Cell::new(Face::NONE), journey: Cell::default(), text: RefCell::default() });
    let edge = window(Kind::Dialog, journey.clone());
    let question = Owned::new(Kind::MessageBox).to_owner();
    journey.question.set(question.face());
    question.belongs_to_parent();
    edge.0.attach(question);
    let none = || Cell::new(Face::NONE);
    psHUD_Flags.set(psHUD_Flags.get() | HUD_CROSSHAIR_RT);
    Box::into_raw(Box::new(GameWindows {
        window: none(),
        menu: none(),
        pda: none(),
        display: none(),
        empty: none(),
        messages: none(),
        talk: Cell::new(talk),
        question: Cell::new(edge.0.face()),
        shows_display: Cell::new(true),
        dialogs: Dialogs::new(true),
        captions: Captions::default(),
        shows_task: Cell::new(false),
        journey,
        edge,
    }))
}
/// Null without a game
#[no_mangle]
extern "C" fn xr_rs_game_windows_now() -> *mut GameWindows {
    NOW.load(Relaxed)
}
/// They are there when their level is loaded. Those that are there stay.
pub unsafe fn open() {
    if now().is_none() {
        let new = new();
        (*new).load();
        NOW.store(new, Relaxed);
    }
}
pub unsafe fn close() {
    let Some(w) = now() else { return };
    w.unload();
    if !w.empty.get().is_none() {
        drop(Owned(control(&w.empty)));
    }
    drop(Owned(control(&w.talk)));
    w.talk.set(Face::NONE);
    drop(Box::from_raw(NOW.load(Relaxed)));
    NOW.store(null_mut(), Relaxed);
    BEGINS_ANEW.store(false, Relaxed);
}
static FRAME: Told = Told::new(table!(follow));
unsafe extern "C-unwind" fn follow(_: *mut Told) {
    if let Some(windows) = now() {
        windows.update();
    }
}
/// They are updated by the frame itself, and not by who updates what the player sees.
pub unsafe fn follow_frames(_: &GameWindows, on: bool) {
    let told = core::ptr::from_ref(&FRAME).cast();
    if on {
        device::tell_too(List::Frame, told, LOW - 1000);
    } else {
        device::tell_no_more(List::Frame, told);
    }
}
/// A level has begun.
#[no_mangle]
pub extern "C" fn xr_rs_game_windows_begin_anew() {
    BEGINS_ANEW.store(true, Relaxed);
}
/// Who gets the keys, or null
#[no_mangle]
extern "C" fn xr_rs_game_windows_top(w: &GameWindows) -> Face {
    w.dialogs().top()
}
/// A window is drawn with the dialogs, or no more.
#[no_mangle]
unsafe extern "C-unwind" fn xr_rs_game_windows_draw_too(w: &GameWindows, window: Face, on: bool) {
    if on {
        w.dialogs().add(window);
    } else {
        w.dialogs().remove(window);
    }
}
/// What a level asks of the windows before it does something with a key itself
impl GameWindows {
    pub fn holds_game() -> bool {
        HOLDS_GAME.load(Relaxed)
    }
    pub unsafe fn input(&self, what: Input, a: i32, b: i32) -> bool {
        xr_rs_game_windows_input(self, what as u32, a, b)
    }
    /// The inventory is open, and numbers choose its tabs.
    pub fn has_tabs(&self) -> bool {
        is_shown(&self.menu) && unsafe { xr_rs_config_is_on(settings(), c"button_sort_settings".as_ptr(), c"hotkeys".as_ptr()) }
    }
    pub unsafe fn open_tab(&self, tab: usize) {
        menu_in(control(&self.menu)).open_tab_by_key(tab);
    }
    /// The PDA is on top and shown, but does not get keys as others do.
    pub unsafe fn sleeping_pda_takes(&self, pressed: i32) -> bool {
        let pda = self.pda.get();
        self.dialogs().top() == pda && pda.is_shown() && !pda.is_enabled() && native::key(pda, pressed, key::PRESSED)
    }
    pub fn is_pda_shown(&self) -> bool {
        is_shown(&self.pda)
    }
    pub fn is_pda_on_top(&self) -> bool {
        self.dialogs().top() == self.pda.get()
    }
    /// Draws the PDA, and its thumb follows the mouse if it has it. `lost_mouse`: it had it not when it was drawn last
    pub unsafe fn draw_pda(&self, is_console_open: bool, lost_mouse: &AtomicBool) {
        let pda = control(&self.pda);
        pda.draw();
        if self.is_pda_on_top() && self.pda.get().is_enabled() && !is_console_open {
            pda.own::<PdaWindow>().follow_mouse(lost_mouse.swap(false, Relaxed));
        } else {
            lost_mouse.store(true, Relaxed);
        }
    }
    /// All dialogs close, and the PDA is as it was at first.
    pub unsafe fn close_all(&self) {
        self.hide_dialogs();
        native::reset(self.pda.get());
    }
    /// What the player sees of the player's state is found anew.
    pub unsafe fn reset_display(&self) {
        hud_page::xr_rs_hud_reset(self.display.get());
    }
    /// Of the place where the player is
    pub(crate) unsafe fn radiation(&self) -> f32 {
        hud_page::xr_rs_hud_radiation(self.display.get())
    }
    /// The player has gone into another room of the level.
    pub(crate) fn enter(&self, room: u32) {
        // SAFETY: the main thread. The display is there as long as the other windows.
        unsafe { hud_page::xr_rs_hud_enter(self.display.get(), room as i32) }
    }
    pub fn has_dialog(&self) -> bool {
        !self.dialogs().top().is_none()
    }
    pub unsafe fn close_top(&self) {
        if self.has_dialog() {
            Control::of(Kind::Window, self.dialogs().top()).close_dialog();
        }
    }
}

/// `XrRsLevelInput`: 0 a key is pressed, 1 it is let go, 2 it is held, 3 the wheel, 4 the mouse moved. True: nobody else needs to hear of it
#[no_mangle]
unsafe extern "C-unwind" fn xr_rs_game_windows_input(w: &GameWindows, what: u32, a: i32, b: i32) -> bool {
    match what {
        0 => w.press(a),
        1 => w.dialogs().release(a),
        2 => w.dialogs().hold(a),
        3 => w.dialogs().wheel(a),
        _ => w.dialogs().mouse_move(a, b),
    }
}
#[no_mangle]
extern "C" fn xr_rs_game_windows_display_hidden(w: &GameWindows) {
    w.dialogs().display_hidden();
}
pub unsafe fn xr_rs_game_windows_load(w: &GameWindows) {
    w.load();
}
pub unsafe fn xr_rs_game_windows_unload(w: &GameWindows) {
    w.unload();
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_game_windows_connected(w: &GameWindows) {
    w.connected();
}
pub unsafe fn xr_rs_game_windows_update(w: &GameWindows) {
    w.update();
}
pub unsafe fn xr_rs_game_windows_draw(w: &GameWindows) {
    w.draw();
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_game_windows_switch_menu(w: &GameWindows) {
    w.switch_menu();
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_game_windows_hide_dialogs(w: &GameWindows) {
    w.hide_dialogs();
}
/// Trade, upgrades, or the search of a body or a box: one of `person` and `chest` is null.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_game_windows_start(w: &GameWindows, mode: Mode, player: Person, person: Person, chest: Chest) {
    w.start_with(mode, player, person, chest);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_game_windows_talk(w: &GameWindows, cannot_end: bool) {
    w.start_talk(cannot_end);
}

// ---- for scripts ----

impl GameWindows {
    /// The marks that a mutant leaves on the picture
    pub(crate) unsafe fn show_claws(&self, claws: Claws) {
        let Some(caption) = self.caption(c"monster_claws", false).as_ref() else { return };
        let marks = Control::of(Kind::Static, caption.window());
        marks.turn(claws.heading);
        let at = marks.pos();
        marks.place(Vec2::new(at.x + claws.x, at.y + claws.y));
    }
    pub unsafe fn caption(&self, name: &CStr, is_only: bool) -> *mut Caption {
        self.captions.add(name, is_only, seconds())
    }
    /// Null: there is none
    pub fn find_caption(&self, name: &CStr) -> *mut Caption {
        self.captions.find(name)
    }
    pub fn remove_caption(&self, name: &CStr) {
        self.captions.remove(name);
    }
    pub fn window(&self) -> Face {
        self.window.get()
    }
    pub fn menu(&self) -> Face {
        self.menu.get()
    }
    pub fn pda(&self) -> Face {
        self.pda.get()
    }
    pub fn message_window(&self) -> Face {
        self.messages.get()
    }
    pub(super) unsafe fn update_ranking(&self) {
        pda_window::xr_rs_pda_window_update_ranking(self.pda.get());
    }
    /// The window for talking to someone
    pub fn talk(&self) -> Face {
        self.talk.get()
    }
    pub fn display(&self) -> Face {
        self.display.get()
    }
    pub unsafe fn close_menu(&self) {
        self.hide_menu();
    }
    pub unsafe fn refresh_menu(&self) {
        if is_shown(&self.menu) {
            menu_in(control(&self.menu)).refresh();
        }
    }
    /// What the menu is about, or null
    pub unsafe fn current_thing(&self) -> Thing {
        menu_in(control(&self.menu)).chosen_thing()
    }
    /// `OnInventoryAction`: the server says that somebody got a thing or lost it. `is_viewed`: the one through whose eyes the player looks
    pub unsafe fn person_has(&self, who: Person, is_viewed: bool, thing: Thing, came: bool) {
        if !is_shown(&self.menu) {
            return;
        }
        let menu = menu_in(control(&self.menu));
        if is_viewed || came && menu.mode() == Mode::Search && menu.partner() == who {
            menu.moved(thing, came);
        }
    }
    /// The same for a box that somebody looks into. It gets a thing.
    pub unsafe fn chest_has(&self, chest: Chest, thing: Thing) {
        let menu = menu_in(control(&self.menu));
        if menu.mode() == Mode::Search && menu.chest() == chest && is_shown(&self.menu) {
            menu.moved(thing, true);
        }
    }
    /// `RefreshCurrentItemCell`
    pub unsafe fn spread_current(&self) {
        menu_in(control(&self.menu)).spread();
    }
    /// `ForgetCurrentItem`
    pub unsafe fn forget_current(&self) {
        menu_in(control(&self.menu)).forget();
    }
    pub unsafe fn messages(&self, shown: bool) {
        self.show_messages(shown);
    }
    /// Without a word to the talk
    pub unsafe fn see_talk(&self, shown: bool) {
        self.talk.get().set_shown(shown);
    }
}

//! The window for talking to someone: what was said above, what the player can say below, and the button for trade or repairs.
//! Numbers, heights, keys and the camera are in [`super::talk`].
//!
//! What can be said, and what comes of it, is in [`crate::conversations`].

#![allow(clippy::missing_safety_doc)]

use super::button::xr_rs_button_set_key;
use super::own::{self, button, key, Base, Held, Own};
use super::page::{said, translated, Control, Kind, Layout};
use super::shared::{OnceCell, Rc, RefCell};
use super::talk::{self, Key, Next};
use super::window_tree::Face;
use crate::conversations::{self, Now, Talker, FIRST};
use crate::file_system::game::files;
use crate::handles::Sound;
use crate::key_bindings;
use crate::scripts::ask;
use super::game_host::{self, tell_player};
use super::game_windows;
use super::person_card::picture_of;
use super::player_menu::Mode;
use crate::alife;
use crate::creatures;
use crate::engine_device;
use crate::entities::cast;
use crate::object::Object;
use crate::player_news::{self, News};
use crate::scripts::owners::Carrier;
use crate::scripts::player::{tell_trader, Act};
use super::hints::{xr_rs_hint_hide, Whose};
use super::native;
use super::xml::Node;
use crate::math::{Vec2, Vec3};
use core::cell::Cell;
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;
use std::ffi::CString;

/// A color within a text: that of what is said, behind the name and in the news
const COLOR: &[u8] = b"%c[250,255,232,208]";

/// The two who talk, or who did last
struct People {
    player: Object,
    other: Object,
    pictures: [CString; 2],
}

/// Of `EGameActions`, compared in `xr_rs_interface.cpp`
mod action {
    pub const SPRINT: u32 = 7;
    pub const QUIT: u32 = 45;
    pub const USE: u32 = 40;
}

pub struct Talk {
    people: RefCell<Option<Rc<People>>>,
    /// The player is there, and talks or has just stopped.
    is_with_player: Cell<bool>,
    window: Cell<Control>,
    /// No key closes it.
    cannot_end: Cell<bool>,
    parts: OnceCell<Parts>,
    /// What the player can say has changed.
    is_stale: Cell<bool>,
    /// He repairs things, which the button is for then.
    is_mechanic: Cell<bool>,
    /// The player and the other one
    talkers: RefCell<[Option<Rc<Talker>>; 2]>,
    voice: RefCell<Option<Sound>>,
    /// Without one the player may choose what to talk about.
    dialogue: Now,
}

/// Something that the player can say
struct Line {
    /// The name of the text. Without one the line is left out, but it counts.
    text: CString,
    id: CString,
    /// The window can be closed with the keys for it.
    is_last: bool,
}

struct Parts {
    layout: Layout,
    page: Control,
    answers: Control,
    questions: Control,
    /// Trade or repairs
    button: Control,
}

/// The window as a whole
struct Whole(Rc<Talk>);
/// The page and each question hear their button, and nothing else.
struct Page(Rc<Talk>, Cell<Face>);
struct Question(Rc<Talk>, Cell<Face>, CString);

impl Own for Whole {
    fn stops_player(&self) -> Option<bool> {
        Some(true)
    }
    unsafe fn show(&self, base: Base, shown: bool) {
        base.show(shown);
        if shown {
            self.0.begin();
        } else {
            self.0.end();
        }
    }
    unsafe fn update(&self, base: Base) {
        let t = &self.0;
        if t.is_over() {
            base.control().close_dialog();
        }
        if t.is_stale.get() {
            t.list_questions();
        }
        base.update();
        t.look();
        t.show_button();
        if let Some(voice) = t.voice.borrow().as_ref().filter(|voice| voice.plays()) {
            voice.move_to(&t.mouth());
        }
    }
    unsafe fn key(&self, base: Base, key: i32, how: i32) -> bool {
        (how == key::PRESSED && self.0.pressed(key)) || base.key(key, how)
    }
}

impl Own for Page {
    unsafe fn hear(&self, _: Base, from: Face, what: i32, _: *mut c_void) {
        if what == button::CLICKED && from == self.1.get() {
            self.0.trade_or_upgrade(talk::button(self.0.is_mechanic.get()));
        }
    }
}

impl Own for Question {
    unsafe fn hear(&self, _: Base, from: Face, what: i32, _: *mut c_void) {
        if what == button::CLICKED && from == self.1.get() {
            self.0.ask(&self.2);
        }
    }
}

/// Nothing is borrowed while a control or the game is called: what is said can do anything, such as closing the window.
impl Talk {
    fn parts(&self) -> &Parts {
        self.parts.get().expect("made with the window")
    }

    unsafe fn build(self: &Rc<Talk>) {
        let layout = Layout::open(c"talk.xml");
        let own = Rc::new(Page(self.clone(), Cell::new(Face::NONE)));
        let page = own::window(Kind::Window, own.clone()).to_parent();
        self.window.get().attach(page);
        page.read(&layout, c"main");
        let answers = Control::from(&layout, c"answers_list", Kind::List, page);
        let questions = Control::from(&layout, c"questions_list", Kind::List, page);
        let button = Control::from(&layout, c"button", Kind::Button, page);
        own.1.set(button.face());
        _ = self.parts.set(Parts { layout, page, answers, questions, button });
    }

    /// `InitTalkDialog`: someone begins to talk.
    unsafe fn begin(self: &Rc<Talk>) {
        let p = self.parts();
        let player = creatures::actor();
        self.is_with_player.set(true);
        if !talks(player) {
            return;
        }
        let other = game_host::talk_partner(player).expect("the player talks with somebody");
        let pictures = [player, other].map(|who| picture_of(who.id()));
        self.people.replace(Some(Rc::new(People { player, other, pictures })));
        *self.talkers.borrow_mut() = [player, other].map(|who| conversations::talks_of(who).map(|talks| (**talks).clone()));
        p.answers.list_clear();
        if let Some([player, other]) = self.both() {
            other.find_topics(&player);
            let first = other.topics.borrow().first().cloned();
            if let Some(first) = first {
                other.begin(&player, first, &self.dialogue);
                self.say(false, FIRST);
            }
        }
        self.is_stale.set(true);
        self.window.get().update();

        self.is_mechanic.set(is_mechanic(other));
        // Then nothing is shown but what the player can say.
        let is_vision = carrier(other).own().becomes_aware;
        p.answers.show(!is_vision);
        p.button.show(!is_vision);
        let (text, hint) = match talk::button(self.is_mechanic.get()) {
            Key::Upgrade => (c"ui_st_upgrade", c"ui_st_upgrade_hint"),
            _ => (c"ui_st_trade", c"ui_st_trade_hint"),
        };
        p.button.button_hint(hint);
        p.button.named_text(text);

        self.told(true);
        p.page.show(true);
        p.page.reset_children();
        self.show_button();
    }

    unsafe fn end(&self) {
        let page = self.parts().page;
        self.hush();
        self.told(false);
        page.show(false);
        self.dialogue.take();
        if self.is_with_player.replace(false) {
            let player = carrier(creatures::actor());
            if player.own().talks {
                player.stop_talk();
            }
        }
    }

    fn people(&self) -> Option<Rc<People>> {
        self.people.borrow().clone()
    }
    /// The player has stopped, or nobody has ever talked.
    unsafe fn is_over(&self) -> bool {
        self.is_with_player.get() && creatures::player().is_some_and(|player| !talks(player)) || self.people().is_none()
    }

    fn both(&self) -> Option<[Rc<Talker>; 2]> {
        let [player, other] = &*self.talkers.borrow();
        Some([player.clone()?, other.clone()?])
    }

    /// How it stands with what is said now
    fn stand(&self) -> talk::Dialogue {
        let dialogue = self.dialogue.borrow().clone();
        dialogue.zip(self.both()).map_or_else(Default::default, |(dialogue, [player, _])| talk::Dialogue {
            is_open: 1,
            do_we_speak: dialogue.waits_for(&player) as u32,
            phrases: dialogue.phrases().len() as u32,
            are_all_empty: dialogue.is_empty() as u32,
        })
    }

    /// What the player can talk about, or say now
    unsafe fn lines(&self, are_topics: bool) -> Vec<Line> {
        let Some([player, other]) = self.both() else { return Vec::new() };
        if are_topics {
            player.find_topics(&other);
            let topics = player.topics.borrow().clone();
            return topics.iter().map(|d| Line { is_last: d.first_phrase().is_last(), text: d.caption(), id: d.id.clone() }).collect();
        }
        let dialogue = self.dialogue.borrow().clone();
        let Some(dialogue) = dialogue else { return Vec::new() };
        dialogue.phrases().iter().map(|phrase| Line { text: dialogue.text(phrase.id()), id: phrase.id().to_owned(), is_last: phrase.is_last() }).collect()
    }

    unsafe fn told(&self, is_open: bool) {
        tell_player(if is_open { c"ui_talk_show" } else { c"ui_talk_hide" });
        if !ask::tell(c"pda.actor_menu_mode", (if is_open { 10.0 } else { 11.0 },)) {
            crate::configs::stop(b"There is no script function pda.actor_menu_mode");
        }
        if !is_open {
            xr_rs_hint_hide(Whose::Button);
        }
    }

    unsafe fn hush(&self) {
        if let Some(people) = self.people().filter(|_| self.is_with_player.get()) {
            if tell_trader(people.other, Act::StopSound, c"") {
                return;
            }
        }
        if let Some(voice) = self.voice.borrow().as_ref().filter(|voice| voice.plays()) {
            voice.stop();
        }
    }

    /// Where the voice of the other one comes from
    unsafe fn mouth(&self) -> Vec3 {
        talk::mouth(self.people().map_or(Vec3::ZERO, |people| people.other.position()))
    }

    /// The player looks at the other one.
    unsafe fn look(&self) {
        let Some(people) = self.people() else { return };
        // Not while the player looks around freely
        if let Some((eye, look)) = game_host::player_view() {
            let (center, radius) = creatures::ball(people.other);
            game_host::turn_player(talk::look(eye, center, radius, look, (*engine_device::data()).time.delta));
        }
    }

    unsafe fn show_button(&self) {
        let trades = self.people().is_some_and(|people| carrier(people.other).own().may_trade);
        self.parts().button.show(trades);
    }

    /// `SwitchToTrade`, `SwitchToUpgrade`: the menu opens for the two.
    unsafe fn turn_to(&self, mode: Mode) {
        let (Some(windows), Some(people)) = (game_windows::now(), self.people()) else { return };
        let [player, other] = [carrier(people.player), carrier(people.other)];
        if mode != Mode::Trade || player.own().may_trade && other.own().may_trade {
            windows.start_with(mode, player.address(), other.address(), null_mut());
        }
    }

    unsafe fn trade_or_upgrade(&self, what: Key) {
        match what {
            Key::Upgrade => self.turn_to(Mode::Upgrade),
            Key::Trade => self.turn_to(Mode::Trade),
            _ => {}
        }
    }

    /// A key was pressed. Returns if that was all it does.
    unsafe fn pressed(&self, pressed: i32) -> bool {
        let does = |action| key_bindings::has(action, pressed);
        match talk::key([does(action::USE) || does(action::QUIT), does(action::SPRINT)], !self.cannot_end.get(), self.is_mechanic.get()) {
            Key::Close => {
                self.window.get().close_dialog();
                true
            }
            key => {
                self.trade_or_upgrade(key);
                false
            }
        }
    }

    /// `UpdateQuestions`: lists what the player can say.
    unsafe fn list_questions(self: &Rc<Talk>) {
        loop {
            self.parts().questions.list_clear();
            let mut next = talk::next(self.stand(), false);
            // It is the player's turn, but there is nothing to say.
            if next == Next::Again {
                break;
            }
            if next == Next::SayAny {
                let phrases = self.dialogue.borrow().as_ref().map(|dialogue| dialogue.phrases()).unwrap_or_default();
                if let Some([player, _]) = self.both() {
                    self.say(true, phrases[player.any(phrases.len())].id());
                }
                next = talk::next(self.stand(), true);
            }
            let lines = match next {
                Next::Again => continue,
                Next::Topics => self.lines(true),
                Next::Phrases => self.lines(false),
                _ => Vec::new(),
            };
            for (i, line) in lines.iter().enumerate().filter(|(_, line)| !line.text.is_empty()) {
                self.add_question(i as u32, line);
            }
            break;
        }
        self.is_stale.set(false);
    }

    unsafe fn add_question(self: &Rc<Talk>, index: u32, line: &Line) {
        let (l, p) = (&self.parts().layout, self.parts());
        let own = Rc::new(Question(self.clone(), Cell::new(Face::NONE), line.id.clone()));
        let item = own::window(Kind::Window, own.clone()).to_parent();
        let text = Control::new(Kind::Button, item);
        item.read(l, c"question_item");
        text.read(l, c"question_item:content_text");
        own.1.set(text.face());
        let number = Control::from(l, c"question_item:num_text", Kind::Text, item);

        text.text(translated(&line.text));
        text.grow_to_text();
        item.set_height(talk::question_height(least(l, c"question_item"), text.pos().y, text.size().y));
        let shown = talk::number(index as i32);
        if let Some((shown, _)) = &shown {
            number.text(&CString::new(shown.as_bytes()).expect("digits"));
        }
        let button = text.held();
        if let Some((_, key)) = shown.filter(|(_, key)| *key != 0) {
            xr_rs_button_set_key(button, 0, key);
        }
        if line.is_last {
            xr_rs_button_set_key(button, 2, action::QUIT as i32);
            xr_rs_button_set_key(button, 3, action::USE as i32);
        }
        p.questions.list_add(item);
        item.set_target(p.page);
    }

    /// `AskQuestion`: the player has chosen what to say.
    unsafe fn ask(&self, id: &CStr) {
        // Two clicks at once
        if self.is_stale.get() {
            return;
        }
        let is_open = self.dialogue.borrow().is_some();
        if is_open {
            self.say(true, id);
        } else if let Some([player, other]) = self.both() {
            let topic = player.topics.borrow().iter().find(|dialogue| *dialogue.id == *id).cloned();
            if let Some(topic) = topic {
                player.begin(&other, topic, &self.dialogue);
                self.say(true, FIRST);
            }
        }
        self.is_stale.set(true);
    }

    unsafe fn say(&self, is_player: bool, id: &CStr) {
        let dialogue = self.dialogue.borrow().clone();
        let (Some(dialogue), Some([player, other])) = (dialogue, self.both()) else { return };
        let Some(people) = self.people() else { return };
        let name = carrier(if is_player { people.player } else { people.other }).name();
        self.add_answer(&dialogue.text(id), &name);
        if is_player { player } else { other }.say(&self.dialogue, id);
        let is_over = self.dialogue.borrow().as_ref().is_some_and(|dialogue| dialogue.is_over());
        if is_over {
            self.dialogue.take();
        }
    }

    /// `text`: its name
    unsafe fn add_answer(&self, text: &CStr, speaker: &CStr) {
        let (text, speaker) = (text.to_owned(), speaker.to_owned());
        let Some(path) = talk::voice(text.to_bytes()) else { return };
        let path = said(path.bytes.as_ptr().cast());
        self.hush();
        if files().exists(Some(c"$game_sounds$"), path.to_bytes()) && !self.people().is_some_and(|people| tell_trader(people.other, Act::StartSound, path)) {
            let voice = Sound::new(path);
            voice.play_at(&self.mouth(), 0);
            self.voice.replace(Some(voice));
        }

        // Someone else who is called like the player looks like him.
        let is_player = self.people().is_some_and(|people| carrier(people.player).name() == speaker);
        let text = translated(&text);
        self.put_answer(if is_player { c"actor_answer_item" } else { c"other_answer_item" }, text, &speaker, None);
        let picture = self.people().map(|people| people.pictures[if is_player { 0 } else { 1 }].clone()).unwrap_or_default();
        player_news::note(News::new(player_news::TALK, speaker, colored(b"", text), picture));
    }

    /// `AddIconedMessage`: scripts add something with a picture.
    unsafe fn add_with_picture(&self, caption: &CStr, text: &CStr, picture: &CStr, template: &CStr) {
        let all = colored(&[caption.to_bytes(), b"\\n "].concat(), text);
        self.put_answer(template, &all, c"", Some(picture));
        player_news::note(News::new(player_news::TALK, caption.to_owned(), text.to_owned(), picture.to_owned()));
    }

    unsafe fn put_answer(&self, template: &CStr, words: &CStr, speaker: &CStr, picture: Option<&CStr>) {
        let (l, answers) = (&self.parts().layout, self.parts().answers);
        let item = Control::alone(Kind::Window);
        let text = Control::new(Kind::Text, item);
        let name = Control::new(Kind::Text, item);
        item.read(l, template);
        text.read_in(l, template, c"content_text");
        name.read_in(l, template, c"name_caption");
        let icon = picture.map(|picture| {
            let icon = Control::new(Kind::Static, item);
            icon.read_in(l, template, c"msg_icon");
            (icon, picture)
        });

        name.text(speaker);
        text.text(words);
        text.grow_to_text();
        let below = l.element(template).float(c"bottom_footer", 0.0);
        item.set_height(talk::answer_height(least(l, template), text.pos().y, text.size().y, below));
        if let Some((icon, picture)) = icon {
            icon.picture(picture);
            icon.show_picture(true);
            icon.stretch_picture(true);
        }
        answers.list_add(item);
        answers.list_to_end();
    }
}

unsafe fn carrier(who: Object) -> Carrier {
    Carrier::of(who).expect("only people talk")
}
unsafe fn talks(who: Object) -> bool {
    carrier(who).own().talks
}
/// He repairs things.
unsafe fn is_mechanic(who: Object) -> bool {
    let entity = alife::game::life().as_ref().and_then(|life| life.entity(who.id()));
    entity.is_some_and(|entity| cast::Person::of(entity).character().is_mechanic)
}

/// How high a line is at least
unsafe fn least(l: &Layout, template: &CStr) -> f32 {
    l.element(template).float(c"min_height", 15.0)
}

fn colored(before: &[u8], text: &CStr) -> CString {
    CString::new([before, COLOR, text.to_bytes()].concat()).expect("no zero inside")
}

// ---- for C++, declared in src/xrGame/xr_rs_talk_page.h ----

pub(super) unsafe fn make() -> Face {
    let talk = Rc::new(Talk {
        people: RefCell::default(),
        is_with_player: Cell::new(false),
        window: Cell::new(Control::of(Kind::Window, Face::NONE)),
        cannot_end: Cell::new(false),
        parts: OnceCell::new(),
        is_stale: Cell::new(false),
        is_mechanic: Cell::new(false),
        talkers: RefCell::default(),
        voice: RefCell::default(),
        dialogue: RefCell::default(),
    });
    let w = native::make_with(Kind::Dialog, Held::new(Kind::Dialog, Rc::new(Whole(talk.clone()))), 0.0);
    let window = Control::of(Kind::Window, w);
    window.resize(Vec2::new(1024.0, 768.0));
    talk.window.set(window);
    talk.build();
    w
}

/// This one, for as long as something is done, even if the window is deleted meanwhile
unsafe fn it(t: Face) -> Rc<Talk> {
    Control::of(Kind::Dialog, t).own::<Whole>().0.clone()
}

/// Whether what is said can be ended by a key
pub(super) unsafe fn hold(t: Face, cannot_end: bool) {
    it(t).cannot_end.set(cannot_end);
}
/// The one of the game that runs, if somebody talks there
unsafe fn open_one() -> Option<Rc<Talk>> {
    let window = super::game_windows::now()?.talk();
    Control::of(Kind::Dialog, window).is_shown().then(|| it(window))
}
/// The other one has said something to the player.
pub(crate) unsafe fn changed() {
    if let Some(talk) = open_one() {
        talk.is_stale.set(true);
    }
}
/// Somebody says it in the window. `text`: its name
pub(crate) unsafe fn answer(text: &CStr, speaker: &CStr) {
    if let Some(windows) = super::game_windows::now() {
        it(windows.talk()).add_answer(text, speaker);
    }
}

/// `AddIconedMessage`: scripts add something with a picture, if the window is open.
pub(crate) unsafe fn answer_with_picture(caption: &CStr, text: &CStr, picture: &CStr, template: &CStr) {
    if let Some(talk) = open_one() {
        talk.add_with_picture(caption, text, picture, template);
    }
}
/// From an open talk to trade, or to repairs
pub(crate) unsafe fn turn_to(is_trade: bool) {
    if let Some(talk) = open_one() {
        talk.turn_to(if is_trade { Mode::Trade } else { Mode::Upgrade });
    }
}

/// What can be said is listed anew with the next update.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_talk_changed() {
    changed();
}
/// The menu to talk with somebody: is it there, is it he with whom the player talks, is the voice there heard? One bit for each
pub(crate) unsafe fn talks_with(who: Object) -> u32 {
    let Some(talk) = open_one() else { return 0 };
    let is_he = talk.people().is_some_and(|people| people.other == who);
    let speaks = talk.voice.borrow().as_ref().is_some_and(Sound::plays);
    1 | u32::from(is_he) << 1 | u32::from(is_he && speaks) << 2
}


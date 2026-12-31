//! Who can say what to whom, from `PhraseDialog.cpp`, `PhraseDialogManager.cpp`, `AI_PhraseDialogManager.cpp`, `Phrase.cpp` and
//! `PhraseScript.cpp`.
//!
//! What can be talked about is a graph of phrases, read from the XML files of `[dialogs]` or made by a script. Whoever has said a phrase
//! lets the other choose from those that follow it and whose conditions are met. The window for it is
//! [`crate::interface::talk_page`].
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

#![allow(clippy::missing_safety_doc)]

use crate::configs;
use crate::creatures;
use crate::interface::native::settings;
use crate::interface::page::said;
use crate::interface::shared::{Rc, RefCell, Weak};
use crate::interface::talk_page;
use crate::ltx::{get_item_count, trim};
use crate::object::Object;
use crate::scripts::ask;
use crate::scripts::bind::offer::{Answer, Pointer, Text};
use crate::scripts::lua::{lua, State};
use crate::scripts::owners::Carrier;
use crate::scripts::rays::object_for_scripts;
use crate::scripts::records::GameObject;
use crate::text_and_console::settings::say;
use crate::text_and_console::xml_files::XmlFile;
use crate::text_and_console::xml_items;
use crate::text_and_console::xml_tree::Node;
use core::cell::Cell;
use core::ffi::{c_char, c_int, CStr};
use core::ptr::{null, null_mut};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

type Name = *const c_char;
/// `CPhraseDialogManager`, a part of a person
type Face = Option<Object>;

/// The phrase that begins everything
pub const FIRST: &CStr = c"0";

/// How a function of a script is written: `!name(one:two)`
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Call<'a> {
    /// No means yes. It begins with `!`.
    negated: bool,
    name: &'a [u8],
    parameters: Option<&'a [u8]>,
}

/// Who hears of it in a script, and about what
struct About<'a> {
    first: Face,
    second: Face,
    dialog: &'a CStr,
    phrase: &'a CStr,
    next: &'a CStr,
}

/// `game_object` for scripts, nil for nobody
unsafe fn in_scripts(person: Face) -> Pointer<GameObject> {
    object_for_scripts(person.map_or(null_mut(), |object| object.address().cast()))
}

/// Who carries things and has a name, if there is one
unsafe fn owner(person: Face) -> Option<Carrier> {
    Carrier::of(person?)
}
unsafe fn player() -> Carrier {
    Carrier::of(creatures::actor()).expect("the player carries things")
}

/// Below `count`, from the engine's `Random`
fn random(count: usize) -> usize {
    crate::game_sound::calls::random(count as u32) as usize
}

/// The game ends.
fn fatal(why: &CStr, what: &CStr) -> ! {
    configs::stop(&[why.to_bytes(), b"[", what.to_bytes(), b"]"].concat());
    std::process::abort()
}

/// The parameters of a [`Call`] as a table
struct Parameters<'a>(Option<&'a [u8]>);

impl Answer for Parameters<'_> {
    unsafe fn give(self, l: *mut State) -> c_int {
        /// `string64`
        const ROOM: usize = 64;
        (lua().createtable)(l, 0, 0);
        let all = self.0.unwrap_or_default();
        for (place, one) in all.split(|&b| b == b':').take(get_item_count(all, b':')).enumerate() {
            (lua().pushnumber)(l, place as f64 + 1.0);
            lua().push(l, trim(&one[..one.len().min(ROOM - 1)]));
            (lua().rawset)(l, -3);
        }
        1
    }
}

/// What a function hears: who, whom, about what, and what is written with it
type Heard<'a> = (Pointer<GameObject>, Pointer<GameObject>, Text, Text, Text, Parameters<'a>);

impl Call<'_> {
    /// `why`: what the game ends with if there is no such function
    unsafe fn hear<'a>(&'a self, about: &About) -> (CString, Heard<'a>) {
        let [dialog, phrase, next] = [about.dialog, about.phrase, about.next].map(|text| Text(text.as_ptr()));
        let name = CString::new(self.name).expect("a part of a text");
        (name, (in_scripts(about.first), in_scripts(about.second), dialog, phrase, next, Parameters(self.parameters)))
    }
    /// Is the condition met?
    unsafe fn asks(&self, about: &About) -> bool {
        let (name, heard) = self.hear(about);
        ask::ask(&name, heard).unwrap_or_else(|| fatal(c"Cannot find phrase precondition", &name))
    }
    unsafe fn does(&self, about: &About) {
        let (name, heard) = self.hear(about);
        if !ask::tell(&name, heard) {
            say([b"! Cannot find phrase dialog script function ", name.to_bytes()].concat());
        }
    }
    /// What there is to say
    unsafe fn words(&self, about: &About) -> CString {
        let (name, heard) = self.hear(about);
        words(&name, heard)
    }
}

unsafe fn words(name: &CStr, heard: impl ask::Values) -> CString {
    if !ask::exists(name) {
        fatal(c"Cannot find phrase script text", name);
    }
    ask::ask_text(name, heard).unwrap_or_default()
}

unsafe fn knows(info: &CStr) -> bool {
    player().has_info(info)
}

/// What a phrase or a dialogue needs and does: `CDialogScriptHelper`, which scripts change too
#[derive(Default)]
pub struct Rules {
    /// The function of a script that gives the text
    pub text: RefCell<CString>,
    /// By [`List`]
    pub infos: [RefCell<Vec<CString>>; 4],
    /// Functions of scripts
    pub conditions: RefCell<Vec<CString>>,
    pub actions: RefCell<Vec<CString>>,
}

/// Which infos of a phrase or dialogue
#[derive(Clone, Copy)]
pub enum List {
    /// The player has to know all of these ...
    Needed = 0,
    /// ... and none of these.
    Unwanted = 1,
    Given = 2,
    Taken = 3,
}

/// `CPhrase`
pub struct Phrase {
    id: CString,
    text: CString,
    /// How much somebody has to like the other one to say it
    goodwill: i32,
    /// The window closes with it.
    is_last: Cell<bool>,
    /// The function that gives the text. Unlike that of the rules it can be one that is only told of the other person.
    says: RefCell<CString>,
    pub rules: Rules,
    /// What can follow. One that is there twice is offered twice.
    next: RefCell<Vec<Weak<Phrase>>>,
}

/// `SPhraseDialogData`: a dialogue as the files or a script wrote it
#[derive(Default)]
struct Topic {
    /// Without one the first phrase stands for it.
    caption: RefCell<CString>,
    /// The highest are listed first.
    priority: Cell<i32>,
    rules: Rules,
    phrases: RefCell<HashMap<CString, Rc<Phrase>>>,
}

/// `CPhraseDialog`: two people talk about a [`Topic`].
pub struct Dialogue {
    pub id: CString,
    topic: Rc<Topic>,
    /// Who began it, and the other one
    first: RefCell<Weak<Talker>>,
    second: RefCell<Weak<Talker>>,
    first_speaks: Cell<bool>,
    is_over: Cell<bool>,
    /// What can be said now
    phrases: RefCell<Vec<Rc<Phrase>>>,
}

/// `CPhraseDialogManager`: somebody who talks
pub struct Talker {
    /// None once the person is gone
    person: Cell<Face>,
    is_player: bool,
    /// What can be begun now
    pub topics: RefCell<Vec<Rc<Dialogue>>>,
    /// Those that were looked at while [`Talker::topics`] were found
    checked: RefCell<Vec<CString>>,
    /// What the person begins with, and what with as usual
    begins: RefCell<CString>,
    usual: RefCell<CString>,
}

/// What is said at the moment, if anything. Scripts can end it in the middle of a phrase.
pub type Now = RefCell<Option<Rc<Dialogue>>>;

/// All that was talked about since the game began
struct Topics(RefCell<Option<HashMap<CString, Rc<Topic>>>>);
// SAFETY: people talk on the main thread.
unsafe impl Sync for Topics {}
static TOPICS: Topics = Topics(RefCell::new(None));

/// `with_sign`: may there be a `!` or `=` before the name?
fn parse(text: &[u8], with_sign: bool) -> Call<'_> {
    let place = |c| text.iter().position(|&b| b == c);
    let (mut name, mut parameters) = (text, None);
    if let (Some(open), Some(close)) = (place(b'('), place(b')')) {
        if open < close {
            (name, parameters) = (&text[..open], Some(&text[open + 1..close]));
        }
    }
    let sign = name.first().copied().filter(|sign| with_sign && matches!(sign, b'!' | b'='));
    Call { negated: sign == Some(b'!'), name: &name[sign.is_some() as usize..], parameters }
}

/// The one at a place in a list that scripts may change while it is walked through
fn at(list: &RefCell<Vec<CString>>, place: usize) -> Option<CString> {
    list.borrow().get(place).cloned()
}

fn each(list: &RefCell<Vec<CString>>) -> impl Iterator<Item = CString> + '_ {
    (0..).map_while(|place| at(list, place))
}

impl Rules {
    unsafe fn read(&self, node: &Node) {
        let lists = [
            (c"precondition", &self.conditions),
            (c"action", &self.actions),
            (c"has_info", &self.infos[List::Needed as usize]),
            (c"dont_has_info", &self.infos[List::Unwanted as usize]),
            (c"give_info", &self.infos[List::Given as usize]),
            (c"disable_info", &self.infos[List::Taken as usize]),
        ];
        for (tag, list) in lists {
            *list.borrow_mut() = node.children(tag).map(|entry| entry.words().unwrap_or_default().to_owned()).collect();
        }
    }

    fn infos(&self, list: List) -> impl Iterator<Item = CString> + '_ {
        each(&self.infos[list as usize])
    }

    /// `Precondition`: can this phrase be said, or this dialogue be started?
    unsafe fn allow(&self, about: &About) -> bool {
        self.infos(List::Needed).all(|info| knows(&info))
            && !self.infos(List::Unwanted).any(|info| knows(&info))
            && each(&self.conditions).all(|text| {
                let call = parse(text.to_bytes(), true);
                call.asks(about) != call.negated
            })
    }

    /// `Action`: what follows when the phrase is said
    unsafe fn act(&self, about: &About) {
        self.infos(List::Given).for_each(|info| player().tell_info(&info, true));
        self.infos(List::Taken).for_each(|info| player().tell_info(&info, false));
        for text in each(&self.actions) {
            parse(text.to_bytes(), true).does(about);
        }
    }
}

impl Phrase {
    pub fn id(&self) -> &CStr {
        &self.id
    }
    pub fn is_last(&self) -> bool {
        self.is_last.get()
    }
    /// `IsDummy`: it is said without being shown.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.says.borrow().is_empty()
    }
}

/// The game cannot go on without it.
fn there<T>(found: Option<T>, why: &CStr, what: &CStr) -> T {
    found.unwrap_or_else(|| fatal(why, what))
}

/// All dialogues of the XML files by their names
#[derive(Default)]
struct Files {
    nodes: HashMap<CString, *const Node>,
    /// The nodes are in them.
    _files: Vec<XmlFile>,
}
// SAFETY: nobody changes a node.
unsafe impl Send for Files {}
static FILES: LazyLock<Mutex<Files>> = LazyLock::new(Mutex::default);
fn files() -> MutexGuard<'static, Files> {
    FILES.lock().unwrap_or_else(PoisonError::into_inner)
}
/// The game begins.
pub(crate) unsafe fn start() {
    let (read, nodes) = xml_items::read(said(configs::xr_rs_config_needed(settings(), c"dialogs".as_ptr(), c"files".as_ptr())), c"dialog");
    *files() = Files { nodes: nodes.into_iter().collect(), _files: read };
}
/// The game ends without it.
fn node_of(id: &CStr) -> *const Node {
    let files = files();
    let found = files.nodes.get(id).copied();
    if found.is_none() {
        xml_items::missing(id, files.nodes.keys().map(|id| &**id));
    }
    found.unwrap_or(null())
}

impl Topic {
    fn phrase(&self, id: &CStr) -> Option<Rc<Phrase>> {
        self.phrases.borrow().get(id).cloned()
    }

    /// `AddPhrase`: one more, which can follow the phrase `after`, unless that is empty. None if there is one of this name already: then it
    /// can follow that phrase too.
    unsafe fn add(&self, text: &CStr, id: &CStr, after: &CStr, goodwill: i32) -> Option<Rc<Phrase>> {
        let known = self.phrase(id);
        let made = known.is_none().then(|| {
            let phrase = Rc::new(Phrase {
                id: id.to_owned(),
                text: text.to_owned(),
                goodwill,
                is_last: Cell::new(false),
                says: RefCell::default(),
                rules: Rules::default(),
                next: RefCell::default(),
            });
            self.phrases.borrow_mut().insert(id.to_owned(), phrase.clone());
            phrase
        });
        if !after.is_empty() {
            let phrase = known.as_ref().or(made.as_ref()).expect("it is there or was made");
            there(self.phrase(after), c"there is no phrase that another one could follow", after).next.borrow_mut().push(Rc::downgrade(phrase));
        }
        made
    }

    /// `load_shared`. `dialogue` is that for which it is read.
    unsafe fn read(&self, node: &Node, dialogue: &Dialogue) {
        self.priority.set(node.int_attribute(c"priority").unwrap_or(0));
        *self.caption.borrow_mut() = node.text(c"caption").unwrap_or_default().to_owned();
        self.rules.read(node);
        let Some(list) = node.child(c"phrase_list") else {
            let fill = node.text(c"init_func").unwrap_or_default();
            let dialogue: *const Dialogue = dialogue;
            if !ask::tell(fill, (Pointer(dialogue.cast_mut()),)) {
                fatal(c"Cannot find precondition", fill);
            }
            return;
        };
        self.read_phrase(list, FIRST, c"");
    }

    unsafe fn read_phrase(&self, list: &Node, id: &CStr, after: &CStr) {
        let node = list.children(c"phrase").find(|node| node.attribute(c"id").unwrap_or_default() == id);
        let node = there(node, c"there is no phrase with this id", id);
        let goodwill = node.int(c"goodwill").unwrap_or(-10000);
        let Some(phrase) = self.add(node.text(c"text").unwrap_or_default(), id, after, goodwill) else { return };
        phrase.is_last.set(node.int(c"is_final") == Some(1));
        *phrase.says.borrow_mut() = node.text(c"script_text").unwrap_or_default().to_owned();
        phrase.rules.read(node);
        for next in node.children(c"next") {
            self.read_phrase(list, next.words().unwrap_or_default(), id);
        }
    }
}

impl Dialogue {
    /// It is read when somebody talks about it for the first time.
    unsafe fn open(id: &CStr) -> Rc<Dialogue> {
        let known = TOPICS.0.borrow().as_ref().and_then(|all| all.get(id).cloned());
        let is_new = known.is_none();
        let dialogue = Rc::new(Dialogue {
            id: id.to_owned(),
            topic: known.unwrap_or_default(),
            first: RefCell::default(),
            second: RefCell::default(),
            first_speaks: Cell::new(false),
            is_over: Cell::new(false),
            phrases: RefCell::default(),
        });
        if is_new {
            let node = there(node_of(&dialogue.id).as_ref(), c"there is no dialogue with this id", id);
            dialogue.topic.read(node, &dialogue);
            TOPICS.0.borrow_mut().get_or_insert_default().insert(id.to_owned(), dialogue.topic.clone());
        }
        dialogue
    }

    pub fn is_over(&self) -> bool {
        self.is_over.get()
    }
    pub fn phrases(&self) -> Vec<Rc<Phrase>> {
        self.phrases.borrow().clone()
    }
    /// Nothing of what can be said is to be shown.
    pub fn is_empty(&self) -> bool {
        self.phrases.borrow().iter().all(|phrase| phrase.is_empty())
    }
    /// Is it the turn of this one?
    pub fn waits_for(&self, who: &Talker) -> bool {
        let is = |side: &RefCell<Weak<Talker>>| core::ptr::eq(side.borrow().as_ptr(), who);
        if self.first_speaks.get() { is(&self.first) } else { is(&self.second) }
    }
    fn speakers(&self) -> [Option<Rc<Talker>>; 2] {
        [self.first.borrow().upgrade(), self.second.borrow().upgrade()]
    }

    unsafe fn phrase(&self, id: &CStr) -> Rc<Phrase> {
        there(self.topic.phrase(id), c"there is no phrase with this id", id)
    }
    pub unsafe fn first_phrase(&self) -> Rc<Phrase> {
        self.phrase(FIRST)
    }

    /// `Init`: somebody begins it.
    unsafe fn begin(&self, first: &Rc<Talker>, second: &Rc<Talker>) {
        *self.first.borrow_mut() = Rc::downgrade(first);
        *self.second.borrow_mut() = Rc::downgrade(second);
        *self.phrases.borrow_mut() = vec![self.first_phrase()];
        self.is_over.set(false);
        self.first_speaks.set(true);
    }

    /// `GetPhraseText`: the name of a text, or the text itself
    pub unsafe fn text(&self, id: &CStr) -> CString {
        let phrase = self.phrase(id);
        let [first, second] = self.speakers();
        let face = |who: &Option<Rc<Talker>>| who.as_ref().and_then(|who| who.person.get());
        let mut about = About { first: face(&first), second: face(&second), dialog: &self.id, phrase: &phrase.id, next: c"" };

        let says = phrase.says.borrow().clone();
        if !says.is_empty() {
            let call = parse(says.to_bytes(), false);
            if call.parameters.is_some() {
                return call.words(&about);
            }
            if !first.is_some_and(|first| first.is_player) {
                about.second = about.first;
            }
            return words(&says, (in_scripts(about.second), Text(about.dialog.as_ptr()), Text(about.phrase.as_ptr())));
        }
        let text = phrase.rules.text.borrow().clone();
        if text.is_empty() {
            return phrase.text.clone();
        }
        parse(text.to_bytes(), false).words(&about)
    }

    /// `DialogCaption`: what the player chooses it by
    pub unsafe fn caption(&self) -> CString {
        let caption = self.topic.caption.borrow().clone();
        if caption.is_empty() { self.text(FIRST) } else { caption }
    }

    /// `SayPhrase`: does what comes with the phrase, and lets the other one hear it. `now` is where the window has the dialogue.
    unsafe fn say(&self, now: &Now, id: &CStr) {
        let first_spoke = self.first_speaks.replace(!self.first_speaks.get());
        let speakers = self.speakers();
        let face = |place: usize| speakers[place].as_ref().and_then(|who| who.person.get());
        let (speaker, listener) = (face(!first_spoke as usize), face(first_spoke as usize));
        let is_open = || now.borrow().as_deref().is_some_and(|now| core::ptr::eq(now, self));

        let phrase = self.phrase(id);
        phrase.rules.act(&About { first: speaker, second: listener, dialog: &self.id, phrase: id, next: c"" });
        if !is_open() {
            return; // the window has closed meanwhile
        }

        let next = phrase.next.borrow().clone();
        let mut offered = Vec::new();
        for phrase in next.iter().filter_map(Weak::upgrade) {
            let may_follow = phrase.rules.allow(&About { first: listener, second: speaker, dialog: &self.id, phrase: id, next: &phrase.id });
            if may_follow {
                offered.push(phrase);
            }
        }
        if next.is_empty() {
            self.is_over.set(true);
        } else if offered.is_empty() {
            fatal(c"No available phrase to say, dialog", &self.id);
        }
        // The rudest last, and otherwise as they came
        offered.sort_by_key(|phrase| core::cmp::Reverse(phrase.goodwill));
        *self.phrases.borrow_mut() = offered;

        if let Some(listener) = &speakers[first_spoke as usize] {
            listener.hear(self, now);
        }
    }
}

/// `AnswerPhrase`: which phrase somebody says who is no player, by how much goodwill each one needs, the friendliest first. There is at
/// least one.
///
/// Any of them, if they all need the same or if nobody is liked enough for the rudest one. Otherwise one of the friendliest that the
/// attitude allows.
fn choose(goodwill: &[i32], attitude: i32, random: impl Fn(usize) -> usize) -> usize {
    let (Some(first), Some(last)) = (goodwill.first(), goodwill.last()) else { return 0 };
    let any = |count: usize| random(count);
    if first == last || attitude < *last {
        return any(goodwill.len());
    }
    let start = goodwill.iter().position(|&needed| attitude >= needed).unwrap_or(0);
    let count = goodwill[start..].iter().take_while(|&&needed| needed == goodwill[start]).count();
    start + any(count)
}

impl Talker {
    /// `ReceivePhrase`: the player looks at what can be said now, and anybody else says something.
    unsafe fn hear(&self, dialogue: &Dialogue, now: &Now) {
        if self.is_player {
            talk_page::changed();
            return;
        }
        if dialogue.is_over() || self.person.get().is_none() {
            return;
        }
        let other = dialogue.speakers().into_iter().flatten().find(|who| !core::ptr::eq(&**who, self));
        let attitude = match (other.as_ref().and_then(|who| owner(who.person.get())), owner(self.person.get())) {
            (Some(other), Some(own)) => other.attitude(&own),
            _ => return,
        };
        let phrases = dialogue.phrases();
        let goodwill: Vec<i32> = phrases.iter().map(|phrase| phrase.goodwill).collect();
        if let Some(phrase) = phrases.get(choose(&goodwill, attitude, random)) {
            let name = owner(self.person.get()).map_or_else(CString::default, |who| who.name());
            talk_page::answer(&dialogue.text(&phrase.id), &name);
            dialogue.say(now, &phrase.id);
        }
    }

    /// One of so many
    pub unsafe fn any(&self, count: usize) -> usize {
        random(count)
    }

    /// Says a phrase of the dialogue of now, which is over if nothing follows.
    pub unsafe fn say(&self, now: &Now, id: &CStr) {
        let dialogue = now.borrow().clone();
        if let Some(dialogue) = dialogue {
            dialogue.say(now, id);
        }
    }

    /// `InitDialog`
    pub unsafe fn begin(self: &Rc<Self>, other: &Rc<Talker>, dialogue: Rc<Dialogue>, now: &Now) {
        dialogue.begin(self, other);
        *now.borrow_mut() = Some(dialogue);
    }

    /// `UpdateAvailableDialogs`: finds what can be begun with the other one.
    pub unsafe fn find_topics(&self, other: &Talker) {
        self.topics.take();
        self.checked.take();
        if self.is_player {
            for id in &owner(other.person.get()).map_or_else(Vec::new, |who| who.dialogs()) {
                self.add_topic(id, other);
            }
        } else {
            let begins = self.begins.borrow().clone();
            if !begins.is_empty() {
                self.add_topic(&begins, other);
            }
            self.add_topic(c"hello_dialog", other);
        }
        self.topics.borrow_mut().sort_by_key(|dialogue| core::cmp::Reverse(dialogue.topic.priority.get()));
    }

    /// `AddAvailableDialog`
    unsafe fn add_topic(&self, id: &CStr, other: &Talker) {
        if self.checked.borrow().iter().any(|known| **known == *id) {
            return;
        }
        self.checked.borrow_mut().push(id.to_owned());
        let dialogue = Dialogue::open(id);
        let about = About { first: self.person.get(), second: other.person.get(), dialog: id, phrase: c"", next: c"" };
        if dialogue.topic.rules.allow(&about) {
            self.topics.borrow_mut().push(dialogue);
        }
    }
}

/// `CPhraseDialog::AddPhrase` for scripts: null if there is one with this id
pub unsafe fn add_phrase(dialogue: &Dialogue, text: Name, id: Name, after: Name, goodwill: i32) -> *const Phrase {
    // The topic keeps it.
    dialogue.topic.add(said(text), said(id), said(after), goodwill).map_or(null(), |phrase| Rc::as_ptr(&phrase))
}

// ---- for C++, declared in src/xrGame/xr_rs_conversations.h ----

/// What somebody has who talks. Others may hold the [`Talker`] for longer.
pub(crate) struct Talks(Rc<Talker>);

impl Talks {
    pub(crate) fn new(person: Object, is_player: bool) -> Talks {
        Talks(Rc::new(Talker {
            person: Cell::new(Some(person)),
            is_player,
            topics: RefCell::default(),
            checked: RefCell::default(),
            begins: RefCell::default(),
            usual: RefCell::default(),
        }))
    }
}
impl core::ops::Deref for Talks {
    type Target = Rc<Talker>;
    fn deref(&self) -> &Rc<Talker> {
        &self.0
    }
}
impl Drop for Talks {
    fn drop(&mut self) {
        self.0.person.set(None);
        self.0.topics.take();
    }
}

/// `CPhraseDialogManager` of somebody, for those who talk
pub(crate) unsafe fn talks_of<'a>(who: Object) -> Option<&'a Talks> {
    if let Some(player) = crate::player::Player::of(who) {
        return Some(player.talks());
    }
    if let Some(stalker) = who.whole::<crate::stalkers::face::Stalker>() {
        return Some(&(*stalker).talks);
    }
    who.whole::<crate::creatures::trader::Trader>().map(|trader| &(*trader).talks)
}

impl Talker {
    /// The player begins with nothing.
    pub(crate) fn has_no_beginning(&self) -> bool {
        !self.is_player && self.begins.borrow().is_empty()
    }
    pub(crate) fn begins_as_usual_with(&self, dialog: &CStr) {
        self.begins.replace(dialog.to_owned());
        self.usual.replace(dialog.to_owned());
    }
    /// The dialog that they begin when the player speaks to them, or an empty text
    pub(crate) fn with_first_dialog<R>(&self, work: impl FnOnce(&[u8]) -> R) -> R {
        work(self.begins.borrow().to_bytes())
    }
}

/// Good until it is set again
#[no_mangle]
pub unsafe extern "C" fn xr_rs_speaker_begins(t: &Talker) -> Name {
    t.begins.borrow().as_ptr()
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_speaker_set_begins(t: &Talker, id: Name) {
    *t.begins.borrow_mut() = said(id).to_owned();
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_speaker_set_usual(t: &Talker, id: Name) {
    *t.usual.borrow_mut() = said(id).to_owned();
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_speaker_as_usual(t: &Talker) {
    *t.begins.borrow_mut() = t.usual.borrow().clone();
}
/// The game ends.
#[no_mangle]
pub extern "C" fn xr_rs_conversations_end() {
    TOPICS.0.take();
    *files() = Files::default();
}

//! What the options show: each control of a setting knows the console command of the setting, and belongs to a group. Scripts load,
//! save and undo a whole group (`COptionsManager`). Some settings are saved as soon as the control changes, others need a restart.

#![allow(clippy::missing_safety_doc)]

use super::own::Held;
use super::page::said;
use super::shared::{Rc, RefCell, Weak};
use crate::text_and_console::console_ffi as console;
use crate::text_and_console::settings::say;
use crate::text_and_console::values::Value;
use core::ffi::{c_char, CStr};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::ffi::CString;

type Name = *const c_char;

/// What the setting is now. None: there is none, or it is only a command.
fn value(name: &CStr) -> Option<Value> {
    Value::shown(console::command(name.to_bytes())?)
}

/// `XrRsSettingWorks`: when a new value counts
#[repr(u32)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Works {
    #[default]
    AtOnce,
    WithNewPicture,
    WithNewSound,
    WithNewGame,
    /// It is saved as soon as the control changes, not only with the group.
    Live,
}

/// What each control of a setting has
#[derive(Default)]
pub struct Link(RefCell<(CString, Works)>);

/// All of these ask the console about the setting that [`Link::connect`] has named.
impl Link {
    fn works(&self) -> Works {
        self.0.borrow().1
    }
    fn name(&self) -> CString {
        self.0.borrow().0.clone()
    }
    pub fn text(&self) -> CString {
        let text = console::command(self.name().to_bytes()).map(console::status);
        CString::new(text.unwrap_or_default()).expect("texts have no zero inside")
    }
    /// Now, the least and the most
    pub unsafe fn whole(&self) -> [i32; 3] {
        let value = value(&self.name());
        let whole = value.and_then(|value| value.int());
        whole.unwrap_or([value.and_then(|value| value.switch()).unwrap_or(false).into(), 0, 1])
    }
    /// The same for floats
    pub unsafe fn float(&self) -> [f32; 3] {
        let name = self.name();
        value(&name).and_then(|value| value.float()).unwrap_or_else(|| {
            const WHY: &[u8] = b"] Failed to get float value, try getting string and casting to float instead (get_console():get_string)";
            say([b"! [", name.to_bytes(), WHY].concat());
            [0.0; 3]
        })
    }
    pub unsafe fn is_on(&self) -> bool {
        let Some(value) = value(&self.name()) else { return false };
        value.switch().unwrap_or_else(|| value.int().is_some_and(|[now, ..]| now != 0))
    }
    /// The names that the setting can have, with their numbers
    pub unsafe fn tokens(&self) -> Vec<(CString, i32)> {
        let name = self.name();
        let words = value(&name).and_then(|value| value.words());
        words.unwrap_or_else(|| panic!("the setting {name:?} is not one of names"))
    }
    /// Gives the setting a value.
    pub unsafe fn write(&self, value: &[u8]) {
        execute(&[self.name().as_bytes(), b" ", value]);
    }
}

pub unsafe fn execute(command: &[&[u8]]) {
    console::execute(command.concat());
}

/// A control that shows a setting. Between the console, the control and what the control keeps for an undo
pub trait Setting {
    fn link(&self) -> &Link;
    /// It knows its setting now.
    unsafe fn named(&self, _: &CStr) {}
    /// Shows what the console says.
    unsafe fn load(&self);
    /// Keeps what it shows for an undo.
    unsafe fn keep(&self);
    /// Tells the console what it shows.
    unsafe fn write(&self);
    /// Shows what it has kept.
    unsafe fn put_back(&self);
    unsafe fn is_changed(&self) -> bool;
    /// Somebody in its group tells something.
    unsafe fn hear(&self, _: &CStr) {}
}

/// `SaveOptValue`
unsafe fn save(control: &dyn Setting) {
    if control.is_changed() {
        needs(control.link().works());
    }
    control.write();
}
/// `UndoOptValue`
unsafe fn undo(control: &dyn Setting) {
    control.put_back();
    changed(control);
}
/// `OnChangedOptValue`: a control calls it when it shows something else.
pub unsafe fn changed(control: &dyn Setting) {
    if control.link().works() == Works::Live {
        save(control);
    }
}

// ---- groups ----

struct Groups(RefCell<Vec<(CString, Vec<Weak<dyn Setting>>)>>);
// SAFETY: the cell lets one thread in at a time, and controls are made for more than one, see `shared.rs`.
unsafe impl Send for Groups {}
unsafe impl Sync for Groups {}
static GROUPS: Groups = Groups(RefCell::new(Vec::new()));
/// What has to start again, by [`Works`]. Of what works at once nobody asks it.
static NEEDED: AtomicU32 = AtomicU32::new(0);

fn needs(what: Works) {
    NEEDED.fetch_or(1 << what as u32, Relaxed);
}

fn join(group: &CStr, new: Weak<dyn Setting>) {
    let mut groups = GROUPS.0.borrow_mut();
    match groups.iter_mut().find(|(name, _)| name.as_c_str() == group) {
        Some((_, members)) => {
            members.retain(|control| control.strong_count() > 0);
            members.push(new);
        }
        None => groups.push((group.to_owned(), vec![new])),
    }
}
/// Those of a group in their order. One may bring others or make them go meanwhile.
unsafe fn each(group: &CStr, mut f: impl FnMut(&dyn Setting)) {
    let member = |i: usize| {
        let groups = GROUPS.0.borrow();
        let (_, members) = groups.iter().find(|(name, _)| name.as_c_str() == group).unwrap_or_else(|| panic!("invalid group name {group:?}"));
        members.get(i).cloned()
    };
    for i in 0.. {
        let Some(member) = member(i) else { break };
        if let Some(control) = member.upgrade() {
            f(&*control);
        }
    }
}
/// Everybody in the group hears it.
pub unsafe fn tell_group(group: &CStr, message: &CStr) {
    each(group, |control| control.hear(message));
}

/// `XrRsSettingsDeed`: what scripts do with a group
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Deed {
    Load,
    Keep,
    /// Only those that have changed
    Save,
    /// The same
    Undo,
}

impl Deed {
    unsafe fn on(self, control: &dyn Setting) {
        match self {
            Deed::Load => control.load(),
            Deed::Keep => control.keep(),
            Deed::Save if control.is_changed() => save(control),
            Deed::Undo if control.is_changed() => undo(control),
            _ => {}
        }
    }
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_settings_do(deed: Deed, group: Name) {
    each(said(group), |control| deed.on(control));
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_settings_tell(group: Name, message: Name) {
    tell_group(said(group), said(message));
}
/// `NeedVidRestart` and `NeedSystemRestart`
#[no_mangle]
pub extern "C" fn xr_rs_settings_is_needed(what: Works) -> bool {
    NEEDED.load(Relaxed) & 1 << what as u32 != 0
}
/// Starts again what has to, but for the game, which the player does.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_settings_start_again() {
    for (what, command) in [(Works::WithNewPicture, c"vid_restart"), (Works::WithNewSound, c"snd_restart")] {
        if xr_rs_settings_is_needed(what) {
            execute(&[command.to_bytes()]);
        }
    }
    NEEDED.fetch_and(1 << Works::WithNewGame as u32, Relaxed);
}
/// `AssignProps`
pub(super) unsafe fn connect(control: Rc<dyn Setting>, entry: &CStr, group: &CStr) {
    join(group, Rc::downgrade(&control));
    control.link().0.borrow_mut().0 = entry.to_owned();
    control.named(entry);
}
/// For the rigs: as if the game had just started
#[no_mangle]
pub extern "C" fn xr_rs_settings_forget() {
    GROUPS.0.borrow_mut().clear();
    NEEDED.store(0, Relaxed);
}
/// Connects a control with a setting.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_setting_connect(held: *const Held, entry: Name, group: Name) {
    connect(Held::setting(held), said(entry), said(group));
}
/// The control shows what the console says.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_setting_load(held: *const Held) {
    Held::setting(held).load();
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_setting_works(held: *const Held, when: Works) {
    Held::setting(held).link().0.borrow_mut().1 = when;
}

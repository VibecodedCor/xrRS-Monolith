//! Captions over the game that the game or a script asks for by name, such as "game saved", and the task that is shown while its key
//! is held. From `CUIGameCustom` and `CUIGameSP`. One thread after the other: the game changes captions while the picture is drawn.

use super::page::{Control, Kind, Layout, Owned};
use super::shared::{RefCell, Turns};
use super::window_tree::Face;
use super::xml::Node;
use core::ffi::CStr;
use core::ptr::null_mut;
use std::ffi::CString;

const FILE: &CStr = c"ui_custom_msgs.xml";
const TASK: &CStr = c"main_task";
const TASK_DETAILS: &CStr = c"secondary_task";
const NO_TASK: &CStr = c"st_no_active_task";

/// `StaticDrawableWrapper`, with what C++ does not see behind it
#[repr(C)]
pub struct Caption {
    window: Face,
    /// When it goes away, in seconds of the game. Below zero: never. Scripts change it.
    end: f32,
    name: CString,
    control: Owned,
}

impl Caption {
    pub fn window(&self) -> Face {
        self.window
    }
    pub fn end(&self) -> f32 {
        self.end
    }
    pub fn end_at(&mut self, end: f32) {
        self.end = end;
    }
    fn is_over(&self, now: f32) -> bool {
        !(self.end < 0.0 || now < self.end)
    }
}

/// `XrRsCaptions`
#[derive(Default)]
pub struct Captions {
    /// Their places stay the same, because the game and scripts keep them for a while.
    all: RefCell<Vec<Box<Caption>>>,
    /// How each looks. Not there while the game has no windows
    layout: RefCell<Option<Layout>>,
    turns: Turns,
}

impl Captions {
    /// The windows of the game are made or go away. Captions that are there stay.
    pub unsafe fn load(&self, is_there: bool) {
        let layout = is_there.then(|| Layout::open(FILE));
        drop(self.layout.replace(layout));
    }

    /// Null: there is none
    pub fn find(&self, name: &CStr) -> *mut Caption {
        let _turn = self.turns.take();
        self.all.borrow_mut().iter_mut().find(|c| c.name.as_c_str() == name).map_or(null_mut(), |c| &raw mut **c)
    }

    /// `is_only`: if there is one of that name already, that one
    pub unsafe fn add(&self, name: &CStr, is_only: bool, now: f32) -> *mut Caption {
        let _turn = self.turns.take();
        let old = if is_only { self.find(name) } else { null_mut() };
        if !old.is_null() {
            return old;
        }
        let layout = self.layout.borrow();
        let layout = layout.as_ref().expect("captions need the windows of the game");
        let control = Owned::from(layout, name, Kind::Static);
        let lasts = layout.element(name).float(c"ttl", -1.0);
        let end = if lasts > 0.0 { now + lasts } else { -1.0 };
        let mut new = Box::new(Caption { window: control.0.face(), end, name: name.to_owned(), control });
        let place = &raw mut *new;
        self.all.borrow_mut().push(new);
        place
    }

    /// The first of that name
    pub fn remove(&self, name: &CStr) {
        let _turn = self.turns.take();
        let mut all = self.all.borrow_mut();
        let gone = all.iter().position(|c| c.name.as_c_str() == name).map(|place| all.remove(place));
        drop(all);
        drop(gone);
    }

    unsafe fn for_shown(&self, now: Option<f32>, act: unsafe fn(Control)) {
        let mut place = 0;
        while let Some(control) = {
            let all = self.all.borrow();
            all.get(place).map(|c| (!now.is_some_and(|now| c.is_over(now))).then_some(c.control.0))
        } {
            place += 1;
            if let Some(control) = control.filter(|c| c.is_shown()) {
                act(control);
            }
        }
    }

    /// `forgets_all`: a level begins
    pub unsafe fn update(&self, now: f32, forgets_all: bool) {
        let _turn = self.turns.take();
        self.for_shown(Some(now), |c| c.update());
        let gone: Vec<_> = {
            let mut all = self.all.borrow_mut();
            let (gone, stays) = all.drain(..).partition(|c| forgets_all || c.is_over(now));
            *all = stays;
            gone
        };
        drop(gone);
    }

    pub unsafe fn draw(&self) {
        let _turn = self.turns.take();
        self.for_shown(None, |c| c.draw());
    }

    /// `title`: none without a task
    pub unsafe fn show_task(&self, title: Option<&CStr>, details: Option<&CStr>, now: f32) {
        let _turn = self.turns.take();
        let write = |name, text| (*self.add(name, true, now)).control.0.named_text(text);
        write(TASK, title.unwrap_or(NO_TASK));
        if let Some(details) = details {
            write(TASK_DETAILS, details);
        }
    }

    pub fn hide_task(&self) {
        let _turn = self.turns.take();
        self.remove(TASK);
        self.remove(TASK_DETAILS);
    }
}

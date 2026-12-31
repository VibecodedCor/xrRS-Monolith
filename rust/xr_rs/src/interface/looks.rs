//! Pictures of a control for each [`Look`], of which one is seen: `CUIInteractiveBackground` in C++. They are windows in the control.

use super::own::{window, Base, Own};
use super::page::{Control, Kind, Look};
use super::shared::{Rc, RefCell};
use crate::math::Vec2;
use core::ffi::CStr;

#[derive(Default)]
struct State {
    all: [Option<Control>; 4],
    now: Option<Control>,
}

/// Of a control that is not here, but is given each time
pub struct Looks {
    /// `Static`, `Line` or `Frame`
    kind: Kind,
    state: RefCell<State>,
}

impl Looks {
    pub fn new(kind: Kind) -> Looks {
        Looks { kind, state: RefCell::default() }
    }
    pub fn of(&self, look: Look) -> Option<Control> {
        self.state.borrow().all[look as usize]
    }
    fn all(&self) -> impl Iterator<Item = Control> {
        let all = self.state.borrow().all;
        all.into_iter().flatten()
    }
    /// Gives a look its picture, and shows it. `stands`: of a line
    pub unsafe fn picture(&self, me: Control, look: Look, name: &CStr, stands: bool) {
        let size = me.size();
        let known = self.of(look);
        let one = known.unwrap_or_else(|| Control::new(self.kind, me));
        self.state.borrow_mut().all[look as usize] = Some(one);
        match self.kind {
            Kind::Static => one.picture(name),
            Kind::Line => {
                one.frame_lies(!stands);
                one.frame_picture(name);
            }
            _ => one.frame_picture(name),
        }
        one.place(Vec2::ZERO);
        one.resize(size);
        self.show(look);
    }
    /// One without a picture looks as an enabled one.
    pub fn show(&self, look: Look) {
        let mut state = self.state.borrow_mut();
        state.now = state.all[look as usize].or(state.all[Look::Enabled as usize]);
    }
    pub fn now(&self) -> Option<Control> {
        self.state.borrow().now
    }
    pub unsafe fn draw(&self) {
        if let Some(now) = self.now() {
            now.draw();
        }
    }
    pub unsafe fn stretch(&self, is_height: bool, length: f32) {
        self.all().for_each(|one| if is_height { one.set_height(length) } else { one.set_width(length) });
    }
    pub unsafe fn move_pictures(&self, by: Vec2) {
        self.all().for_each(|one| one.picture_offset(by));
    }
    pub unsafe fn stretch_pictures(&self) {
        self.all().for_each(|one| one.stretch_picture(true));
    }
    /// The pictures at the ends of lines keep their shape.
    pub unsafe fn keep_ends(&self) {
        self.all().for_each(|one| one.frame_keeps_ends());
    }
}

/// A window that is only such pictures. Its own size stays when it gets another width or height, only theirs change.
pub struct LooksWindow(pub Control, pub Rc<Looks>);

struct Shown(Rc<Looks>);

impl Own for Shown {
    unsafe fn draw(&self, _: Base) {
        self.0.draw();
    }
}

impl LooksWindow {
    pub unsafe fn new(kind: Kind) -> LooksWindow {
        let looks = Rc::new(Looks::new(kind));
        LooksWindow(window(Kind::Window, Rc::new(Shown(looks.clone()))).to_owner(), looks)
    }
    pub unsafe fn picture(&self, look: Look, name: &CStr, stands: bool) {
        self.1.picture(self.0, look, name, stands);
    }
}

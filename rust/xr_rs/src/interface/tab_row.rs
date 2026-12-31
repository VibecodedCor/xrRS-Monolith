//! `CUITabControl`: a row of tabs of which one is chosen. Scripts know it, and can add tabs to those of the layout file. The rules for
//! places are in [`super::tabs`], the tabs themselves in [`super::tab_button`].

#![allow(clippy::missing_safety_doc)]

use super::own::{button, key, mouse, Base, Held, Own};
use super::page::{said, small_font, Control, Kind};
use super::settings::{Link, Setting};
use super::shared::{Rc, RefCell};
use super::tab_button::{ask, TabButton, CHANGED};
use super::tabs::{self, Row, Tab};
use super::window_tree::Face;
use crate::math::{Rect, Vec2};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use std::ffi::CString;

/// `WINDOW_FOCUS_RECEIVED` and `WINDOW_FOCUS_LOST`
const CURSOR_CAME: i32 = 15;
const CURSOR_LEFT: i32 = 16;

/// The name of a tab. A null pointer is another one than an empty text.
type Id = Option<CString>;

unsafe fn id<'a>(name: *const c_char) -> Option<&'a CStr> {
    (!name.is_null()).then(|| CStr::from_ptr(name))
}

/// How a tab is drawn in a row that scrolls
#[derive(Clone, Copy, PartialEq, Debug)]
enum Drawn {
    Not,
    Whole,
    /// By a slanted end of the row
    Cut,
}

/// What is seen of a row that scrolls, on the screen
struct RowLook {
    tabs: Rect,
    texts: Rect,
    /// How wide the slanted ends are, or 0
    slant: f32,
    /// Those of the left end, bottom and top, and of the right end
    ends: [Vec2; 4],
}

/// One that scrolls the row, left and right
#[derive(Clone)]
struct Arrow {
    tab: Rc<TabButton>,
    /// Where the layout file has put it. 0: where the row ends
    pin: Vec2,
}

struct State {
    row: Row,
    chosen: Id,
    /// Whose tab was told so
    told: Id,
    /// Before the options were changed
    before: Id,
    /// Tabs listen to clicks and keys.
    listens: bool,
    icon_at: Vec2,
    /// Below 0: as high as a tab
    icon_room: Vec2,
    icon_anchor: Vec2,
}

pub struct TabRow {
    link: Link,
    me: RefCell<Option<Control>>,
    tabs: RefCell<Vec<Rc<TabButton>>>,
    arrows: RefCell<[Option<Arrow>; 2]>,
    state: RefCell<State>,
}

/// The tabs in the list exist.
impl TabRow {
    fn new() -> TabRow {
        let state = State {
            row: Row::default(),
            chosen: None,
            told: None,
            before: None,
            listens: true,
            icon_at: Vec2::ZERO,
            icon_room: Vec2::ZERO,
            icon_anchor: Vec2::new(0.5, 0.5),
        };
        TabRow { link: Link::default(), me: RefCell::default(), tabs: RefCell::default(), arrows: RefCell::default(), state: RefCell::new(state) }
    }
    fn me(&self) -> Control {
        self.me.borrow().expect("it is built at once")
    }
    fn all(&self) -> Vec<Rc<TabButton>> {
        self.tabs.borrow().clone()
    }
    unsafe fn numbers(&self) -> Vec<Tab> {
        self.tabs.borrow().iter().map(|t| t.numbers()).collect()
    }
    fn row(&self) -> Row {
        self.state.borrow().row
    }
    /// Without those that are only there to be told things
    unsafe fn seen(&self) -> Vec<(usize, Rc<TabButton>)> {
        self.all().into_iter().enumerate().filter(|(_, t)| !t.numbers().is_parked()).collect()
    }
    fn find(&self, id: Option<&CStr>) -> Option<usize> {
        self.tabs.borrow().iter().position(|t| t.id().as_deref() == id)
    }
    fn tab(&self, id: Option<&CStr>) -> Option<Rc<TabButton>> {
        let at = self.find(id)?;
        Some(self.tabs.borrow()[at].clone())
    }

    // ---- which tabs there are ----

    unsafe fn insert(&self, at: usize, tab: Rc<TabButton>) {
        let c = tab.me();
        c.belongs_to_parent();
        c.show(true); // This enables it too.
        tab.button().stay_down(true);
        self.me().attach(c);
        assert!(tab.id().is_some_and(|id| !id.is_empty()), "a tab has no name");
        self.tabs.borrow_mut().insert(at, tab.clone());
        if tab.is_added() {
            return;
        }
        let mut numbers = self.numbers();
        if let Some(origin) = tabs::overlaps(&mut numbers) {
            self.state.borrow_mut().row.origin = origin;
        }
        for (tab, numbers) in self.tabs.borrow().iter().zip(&numbers) {
            tab.set_overlap(numbers.overlap);
        }
    }
    unsafe fn clear(&self) {
        let me = self.me();
        for tab in self.tabs.take() {
            me.detach(tab.me());
        }
        let row = &mut self.state.borrow_mut().row;
        (row.all, row.origin) = (0.0, 0.0);
    }
    /// For scripts: behind the tab `behind`, or behind all that are seen. It looks as the first one.
    unsafe fn add(&self, name: &CStr, text: &CStr, behind: Option<&CStr>) -> bool {
        let seen = self.seen();
        let Some((_, first)) = seen.first() else {
            ask().say(&[b"! [CUITabControl] AddTab(", name.to_bytes(), b"): control has no tabs to derive geometry from"]);
            return false;
        };
        let behind = behind.filter(|id| !id.is_empty());
        let found = behind.and_then(|id| seen.iter().find(|(_, t)| t.id().as_deref() == Some(id)));
        if let (Some(id), None) = (behind, found) {
            ask().say(&[b"! [CUITabControl] AddTab(", name.to_bytes(), b"): anchor tab [", id.to_bytes(), b"] not found, appending"]);
        }
        let (at, before) = found.or(seen.last()).expect("there is a first one");
        let numbers = before.numbers();
        let place = Vec2::new(before.me().pos().x + (numbers.width - numbers.overlap), before.me().pos().y);
        let new = first.another(place, first.me().size());
        new.set_overlap(numbers.overlap);
        let c = new.me();
        c.text(text);
        if c.text_font_now().is_null() {
            c.text_font(small_font());
        }
        new.set_added(name);
        self.insert(at + 1, new);
        true
    }
    unsafe fn remove_added(&self) {
        let added = || {
            let mut tabs = self.tabs.borrow_mut();
            let at = tabs.iter().position(|t| t.is_added())?;
            Some(tabs.remove(at))
        };
        while let Some(tab) = added() {
            self.me().detach(tab.me());
        }
    }
    /// Returns if there is such a picture.
    unsafe fn set_icon(&self, id: Option<&CStr>, picture: &CStr) -> bool {
        let Some(tab) = self.tab(id) else {
            ask().say(&[b"! [CUITabControl] SetTabIcon: tab [", id.unwrap_or_default().to_bytes(), b"] not found"]);
            return false;
        };
        if !tab.set_icon(picture) {
            return false;
        }
        let (at, mut room, anchor) = {
            let state = self.state.borrow();
            (state.icon_at, state.icon_room, state.icon_anchor)
        };
        let height = tab.me().size().y;
        for side in [&mut room.x, &mut room.y] {
            if *side <= 0.0 {
                *side = height;
            }
        }
        tab.fit_icon(room, at, anchor);
        true
    }

    // ---- the chosen one ----

    unsafe fn tell_of_change(&self) {
        let (now, old) = {
            let state = self.state.borrow();
            (state.chosen.clone(), state.told.clone())
        };
        let (old, now) = (self.tab(old.as_deref()), self.tab(now.as_deref()));
        let face = now.as_ref().map(|tab| tab.me());
        for tab in [old, now].into_iter().flatten() {
            tab.me().tell_from(face, CHANGED, null_mut());
        }
        if self.state.borrow().listens {
            self.me().tell_target(CHANGED, null_mut());
        }
        let mut state = self.state.borrow_mut();
        state.told = state.chosen.clone();
    }
    unsafe fn choose(&self, id: Id) {
        if self.state.borrow().chosen == id {
            return;
        }
        self.state.borrow_mut().chosen = id;
        self.tell_of_change();
        let now = self.state.borrow().chosen.clone();
        self.scroll_to(now.as_deref());
    }
    unsafe fn choose_none(&self) {
        self.all().iter().for_each(|tab| tab.button().set_press(super::button::Press::Not));
        let mut state = self.state.borrow_mut();
        (state.chosen, state.told) = (Some(CString::default()), Some(CString::default()));
    }

    // ---- scrolling ----

    fn can_scroll(&self) -> bool {
        let row = self.row();
        tabs::can_scroll(row.all, row.room)
    }
    /// After tabs came or went
    unsafe fn measure(&self) {
        let [all, room, squeeze] = tabs::measure(&self.numbers());
        {
            let row = &mut self.state.borrow_mut().row;
            (row.all, row.room) = (all, room);
        }
        let first = self.seen().into_iter().next().map(|(_, tab)| tab);
        if self.can_scroll() {
            if let Some(first) = &first {
                self.make_arrows(first);
            }
        }
        let width = |arrow: &Option<Arrow>| arrow.as_ref().filter(|a| a.pin.x == 0.0).map_or(0.0, |a| a.tab.me().size().x);
        let widths = {
            let arrows = self.arrows.borrow();
            [width(&arrows[0]), width(&arrows[1])]
        };
        let mut row = self.row();
        tabs::view(&self.numbers(), &mut row, widths);
        self.state.borrow_mut().row = row;

        let top = first.map_or(0.0, |tab| tab.me().pos().y);
        for (arrow, x) in self.arrows().into_iter().zip([row.origin, row.right]) {
            let Some(Arrow { tab, pin }) = arrow else { continue };
            tab.me().place(Vec2::new(if pin.x != 0.0 { pin.x } else { x }, if pin.y != 0.0 { pin.y } else { top }));
        }
        self.show_arrows(self.can_scroll());
        self.lay_out(0.0, squeeze);
    }
    unsafe fn lay_out(&self, scroll: f32, squeeze: f32) {
        let mut numbers = self.numbers();
        tabs::place(&mut numbers, &self.row(), scroll, squeeze);
        for (tab, to) in self.all().iter().zip(&numbers).filter(|(_, to)| !to.is_parked()) {
            let face = tab.me().face();
            face.set_pos(Vec2::new(to.x, face.pos().y));
            face.set_shown(to.is_visible != 0);
        }
    }
    unsafe fn scroll_by(&self, by: f32) {
        if let Some(scroll) = tabs::scroll_by(&self.numbers(), &self.row(), by) {
            self.lay_out(scroll, 1.0);
        }
    }
    /// Until that tab is seen as a whole
    unsafe fn scroll_to(&self, id: Option<&CStr>) {
        let scroll = self.find(id).and_then(|i| tabs::scroll_to(&self.numbers(), &self.row(), i));
        if let Some(scroll) = scroll {
            self.lay_out(scroll, 1.0);
        }
    }

    // ---- arrows ----

    fn arrows(&self) -> [Option<Arrow>; 2] {
        self.arrows.borrow().clone()
    }
    unsafe fn show_arrows(&self, shown: bool) {
        for arrow in self.arrows().into_iter().flatten() {
            arrow.tab.me().show(shown);
        }
    }
    unsafe fn take_arrow(&self, side: usize, tab: Rc<TabButton>) {
        let (me, c) = (self.me(), tab.me());
        c.belongs_to_parent();
        c.set_name([c"tab_scroll_left", c"tab_scroll_right"][side]);
        c.show(false);
        let pin = c.pos();
        me.attach(c);
        self.arrows.borrow_mut()[side] = Some(Arrow { tab, pin });
    }
    /// Those that the layout file does not have, from the art of a tab
    unsafe fn make_arrows(&self, like: &Rc<TabButton>) {
        let size = like.me().size();
        let (width, has_art) = tabs::arrow(like.has_art(), like.cap(), size.x);
        for side in 0..2 {
            if self.arrows.borrow()[side].is_some() {
                continue;
            }
            let arrow = TabButton::make(Kind::Arrow);
            arrow.button().init(Vec2::ZERO, Vec2::new(width, size.y));
            let c = arrow.me();
            c.text([c"<", c">"][side]);
            let font = like.me().text_font_now();
            if !font.is_null() {
                c.text_font(font);
            }
            self.take_arrow(side, arrow.clone());
            arrow.become_arrow(like, has_art);
        }
    }

    // ---- what is seen and clicked on ----

    /// There has to be a tab.
    unsafe fn look(&self) -> Option<RowLook> {
        let on_screen = self.me().face().on_screen();
        let (_, first) = self.seen().into_iter().next()?;
        let (tab, row) = (first.numbers(), self.row());
        let [from, to, text_from, text_to] = tabs::drawn(&tab, &row, on_screen.x1);
        let slant = tab.slant();
        let top = on_screen.y1 + first.me().pos().y;
        let bottom = top + first.me().size().y;
        let end = |x: f32| [Vec2::new(on_screen.x1 + x, bottom), Vec2::new(on_screen.x1 + x + slant, top)];
        let ([a, b], [c, d]) = (end(row.left), end(row.right));
        let part = |x1, x2| Rect { x1, x2, ..on_screen };
        Some(RowLook { tabs: part(from, to), texts: part(text_from, text_to), slant, ends: [a, b, c, d] })
    }
    unsafe fn drawn(&self, tab: &TabButton, slant: f32) -> Drawn {
        let numbers = tab.numbers();
        if !tab.me().is_shown() || numbers.is_parked() {
            Drawn::Not
        } else if tabs::is_cut(&numbers, &self.row(), slant) {
            Drawn::Cut
        } else {
            Drawn::Whole
        }
    }
    /// Where the tabs take clicks: inside their slanted sides, and inside the row
    unsafe fn set_hit_areas(&self) {
        let at = self.me().face().on_screen().lt();
        let on_screen = |p: Vec2| Vec2::new(p.x + at.x, p.y + at.y);
        let (scrolls, row) = (self.can_scroll(), self.row());
        for (_, tab) in self.seen() {
            let (face, slant) = (tab.me().face(), tab.numbers().slant());
            if !scrolls && slant <= 0.0 {
                face.set_hit_area(&[]);
                continue;
            }
            let mut outline = tabs::outline(face.pos(), face.size(), slant);
            if scrolls {
                tabs::into_row(&mut outline, row.left, row.right);
            }
            face.set_hit_area(&outline.map(on_screen));
        }
        for arrow in self.arrows().into_iter().flatten() {
            let face = arrow.tab.me().face();
            if face.is_shown() {
                let slant = arrow.tab.numbers().slant();
                face.set_hit_area(&tabs::outline(face.pos(), face.size(), slant).map(on_screen));
            }
        }
    }
}

impl Setting for TabRow {
    fn link(&self) -> &Link {
        &self.link
    }
    /// Without a tab of that name it is the first one.
    unsafe fn load(&self) {
        let name = self.link.text();
        let has_it = self.find(Some(&name)).is_some();
        self.choose(if has_it { Some(name) } else { self.all()[0].id() });
    }
    unsafe fn keep(&self) {
        let mut state = self.state.borrow_mut();
        state.before = state.chosen.clone();
    }
    unsafe fn write(&self) {
        let now = self.state.borrow().chosen.clone();
        self.link.write(now.unwrap_or_default().as_bytes());
    }
    unsafe fn put_back(&self) {
        let before = self.state.borrow().before.clone();
        self.choose(before);
    }
    unsafe fn is_changed(&self) -> bool {
        let state = self.state.borrow();
        state.chosen != state.before
    }
}

impl Own for TabRow {
    fn setting(self: Rc<Self>) -> Option<Rc<dyn Setting>> {
        Some(self)
    }
    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        if what == button::CLICKED {
            let side = self.arrows.borrow().iter().position(|a| a.as_ref().is_some_and(|a| a.tab.me().face() == from));
            if let Some(side) = side {
                let step = tabs::step(&self.numbers());
                return self.scroll_by(if side == 0 { -step } else { step });
            }
        }
        if !self.state.borrow().listens {
            return;
        }
        if !matches!(what, CHANGED | CURSOR_CAME | CURSOR_LEFT) {
            return base.hear(from, what, data);
        }
        let tab = self.all().into_iter().find(|t| t.me().face() == from);
        let Some(tab) = tab else { return };
        if what != CHANGED {
            return self.me().tell_target(what, from.as_ptr());
        }
        let is_new = {
            let mut state = self.state.borrow_mut();
            state.chosen = tab.id();
            state.chosen != state.told
        };
        if is_new {
            self.tell_of_change();
        }
    }
    unsafe fn key(&self, _: Base, key: i32, action: i32) -> bool {
        if action != key::PRESSED || !self.state.borrow().listens {
            return false;
        }
        let tab = self.all().into_iter().find(|t| t.button().has_key(key));
        let Some(tab) = tab else { return false };
        self.choose(tab.id());
        true
    }
    unsafe fn enable(&self, base: Base, on: bool) {
        self.all().iter().for_each(|tab| tab.me().enable(on));
        base.enable(on);
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        if matches!(action, mouse::WHEEL_UP | mouse::WHEEL_DOWN) && self.can_scroll() {
            let step = tabs::wheel_step(&self.numbers());
            self.scroll_by(if action == mouse::WHEEL_UP { -step } else { step });
            return true;
        }
        base.mouse(at, action)
    }
    unsafe fn update(&self, base: Base) {
        self.set_hit_areas();
        base.update();
    }
    unsafe fn draw(&self, base: Base) {
        let look = if self.can_scroll() { self.look() } else { None };
        let Some(look) = look else { return base.draw() };
        super::page::clipped(&look.tabs, || {
            for tab in self.all() {
                match self.drawn(&tab, look.slant) {
                    Drawn::Not => {}
                    Drawn::Whole => (ask().draw_picture)(tab.me().face(), null()),
                    Drawn::Cut => (ask().draw_picture)(tab.me().face(), &look.ends),
                }
            }
        });
        super::page::clipped(&look.texts, || {
            for tab in self.all().iter().filter(|t| t.me().is_shown()) {
                (ask().draw_text)(tab.me().face());
            }
        });
        for arrow in self.arrows().into_iter().flatten() {
            if arrow.tab.me().is_shown() {
                arrow.tab.me().draw();
            }
        }
    }
}

unsafe fn own(held: *const Held) -> Rc<TabRow> {
    Held::own(held)
}
unsafe fn face(tab: Option<Rc<TabButton>>) -> Face {
    tab.map_or(Face::NONE, |tab| tab.me().face())
}

#[no_mangle]
pub extern "C" fn xr_rs_tabs_new() -> *mut Held {
    Held::new(Kind::Window, Rc::new(TabRow::new()))
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_tabs_build(held: *const Held, w: Face) {
    *own(held).me.borrow_mut() = Some(Control::of(Kind::Window, w));
}
/// `CUITabButton`, which has a name already. It comes behind the others.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_tabs_take(held: *const Held, tab: Face) {
    let own = own(held);
    let end = own.tabs.borrow().len();
    own.insert(end, TabButton::of(tab));
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_tabs_clear(held: *const Held) {
    let own = own(held);
    own.clear();
    own.show_arrows(false);
}
/// `behind`: may be null
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_tabs_add(held: *const Held, name: *const c_char, text: *const c_char, behind: *const c_char) -> bool {
    own(held).add(said(name), said(text), id(behind))
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_tabs_remove_added(held: *const Held) {
    own(held).remove_added();
}
/// `side`: 0 left, 1 right. The arrow is a `CUIScrollArrowButton`.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_tabs_take_arrow(held: *const Held, side: u32, arrow: Face) {
    own(held).take_arrow(side as usize, TabButton::of(arrow));
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_tabs_icons(held: *const Held, at: &Vec2, room: &Vec2, anchor: &Vec2) {
    let own = own(held);
    let mut state = own.state.borrow_mut();
    (state.icon_at, state.icon_room, state.icon_anchor) = (*at, *room, *anchor);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_tabs_set_icon(held: *const Held, tab: *const c_char, picture: *const c_char) -> bool {
    own(held).set_icon(id(tab), said(picture))
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_tabs_measure(held: *const Held) {
    own(held).measure();
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_tabs_scroll_to(held: *const Held, tab: *const c_char) {
    own(held).scroll_to(id(tab));
}
/// The name of the chosen tab, or null. It stays until another one is chosen.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_tabs_chosen(held: *const Held) -> *const c_char {
    let own = own(held);
    let name = own.state.borrow().chosen.as_ref().map_or(null(), |id| id.as_ptr());
    name
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_tabs_choose(held: *const Held, tab: *const c_char) {
    own(held).choose(id(tab).map(CStr::to_owned));
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_tabs_choose_none(held: *const Held) {
    own(held).choose_none();
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_tabs_count(held: *const Held) -> u32 {
    own(held).tabs.borrow().len() as u32
}
/// `CUITabButton`, or null
#[no_mangle]
pub unsafe extern "C" fn xr_rs_tabs_at(held: *const Held, i: u32) -> Face {
    face(own(held).all().get(i as usize).cloned())
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_tabs_find(held: *const Held, tab: *const c_char) -> Face {
    face(own(held).tab(id(tab)))
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_tabs_listen(held: *const Held, on: bool) {
    own(held).state.borrow_mut().listens = on;
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_tabs_listens(held: *const Held) -> bool {
    own(held).state.borrow().listens
}

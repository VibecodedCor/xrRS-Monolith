//! Scroll bars, and lists that scroll: `CUIScrollBar`, `CUIFixedScrollBar` and `CUIScrollView`. What the numbers mean is in
//! [`super::list`], and lists of texts are in [`super::list_box`].

#![allow(clippy::missing_safety_doc)]

use super::list::*;
use super::list_box::Rows;
use super::own::{self, button, mouse, Base, Held, Own, LEFT_BUTTON, SCROLLED, SCROLLED_SIDEWAYS};
use super::page::{self, clipped, clock, cursor, cursor_moved, is_button_held, joined, Control, Kind, Layout, Owned};
use super::shared::{Rc, RefCell, Weak};
use super::window_tree::{mouse_holder, Face};
use super::xml::{self, Node};
use crate::math::scalar::i_floor;
use crate::math::{IVec2, Rect, Vec2};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::ffi::CString;

/// `SCROLLBOX_MOVE`: the knob was moved
const KNOB_MOVED: i32 = 30;
/// `CHILD_CHANGED_SIZE`
const CHILD_CHANGED: i32 = 34;

// ---- scroll bars ----

/// The windows of a scroll bar
#[derive(Clone, Copy)]
struct Parts {
    me: Control,
    /// Back and forward
    dec: Control,
    inc: Control,
    knob: Control,
    /// Behind the knob
    back: Control,
}

#[derive(Clone, Copy)]
struct BarState {
    low: i32,
    high: i32,
    page: i32,
    step: i32,
    pos: i32,
    /// Between the buttons, in whole pixels
    work: i32,
    /// The way it scrolls since the button is down: 1 back, 2 forward, else 0
    held: i32,
    hold_delay: f32,
    lies: bool,
    /// Between the buttons and the knob, lying and standing. Only of a fixed one
    offset: IVec2,
}

impl BarState {
    /// Along the bar, and across it
    fn turn(&self, v: Vec2) -> (f32, f32) {
        if self.lies {
            (v.x, v.y)
        } else {
            (v.y, v.x)
        }
    }
    fn vec(&self, along: f32, across: f32) -> Vec2 {
        if self.lies {
            Vec2::new(along, across)
        } else {
            Vec2::new(across, along)
        }
    }
    /// Without the sizes of its parts
    fn numbers(&self) -> Bar {
        let gap = (if self.lies { self.offset.x } else { self.offset.y }) as f32;
        Bar { low: self.low, high: self.high, page: self.page, step: self.step, pos: self.pos, work: self.work, gap, ..Default::default() }
    }
    unsafe fn bar(&self, parts: &Parts) -> Bar {
        let (along, across) = self.turn(parts.me.size());
        let (dec, inc) = (self.turn(parts.dec.size()).0, self.turn(parts.inc.size()).0);
        Bar { along, across, dec, inc, ..self.numbers() }
    }
    fn set_pos(&mut self, pos: i32) {
        self.pos = self.numbers().clamp(pos);
    }
}

/// A scroll bar. The knob of a fixed one is a button that always has the same size.
pub struct ScrollBar {
    is_fixed: bool,
    parts: RefCell<Option<Parts>>,
    state: RefCell<BarState>,
}

/// When a button that is held down scrolled for the last time, for both kinds of bars
static LAST_HOLD: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

/// For a rig that begins anew
#[no_mangle]
pub extern "C" fn xr_rs_bar_forget_hold() {
    LAST_HOLD.iter().for_each(|last| last.store(0, Relaxed));
}

/// `CUIScrollBox`: the knob of a bar, which follows the mouse
struct Knob(Weak<ScrollBar>);

impl Own for Knob {
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        let me = base.control();
        let capture = |on| {
            if let Some(parent) = me.parent() {
                parent.capture(me, on);
            }
        };
        let is_near = is_near(at, me.size());
        let was_mine = mouse_holder() == me.face();
        match action {
            mouse::LEFT_DOWN | mouse::DOUBLE_CLICK => capture(true),
            mouse::LEFT_UP => capture(false),
            _ => {
                if was_mine && action == mouse::MOVE && is_near {
                    if let Some(bar) = self.0.upgrade() {
                        bar.drag_knob();
                    }
                }
                if !is_near {
                    capture(false);
                }
            }
        }
        true
    }
}

impl ScrollBar {
    pub fn new(is_fixed: bool) -> Rc<ScrollBar> {
        let none = IVec2::new(0, 0);
        let state = BarState { low: 1, high: 1, page: 1, step: 1, pos: 0, work: 0, held: 0, hold_delay: 50.0, lies: false, offset: none };
        Rc::new(ScrollBar { is_fixed, parts: RefCell::new(None), state: RefCell::new(state) })
    }
    /// A bar without a class of its own in C++
    pub unsafe fn window(is_fixed: bool) -> (Owned, Rc<ScrollBar>) {
        let own = ScrollBar::new(is_fixed);
        let window = own::window(Kind::Window, own.clone());
        own.build(window.0);
        (window, own)
    }
    /// Its windows, in `me`, which is its own. The knob of a fixed one is above what is behind it, that of others below.
    pub unsafe fn build(self: &Rc<Self>, me: Control) {
        let [dec, inc] = [(); 2].map(|_| Control::new(Kind::Button, me));
        let (knob, back);
        if self.is_fixed {
            back = Control::new(Kind::Line, me);
            knob = Control::new(Kind::Button, me);
        } else {
            let own = own::window(Kind::Line, Rc::new(Knob(Rc::downgrade(self))));
            me.attach(own.0);
            knob = own.to_parent();
            back = Control::new(Kind::Line, me);
        }
        *self.parts.borrow_mut() = Some(Parts { me, dec, inc, knob, back });
    }
    fn parts(&self) -> Parts {
        self.parts.borrow().expect("a scroll bar is built at once")
    }
    fn state(&self) -> BarState {
        *self.state.borrow()
    }

    /// Reads how it looks. A fixed one has its length from the layout file.
    pub unsafe fn init(&self, at: Vec2, length: f32, lies: bool, profile: &CStr) {
        let Parts { me, dec, inc, knob, back } = self.parts();
        let layout = Layout::open(c"scroll_bar.xml");
        let path = |name: &CStr| joined(&[profile.to_bytes(), b":", name.to_bytes()], 256);
        let look = layout.element(profile);
        let names = if lies { [c"left_arrow", c"right_arrow", c"box", c"back"] } else { [c"up_arrow", c"down_arrow", c"box_v", c"back_v"] };
        let [dec_name, inc_name, knob_name, back_name] = names.map(path);
        me.place(at);
        let (size, thickness);
        if self.is_fixed {
            let of = |lying, standing| look.float(if lies { lying } else { standing }, 17.0);
            size = Vec2::new(of(c"width", c"width_v"), of(c"height", c"height_v"));
            thickness = if lies { size.y } else { size.x };
        } else {
            thickness = look.float(if lies { c"height" } else { c"height_v" }, 0.0);
            assert!(thickness > 0.0, "a scroll bar in scroll_bar.xml has no height");
            back.frame_lies(lies);
            size = if lies { Vec2::new(length, thickness) } else { Vec2::new(thickness, length) };
        }
        me.resize(size);
        {
            let mut state = self.state.borrow_mut();
            state.lies = lies;
            state.hold_delay = look.float(c"hold_delay", 50.0);
            if self.is_fixed {
                state.offset = IVec2::new(look.int(c"scroll_box_offset_x", 0), look.int(c"scroll_box_offset_y", 0));
            }
            let along = state.turn(size).0;
            state.work = i_floor(along - 2.0 * thickness).max(0);
        }
        dec.read(&layout, &dec_name);
        if !self.is_fixed {
            dec.place(Vec2::ZERO);
        }
        inc.read(&layout, &inc_name);
        if self.is_fixed {
            knob.read(&layout, &knob_name);
            back.read(&layout, &back_name);
        } else {
            inc.place(if lies { Vec2::new(length - inc.size().x, 0.0) } else { Vec2::new(0.0, length - inc.size().y) });
            knob.frame_lies(lies);
            knob.read(&layout, &knob_name);
            back.frame_picture(layout.words(&joined(&[back_name.to_bytes(), b":texture"], 256)).unwrap_or(c""));
        }
        self.refresh();
    }

    pub unsafe fn set_range(&self, low: i32, high: i32) {
        {
            let mut state = self.state.borrow_mut();
            (state.low, state.high) = (low, high);
        }
        self.refresh();
    }
    pub unsafe fn set_page(&self, page: i32) {
        self.state.borrow_mut().page = page.max(0);
        self.refresh();
    }
    pub unsafe fn set_step(&self, step: i32) {
        self.state.borrow_mut().step = step;
        self.refresh();
    }
    pub unsafe fn set_pos(&self, pos: i32) {
        self.state.borrow_mut().set_pos(pos);
        self.refresh();
    }
    pub fn step(&self) -> i32 {
        self.state().step
    }
    /// The first and the last position
    pub fn range(&self) -> (i32, i32) {
        let state = self.state();
        (state.low, state.high)
    }
    pub fn pos(&self) -> i32 {
        let state = self.state();
        state.low.max(state.pos)
    }
    /// One step, or with `far` four
    pub unsafe fn scroll(&self, forward: bool, far: bool) {
        {
            let mut state = self.state.borrow_mut();
            let Some(to) = state.numbers().scroll(forward, far) else { return };
            state.set_pos(to);
        }
        self.refresh();
        self.tell();
    }
    unsafe fn tell(&self) {
        self.parts().me.tell_target(if self.state().lies { SCROLLED_SIDEWAYS } else { SCROLLED }, null_mut());
    }

    /// Everything is where the numbers say.
    unsafe fn refresh(&self) {
        let parts = self.parts();
        if parts.me.is_shown() {
            self.place_knob(&parts);
        }
        let color = if self.state().numbers().is_relevant() { u32::MAX } else { 0x00ff_ffff };
        if self.is_fixed {
            parts.knob.tint(color);
        } else {
            parts.knob.frame_tint(color);
        }
        self.keep_knob(&parts);
    }
    /// The size and the place of the knob between the buttons, and of the second button
    unsafe fn place_knob(&self, parts: &Parts) {
        let state = self.state();
        let bar = state.bar(parts);
        let to = bar.place_box();
        self.state.borrow_mut().high = to.high;
        if !to.relevant {
            return;
        }
        let stretch = |along: bool, length| if along == state.lies { parts.knob.set_width(length) } else { parts.knob.set_height(length) };
        stretch(true, to.length);
        if !self.is_fixed {
            stretch(false, bar.across);
        }
        let across = state.turn(parts.knob.face().rect().lt()).1;
        parts.knob.face().set_pos(state.vec(to.at as f32, across));
        parts.inc.face().set_pos(state.vec(bar.along - bar.inc, 0.0));
    }
    /// Keeps the knob between the buttons.
    unsafe fn keep_knob(&self, parts: &Parts) {
        let state = self.state();
        let rect = parts.knob.face().rect();
        let (start, across) = state.turn(rect.lt());
        let end = state.turn(rect.rb()).0;
        let length = state.turn(parts.knob.size()).0;
        let inc_at = state.turn(parts.inc.pos()).0;
        if let Some(to) = state.bar(parts).keep_box(start, end, length, inc_at) {
            if to != start {
                parts.knob.face().set_pos(state.vec(to, across));
            }
        }
    }
    /// The knob goes with the mouse.
    unsafe fn drag_knob(&self) {
        let knob = self.parts().knob;
        let (at, by) = (knob.pos(), cursor_moved());
        knob.place(if self.state().lies { Vec2::new(at.x + by.x, at.y) } else { Vec2::new(at.x, at.y + by.y) });
        knob.tell_target(KNOB_MOVED, null_mut());
    }
    unsafe fn knob_moved(&self) {
        let parts = self.parts();
        self.keep_knob(&parts);
        {
            let mut state = self.state.borrow_mut();
            let (at, length) = (state.turn(parts.knob.pos()).0, state.turn(parts.knob.size()).0);
            state.pos = state.numbers().pos_from_view(at, length, state.turn(parts.me.size()).1);
        }
        if self.is_fixed {
            self.refresh();
        }
        self.tell();
    }

    /// The left button went down, or is still held.
    unsafe fn pressed(&self) -> bool {
        let (parts, state) = (self.parts(), self.state());
        let [dec, inc, knob] = [parts.dec, parts.inc, parts.knob].map(|c| c.face().on_screen());
        let (forward, far) = match press(state.lies, &dec, &inc, &knob, cursor(), state.held) {
            Press::Nothing => return false,
            Press::Button { forward } => (forward, false),
            Press::Beside { forward } => (forward, true),
        };
        self.scroll(forward, far && !self.is_fixed);
        if !far || !self.is_fixed {
            self.state.borrow_mut().held = 1 + forward as i32;
        }
        true
    }
    /// A mouse on a fixed one. Its knob is a button, so the bar itself follows the mouse.
    unsafe fn mouse_on_fixed(&self, action: i32) -> bool {
        let Parts { me, knob, .. } = self.parts();
        match action {
            mouse::LEFT_UP => {
                me.capture(me, false);
                self.state.borrow_mut().held = 0;
            }
            mouse::LEFT_DOWN => me.capture(me, true),
            mouse::MOVE => {
                let is_mine = mouse_holder() == me.face();
                if !knob.face().on_screen().contains(cursor()) {
                    me.capture(me, false);
                } else if is_mine {
                    self.drag_knob();
                }
            }
            _ => return false,
        }
        true
    }
}

impl Own for ScrollBar {
    unsafe fn draw(&self, base: Base) {
        if !self.is_fixed {
            let (parts, state) = (self.parts(), self.state());
            let bar = state.bar(&parts);
            // The buttons are taken off in this order, because each difference is rounded.
            let length = if state.lies { bar.along - bar.dec - bar.inc } else { bar.along - bar.inc - bar.dec };
            parts.back.face().set_size(state.vec(length, bar.across));
            parts.back.face().set_pos(state.vec(bar.dec, 0.0));
        }
        base.draw();
    }
    unsafe fn stretch(&self, base: Base, is_height: bool, length: f32) {
        if self.is_fixed {
            return;
        }
        base.stretch(is_height, if length <= 0.0 { 1.0 } else { length });
        let state = self.state();
        if state.lies != is_height {
            let bar = state.bar(&self.parts());
            self.state.borrow_mut().work = work_area(bar.along, bar.dec, bar.inc);
        }
        self.refresh();
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        match action {
            mouse::WHEEL_DOWN | mouse::WHEEL_UP => {
                self.scroll(action == mouse::WHEEL_DOWN, true);
                return true;
            }
            _ if self.is_fixed => {
                if self.mouse_on_fixed(action) {
                    return true;
                }
            }
            mouse::LEFT_UP => self.state.borrow_mut().held = 0,
            _ => {}
        }
        base.mouse(at, action)
    }
    unsafe fn press(&self, base: Base, button: i32) -> bool {
        (button == LEFT_BUTTON && self.pressed()) || base.press(button)
    }
    unsafe fn held_key(&self, base: Base, key: i32) -> bool {
        let last = &LAST_HOLD[self.is_fixed as usize];
        let now = clock().real;
        if key == LEFT_BUTTON && repeats(last.load(Relaxed), self.state().hold_delay, now) && self.pressed() {
            last.store(now, Relaxed);
            return true;
        }
        base.held_key(key)
    }
    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        let parts = self.parts();
        if from == parts.dec.face() || from == parts.inc.face() {
            if matches!(what, button::CLICKED | button::DOWN) {
                self.scroll(from == parts.inc.face(), false);
            }
        } else if from == parts.knob.face() && what == KNOB_MOVED {
            self.knob_moved();
        }
        base.hear(from, what, data);
    }
    unsafe fn reset(&self, base: Base) {
        base.control().reset_children();
    }
}

// For the few classes in C++ that have a bar: `CUIScrollBar` in `UIScrollBar.h`

#[no_mangle]
pub extern "C" fn xr_rs_bar_new(is_fixed: bool) -> *mut Held {
    Held::new(Kind::Window, ScrollBar::new(is_fixed))
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bar_build(bar: *const Held, w: Face) {
    Held::own::<ScrollBar>(bar).build(Control::of(Kind::Window, w));
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bar_init(bar: *const Held, at: &Vec2, length: f32, lies: bool, profile: *const c_char) {
    Held::own::<ScrollBar>(bar).init(*at, length, lies, CStr::from_ptr(profile));
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bar_set_range(bar: *const Held, low: i32, high: i32) {
    Held::own::<ScrollBar>(bar).set_range(low, high);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bar_set_page(bar: *const Held, page: i32) {
    Held::own::<ScrollBar>(bar).set_page(page);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bar_set_step(bar: *const Held, step: i32) {
    Held::own::<ScrollBar>(bar).set_step(step);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bar_set_pos(bar: *const Held, pos: i32) {
    Held::own::<ScrollBar>(bar).set_pos(pos);
}
/// The first and the last position, the one of now, and how far a step goes
#[no_mangle]
pub unsafe extern "C" fn xr_rs_bar_numbers(bar: *const Held, to: &mut [i32; 4]) {
    let bar = Held::own::<ScrollBar>(bar);
    let (low, high) = bar.range();
    *to = [low, high, bar.pos(), bar.step()];
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bar_scroll(bar: *const Held, forward: bool) {
    Held::own::<ScrollBar>(bar).scroll(forward, false);
}

// ---- lists ----

const NOTHING_SEEN: IVec2 = IVec2::new(-1, -1);

/// The scroll bar of a list
#[derive(Clone)]
struct Beside {
    window: Control,
    bar: Rc<ScrollBar>,
}

#[derive(Default)]
struct ListParts {
    /// What is in the list is in this window, which moves when the list scrolls.
    pad: Option<Control>,
    beside: Option<Beside>,
}

struct ListState {
    /// The name of the look of its scroll bar
    profile: Option<CString>,
    right: f32,
    left: f32,
    up: f32,
    down: f32,
    between: f32,
    upside_down: bool,
    /// Everything has to get its place anew.
    changed: bool,
    /// The scroll bar is always there.
    has_bar: bool,
    /// The last item stays at the bottom.
    from_below: bool,
    can_choose: bool,
    is_dragged: bool,
    /// The first and the last item that is seen. -1: nobody has looked yet.
    seen: IVec2,
}

/// `CUIScrollView`, and with `rows` `CUIListBox`
pub struct List {
    has_fixed_bar: bool,
    parts: RefCell<ListParts>,
    state: RefCell<ListState>,
    pub(super) rows: Option<RefCell<Rows>>,
}

/// `XrRsListKind`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub enum ListKind {
    Plain,
    /// With a scroll bar whose knob always has the same size
    FixedBar,
    /// A `CUIListBox`
    Rows,
}

/// `me` is the window of the list.
impl List {
    pub fn new(kind: ListKind) -> Rc<List> {
        let is_box = kind == ListKind::Rows;
        let state = ListState {
            profile: None,
            right: 0.0,
            left: 0.0,
            up: 0.0,
            down: 0.0,
            between: 0.0,
            upside_down: false,
            changed: false,
            has_bar: !is_box,
            from_below: false,
            can_choose: is_box,
            is_dragged: false,
            seen: NOTHING_SEEN,
        };
        Rc::new(List {
            has_fixed_bar: kind == ListKind::FixedBar,
            parts: RefCell::default(),
            state: RefCell::new(state),
            rows: is_box.then(RefCell::default),
        })
    }
    /// What it has before it is initialized
    unsafe fn build(&self, me: Control) {
        if self.has_fixed_bar {
            self.make_bar(me);
        }
        if self.rows.is_some() {
            self.init(me);
        }
    }
    unsafe fn make_bar(&self, me: Control) -> Beside {
        let (window, bar) = ScrollBar::window(self.has_fixed_bar);
        let beside = Beside { window: window.to_parent(), bar };
        me.attach(beside.window);
        self.parts.borrow_mut().beside = Some(beside.clone());
        beside
    }

    /// The window with what is in the list
    pub fn pad(&self) -> Option<Control> {
        self.parts.borrow().pad
    }
    fn made_pad(&self) -> Control {
        self.pad().expect("something is put into a list that is not initialized")
    }
    fn beside(&self) -> Option<Beside> {
        self.parts.borrow().beside.clone()
    }
    /// All that is in it
    pub unsafe fn items<'a>(&self) -> &'a [Face] {
        self.pad().map_or(&[], |pad| pad.face().children())
    }
    unsafe fn view(&self, me: Control) -> View {
        let bar = self.beside().map_or(Vec2::ZERO, |b| b.window.size());
        let s = self.state.borrow();
        View { size: me.size(), left: s.left, right: s.right, up: s.up, down: s.down, interval: s.between, bar, fixed_bar: s.has_bar }
    }
    unsafe fn pad_height(&self) -> f32 {
        self.pad().map_or(0.0, |pad| pad.size().y)
    }

    pub unsafe fn init(&self, me: Control) {
        let pad = self.pad().unwrap_or_else(|| {
            let pad = Control::new(Kind::Window, me);
            self.parts.borrow_mut().pad = Some(pad);
            pad
        });
        pad.place(Vec2::ZERO);
        let Beside { window, bar } = self.beside().unwrap_or_else(|| self.make_bar(me));
        let size = me.size();
        let profile = self.state.borrow().profile.clone();
        bar.init(Vec2::new(size.x, 0.0), size.y, false, profile.as_deref().unwrap_or(if self.has_fixed_bar { c"pda" } else { c"default" }));
        window.place(Vec2::new(window.pos().x - window.size().x, window.pos().y));
        window.set_name(c"scroll_v");
        let steps = self.view(me).steps();
        bar.set_step(steps.x);
        bar.set_page(steps.y);
    }
    /// How a layout file has it. `profile`: of the scroll bar
    unsafe fn set(&self, me: Control, look: &xml::ScrollView, profile: &CStr) {
        {
            let mut state = self.state.borrow_mut();
            [state.right, state.left, state.up, state.down] = look.indents;
            state.between = look.between;
            state.changed = true;
            state.from_below = look.inverse != 0;
            state.profile = Some(profile.to_owned());
        }
        self.init(me);
        let mut state = self.state.borrow_mut();
        state.upside_down = look.flip != 0;
        state.has_bar = look.always_show_scroll != 0;
        state.can_choose = look.can_select != 0;
    }

    pub fn changed(&self) {
        self.state.borrow_mut().changed = true;
    }
    pub unsafe fn add(&self, item: Control, belongs_to_it: bool) {
        if belongs_to_it {
            item.belongs_to_parent();
        }
        self.made_pad().attach(item);
        self.changed();
    }
    pub unsafe fn remove(&self, item: Control) {
        self.made_pad().detach(item);
        self.changed();
    }
    pub unsafe fn clear(&self, me: Control) {
        self.made_pad().detach_all();
        self.changed();
        self.to_end(me, false);
    }

    /// Everything gets its place, if something has changed.
    pub unsafe fn place_all(&self, me: Control) {
        if !self.state.borrow().changed {
            return;
        }
        let Some(pad) = self.pad() else { return };
        let _lock = pad.lock();
        let view = self.view(me);
        let (upside_down, from_below) = {
            let state = self.state.borrow();
            (state.upside_down, state.from_below)
        };
        let items = pad.face().children();
        let item = |i: usize| items[if upside_down { items.len() - 1 - i } else { i }];
        let all = view.lay_out((0..items.len()).map(|i| item(i).size()), |i, at| item(i).set_pos(at));
        pad.face().set_size(all);
        if from_below {
            pad.face().set_pos(Vec2::new(pad.pos().x, me.size().y - all.y));
        }
        {
            let mut state = self.state.borrow_mut();
            state.changed = false;
            state.seen = NOTHING_SEEN;
        }
        self.place_bar(me);
    }
    /// The scroll bar shows how much there is and where the list is.
    unsafe fn place_bar(&self, me: Control) {
        let (Some(pad), Some(beside)) = (self.pad(), self.beside()) else { return };
        beside.window.set_height(me.size().y);
        let scroll = self.view(me).scroll(pad.pos().y, pad.size().y);
        beside.bar.set_range(0, scroll.x);
        beside.bar.set_pos(scroll.y);
    }
    /// The list goes where its scroll bar is.
    unsafe fn follow_bar(&self) {
        let (Some(pad), Some(beside)) = (self.pad(), self.beside()) else { return };
        pad.place(Vec2::new(pad.pos().x, -beside.bar.pos() as f32));
        self.state.borrow_mut().seen = NOTHING_SEEN;
    }
    pub fn bar_range(&self) -> (i32, i32) {
        self.beside().map_or((0, 0), |b| b.bar.range())
    }
    pub fn scroll_pos(&self) -> i32 {
        self.beside().map_or(0, |b| b.bar.pos())
    }
    pub unsafe fn scroll_to(&self, me: Control, pos: i32) {
        self.place_all(me);
        let Some(beside) = self.beside() else { return };
        let (low, high) = beside.bar.range();
        beside.bar.set_pos(if pos < low { low } else { pos.min(high) });
        self.follow_bar();
    }
    /// To the first item or the last one
    pub unsafe fn to_end(&self, me: Control, is_last: bool) {
        self.place_all(me);
        let Some(beside) = self.beside() else { return };
        let (low, high) = beside.bar.range();
        beside.bar.set_pos(if is_last { high } else { low });
        self.follow_bar();
    }
    /// A step of the scroll bar, or the least that it can move
    pub unsafe fn step(&self, forward: bool, least: bool) {
        let Some(Beside { bar, .. }) = self.beside() else { return };
        let step = bar.step();
        if least {
            bar.set_step(1);
        }
        bar.scroll(forward, false);
        if least {
            bar.set_step(step);
        }
    }
    pub unsafe fn bar_window(&self) -> Option<Control> {
        self.beside().map(|b| b.window)
    }
    /// The bar goes to the end of a list that is this high.
    pub unsafe fn set_bar_range(&self, high: i32) {
        if let Some(beside) = self.beside() {
            beside.bar.set_range(0, high);
        }
    }

    pub unsafe fn inner_size(&self, me: Control) -> Vec2 {
        self.place_all(me);
        self.made_pad().size()
    }
    pub unsafe fn item_width(&self, me: Control) -> f32 {
        self.view(me).item_width(self.pad_height())
    }
    /// Everything in it gets the width that it should have.
    pub unsafe fn stretch_all(&self, me: Control) {
        let width = self.item_width(me);
        let pad = self.made_pad();
        let _lock = pad.lock();
        for i in 0.. {
            let Some(&item) = pad.face().children().get(i) else { break };
            Control::of(Kind::Window, item).set_width(width);
        }
    }
    /// Empty space to the sides, and above and below
    pub fn indents(&self) -> Vec2 {
        let state = self.state.borrow();
        Vec2::new(state.right + state.left, state.up + state.down)
    }

    pub unsafe fn choose(&self, chosen: Face) {
        let Some(pad) = self.pad().filter(|_| self.state.borrow().can_choose) else { return };
        let _lock = pad.lock();
        for i in 0.. {
            let Some(&item) = pad.face().children().get(i) else { break };
            page::choose(item, item == chosen);
        }
    }
    pub unsafe fn chosen(&self) -> Option<Face> {
        let pad = self.pad().filter(|_| self.state.borrow().can_choose)?;
        let _lock = pad.lock();
        pad.face().children().iter().copied().find(|&item| page::is_chosen(item))
    }

    /// The mouse on a list that can be dragged
    unsafe fn mouse_on_pad(&self, me: Control, action: i32) -> bool {
        let (Some(pad), Some(beside)) = (self.pad(), self.beside()) else { return false };
        let before = beside.bar.pos();
        let mut is_done = false;
        match action {
            mouse::WHEEL_UP | mouse::WHEEL_DOWN => {
                beside.bar.scroll(action == mouse::WHEEL_DOWN, true);
                is_done = true;
            }
            mouse::LEFT_DOWN => self.state.borrow_mut().is_dragged = true,
            mouse::LEFT_UP => self.state.borrow_mut().is_dragged = false,
            mouse::MOVE if !is_button_held() => self.state.borrow_mut().is_dragged = false,
            mouse::MOVE if self.state.borrow().is_dragged => {
                let at = pad.pos();
                pad.face().set_pos(Vec2::new(at.x, self.view(me).drag(at.y, cursor_moved().y, pad.size().y)));
                self.place_bar(me);
                is_done = true;
            }
            _ => {}
        }
        if beside.bar.pos() != before {
            self.state.borrow_mut().seen = NOTHING_SEEN;
        }
        is_done
    }
}

impl Own for List {
    unsafe fn update(&self, base: Base) {
        self.place_all(base.control());
        base.update();
    }
    unsafe fn draw(&self, base: Base) {
        let me = base.control();
        self.place_all(me);
        let visible = self.view(me).visible(&me.face().on_screen());
        let Some(pad) = self.pad() else { return };
        clipped(&visible, || {
            let _lock = pad.lock();
            let items = || pad.face().children();
            let mut on = self.state.borrow().seen;
            if on.x == -1 {
                on = seen(&visible, |i| items().get(i).map(|item| item.on_screen()));
                self.state.borrow_mut().seen = on;
            }
            if on.x == -1 {
                return;
            }
            for i in on.x..=on.y {
                let Some(&item) = items().get(i as usize) else { break };
                if item.is_shown() {
                    Control::of(Kind::Window, item).draw();
                }
            }
        });
        if self.view(me).shows_bar(self.pad_height()) {
            if let Some(beside) = self.beside() {
                beside.window.draw();
            }
        }
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        if base.mouse(at, action) {
            return true;
        }
        if self.rows.is_none() {
            return self.mouse_on_pad(base.control(), action);
        }
        let is_wheel = matches!(action, mouse::WHEEL_UP | mouse::WHEEL_DOWN);
        if is_wheel {
            self.step(action == mouse::WHEEL_DOWN, false);
        }
        is_wheel
    }
    /// The windows in it do not hear what others tell.
    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        let is_item = self.pad().is_some_and(|pad| {
            let _lock = pad.lock();
            pad.face().is_child(from)
        });
        if is_item && self.rows.is_some() {
            self.row_tells(base.control(), from, what, data);
        }
        if what == SCROLLED && self.beside().is_some_and(|b| b.window.face() == from) {
            self.follow_bar();
        }
        if is_item && what == CHILD_CHANGED {
            self.changed();
        }
    }
}

// For `CUIScrollView`, which scripts know

unsafe fn list(held: *const Held, w: Face) -> (Rc<List>, Control) {
    (Held::own(held), Control::of(Kind::Window, w))
}

#[no_mangle]
pub extern "C" fn xr_rs_list_new(kind: ListKind) -> *mut Held {
    Held::new(Kind::Window, List::new(kind))
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_list_build(held: *const Held, w: Face) {
    let (list, me) = list(held, w);
    list.build(me);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_list_init(held: *const Held, w: Face) {
    let (list, me) = list(held, w);
    list.init(me);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_list_set(held: *const Held, w: Face, look: &xml::ScrollView, profile: *const c_char) {
    let (list, me) = list(held, w);
    list.set(me, look, page::said(profile));
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_list_set_has_bar(held: *const Held, on: bool) {
    Held::own::<List>(held).state.borrow_mut().has_bar = on;
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_list_add(held: *const Held, item: Face, belongs_to_it: bool) {
    Held::own::<List>(held).add(Control::of(Kind::Window, item), belongs_to_it);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_list_remove(held: *const Held, item: Face) {
    Held::own::<List>(held).remove(Control::of(Kind::Window, item));
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_list_clear(held: *const Held, w: Face) {
    let (list, me) = list(held, w);
    list.clear(me);
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_list_changed(held: *const Held) {
    Held::own::<List>(held).changed();
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_list_scroll_to(held: *const Held, w: Face, pos: i32) {
    let (list, me) = list(held, w);
    list.scroll_to(me, pos);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_list_to_end(held: *const Held, w: Face, is_last: bool) {
    let (list, me) = list(held, w);
    list.to_end(me, is_last);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_list_step(held: *const Held, forward: bool, least: bool) {
    Held::own::<List>(held).step(forward, least);
}
/// The first and the last position of its scroll bar, and the one of now
#[no_mangle]
pub unsafe extern "C" fn xr_rs_list_scrolled(held: *const Held, to: &mut [i32; 3]) {
    let list = Held::own::<List>(held);
    let (low, high) = list.bar_range();
    *to = [low, high, list.scroll_pos()];
}
/// The window with all that is in it, or none
#[no_mangle]
pub unsafe extern "C" fn xr_rs_list_inside(held: *const Held) -> Face {
    Held::own::<List>(held).pad().map_or(Face::NONE, Control::face)
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_list_inner_size(held: *const Held, w: Face, to: &mut Vec2) {
    let (list, me) = list(held, w);
    *to = list.inner_size(me);
}
/// Where what is in it is seen, on the screen
#[no_mangle]
pub unsafe extern "C" fn xr_rs_list_visible(held: *const Held, w: Face, to: &mut Rect) {
    let (list, me) = list(held, w);
    *to = list.view(me).visible(&w.on_screen());
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_list_item_width(held: *const Held, w: Face) -> f32 {
    let (list, me) = list(held, w);
    list.item_width(me)
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_list_choose(held: *const Held, item: Face) {
    Held::own::<List>(held).choose(item);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_list_chosen(held: *const Held) -> Face {
    Held::own::<List>(held).chosen().unwrap_or(Face::NONE)
}

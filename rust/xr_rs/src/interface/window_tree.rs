//! Who owns the tree of windows: Rust. Each window of the engine has a [`Node`] with its place, its
//! flags, its parent and children. The node lies inside the C++ object, which stays for scripts, for
//! the classes of the game and for what a window does. Rust goes through the tree and calls those
//! objects through [`Calls`].
//!
//! A window may do anything while it is called: attach, detach, hide or delete others. So nothing here
//! holds a reference into a node over a call, and each walk asks the list again after every child.
//!
//! A failing script does not jump out through these functions: luabind calls every method of a script
//! with `lua_pcall`, and what fails there ends the game. The calls are `C-unwind` all the same, and
//! nothing waits here to be dropped while one runs.

#![allow(clippy::missing_safety_doc)]

use super::window::*;
use crate::math::{Rect, Vec2, EPS_L};
use core::ffi::c_void;
use core::mem::ManuallyDrop;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};

/// `waCenter`
const CENTERED: u32 = 16;

// EUIMessages
const BUTTON_1_DOWN: i32 = 0;
const BUTTON_2_DOWN: i32 = 1;
const BUTTON_3_DOWN: i32 = 2;
const MOUSE_MOVE: i32 = 6;
const WHEEL_UP: i32 = 7;
const WHEEL_DOWN: i32 = 8;
const DOUBLE_CLICK: i32 = 9;
const MOUSE_LOST: i32 = 13;
const KEYBOARD_LOST: i32 = 14;
const FOCUS_RECEIVED: i32 = 15;
const FOCUS_LOST: i32 = 16;

/// A list that C++ reads directly (`XrRsWndArray`). Only Rust makes it longer or shorter.
#[repr(C)]
pub struct Array<T> {
    data: *mut T,
    count: u32,
    room: u32,
}

impl<T: Copy + PartialEq> Default for Array<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy + PartialEq> Array<T> {
    pub(super) fn new() -> Self {
        let v = ManuallyDrop::new(Vec::<T>::new());
        Array { data: v.as_ptr().cast_mut(), count: 0, room: 0 }
    }
    pub(super) fn change<R>(&mut self, f: impl FnOnce(&mut Vec<T>) -> R) -> R {
        // SAFETY: these three come from a Vec, and go back to one before anyone sees them again.
        let mut v = ManuallyDrop::new(unsafe { Vec::from_raw_parts(self.data, self.count as usize, self.room as usize) });
        let r = f(&mut v);
        (self.data, self.count, self.room) = (v.as_mut_ptr(), v.len() as u32, v.capacity() as u32);
        r
    }
    pub(super) fn get(&self) -> &[T] {
        // SAFETY: as above; the pointer is never null.
        unsafe { core::slice::from_raw_parts(self.data, self.count as usize) }
    }
    pub(super) fn take(&mut self) -> Vec<T> {
        self.change(core::mem::take)
    }
}

/// `XrRsWnd`: what the engine knows about a window. C++ reads and writes the simple fields itself. What
/// every walk asks for comes first, so that it is in one cache line.
#[repr(C)]
pub struct Node {
    /// Scripts keep a reference to it (`GetWndPos`).
    pos: Vec2,
    size: Vec2,
    parent: Face,
    alignment: u32,
    shown: bool,
    enabled: bool,
    under_cursor: bool,
    custom_draw: bool,
    auto_delete: bool,
    hide_lock: bool,
    clip_enabled: bool,
    clip_set: bool,
    wants_moves: bool,
    after_effects: bool,
    /// The child on the way to the window that has the keyboard.
    keyboard: Face,
    /// Who gets this window's messages, if not the parent.
    target: Face,
    children: Array<Face>,
    /// Children that were detached and have to be deleted after the update.
    dying: Array<Face>,
    /// The window that has this one in its `dying`.
    dies_with: Face,
    /// A convex shape on the screen that the cursor has to be in too.
    hit_area: Array<Vec2>,
    /// Where the last mouse action was, inside this window.
    place: Vec2,
    clip: Rect,
    /// The cursor when the mouse was taken or last moved.
    last_cursor: Vec2,
    last_click: u32,
    focus_time: u32,
    /// How many lists of children this window is in.
    in_lists: u32,
}

impl Node {
    pub fn new() -> Self {
        Node {
            pos: Vec2::ZERO,
            size: Vec2::ZERO,
            parent: Face::NONE,
            keyboard: Face::NONE,
            target: Face::NONE,
            children: Array::new(),
            dying: Array::new(),
            dies_with: Face::NONE,
            hit_area: Array::new(),
            place: Vec2::ZERO,
            clip: Rect::default(),
            last_cursor: Vec2::ZERO,
            alignment: 0,
            last_click: 0,
            focus_time: 0,
            in_lists: 0,
            shown: false,
            enabled: false,
            under_cursor: false,
            custom_draw: false,
            auto_delete: false,
            hide_lock: false,
            clip_enabled: false,
            clip_set: false,
            wants_moves: false,
            after_effects: false,
        }
    }
}

impl Default for Node {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        self.children.take();
        self.dying.take();
        self.hit_area.take();
    }
}

/// The C++ object of a window, or none.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Face(usize);

/// Where the node is in a `CUISimpleWindow`: behind the table of its virtual functions. C++ checks it.
const NODE_AT: usize = 8;

/// `XrRsWndCalls`: what Rust asks the C++ objects for. Each one calls a virtual function.
#[repr(C)]
pub struct Calls {
    pub(super) cursor: unsafe extern "C-unwind" fn(to: &mut Vec2),
    pub(super) draw: unsafe extern "C-unwind" fn(w: Face),
    pub(super) update: unsafe extern "C-unwind" fn(w: Face),
    pub(super) mouse: unsafe extern "C-unwind" fn(w: Face, x: f32, y: f32, action: i32) -> i32,
    /// `OnMouseMove`, `OnMouseScroll`, `OnMouseDown`, `OnDbClick`
    pub(super) event: unsafe extern "C-unwind" fn(w: Face, event: Event, what: i32) -> i32,
    pub(super) moved: unsafe extern "C-unwind" fn(w: Face, x: f32, y: f32),
    pub(super) focus: unsafe extern "C-unwind" fn(w: Face, received: i32),
    /// `action` is -1 for `OnKeyboardHold`.
    pub(super) key: unsafe extern "C-unwind" fn(w: Face, key: i32, action: i32) -> i32,
    pub(super) message: unsafe extern "C-unwind" fn(w: Face, from: Face, message: i32, data: *mut c_void),
    pub(super) delete: unsafe extern "C-unwind" fn(w: Face),
}

/// `XrRsWndEvent`
#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    Move,
    Wheel,
    /// `what` is the number of the button, from 0.
    Down,
    DoubleClick,
}

/// What becomes of a mouse action after the window itself has seen it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Then {
    Refused,
    Done,
    Children,
}

/// Windows that have taken the mouse, oldest first. The last one gets all of it.
static TAKEN: Mutex<Vec<Face>> = Mutex::new(Vec::new());
/// The frame of the last double click on any window.
static LAST_DOUBLE: AtomicU32 = AtomicU32::new(0);

fn taken() -> MutexGuard<'static, Vec<Face>> {
    TAKEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Who has the mouse.
pub fn mouse_holder() -> Face {
    taken().last().copied().unwrap_or(Face::NONE)
}

pub fn mouse_holders() -> usize {
    taken().len()
}

/// All functions but `is_none` need a window that exists.
impl Face {
    /// The window at this address
    pub unsafe fn at(object: *mut c_void) -> Face {
        Face(object as usize)
    }
    pub const NONE: Face = Face(0);

    #[inline(always)]
    pub fn is_none(self) -> bool {
        self.0 == 0
    }
    /// As something that comes with a message
    pub fn as_ptr(self) -> *mut core::ffi::c_void {
        self.0 as *mut _
    }
    #[inline(always)]
    pub(super) fn node(self) -> *mut Node {
        (self.0 + NODE_AT) as *mut Node
    }
    #[inline(always)]
    pub unsafe fn parent(self) -> Face {
        (*self.node()).parent
    }
    pub unsafe fn children<'a>(self) -> &'a [Face] {
        (*self.node()).children.get()
    }
    unsafe fn holds(self, child: Face) -> bool {
        self.children().contains(&child)
    }
    #[inline(always)]
    unsafe fn window(self) -> Window {
        let n = self.node();
        Window {
            pos: (*n).pos,
            size: (*n).size,
            centered: (*n).alignment == CENTERED,
            enabled: (*n).enabled,
            shown: (*n).shown,
            under_cursor: (*n).under_cursor,
            custom_draw: (*n).custom_draw,
        }
    }

    // ---- places ----------------------------------------------------------------------------

    pub unsafe fn pos(self) -> Vec2 {
        (*self.node()).pos
    }
    /// Only for windows whose class does not want to know about it.
    pub unsafe fn set_pos(self, to: Vec2) {
        (*self.node()).pos = to;
    }
    pub unsafe fn size(self) -> Vec2 {
        (*self.node()).size
    }
    /// Like [`Face::set_pos`].
    pub unsafe fn set_size(self, to: Vec2) {
        (*self.node()).size = to;
    }
    pub unsafe fn is_shown(self) -> bool {
        (*self.node()).shown
    }
    pub unsafe fn is_enabled(self) -> bool {
        (*self.node()).enabled
    }
    pub unsafe fn is_under_cursor(self) -> bool {
        (*self.node()).under_cursor
    }
    pub unsafe fn set_under_cursor(self, is_there: bool) {
        (*self.node()).under_cursor = is_there;
    }
    /// It is not drawn with the others in its parent.
    pub unsafe fn set_custom_draw(self, on: bool) {
        (*self.node()).custom_draw = on;
    }
    /// From when on the cursor has been there for a while
    pub unsafe fn mouse_at(self) -> Vec2 {
        (*self.node()).place
    }
    pub unsafe fn focus_time(self) -> u32 {
        (*self.node()).focus_time
    }
    /// Whether its parent deletes it
    pub unsafe fn is_owned(self) -> bool {
        (*self.node()).auto_delete
    }
    pub unsafe fn set_owned(self, by_parent: bool) {
        (*self.node()).auto_delete = by_parent;
    }
    /// Nothing shows it as long as it is locked.
    pub unsafe fn is_locked_hidden(self) -> bool {
        (*self.node()).hide_lock
    }
    pub unsafe fn lock_hidden(self, on: bool) {
        (*self.node()).hide_lock = on;
    }
    /// Whether it is shown and hidden together with what is done to the picture of the game
    pub(super) unsafe fn has_after_effects(self) -> bool {
        (*self.node()).after_effects
    }
    pub(super) unsafe fn set_after_effects(self, on: bool) {
        (*self.node()).after_effects = on;
    }
    pub(super) unsafe fn set_clipped(self, on: bool) {
        (*self.node()).clip_enabled = on;
    }
    pub(super) unsafe fn set_clip(self, to: Rect) {
        ((*self.node()).clip, (*self.node()).clip_set) = (to, true);
    }
    /// What it is clipped to
    pub(super) unsafe fn clip(self) -> Rect {
        if (*self.node()).clip_set {
            (*self.node()).clip
        } else {
            self.on_screen()
        }
    }
    pub(super) unsafe fn set_enabled(self, on: bool) {
        (*self.node()).enabled = on;
    }
    pub(super) unsafe fn set_centered(self) {
        (*self.node()).alignment = CENTERED;
    }
    pub(super) unsafe fn set_target(self, to: Face) {
        (*self.node()).target = to;
    }
    pub unsafe fn is_clipped(self) -> bool {
        (*self.node()).clip_enabled
    }
    /// It is clipped to itself again.
    pub unsafe fn forget_clip(self) {
        (*self.node()).clip_set = false;
    }
    /// Where its place is, for those who follow it
    pub unsafe fn pos_at(self) -> *const Vec2 {
        &raw const (*self.node()).pos
    }
    /// `SetVisible`
    pub unsafe fn set_shown(self, shown: bool) {
        (*self.node()).shown = shown;
    }
    /// Is it shown, and everything that it is in?
    pub unsafe fn is_seen(self) -> bool {
        let mut w = self;
        while !w.is_none() && w.is_shown() {
            w = w.parent();
        }
        w.is_none()
    }
    pub unsafe fn rect(self) -> Rect {
        self.window().rect()
    }
    /// The left and upper corner on the screen. Added up from the root on, because each sum is rounded.
    unsafe fn corner(self) -> Vec2 {
        let n = self.node();
        let at = if (*n).alignment == CENTERED { self.rect().lt() } else { (*n).pos };
        if (*n).parent.is_none() {
            at
        } else {
            (*n).parent.corner().add(at)
        }
    }
    pub unsafe fn on_screen(self) -> Rect {
        let parent = self.parent();
        self.window().on_screen((!parent.is_none()).then(|| parent.corner()))
    }
    unsafe fn in_hit_area(self, p: Vec2) -> bool {
        in_hit_area((*self.node()).hit_area.get(), p)
    }
    unsafe fn is_under(self, cursor: Vec2) -> bool {
        self.on_screen().contains(cursor) && self.in_hit_area(cursor)
    }
    /// `SetHitClip`. A shape without corners or size takes the old one away.
    pub unsafe fn set_hit_area(self, corners: &[Vec2]) {
        let has_size = |of: fn(&Vec2) -> f32| {
            let (lo, hi) = corners.iter().map(of).fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
            hi - lo >= EPS_L
        };
        let good = corners.len() >= 3 && (has_size(|c| c.x) || has_size(|c| c.y));
        (*self.node()).hit_area.change(|area| {
            area.clear();
            if good {
                area.extend_from_slice(corners);
            }
        });
    }

    // ---- who belongs to whom ---------------------------------------------------------------

    pub unsafe fn top(self) -> Face {
        let mut w = self;
        while !w.parent().is_none() {
            w = w.parent();
        }
        w
    }
    /// False: the window is still in the list of its old parent, and nothing changes.
    pub unsafe fn set_parent(self, parent: Face) -> bool {
        let n = self.node();
        // Most windows are in no list when they get a parent, and lists can be long.
        if (*n).in_lists != 0 && !(*n).parent.is_none() && (*n).parent.holds(self) {
            return false;
        }
        (*n).parent = parent;
        true
    }
    pub unsafe fn is_child(self, child: Face) -> bool {
        !child.is_none() && (*child.node()).in_lists != 0 && self.holds(child)
    }
    /// A child that keeps another parent comes into this list all the same, as it always did.
    pub unsafe fn attach(self, child: Face) -> Attached {
        if self.is_child(child) {
            return Attached::Already;
        }
        child.lives_on();
        let moved = child.set_parent(self);
        (*self.node()).children.change(|all| all.push(child));
        (*child.node()).in_lists += 1;
        if moved {
            Attached::Yes
        } else {
            Attached::ButKeepsParent
        }
    }
    pub unsafe fn detach(self, child: Face) -> Attached {
        release_mouse(child, true);
        self.release_keyboard(child);
        // From the end, where a list is emptied from.
        let Some(place) = self.children().iter().rposition(|&c| c == child) else { return Attached::NotHere };
        (*self.node()).children.change(|all| all.remove(place));
        (*child.node()).in_lists -= 1;
        let moved = child.set_parent(Face::NONE);
        // One that is in another list too belongs to that window now.
        if (*child.node()).auto_delete && (*child.node()).in_lists == 0 && (*child.node()).dies_with.is_none() {
            (*self.node()).dying.change(|all| all.push(child));
            (*child.node()).dies_with = self;
        }
        if moved {
            Attached::Yes
        } else {
            Attached::ButKeepsParent
        }
    }
    /// The window it was detached from does not delete it any more. C++ forgot that, and deleted windows that had a new parent.
    pub unsafe fn lives_on(self) {
        let old = core::mem::replace(&mut (*self.node()).dies_with, Face::NONE);
        if !old.is_none() {
            (*old.node()).dying.change(|all| all.retain(|&w| w != self));
        }
    }
    /// Two children change places.
    pub unsafe fn swap(self, a: usize, b: usize) {
        (*self.node()).children.change(|all| all.swap(a, b));
    }
    /// All children in another order
    pub unsafe fn set_order(self, order: impl Iterator<Item = Face>) {
        (*self.node()).children.change(|all| all.iter_mut().zip(order).for_each(|(place, child)| *place = child));
    }
    /// Empties the list. The children keep their parent.
    pub unsafe fn forget_children(self) {
        for child in (*self.node()).children.take() {
            (*child.node()).in_lists -= 1;
        }
    }
    /// Deletes the children that were detached.
    pub unsafe fn delete_detached(self, calls: &Calls) {
        while let Some(child) = (*self.node()).dying.change(|all| (!all.is_empty()).then(|| all.remove(0))) {
            (*child.node()).dies_with = Face::NONE;
            (calls.delete)(child);
        }
    }

    // ---- walks -----------------------------------------------------------------------------

    /// The child to visit after the one at `last`.
    #[inline(always)]
    unsafe fn next(self, visit: Visit, last: Option<usize>) -> Option<(usize, Face)> {
        let children = self.children();
        let i = next(visit, children.len(), last, |i| Some(children[i].window()), |i, p| children[i].in_hit_area(p))?;
        Some((i, children[i]))
    }
    /// Calls `f` for the children until one says true.
    #[inline(always)]
    unsafe fn walk(self, visit: impl Fn() -> Visit, f: impl Fn(Face) -> bool) -> bool {
        let mut last = None;
        while let Some((i, child)) = self.next(visit(), last) {
            if f(child) {
                return true;
            }
            last = Some(i);
        }
        false
    }

    pub unsafe fn draw(self, calls: &Calls) {
        self.walk(
            || Visit::Draw,
            |w| {
                (calls.draw)(w);
                false
            },
        );
    }
    pub unsafe fn update(self, calls: &Calls) {
        self.walk(
            || Visit::Update,
            |w| {
                (calls.update)(w);
                false
            },
        );
    }
    /// Tells the window if the cursor came or went.
    pub unsafe fn look_for_cursor(self, calls: &Calls) {
        let mut cursor = Vec2::ZERO;
        (calls.cursor)(&mut cursor);
        let under = self.is_under(cursor);
        if (*self.node()).under_cursor != under {
            (calls.focus)(self, under as i32);
        }
    }
    /// What `OnFocusReceive` and `OnFocusLost` do if no class has its own. `now` is 0 when it is lost.
    pub unsafe fn focus(self, received: bool, now: u32, calls: &Calls) {
        let n = self.node();
        (*n).focus_time = now;
        (*n).under_cursor = received;
        self.tell(if received { FOCUS_RECEIVED } else { FOCUS_LOST }, calls);
    }

    /// Who gets its messages.
    pub unsafe fn target(self) -> Face {
        let n = self.node();
        if (*n).target.is_none() {
            (*n).parent
        } else {
            (*n).target
        }
    }
    /// Sends a message to the target, if there is one.
    pub unsafe fn tell(self, message: i32, calls: &Calls) {
        let to = self.target();
        if !to.is_none() {
            (calls.message)(to, self, message, core::ptr::null_mut());
        }
    }
    /// `SendMessage`: on to the children.
    pub unsafe fn message(self, from: Face, message: i32, data: *mut c_void, calls: &Calls) {
        self.walk(
            || Visit::Message,
            |w| {
                (calls.message)(w, from, message, data);
                false
            },
        );
    }

    /// The first half of `OnMouseAction`. `at` is a place in the parent for the root of a tree, else in
    /// this window.
    pub unsafe fn mouse(self, at: Vec2, action: &mut i32, now: u32, frame: u32, calls: &Calls) -> Then {
        let n = self.node();
        let rect = self.rect();
        let cursor = || {
            let mut p = Vec2::ZERO;
            (calls.cursor)(&mut p);
            p
        };
        (*n).place = at;
        if *action == BUTTON_1_DOWN {
            let mut c = Clicks { last_time: (*n).last_click, last_double_frame: LAST_DOUBLE.load(Relaxed) };
            if c.click(now, frame) {
                *action = DOUBLE_CLICK;
            }
            (*n).last_click = c.last_time;
            LAST_DOUBLE.store(c.last_double_frame, Relaxed);
        }
        if (*n).parent.is_none() {
            // Who has the mouse gets everything, wherever the cursor is
            let holder = mouse_holder();
            let took = who_took(self.0, (!holder.is_none()).then_some(holder.0), |w| Face(w).parent().0);
            if took == Taken::ByOther {
                let (r, p) = (holder.on_screen(), cursor());
                if *action == MOUSE_MOVE {
                    holder.follow(p, calls);
                }
                (calls.mouse)(holder, p.x - r.x1, p.y - r.y1, *action);
                return Then::Done;
            }
            if took == Taken::ByRoot && *action == MOUSE_MOVE {
                self.follow(cursor(), calls);
            }
            match at_root(&rect, (*n).place, took) {
                Some(p) => (*n).place = p,
                None => return Then::Refused,
            }
        }
        let event = |event, what| (calls.event)(self, event, what) != 0;
        let done = match *action {
            MOUSE_MOVE => event(Event::Move, 0),
            WHEEL_UP | WHEEL_DOWN => event(Event::Wheel, *action),
            BUTTON_1_DOWN | BUTTON_2_DOWN | BUTTON_3_DOWN => event(Event::Down, *action),
            DOUBLE_CLICK => event(Event::DoubleClick, 0),
            _ => false,
        };
        if done {
            Then::Done
        } else {
            Then::Children
        }
    }
    /// The second half: the children under the cursor, the one on top first.
    pub unsafe fn mouse_children(self, action: i32, calls: &Calls) -> bool {
        let n = self.node();
        self.walk(
            || {
                let mut cursor = Vec2::ZERO;
                (calls.cursor)(&mut cursor);
                Visit::Mouse { at: (*n).place, cursor }
            },
            |w| {
                let (at, r) = ((*n).place, w.rect());
                (calls.mouse)(w, at.x - r.x1, at.y - r.y1, action) != 0
            },
        )
    }
    /// The child that a mouse action at the last place goes to.
    pub unsafe fn mouse_child(self) -> Face {
        self.next(Visit::MouseHandler { at: (*self.node()).place }, None).map_or(Face::NONE, |(_, w)| w)
    }

    /// `OnKeyboardAction`, `OnKeyboardHold`, first half: who has the keyboard. True: the key is done.
    pub unsafe fn key(self, key: i32, action: i32, calls: &Calls) -> bool {
        let w = (*self.node()).keyboard;
        !w.is_none() && (calls.key)(w, key, action) != 0
    }
    pub unsafe fn key_children(self, key: i32, action: i32, calls: &Calls) -> bool {
        self.walk(|| Visit::Key, |w| (calls.key)(w, key, action) != 0)
    }

    // ---- who has the mouse and the keyboard ------------------------------------------------

    /// `SetKeyboardCapture`: the way from the root to `child`, the root first.
    pub unsafe fn set_keyboard(self, child: Face, take: bool, calls: &Calls) {
        let n = self.node();
        let parent = self.parent();
        if !parent.is_none() {
            parent.set_keyboard(self, take, calls);
        }
        let old = (*n).keyboard;
        if take && !old.is_none() {
            (calls.message)(old, self, KEYBOARD_LOST, core::ptr::null_mut());
        }
        (*n).keyboard = if take { child } else { Face::NONE };
    }
    /// Without this, windows above would go on sending keys to a child that is gone.
    unsafe fn release_keyboard(self, child: Face) {
        let (mut w, mut child) = (self, child);
        while !w.is_none() && (*w.node()).keyboard == child {
            (*w.node()).keyboard = Face::NONE;
            (w, child) = (w.parent(), w);
        }
    }
    /// `SetCapture`: `w` need not be a child of this window, nor of any.
    pub unsafe fn take_mouse(self, w: Face, calls: &Calls) {
        let old = mouse_holder();
        if !old.is_none() && old != w {
            (calls.message)(old, self, MOUSE_LOST, core::ptr::null_mut());
        }
        release_mouse(w, false);
        taken().push(w);
        (calls.cursor)(&mut (*w.node()).last_cursor);
    }
    pub unsafe fn give_mouse_back(self, calls: &Calls) {
        release_mouse(self, false);
        // The window below missed every move
        let holder = mouse_holder();
        if !holder.is_none() {
            (calls.cursor)(&mut (*holder.node()).last_cursor);
        }
    }
    /// `SetMouseCapture`: with `take`, the window also gets every move of the mouse.
    pub unsafe fn follow_mouse(self, take: bool, calls: &Calls) {
        (*self.node()).wants_moves = take;
        if take {
            self.take_mouse(self, calls);
        } else {
            self.give_mouse_back(calls);
        }
    }
    /// `ReleaseMouseCapture`
    pub unsafe fn let_go(self) {
        (*self.node()).wants_moves = false;
        release_mouse(self, true);
    }
    /// `FeedCursorDelta`
    unsafe fn follow(self, cursor: Vec2, calls: &Calls) {
        let n = self.node();
        if !(*n).wants_moves {
            return;
        }
        let by = moved(cursor, (*n).last_cursor);
        (*n).last_cursor = cursor;
        if let Some(d) = by {
            (calls.moved)(self, d.x, d.y);
        }
    }
}

/// How attaching or detaching a child went.
#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Attached {
    Yes,
    /// It is a child already.
    Already,
    /// It is still in the list of another parent.
    ButKeepsParent,
    NotHere,
}

/// `w` loses the mouse, and with `inside` also every window in it.
///
/// # Safety
/// `w` and all windows that have the mouse exist.
pub unsafe fn release_mouse(w: Face, inside: bool) {
    taken().retain(|&t| if inside { !is_inside(t.0, w.0, |w| Face(w).parent().0) } else { t != w });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window without a body: the table of its functions, then the node.
    #[repr(C)]
    struct Bare(usize, Node);

    fn bare(all: &mut [Bare]) -> Vec<Face> {
        // SAFETY: only the nodes are used, as long as they live.
        all.iter_mut().map(|w| unsafe { Face::at((w as *mut Bare).cast()) }).collect()
    }
    unsafe fn dying(w: Face) -> Vec<Face> {
        (*w.node()).dying.get().to_vec()
    }

    #[test]
    fn a_window_with_a_new_parent_is_not_deleted() {
        let mut all = [(); 3].map(|()| Bare(0, Node::new()));
        let w = bare(&mut all);
        let (old, new, child) = (w[0], w[1], w[2]);
        // SAFETY: as above.
        unsafe {
            child.set_owned(true);
            old.attach(child);
            old.detach(child);
            assert_eq!(dying(old), [child], "nobody has it");
            new.attach(child);
            assert!(dying(old).is_empty() && new.children() == [child]);

            // Attached to the other one before it was taken out of the first
            old.attach(child);
            new.detach(child);
            assert!(dying(new).is_empty() && old.children() == [child]);

            old.detach(child);
            old.attach(child);
            assert!(dying(old).is_empty(), "back where it was");
            old.detach(child);
            assert_eq!(dying(old), [child]);
            child.lives_on();
            assert!(dying(old).is_empty(), "it was deleted by somebody else");
        }
    }
}

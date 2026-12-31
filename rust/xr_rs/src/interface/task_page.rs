//! The page of tasks in the PDA: the story's task, the list of all tasks, the legend, and the check boxes that hide kinds of marks
//! on the map. `CUITaskWnd`, `UITaskListWnd` and `UIMapLegend` are gone. The map in it is [`super::map_window`].
//!
//! The layout is `pda_tasks.xml`. Rules of the page are in [`super::pda`].

#![allow(clippy::missing_safety_doc)]

use super::page::clock;
use super::map_marks;
use super::map_window::MapWindow;
use super::own::{self, button, mouse, Base, Own};
use super::page::{Control, Kind, Layout, Owned};
use super::pda::{filter, has_focus_button, is_hint_due, is_task_before, task_color, task_height, Filter};
use super::screens::legend_height;
use super::shared::{OnceCell, Rc, Weak};
use super::window_tree::Face;
use super::xml::Node;
use crate::math::Vec2;
use crate::quests::{self, Task};
use core::cell::Cell;
use core::cmp::Ordering;
use core::ffi::{c_void, CStr};

/// Milliseconds of the engine
/// None until the page has been filled with one
type Shown = Option<Task>;

/// Where the rows of the list come from, whatever layout the page has
const LAYOUT: &CStr = c"pda_tasks.xml";
/// Milliseconds that the mouse is on the name of a task in the list before its hint shows
const HINT_DELAY: u32 = 700;

/// The check boxes, in the order of [`Filter`] and `XrRsTaskFilter`
const FILTERS: [&CStr; 4] = [c"filter_treasures", c"filter_primary_objects", c"filter_secondary_tasks", c"filter_quest_npcs"];
const SECONDARY: usize = Filter::Secondary as usize - 1;

/// `XrRsTaskPage`. Nothing is borrowed while a control or the game is called.
pub struct Page {
    /// Of the kinds of marks, which are on the map?
    shown: [Cell<bool>; 4],
    /// [`quests::changes`] when the page was filled
    seen: Cell<Option<u32>>,
    /// Is the list open whenever the page is?
    list_open: Cell<bool>,
    parts: OnceCell<Parts>,
}

struct Parts {
    /// The list and the legend are in it.
    map: (Owned, Rc<MapWindow>),
    checks: [Control; 4],
    story: (Control, Rc<Story>),
    to_active: Control,
    list_button: Control,
    list: (Control, Rc<List>),
    legend: Control,
}

/// The task that the player follows
struct Story {
    icon: Option<Control>,
    icon_over: Option<Control>,
    caption: Control,
    delay: u32,
    task: Cell<Shown>,
    can_hint: Cell<bool>,
    hints: Cell<bool>,
}

/// The window with all tasks
struct List {
    page: Weak<Page>,
    close: Control,
    rows: Control,
}

/// A task in the list
struct Row {
    page: Weak<Page>,
    task: Task,
    /// Itself, its name, the picture of its kind, the button that shows it on the map
    controls: OnceCell<[Control; 4]>,
    colors: [u32; 3],
    can_hint: Cell<bool>,
}

struct Legend {
    close: OnceCell<Control>,
}

// ---- the page ----

impl Page {
    /// Its window is the caller's.
    unsafe fn build(this: &Rc<Page>, layout: &CStr) -> Control {
        let layout = Layout::open(layout);
        let window = own::window(Kind::Window, this.clone()).to_owner();
        window.read(&layout, c"main_wnd");
        Control::from(&layout, c"background", Kind::Frame, window);
        let checks = FILTERS.map(|name| {
            let check = Control::from(&layout, name, Kind::Check, window);
            check.press(true);
            check
        });
        let map = MapWindow::build(this, &layout, c"map_wnd");
        window.attach(map.0 .0);
        for name in [c"center_background", c"line_devider"] {
            Control::from(&layout, name, Kind::Static, window);
        }
        let story = Story::build(&layout, window);
        let to_active = Control::from(&layout, c"btn_task_focus", Kind::Button, window);
        let list_button = Control::from(&layout, c"btn_second_task", Kind::Button, window);
        let list = List::build(&layout, map.0 .0, this);
        let legend = Legend::build(&layout, map.0 .0);
        for w in [list.0, legend] {
            w.set_target(window);
            w.show(false);
        }
        let _ = this.parts.set(Parts { map, checks, story, to_active, list_button, list, legend });
        window
    }

    fn hide_hint(&self) {
        if let Some(parts) = self.parts.get() {
            parts.map.1.hide_hint();
        }
    }

    /// Shows the legend or hides it.
    pub(super) unsafe fn turn_legend(&self) {
        if let Some(parts) = self.parts.get() {
            parts.legend.show(!parts.legend.is_shown());
        }
    }

    /// Shows the mark of a task on the map.
    unsafe fn go_to(&self, task: Option<Task>) {
        let Some(parts) = self.parts.get() else { return };
        let Some(task) = task.filter(|_| self.shown[SECONDARY].get()) else { return };
        let mark = (*task).mark();
        if !mark.is_null() {
            let mark = map_marks::of(mark);
            mark.show(true);
            mark.look_where();
            parts.map.1.go_to(mark.level(), Some(mark.place()), true);
        }
    }

    /// `ReloadTaskInfo`
    unsafe fn fill(&self) {
        let Some(parts) = self.parts.get() else { return };
        let task = quests::active();
        parts.story.1.set_task(task);
        let to_active = task.is_none_or(|task| {
            let has_place = !(*task).place.get().is_empty();
            has_focus_button(true, (*task).object.get(), has_place)
        });
        parts.to_active.show(to_active);

        for mark in map_marks::all() {
            match filter(mark.kind.to_bytes()) {
                Filter::None => {}
                filter => mark.show(self.shown[filter as usize - 1].get()),
            }
        }

        // Without a task it is filled again in every frame.
        if task.is_some() {
            self.seen.set(Some(quests::changes()));
            if parts.list.0.is_shown() {
                parts.list.1.fill();
            }
        }
    }

    unsafe fn open_list(&self, open: bool) {
        self.list_open.set(open);
        if let Some(parts) = self.parts.get() {
            parts.list.0.show(open);
        }
    }
}

impl Own for Page {
    unsafe fn update(&self, base: Base) {
        if self.seen.get() != Some(quests::changes()) {
            self.fill();
        }
        if let Some(Parts { map, story: (window, story), .. }) = self.parts.get() {
            match story.task.get().filter(|_| story.hints.get()) {
                Some(task) => map.1.hint_task(task, window.face()),
                None => self.hide_hint(),
            }
        }
        base.update();
    }

    unsafe fn show(&self, base: Base, shown: bool) {
        base.show(shown);
        let Some(parts) = self.parts.get() else { return };
        parts.map.0 .0.show(shown);
        self.hide_hint();
        parts.legend.show(false);
        if shown {
            self.fill();
        }
        parts.list.0.show(shown && self.list_open.get());
    }

    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        base.hear(from, what, data);
        let Some(parts) = self.parts.get() else { return };
        match what {
            button::CLICKED if from == parts.list_button.face() => {
                self.list_open.set(!self.list_open.get());
                parts.list.0.show(!parts.list.0.is_shown());
            }
            button::CLICKED => {
                if let Some(i) = parts.checks.iter().position(|c| c.face() == from) {
                    self.shown[i].set(!self.shown[i].get());
                    self.fill();
                }
            }
            button::DOWN if from == parts.to_active.face() => self.go_to(quests::active()),
            mouse::DOUBLE_CLICK if from == parts.story.0.face() => self.go_to(quests::active()),
            _ => {}
        }
    }
}

// ---- the task that the player follows ----

impl Story {
    unsafe fn build(layout: &Layout, parent: Control) -> (Control, Rc<Story>) {
        const PATH: &CStr = c"storyline_task_item";
        // The window needs the task and the task its controls, which are put into the window afterwards.
        let part = |path| {
            let c = Control::alone(Kind::Static);
            c.read(layout, path);
            c
        };
        let part_if_there = |path| if layout.has(path) { Some(part(path)) } else { None };
        let icon = part_if_there(c"storyline_task_item:t_icon");
        let icon_over = part_if_there(c"storyline_task_item:t_icon_over");
        let caption = part(c"storyline_task_item:t_caption");
        let story = Rc::new(Story {
            icon,
            icon_over,
            caption,
            delay: layout.element(PATH).int(c"hint_wt", 500) as u32,
            task: Cell::new(None),
            can_hint: Cell::new(false),
            hints: Cell::new(false),
        });
        let window = own::window(Kind::Window, story.clone()).to_parent();
        window.read(layout, PATH);
        for c in [icon, icon_over, Some(caption)].into_iter().flatten() {
            window.attach(c);
        }
        parent.attach(window);
        (window, story)
    }

    unsafe fn set_task(&self, task: Shown) {
        self.task.set(task);
        let look = task.map(|task| ((*task).icon.get(), (*task).title.get()));
        if let Some(icon) = self.icon {
            match &look {
                Some((picture, _)) => {
                    icon.picture(picture);
                    icon.stretch_picture(true);
                }
                None => icon.show_picture(false),
            }
            if let Some(over) = self.icon_over {
                over.show(look.is_some());
            }
        }
        self.caption.named_text(look.as_ref().map_or(c"", |(_, title)| title));
    }
}

impl Own for Story {
    unsafe fn update(&self, base: Base) {
        base.update();
        let face = base.face();
        if self.task.get().is_some()
            && face.is_under_cursor()
            && self.can_hint.get()
            && is_hint_due(clock().now, face.focus_time(), self.delay)
        {
            self.hints.set(true);
        }
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        base.mouse(at, action);
        if hides_hint(action) {
            self.can_hint.set(false);
            self.hints.set(false);
        }
        true
    }
    unsafe fn focus(&self, base: Base, received: bool) {
        base.focus(received);
        self.can_hint.set(received);
        self.hints.set(false);
    }
}

/// Whoever clicks does not want to read.
fn hides_hint(action: i32) -> bool {
    matches!(action, mouse::LEFT_DOWN | mouse::RIGHT_DOWN | button::DOWN)
}

// ---- the list ----

impl List {
    unsafe fn build(layout: &Layout, parent: Control, page: &Rc<Page>) -> (Control, Rc<List>) {
        const PATH: &CStr = c"second_task_wnd";
        layout.within(layout.element(PATH), || {
            let part = |path, kind| {
                let c = Control::alone(kind);
                c.read(layout, path);
                c
            };
            let back = [part(c"background_frame", Kind::Frame), part(c"t_caption", Kind::Static)];
            let list = Rc::new(List { page: Rc::downgrade(page), close: part(c"btn_close", Kind::Button), rows: part(c"task_list", Kind::List) });
            let window = own::window(Kind::Window, list.clone()).to_parent();
            layout.within(Layout::ROOT, || window.read(layout, PATH));
            for c in back.into_iter().chain([list.close, list.rows]) {
                window.attach(c);
            }
            parent.attach(window);
            (window, list)
        })
    }

    /// `UpdateList`
    unsafe fn fill(&self) {
        let at = self.rows.list_at();
        self.rows.list_clear();
        let mut tasks: Vec<(u32, Task)> = quests::in_progress().into_iter().map(|task| ((*task).priority.get(), task)).collect();
        tasks.sort_by(|a, b| match (is_task_before(a.0, b.0), is_task_before(b.0, a.0)) {
            (true, _) => Ordering::Less,
            (_, true) => Ordering::Greater,
            _ => Ordering::Equal,
        });
        if !tasks.is_empty() {
            let layout = Layout::open(LAYOUT);
            let [active, unread, read] = [c"second_task_wnd:task_item:activ", c"second_task_wnd:task_item:unread", c"second_task_wnd:task_item:read"];
            let colors = [layout.color(active, u32::MAX), layout.color(unread, u32::MAX), layout.color(read, u32::MAX)];
            for (_, task) in tasks {
                self.rows.list_add(Row::build(&layout, self.page.clone(), task, colors));
            }
        }
        self.rows.list_to(at);
    }

    fn hide_hint(&self) {
        if let Some(page) = self.page.upgrade() {
            page.hide_hint();
        }
    }
}

impl Own for List {
    unsafe fn show(&self, base: Base, shown: bool) {
        base.show(shown);
        self.hide_hint();
        if let (true, Some(_)) = (shown, self.page.upgrade()) {
            self.fill();
        }
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        base.mouse(at, action);
        true
    }
    unsafe fn scroll(&self, _: Base, wheel: i32) {
        self.rows.list_step(wheel == mouse::WHEEL_DOWN);
    }
    unsafe fn focus(&self, base: Base, received: bool) {
        base.focus(received);
        self.hide_hint();
    }
    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        base.hear(from, what, data);
        if what == button::DOWN && from == self.close.face() {
            if let Some(page) = self.page.upgrade() {
                page.open_list(false);
            }
            self.close.press(false);
        }
    }
}

impl Row {
    unsafe fn build(layout: &Layout, page: Weak<Page>, task: Task, colors: [u32; 3]) -> Control {
        let row = Rc::new(Row { page, task, controls: OnceCell::new(), colors, can_hint: Cell::new(false) });
        let window = own::window(Kind::Window, row.clone()).to_parent();
        window.read(layout, c"second_task_wnd:task_item");
        let name = Control::from(layout, c"second_task_wnd:task_item:name", Kind::Button, window);
        let kind = Control::from(layout, c"second_task_wnd:task_item:st_story", Kind::Static, window);
        let to_map = Control::from(layout, c"second_task_wnd:task_item:btn_focus", Kind::Button, window);
        let _ = row.controls.set([window, name, kind, to_map]);
        row.look();
        window
    }

    fn controls(&self) -> [Control; 4] {
        *self.controls.get().expect("a task is built before it is used")
    }

    /// `update_view`
    unsafe fn look(&self) {
        let ([window, name, kind, to_map], quest) = (self.controls(), &*self.task);
        let mark = quest.mark();
        to_map.show(!mark.is_null() && map_marks::of(mark).is_shown());
        kind.picture(if quest.kind.get() == 0 { c"ui_inGame2_PDA_icon_Primary_mission" } else { c"ui_inGame2_PDA_icon_Secondary_mission" });
        let title = quest.title.get();
        name.named_text(&title);
        name.grow_to_text();
        window.set_height(task_height(name.pos().y, name.size().y, window.size().y));
        name.button_color(self.colors[task_color(quests::active() == Some(self.task), quest.is_read.get()) as usize]);
    }

    fn hide_hint(&self) {
        self.can_hint.set(false);
        if let Some(page) = self.page.upgrade() {
            page.hide_hint();
        }
    }
}

impl Own for Row {
    unsafe fn update(&self, base: Base) {
        base.update();
        let Some(page) = self.page.upgrade() else { return };
        self.look();
        let [window, name, ..] = self.controls();
        let face = name.face();
        if face.is_under_cursor() && self.can_hint.get() && is_hint_due(clock().now, face.focus_time(), HINT_DELAY) {
            if let Some(parts) = page.parts.get() {
                parts.map.1.hint_task(self.task, window.face());
            }
        }
    }
    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        let (Some(&[_, name, _, to_map]), Some(page)) = (self.controls.get(), self.page.upgrade()) else { return };
        match what {
            button::DOWN if from == name.face() => return quests::activate(self.task),
            button::DOWN if from == to_map.face() => page.go_to(Some(self.task)),
            mouse::DOUBLE_CLICK if from == name.face() => page.go_to(Some(self.task)),
            _ => {}
        }
        base.hear(from, what, data);
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        base.mouse(at, action);
        if hides_hint(action) {
            self.hide_hint();
        }
        true
    }
    unsafe fn focus(&self, base: Base, received: bool) {
        base.focus(received);
        self.hide_hint();
        self.can_hint.set(received);
    }
}

// ---- the legend ----

impl Legend {
    unsafe fn build(layout: &Layout, parent: Control) -> Control {
        const PATH: &CStr = c"map_legend_wnd";
        let legend = Rc::new(Legend { close: OnceCell::new() });
        let window = own::window(Kind::Window, legend.clone()).to_parent();
        window.read(layout, PATH);
        layout.within(layout.element(PATH), || {
            Control::from(layout, c"background_frame", Kind::Frame, window);
            Control::from(layout, c"t_caption", Kind::Static, window);
            let _ = legend.close.set(Control::from(layout, c"btn_close", Kind::Button, window));
            let rows = Control::from(layout, c"legend_list", Kind::List, window);
            let list = layout.element(c"legend_list");
            for (i, row) in layout.all_in(list, c"item").into_iter().enumerate() {
                let window = Control::alone(Kind::Window);
                layout.within(list, || window.read_at(layout, c"item", i as i32));
                layout.within(row, || Legend::fill_row(layout, window));
                rows.list_add(window);
            }
        });
        parent.attach(window);
        window
    }

    /// Up to four pictures and what they mean
    unsafe fn fill_row(layout: &Layout, window: Control) {
        Control::from(layout, c"image", Kind::Static, window);
        for name in [c"image_1", c"image_2", c"image_3"] {
            Control::if_there(layout, name, Kind::Static, window);
        }
        let text = Control::from(layout, c"text_static", Kind::Static, window);
        text.grow_to_text();
        window.set_height(legend_height(text.pos().y, text.size().y, window.size().y));
    }
}

impl Own for Legend {
    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        if what == button::DOWN && self.close.get().is_some_and(|c| c.face() == from) {
            return base.control().show(false);
        }
        base.hear(from, what, data);
    }
}

// ---- for the PDA and the map: `src/xrGame/xr_rs_task_page.h` ----

/// Makes the page. Its window is the caller's, and the result lives as long as that window.
pub(super) unsafe fn new(layout: &CStr, window: &mut Face) -> *const Page {
    let page =
        Rc::new(Page { shown: [const { Cell::new(true) }; 4], seen: Cell::new(None), list_open: Cell::new(false), parts: OnceCell::new() });
    *window = Page::build(&page, layout).face();
    Rc::as_ptr(&page)
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_task_page_fill(page: &Page) {
    page.fill();
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_task_page_draw_hint(page: &Page) {
    if let Some(parts) = page.parts.get() {
        parts.map.1.draw_hint();
    }
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_task_page_open_list(page: &Page, open: bool) {
    page.open_list(open);
}

#[no_mangle]
pub extern "C" fn xr_rs_task_page_shows(page: &Page, filter: u32) -> bool {
    page.shown[filter as usize].get()
}

/// The marks change when the page is filled the next time.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_task_page_set_shows(page: &Page, filter: u32, shown: bool) {
    page.shown[filter as usize].set(shown);
    if let Some(parts) = page.parts.get() {
        parts.checks[filter as usize].press(shown);
    }
}

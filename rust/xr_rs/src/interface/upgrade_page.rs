//! The page where an item is repaired and upgraded: `CUIInventoryUpgradeWnd` with its cells `UIUpgrade`, which are gone.
//!
//! `inventory_upgrade.xml` has a scheme for each kind of item: columns of cells, each with a point on the item's picture. A
//! cell stands for the upgrade that the item has at this place. What the mouse does with a cell and how it looks are rules
//! of [`super::menu`]; which upgrades go together, and what they cost, say [`crate::items::upgrades`].

#![allow(clippy::missing_safety_doc)]

use super::things;
use super::items::upgrade_picture;
use super::menu::{button, can_install, state, upgrade_button, upgrade_look, upgrade_state, upgrade_state_under};
use super::own::{self, mouse, Base, Own};
use super::page::{clock, is_wide, joined, translated, Control, Kind, Layout, Owned};
use super::shared::{OnceCell, Rc, RefCell, Weak};
use super::xml::Node;
use crate::items::upgrades::{self, Item, Workshop};
use crate::math::{Rect, Vec2};
use core::cell::Cell;
use core::ffi::CStr;
use core::ptr::null_mut;
use std::ffi::CString;


/// The menu that the page is in
pub trait Menu {
    unsafe fn can_repair(&self, item: Item) -> bool;
    /// Tells the player why it cannot be repaired.
    unsafe fn tell_repair(&self, item: Item);
    /// Shows the card about an upgrade. Returns if it shows another one now.
    unsafe fn show_upgrade(&self, upgrade: Option<&CStr>, item: Item) -> bool;
    unsafe fn ask(&self, question: &CStr);
    /// The item that is shown has got an upgrade.
    unsafe fn installed(&self);
}

const STATES: usize = state::DISABLED_FOCUSED as usize + 1;
/// No state is this one, so the next one is shown.
const NOT_SHOWN: u32 = STATES as u32;

#[derive(Default)]
struct Pictures {
    cells: [Option<CString>; STATES],
    points: [Option<CString>; STATES],
}

/// Controls that are deleted in this order
struct Place {
    cell: Rc<Upgrade>,
    /// On the item's picture
    _point: Owned,
    window: Owned,
}

struct Scheme {
    name: CString,
    places: Vec<Place>,
}

struct Parts {
    window: Control,
    item: Control,
    points: Control,
    cells: Control,
    repair: Control,
    pictures: Pictures,
    schemes: Vec<Scheme>,
}

pub struct Page {
    menu: Weak<dyn Menu>,
    item: Cell<Item>,
    scheme: Cell<Option<usize>>,
    /// The upgrade that the player is asked about
    asked: RefCell<Rc<CStr>>,
    parts: OnceCell<Parts>,
}

struct Upgrade {
    page: Weak<Page>,
    column: i32,
    row: i32,
    name: RefCell<Rc<CStr>>,
    /// Itself, the icon, the strip with the color of the state, the point
    controls: OnceCell<[Control; 4]>,
    button: Cell<u32>,
    state: Cell<u32>,
    shown_state: Cell<u32>,
    is_locked: Cell<bool>,
}

/// What hears the mouse for the point of an upgrade
struct Point(Weak<Upgrade>);

/// All upgrades and the number of this one. The empty name of a cell without one is none.
fn found<'a>(name: &CStr) -> Option<(&'a Workshop, u32)> {
    let all = upgrades::current()?;
    Some((all, all.find(name)?))
}

// ---- the page ----

impl Page {
    fn parts(&self) -> &Parts {
        self.parts.get().expect("a page is built before it is used")
    }

    unsafe fn build(this: &Rc<Page>, parent: Control) {
        let layout = Layout::open(c"inventory_upgrade.xml");
        let window = own::window(Kind::Window, this.clone()).to_parent();
        parent.attach(window);
        window.read(&layout, c"main");
        let item = Control::from(&layout, c"item_static", Kind::Static, window);
        let points = Control::from(&layout, c"back", Kind::Window, window);
        let cells = Control::from(&layout, c"scheme", Kind::Window, window);
        let repair = Control::from(&layout, c"repair_button", Kind::Button, window);
        let pictures = Pictures::read(&layout);
        let schemes = Scheme::read_all(&layout, this);
        let _ = this.parts.set(Parts { window, item, points, cells, repair, pictures, schemes });
    }

    fn places(&self) -> &[Place] {
        self.scheme.get().map_or(&[], |i| &self.parts().schemes[i].places)
    }

    /// `InitInventory`
    unsafe fn set_item(&self, item: Item, can_upgrade: bool) {
        self.item.set(item);
        let parts = self.parts();
        let place = if item.is_null() { None } else { things::picture(item, parts.item) };
        if let Some(place) = place {
            let (part, size) = upgrade_picture(place, is_wide());
            parts.item.picture_part(part);
            parts.item.show_picture(true);
            parts.item.picture_size(size);
            parts.item.set_width(size.x);
            parts.item.set_height(size.y);
        }
        parts.item.show(place.is_some());
        for c in [parts.cells, parts.points] {
            c.detach_all();
            c.show(false);
        }
        parts.repair.enable(false);
        if self.has_upgrades() && !item.is_null() && self.open_scheme(can_upgrade) {
            self.look_again();
        }
    }

    /// `install_item`: puts in the cells for the item
    unsafe fn open_scheme(&self, can_upgrade: bool) -> bool {
        let (parts, item) = (self.parts(), self.item.get());
        let menu = self.menu.upgrade();
        let can_repair = menu.as_ref().is_some_and(|menu| menu.can_repair(item));
        parts.repair.enable(can_repair);
        if let (false, Some(menu)) = (can_repair, menu) {
            menu.tell_repair(item);
        }
        let all = upgrades::current().filter(|_| can_upgrade);
        let Some((all, scheme)) = all.and_then(|all| Some((all, all.scheme(item)?))) else {
            self.scheme.set(None);
            return false;
        };
        // If there is none with this name, the last one stays.
        if let Some(i) = parts.schemes.iter().position(|s| s.name.as_c_str() == scheme) {
            self.scheme.set(Some(i));
        }
        for place in self.places() {
            let cell = &place.cell;
            let [window, icon, strip, point] = cell.controls();
            parts.cells.attach(window);
            parts.points.attach(point);
            let upgrade = all.at(item, cell.column, cell.row);
            cell.name.replace(upgrade.map_or(c"", |upgrade| &upgrade.id).into());
            cell.shown_state.set(NOT_SHOWN);
            cell.look(item);
            icon.picture(upgrade.map_or(c"", |upgrade| &upgrade.icon));
            if let Some(picture) = &parts.pictures.points[state::ENABLED as usize] {
                point.picture(picture);
            }
            show_strip(strip, &parts.pictures.cells[state::ENABLED as usize]);
        }
        for c in [parts.cells, parts.item, parts.points] {
            c.show(true);
        }
        self.look_again();
        true
    }

    /// `UpdateAllUpgrades`: which of them can be installed now?
    unsafe fn look_again(&self) {
        let item = self.item.get();
        if !item.is_null() {
            for place in self.places() {
                place.cell.look(item);
            }
        }
    }

    unsafe fn place_of(&self, upgrade: &CStr) -> Option<&Place> {
        self.places().iter().find(|p| &**p.cell.name.borrow() == upgrade)
    }

    /// `set_info_cur_upgrade`: the card about an upgrade comes when the cursor has been there for a while.
    unsafe fn show_card(&self, upgrade: Option<&CStr>) {
        let upgrade = upgrade.filter(|name| self.place_of(name).is_some_and(|p| clock().now >= p.window.0.face().focus_time()));
        if self.menu.upgrade().is_some_and(|menu| menu.show_upgrade(upgrade, self.item.get())) {
            self.look_again();
        }
    }

    /// Lights an upgrade with those that it needs, or none
    unsafe fn light(&self, upgrade: Option<&CStr>) {
        self.look_again();
        let (Some(all), item) = (upgrades::current(), self.item.get()) else { return };
        match upgrade {
            Some(name) => all.light(item, name),
            None => all.darken(item),
        }
    }

    unsafe fn ask_for(&self, upgrade: Rc<CStr>) {
        let Some((all, number)) = found(&upgrade) else { return };
        let title = all.upgrade(number).title.to_bytes();
        let question = joined(&[translated(c"st_upgrade_install").to_bytes(), b" ", title], 4096);
        self.look_again();
        self.asked.replace(upgrade);
        if let Some(menu) = self.menu.upgrade() {
            menu.ask(&question);
        }
    }
}

impl Own for Page {
    unsafe fn show(&self, base: Base, shown: bool) {
        base.show(shown);
        if self.parts.get().is_some() {
            self.look_again();
        }
    }
    unsafe fn reset(&self, _: Base) {
        let Some(parts) = self.parts.get() else { return };
        for place in parts.schemes.iter().flat_map(|s| &s.places) {
            place.cell.reset();
        }
        parts.window.reset_children();
    }
}

impl Pictures {
    unsafe fn read(layout: &Layout) -> Pictures {
        let mut all = Pictures::default();
        for state in layout.all_in(layout.element(c"cell_states"), c"state") {
            layout.within(state, || {
                let texture = |path| layout.words(path).filter(|t| !t.is_empty()).map(CStr::to_owned);
                let state = upgrade_state(layout.words(c"type").unwrap_or_default().to_bytes()) as usize;
                all.cells[state] = texture(c"back_texture");
                all.points[state] = texture(c"point_texture");
            });
        }
        all
    }
}

impl Scheme {
    unsafe fn read_all(layout: &Layout, page: &Rc<Page>) -> Vec<Scheme> {
        let templates = layout.element(c"templates");
        let is_wide = is_wide();
        // The icon within each cell
        let icon = layout.within(templates, || {
            let e = layout.element(c"cell_item");
            let (x, y) = (e.float(c"x", 0.0), e.float(c"y", 0.0));
            let narrower = if is_wide { 0.8 } else { 1.0 };
            Rect::new(x, y, x + e.float(c"width", 0.0) * narrower, y + e.float(c"height", 0.0))
        });
        let read = |template| {
            let mut places = Vec::new();
            for (column, element) in (0..).zip(layout.all_in(template, c"column")) {
                layout.within(element, || {
                    for row in (0..).take_while(|&row| layout.has_at(c"cell", row)) {
                        places.push(Place::read(layout, page, (column, row), icon, is_wide));
                    }
                });
            }
            Scheme { name: CString::new(template.text(c"name")).unwrap_or_default(), places }
        };
        layout.all_in(templates, c"template").into_iter().map(read).collect()
    }
}

// ---- an upgrade ----

impl Place {
    unsafe fn read(layout: &Layout, page: &Rc<Page>, (column, row): (i32, i32), at: Rect, is_wide: bool) -> Place {
        let cell = Rc::new(Upgrade {
            page: Rc::downgrade(page),
            column,
            row,
            name: RefCell::new(c"".into()),
            controls: OnceCell::new(),
            button: Cell::new(button::FREE),
            state: Cell::new(state::ENABLED),
            shown_state: Cell::new(state::UNKNOWN),
            is_locked: Cell::new(false),
        });
        let window = own::window(Kind::Window, cell.clone());
        let [icon, strip] = [(); 2].map(|_| Control::new(Kind::Static, window.0));
        strip.show(false);
        window.0.read_at(layout, c"cell", row);
        let (corner, size) = (Vec2::new(at.x1, at.y1), Vec2::new(at.x2 - at.x1, at.y2 - at.y1));
        icon.place(corner);
        strip.place(Vec2::new(corner.x + if is_wide { 2.0 } else { 3.0 }, corner.y + 3.0));
        icon.resize(size);
        strip.resize(Vec2::new(5.0, 38.0));
        window.0.resize(size);

        let point = own::window(Kind::Static, Rc::new(Point(Rc::downgrade(&cell))));
        let element = layout.element_at(c"cell", row);
        let x = element.float(c"point_x", 0.0) * if is_wide { 0.8 } else { 1.0 };
        point.0.place(Vec2::new(x, element.float(c"point_y", 0.0)));
        point.0.resize(Vec2::new(if is_wide { 11.0 } else { 14.0 }, 14.0));
        for c in [icon, strip, point.0] {
            c.stretch_picture(true);
        }
        point.0.show(false);
        let _ = cell.controls.set([window.0, icon, strip, point.0]);
        Place { cell, _point: point, window }
    }
}

unsafe fn show_strip(strip: Control, picture: &Option<CString>) {
    if let Some(picture) = picture {
        strip.picture(picture);
    }
    strip.show(picture.is_some());
}

impl Upgrade {
    fn controls(&self) -> [Control; 4] {
        *self.controls.get().expect("a cell is built before it is used")
    }
    fn name(&self) -> Rc<CStr> {
        self.name.borrow().clone()
    }

    unsafe fn reset(&self) {
        self.shown_state.set(state::UNKNOWN);
        self.state.set(state::ENABLED);
        self.button.set(button::FREE);
        self.is_locked.set(false);
        self.controls()[2].show(false);
    }

    /// `update_item`: can it be installed?
    unsafe fn look(&self, item: Item) {
        let Some((all, number)) = found(&self.name()) else { return };
        let result = all.can_install(number, item, false);
        if let Some(look) = upgrade_look(result) {
            self.controls()[1].tint(look.color);
            self.state.set(look.state);
            self.is_locked.set(look.is_locked);
        }
    }

    /// `update_mask`
    unsafe fn show_state(&self, page: &Page) {
        let [_, _, strip, point] = self.controls();
        let pictures = &page.parts().pictures;
        let state = self.state.get();
        show_strip(strip, &pictures.cells[state as usize]);
        if let Some(picture) = &pictures.points[state as usize] {
            point.picture(picture);
        }
        self.shown_state.set(state);
    }

    unsafe fn is_under_cursor(&self) -> bool {
        let [window, _, _, point] = self.controls();
        window.face().is_under_cursor() || point.face().is_under_cursor()
    }

    unsafe fn press(&self, page: &Page) {
        if can_install(self.state.get()) {
            page.ask_for(self.name());
        }
        self.touch(page);
    }
    unsafe fn touch(&self, page: &Page) {
        page.show_card(None);
        page.light(Some(&self.name()));
        self.button.set(button::PRESSED);
    }

    unsafe fn pressed_twice(&self, page: &Page) {
        page.show_card(None);
        self.button.set(button::PRESSED_TWICE);
    }

    /// A click on it or on its point
    unsafe fn clicked(&self, page: &Page, action: i32, is_over: bool) -> bool {
        if is_over {
            page.light(Some(&self.name()));
            match action {
                mouse::LEFT_DOWN => self.press(page),
                mouse::RIGHT_DOWN => self.touch(page),
                mouse::DOUBLE_CLICK => self.pressed_twice(page),
                _ => {}
            }
            if matches!(action, mouse::LEFT_DOWN | mouse::RIGHT_DOWN | mouse::DOUBLE_CLICK) {
                return true;
            }
        }
        let is_up = matches!(action, mouse::LEFT_UP | mouse::RIGHT_UP);
        if is_up {
            self.button.set(button::FREE);
        }
        is_up
    }
}

impl Own for Upgrade {
    unsafe fn draw(&self, base: Base) {
        if found(&self.name()).is_some() {
            base.draw();
        }
    }

    unsafe fn update(&self, base: Base) {
        base.update();
        let Some(page) = self.page.upgrade() else { return };
        self.button.set(upgrade_button(self.button.get(), self.is_under_cursor()));
        if self.button.get() == button::FOCUSED {
            page.show_card(Some(&self.name()));
        }
        if !self.is_locked.get() {
            self.state.set(upgrade_state_under(self.button.get(), self.state.get()));
        }
        if self.shown_state != self.state {
            self.show_state(&page);
        }
        self.controls()[3].show(found(&self.name()).is_some_and(|(all, number)| all.is_lit(number)));
    }

    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        base.mouse(at, action) || self.page.upgrade().is_some_and(|page| self.clicked(&page, action, self.is_under_cursor()))
    }

    unsafe fn double_click(&self, _: Base) -> bool {
        if let Some(page) = self.page.upgrade() {
            self.pressed_twice(&page);
        }
        true
    }

    unsafe fn focus(&self, base: Base, received: bool) {
        base.focus(received);
        let Some(page) = self.page.upgrade() else { return };
        if received {
            self.show_state(&page);
            page.light(Some(&self.name()));
        } else {
            page.light(None);
            page.show_card(None);
            self.button.set(button::FREE);
        }
    }

    unsafe fn reset(&self, _: Base) {
        Upgrade::reset(self);
    }
}

impl Own for Point {
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        if base.mouse(at, action) {
            return true;
        }
        let Some(cell) = self.0.upgrade() else { return false };
        let is_over = cell.controls()[3].face().is_under_cursor();
        cell.page.upgrade().is_some_and(|page| cell.clicked(&page, action, is_over))
    }

    unsafe fn focus(&self, base: Base, received: bool) {
        base.focus(received);
        let Some(cell) = self.0.upgrade() else { return };
        let Some(page) = cell.page.upgrade() else { return };
        let name = cell.name();
        let upgrade = received.then_some(&*name);
        cell.button.set(if received { button::FOCUSED } else { button::FREE });
        page.show_card(upgrade);
        page.light(upgrade);
        cell.show_state(&page);
    }
}

// ---- for the menu ----

impl Page {
    /// Makes the page in the menu's window, which deletes it.
    pub unsafe fn new(menu: Weak<dyn Menu>, parent: Control) -> Rc<Page> {
        let page =
            Rc::new(Page { menu, item: Cell::new(null_mut()), scheme: Cell::new(None), asked: RefCell::new(c"".into()), parts: OnceCell::new() });
        Page::build(&page, parent);
        page
    }
    /// The button that the menu hears
    pub fn repair_button(&self) -> Control {
        self.parts().repair
    }
    pub fn window(&self) -> Control {
        self.parts().window
    }
    /// The card about an upgrade goes away.
    pub unsafe fn hide_card(&self) {
        self.show_card(None);
    }
    /// `item`: null for none
    pub unsafe fn show_item(&self, item: Item, can_upgrade: bool) {
        self.set_item(item, can_upgrade);
    }
    /// As if the cell of an upgrade were clicked
    pub unsafe fn press(&self, upgrade: &CStr) {
        self.look_again();
        if let Some(place) = self.place_of(upgrade) {
            place.cell.press(self);
        }
    }
    /// The player has said yes.
    pub unsafe fn install(&self) {
        let item = self.item.get();
        if !item.is_null() {
            let asked = self.asked.borrow().clone();
            if upgrades::current().is_some_and(|all| all.install(item, &asked, false)) {
                things::told(item, &asked);
                if let Some(menu) = self.menu.upgrade() {
                    menu.installed();
                }
            }
        }
        self.look_again();
    }
    pub fn has_upgrades(&self) -> bool {
        upgrades::current().is_some()
    }
}

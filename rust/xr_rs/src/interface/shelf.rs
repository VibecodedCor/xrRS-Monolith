//! The shelves of the player's menu, where things lie in cells and are dragged from one to another: `CUIDragDropListEx`,
//! `CUIDragDropReferenceList`, `CUICellItem` with its three kinds and `CUIDragItem`, which are gone.
//!
//! An [`Icon`] shows a thing and stands for all equal ones that are stacked on it. It lies on a [`Shelf`] or in the stack of
//! another icon, which own it. All others belong to the [`Shelves`]: those that were just made, and those that were
//! taken away and not deleted. The player's menu ([`super::player_menu`]) decides what happens to a thing. Numbers are in [`super::grid`] and [`super::items`].

#![allow(clippy::missing_safety_doc)]

use super::things;
use super::grid::{look_equal, scroll, turn_back, Grid};
use super::hud::icon as on_picture;
use super::items::{addon, click, drag, quick_slot_color, same_addons, Addon, Click};
use super::own::{self, mouse, Base, Own};
use super::page::{clock, cursor, is_button_held, narrow, said, to_screen, Control, Kind, Layout, Owned, Settings};
use super::screen;
use super::shared::{OnceCell, Rc, RefCell, Weak};
use super::window_tree::Face;
use super::xml::{self, Node};
use crate::graphics::kept_shaders::xr_rs_ui_shader;
use crate::graphics::painter::xr_rs_painter_drop_shader;
use crate::items::guns;
use crate::math::color::rgba;
use crate::math::scalar::i_floor;
use crate::math::{IRect, IVec2, Rect, Vec2};
use core::cell::Cell;
use core::f32::consts::PI;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::eq;
use std::ffi::CString;

/// `CInventoryItem*`
type Item = *mut c_void;
/// `CUIActorMenu*`
/// `CInventoryOwner*`
type Owner = *mut c_void;
type Name = *const c_char;
/// Two corners on the screen and two in the picture
type Quad = [f32; 8];

// ---- what the game is asked ----

/// The class of a thing, as far as its icon cares
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Class {
    Plain,
    Ammo,
    Weapon,
}

/// What an icon has to know once
pub struct Facts {
    /// Of the settings. Equal names are the same text.
    pub section: Name,
    pub class: Class,
    /// Corner and size on the picture with all icons, in cells
    pub icon: [i32; 4],
}

/// What the bar on an icon shows
pub struct Wear {
    pub condition: f32,
    /// How often it can be used and how often it still can. 0: this does not matter.
    pub most: u8,
    pub left: u8,
}

/// An addon of a weapon
struct Fitted {
    /// On the weapon's icon, if it can be there
    at: Vec2,
    /// Such a thing fits on the weapon.
    can_be: bool,
    is_there: bool,
}
/// How an icon counts them
const ADDON: [guns::Addon; 3] = [guns::Addon::Silencer, guns::Addon::Scope, guns::Addon::Launcher];

/// What the menu hears
#[derive(Clone, Copy, PartialEq)]
pub enum Event {
    /// True: the menu has done all.
    Drop,
    /// True: it is not dragged.
    Drag,
    /// True: the menu has done all.
    DoubleClick,
    Selected,
    RightClick,
    FocusCame,
    FocusLost,
    /// The cursor is still there.
    Focused,
}

/// The menu, which decides what happens to a thing
pub(super) trait Keeper {
    unsafe fn hear(&self, what: Event, icon: &Rc<Icon>) -> bool;
    /// The thing that it is about may be thrown away.
    unsafe fn can_throw(&self) -> bool;
}

// ---- all shelves of the menu ----

/// What the shelves have in common
pub struct Shelves {
    keeper: Weak<dyn Keeper>,
    layout: Layout,
    dragged: RefCell<Option<Lifted>>,
    /// The icon on which the left button went down last
    pressed: RefCell<Weak<Icon>>,
    /// Icons that lie nowhere
    loose: RefCell<Vec<Piece>>,
}

/// An icon, whose window goes with it
struct Piece {
    icon: Rc<Icon>,
    window: Owned,
}

struct Lifted {
    drag: Rc<Drag>,
    window: Owned,
}

impl Shelves {
    unsafe fn tell(&self, what: Event, icon: &Icon) -> bool {
        let icon = icon.held();
        self.keeper.upgrade().is_some_and(|keeper| keeper.hear(what, &icon))
    }
    fn drag(&self) -> Option<Rc<Drag>> {
        self.dragged.borrow().as_ref().map(|l| l.drag.clone())
    }
    fn lay_aside(&self, piece: Piece) -> Rc<Icon> {
        let icon = piece.icon.clone();
        self.loose.borrow_mut().push(piece);
        icon
    }
    /// An icon that lies nowhere, to put it somewhere
    fn pick_up(&self, icon: &Icon) -> Piece {
        let mut loose = self.loose.borrow_mut();
        let i = loose.iter().rposition(|p| eq(&*p.icon, icon)).expect("an icon can only lie in one place");
        loose.remove(i)
    }
}

// ---- icons ----

/// A picture on that of the thing, from the settings
struct Layer {
    section: CString,
    at: Vec2,
    scale: f32,
    picture: OnceCell<Control>,
}

struct IconParts {
    window: Control,
    text: Control,
    upgrade: Control,
    upgrade_at: Vec2,
    condition: Control,
}

const ADDONS: usize = 3;

/// `CUICellItem`. It lives as long as its window.
pub struct Icon {
    me: Weak<Icon>,
    all: Weak<Shelves>,
    class: Class,
    /// Another equal one when the stack gets smaller
    item: Cell<Item>,
    section: usize,
    /// In cells, as long as it lies
    size: IVec2,
    texture: Option<CString>,
    picture: Rect,
    /// Equal ones that this one stands for. They have no stack.
    stack: RefCell<Vec<Piece>>,
    /// Where it lies, also in a stack
    on: RefCell<Weak<Shelf>>,
    /// The shelf that hears of the mouse, where it lay last by itself
    hears: RefCell<Weak<Shelf>>,
    /// The frame it was drawn in: it covers many cells, but is drawn once.
    drawn: Cell<u32>,
    is_selected: Cell<bool>,
    fits_weapon: Cell<bool>,
    is_equipped: Cell<bool>,
    is_marked: Cell<bool>,
    parts: OnceCell<IconParts>,
    color: Cell<u32>,
    lies_on_side: Cell<bool>,
    angle: Cell<f32>,
    layers: Vec<Layer>,
    addons: RefCell<[Option<Owned>; ADDONS]>,
    addons_at: [Cell<Vec2>; ADDONS],
}

fn texture_of(section: Settings) -> Option<CString> {
    section.has(c"icons_texture").then(|| section.text(c"icons_texture").to_owned())
}

/// Corner and size on the picture with icons, in cells
fn cells_of(section: Settings, as_whole: bool) -> Rect {
    let number = |line: &CStr| if as_whole { section.whole(line) as f32 } else { section.number(line) };
    Rect::new(number(c"inv_grid_x"), number(c"inv_grid_y"), number(c"inv_grid_width"), number(c"inv_grid_height"))
}

impl Icon {
    unsafe fn make(shelves: &Rc<Shelves>, item: Item) -> Piece {
        let facts = things::icon_facts(item);
        let section = Settings(CStr::from_ptr(facts.section));
        let [x, y, width, height] = facts.icon;
        let layers = (1..)
            .map_while(|i| {
                let line = |end: &str| CString::new(format!("{i}icon_layer{end}")).expect("no zero inside");
                section.has(&line("")).then(|| Layer {
                    section: section.text(&line("")).to_owned(),
                    at: Vec2::new(section.number(&line("_x")), section.number(&line("_y"))),
                    scale: section.number_if_there(&line("_scale")).unwrap_or(1.0),
                    picture: OnceCell::new(),
                })
            })
            .collect();
        let icon = Rc::new_cyclic(|me| Icon {
            me: me.clone(),
            all: Rc::downgrade(shelves),
            class: facts.class,
            item: Cell::new(item),
            section: facts.section as usize,
            size: IVec2::new(width, height),
            texture: texture_of(section),
            picture: on_picture(&Rect::new(x as f32, y as f32, width as f32, height as f32)),
            stack: RefCell::default(),
            on: RefCell::default(),
            hears: RefCell::default(),
            drawn: Cell::new(0),
            is_selected: Cell::new(false),
            fits_weapon: Cell::new(false),
            is_equipped: Cell::new(false),
            is_marked: Cell::new(false),
            parts: OnceCell::new(),
            color: Cell::new(0xffff_ffff),
            lies_on_side: Cell::new(false),
            angle: Cell::new(0.0),
            layers,
            addons: RefCell::default(),
            addons_at: Default::default(),
        });
        let held = own::window(Kind::Static, icon.clone());
        let (window, layout) = (held.0, &shelves.layout);
        let text = Control::from(layout, c"cell_item_text", Kind::Static, window);
        text.show(false);
        let upgrade = Control::from(layout, c"cell_item_upgrade", Kind::Static, window);
        let upgrade_at = upgrade.pos();
        upgrade.show(false);
        let condition = Control::from(layout, c"condition_progess_bar", Kind::Bar, window);
        condition.show(true);
        window.picture_from(icon.texture.as_deref());
        window.picture_part(icon.picture);
        if section.has(c"condition_bar") {
            condition.read(layout, section.text(c"condition_bar"));
        }
        let _ = icon.parts.set(IconParts { window, text, upgrade, upgrade_at, condition });
        if icon.class == Class::Weapon {
            icon.find_addons_places();
        }
        Piece { icon, window: held }
    }

    fn parts(&self) -> &IconParts {
        self.parts.get().expect("make fills it")
    }
    pub(super) fn held(&self) -> Rc<Icon> {
        self.me.upgrade().expect("somebody has the icon")
    }
    pub(super) fn shelf(&self) -> Option<Rc<Shelf>> {
        self.on.borrow().upgrade()
    }
    pub(super) fn others(&self) -> u32 {
        self.stack.borrow().len() as u32
    }
    fn is_same(&self, other: *const Icon) -> bool {
        eq(self, other)
    }

    // ---- stacks ----

    /// `EqualTo`: they can share a cell.
    unsafe fn equals(&self, other: &Icon) -> bool {
        let (a, b) = (self.item.get(), other.item.get());
        if self.section != other.section || !things::has_same_upgrades(a, b) {
            return false;
        }
        let looks = [a, b].map(|item| things::looks(item));
        if !look_equal(&looks[0], &looks[1]) {
            return false;
        }
        if self.class != Class::Weapon {
            return true;
        }
        let guns = [a, b].map(|item| things::gun(item));
        let looks = guns.map(|gun| gun.looks());
        let has_scope = looks.map(|look| look.can_be[0] && look.is_on[0]);
        let scope = |i: usize| has_scope[i].then(|| guns[i].addon(guns::Addon::Scope));
        same_addons(looks.map(|look| look.flags), [scope(0), scope(1)], has_scope)
    }

    unsafe fn push(&self, piece: Piece) {
        assert!(piece.icon.others() == 0, "an icon in a stack has none itself");
        self.stack.borrow_mut().push(piece);
        self.show_count();
    }

    /// The last icon leaves the stack, but as that of `needed` (none: of this one), which gets the thing of the last one.
    unsafe fn pop(&self, needed: Option<&Icon>) -> Option<Piece> {
        let last = self.stack.borrow_mut().pop()?;
        last.icon.item.swap(&needed.unwrap_or(self).item);
        self.show_count();
        *last.icon.on.borrow_mut() = Weak::new();
        Some(last)
    }

    /// `UpdateItemText`
    unsafe fn show_count(&self) {
        let text = self.parts().text;
        let (count, is_shown) = if self.class == Class::Ammo {
            let rounds = |icon: &Icon| things::rounds(icon.item.get());
            let count = self.stack.borrow().iter().fold(rounds(self), |sum, p| sum.wrapping_add(rounds(&p.icon)));
            (count.cast_signed().to_string(), true)
        } else {
            let others = self.others();
            (if others > 0 { format!("x{}", others + 1) } else { String::new() }, others > 0)
        };
        text.text(&CString::new(count).expect("a number"));
        text.show(is_shown);
    }

    // ---- looks ----

    pub(super) unsafe fn tint(&self, color: u32) {
        self.color.set(color);
        self.parts().window.tint(color);
        self.layers.iter().filter_map(|l| l.picture.get()).for_each(|c| c.tint(color));
        self.addons.borrow().iter().flatten().for_each(|c| c.0.tint(color));
    }

    /// `UpdateConditionProgressBar`
    pub(super) unsafe fn show_condition(&self) {
        let bar = self.parts().condition;
        let shelf = self.shelf().filter(|s| s.rules.get().shows_condition);
        let Some((shelf, wear)) = shelf.and_then(|shelf| Some((shelf, things::wear(self.item.get())?))) else {
            bar.show(false);
            return;
        };
        let look = shelf.grid.get().bar(self.size, bar.size().y, wear.condition, Some((wear.most, wear.left)));
        bar.bar_without(look.no_background != 0, look.portions != 0);
        bar.place(look.pos);
        bar.bar(look.progress);
        bar.show(true);
    }

    /// Puts a picture on that of the thing. `is_on_side`: this one lies on its side.
    unsafe fn lay_on(&self, picture: Control, icon: Rect, at: Vec2, scale: f32, is_on_side: bool) {
        let place = addon(&Addon {
            window: self.parts().window.size(),
            cells: Vec2::new(self.size.x as f32, self.size.y as f32),
            icon,
            at,
            scale,
            kx: narrow(),
            is_item_turned: self.lies_on_side.get() as u32,
            is_turned: is_on_side as u32,
        });
        picture.resize(place.size);
        picture.place(place.at);
        picture.picture_part(place.picture);
        picture.lay(is_on_side, self.angle.get());
    }

    unsafe fn lay_layers(&self, is_on_side: bool) {
        for layer in &self.layers {
            let section = Settings(&layer.section);
            let picture = *layer.picture.get_or_init(|| {
                let picture = Control::new(Kind::Static, self.parts().window);
                picture.picture_from(texture_of(section).as_deref());
                picture.tint(self.color.get());
                picture
            });
            self.lay_on(picture, cells_of(section, false), layer.at, layer.scale, is_on_side);
        }
    }

    unsafe fn addon(&self, which: usize) -> Fitted {
        let looks = things::gun(self.item.get()).looks();
        let i = ADDON[which] as usize;
        let [x, y] = looks.at[i].map(|at| at as f32);
        Fitted { at: Vec2::new(x, y), can_be: looks.can_be[i], is_there: looks.is_on[i] }
    }
    /// `RefreshOffset`
    unsafe fn find_addons_places(&self) {
        for (which, at) in self.addons_at.iter().enumerate() {
            let addon = self.addon(which);
            if addon.can_be {
                at.set(addon.at);
            }
        }
    }
    unsafe fn lay_addon(&self, which: usize, picture: Control, is_on_side: bool) {
        let section = said(things::gun(self.item.get()).addon(ADDON[which]));
        self.lay_on(picture, cells_of(Settings(section), true), self.addons_at[which].get(), 1.0, is_on_side);
    }
    fn shown_addon(&self, which: usize) -> Option<Control> {
        self.addons.borrow()[which].as_ref().map(|c| c.0)
    }

    unsafe fn update_addons(&self, was_on_side: bool) {
        let is_on_side = self.lies_on_side.get();
        for which in 0..ADDONS {
            let addon = self.addon(which);
            if !addon.can_be {
                continue;
            }
            let shown = self.shown_addon(which);
            if !addon.is_there {
                let old = self.addons.borrow_mut()[which].take();
                drop(old);
            } else if shown.is_none() || was_on_side != is_on_side {
                let picture = match shown {
                    Some(picture) => picture,
                    None => {
                        let new = Owned::new(Kind::Static);
                        let picture = new.0;
                        self.parts().window.attach(picture);
                        picture.picture_from(None);
                        picture.tint(self.color.get());
                        self.addons.borrow_mut()[which] = Some(new);
                        picture
                    }
                };
                self.find_addons_places();
                self.lay_addon(which, picture, is_on_side);
            }
        }
    }

    /// `OnAfterChild`: it has its place on a shelf, where things may lie on their side.
    unsafe fn placed(&self, is_on_side: bool) {
        if self.class != Class::Weapon {
            self.lay_layers(is_on_side);
            return;
        }
        for which in 0..ADDONS {
            let addon = self.addon(which);
            if let Some(picture) = self.shown_addon(which).filter(|_| addon.can_be && addon.is_there) {
                self.lay_addon(which, picture, is_on_side);
            }
        }
    }

    /// `CreateDragItem`
    unsafe fn lift(self: &Rc<Icon>) -> Lifted {
        let at = cursor();
        let mut r = self.parts().window.face().on_screen();
        if self.lies_on_side.get() {
            r = turn_back(&r, narrow(), at);
        }
        let picture = Owned::new(Kind::Static);
        let drag = Rc::new(Drag {
            icon: self.clone(),
            held_at: r.lt().sub(at),
            over: RefCell::default(),
            window: OnceCell::new(),
            throws: RefCell::default(),
            picture,
        });
        let picture = drag.picture.0;
        let window = own::window(Kind::Dragged, drag.clone());
        let _ = drag.window.set(window.0);
        window.0.attach(picture);
        window.0.place(r.lt());
        window.0.resize(r.size());
        picture.place(Vec2::ZERO);
        picture.resize(window.0.size());
        picture.icon(self.texture.as_deref(), self.picture);
        picture.tint(DRAGGED);
        for layer in &self.layers {
            let section = Settings(&layer.section);
            let on = Control::new(Kind::Static, picture);
            on.picture_from(texture_of(section).as_deref());
            self.lay_on(on, cells_of(section, false), layer.at, layer.scale, false);
            on.tint(DRAGGED);
        }
        for which in 0..ADDONS {
            if self.shown_addon(which).is_some() {
                let on = Control::new(Kind::Static, picture);
                on.picture_from(None);
                self.lay_addon(which, on, false);
                on.tint(DRAGGED);
            }
        }
        Lifted { drag, window }
    }
}

const DRAGGED: u32 = rgba(255, 255, 255, 170);

impl Own for Icon {
    unsafe fn draw(&self, base: Base) {
        self.drawn.set(clock().frame);
        base.draw();
        let mark = self.parts().upgrade;
        if self.class == Class::Weapon && mark.is_shown() {
            mark.draw(); // again, over the addons
        }
    }

    unsafe fn update(&self, base: Base) {
        let Some(shelf) = self.shelf() else { return };
        let was_on_side = self.lies_on_side.replace(shelf.grid.get().is_upright);
        if self.lies_on_side.get() {
            self.angle.set(90.0 * (PI / 180.0));
        }
        base.control().lay(self.lies_on_side.get(), self.angle.get());
        base.update();
        let parts = self.parts();
        if base.face().is_under_cursor() && shelf.client().contains(cursor()) {
            shelf.tell(Event::Focused, self);
        }
        let mut at = parts.upgrade_at;
        if self.others() > 0 {
            at.x += parts.text.size().x + 2.0;
        }
        parts.upgrade.place(at);
        parts.upgrade.show(things::has_upgrades(self.item.get()));

        self.show_condition();
        self.show_count();
        self.tint(self.color.get());
        self.lay_layers(self.lies_on_side.get());
        if self.class == Class::Weapon {
            self.update_addons(was_on_side);
        }
    }

    unsafe fn mouse(&self, _: Base, _: Vec2, action: i32) -> bool {
        let (Some(all), Some(shelf)) = (self.all.upgrade(), self.hears.borrow().upgrade()) else { return false };
        let is_held = action == mouse::MOVE && is_button_held() && self.is_same(all.pressed.borrow().as_ptr());
        let action = match action {
            mouse::LEFT_DOWN => 1,
            mouse::MOVE => 2,
            mouse::DOUBLE_CLICK => 3,
            mouse::RIGHT_DOWN => 4,
            _ => 0,
        };
        match click(action, is_held) {
            Click::Press => {
                shelf.select(self);
                *all.pressed.borrow_mut() = self.me.clone();
                return false;
            }
            Click::Drag => shelf.start_drag(self),
            Click::Use => shelf.double_clicked(self),
            Click::Menu => {
                shelf.tell(Event::RightClick, self);
            }
            Click::Forget => {
                *all.pressed.borrow_mut() = Weak::new();
                return false;
            }
        }
        true
    }

    unsafe fn focus(&self, base: Base, received: bool) {
        base.focus(received);
        let shelf = self.hears.borrow().upgrade();
        if let Some(shelf) = shelf {
            shelf.tell(if received { Event::FocusCame } else { Event::FocusLost }, self);
        }
    }
}

/// The picture of a thing under the cursor: `CUIDragItem`
struct Drag {
    icon: Rc<Icon>,
    /// Its corner from the cursor
    held_at: Vec2,
    /// The shelf under it
    over: RefCell<Weak<Shelf>>,
    window: OnceCell<Control>,
    picture: Owned,
    /// Says that it is thrown away here
    throws: RefCell<Option<Owned>>,
}

impl Drag {
    fn over(&self) -> Option<Rc<Shelf>> {
        self.over.borrow().upgrade()
    }
    /// `SetBackList`
    unsafe fn set_over(&self, shelf: Option<&Rc<Shelf>>) {
        let old = self.over();
        *self.over.borrow_mut() = shelf.map_or(Weak::new(), Rc::downgrade);
        if old.is_some_and(|s| s.kind == ShelfKind::Trash) {
            let sign = self.throws.take();
            drop(sign);
        }
        if let Some(shelf) = shelf.filter(|s| s.kind == ShelfKind::Trash) {
            if shelf.all.keeper.upgrade().is_some_and(|keeper| keeper.can_throw()) {
                let sign = Owned::new(Kind::Static);
                sign.0.resize(Vec2::new(29.0 * narrow(), 36.0));
                sign.0.stretch_picture(true);
                sign.0.picture(c"ui_inGame2_inv_trash");
                self.throws.replace(Some(sign));
            }
        }
    }
}

impl Own for Drag {
    unsafe fn mouse(&self, _: Base, _: Vec2, action: i32) -> bool {
        if action != mouse::LEFT_UP {
            return false;
        }
        let shelf = self.icon.hears.borrow().upgrade();
        if let Some(shelf) = shelf {
            shelf.dropped(&self.icon);
        }
        true
    }

    unsafe fn draw(&self, base: Base) {
        let window = base.control();
        window.place(window.pos().add(drag(window.pos(), cursor(), self.held_at)));
        base.draw();
        if let Some(sign) = self.throws.borrow().as_ref().map(|s| s.0) {
            let at = window.pos();
            sign.place(Vec2::new(at.x - sign.size().x, at.y + window.size().y));
            sign.draw();
        }
    }
}

// ---- shelves ----

/// `XrRsShelfKind`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShelfKind {
    Plain,
    /// `CUIDragDropReferenceList`: a row that shows what the quick slots are for
    Quick,
    /// What is dropped here is thrown away.
    Trash,
}

/// What the layout file says about a shelf besides its grid
#[derive(Clone, Copy, Default)]
struct Rules {
    groups: bool,
    grows: bool,
    places_by_hand: bool,
    always_scrolls: bool,
    shows_condition: bool,
    /// Columns and rows of an empty one
    start: IVec2,
    color: u32,
}

struct ShelfParts {
    window: Control,
    scroll: Control,
    /// What the icons lie on. It moves behind the shelf when that scrolls.
    floor: Owned,
}

/// `CUIDragDropListEx`. It lives as long as its window.
pub struct Shelf {
    all: Rc<Shelves>,
    kind: ShelfKind,
    me: Weak<Shelf>,
    grid: Cell<Grid>,
    rules: Cell<Rules>,
    /// Row by row, as many as the grid has. A large icon is there more than once.
    cells: RefCell<Vec<Option<Rc<Icon>>>>,
    /// All icons that lie here, in the order in which they came
    icons: RefCell<Vec<Piece>>,
    selected: RefCell<Weak<Icon>>,
    parts: OnceCell<ShelfParts>,
    /// Pictures of what the quick slots are for, also if the player has none
    signs: RefCell<Vec<Control>>,
}

/// `CUICellContainer`
struct Floor(Weak<Shelf>);

impl Own for Floor {
    unsafe fn draw(&self, _: Base) {
        if let Some(shelf) = self.0.upgrade() {
            shelf.draw_floor();
        }
    }
}

impl Shelf {
    unsafe fn make(all: &Rc<Shelves>, kind: ShelfKind, parent: Control, layout: &Layout, path: &CStr) -> Rc<Shelf> {
        assert!(layout.has(path), "XML node not found");
        let e = layout.element(path);
        let cells = xml::cells(&e);
        let [size, spacing, start] = [cells.size, cells.space, cells.count].map(|[x, y]| IVec2::new(x, y));
        let is_virtual = cells.virtual_cells != 0;
        let align = |name, start, end| match e.text(name) {
            _ if !is_virtual => 0,
            text if text.contains(&start) => 0,
            text if text.contains(&end) => 2,
            _ => 1,
        };
        let shelf = Rc::new_cyclic(|me| Shelf {
            all: all.clone(),
            kind,
            me: me.clone(),
            grid: Cell::new(Grid {
                capacity: IVec2::new(0, 0),
                cell: size,
                spacing,
                align: IVec2::new(align(c"vc_horiz_align", b'l', b'r'), align(c"vc_vert_align", b't', b'b')),
                is_upright: cells.vertical_placement != 0,
                has_one_place: is_virtual,
            }),
            rules: Cell::new(Rules {
                groups: cells.group_similar != 0,
                grows: cells.unlimited != 0,
                places_by_hand: cells.custom_placement != 0,
                always_scrolls: cells.always_show_scroll != 0,
                shows_condition: cells.condition_bar != 0,
                start,
                color: layout.color(path, 0xffff_ffff),
            }),
            cells: RefCell::default(),
            icons: RefCell::default(),
            selected: RefCell::default(),
            parts: OnceCell::new(),
            signs: RefCell::default(),
        });
        let window = own::window(Kind::Window, shelf.clone()).to_parent();
        parent.attach(window);
        let floor = own::window(Kind::Window, Rc::new(Floor(Rc::downgrade(&shelf))));
        window.attach(floor.0);
        let scroll = Control::new(Kind::ScrollBar, window);
        scroll.set_target(window);
        if xml::alignment(&e).centered != 0 {
            window.center();
        }
        let place = xml::place(&e);
        window.place(place.pos);
        window.resize(place.size);
        scroll.scroll_init(Vec2::new(window.size().x, 0.0), window.size().y);
        scroll.place(Vec2::new(scroll.pos().x - scroll.size().x, scroll.pos().y));
        let _ = shelf.parts.set(ShelfParts { window, scroll, floor });
        // The bar that always shows does so when the shelf is filled for the first time.
        let rules = shelf.rules.get();
        shelf.rules.set(Rules { always_scrolls: false, ..rules });
        shelf.resize(start);
        shelf.rules.set(rules);
        if kind == ShelfKind::Quick {
            shelf.make_signs();
        }
        shelf
    }

    fn parts(&self) -> &ShelfParts {
        self.parts.get().expect("make fills it")
    }
    fn is(&self, other: &Shelf) -> bool {
        eq(self, other)
    }

    // ---- cells ----

    fn cell(&self, at: IVec2) -> Option<Rc<Icon>> {
        let grid = self.grid.get();
        grid.has(at).then(|| self.cells.borrow()[grid.index(at)].clone()).flatten()
    }
    fn is_free(&self, at: IVec2, size: IVec2) -> bool {
        self.grid.get().is_free(at, size, |i| self.cells.borrow()[i].is_none())
    }
    fn find_free(&self, size: IVec2) -> Option<IVec2> {
        self.grid.get().find_free(size, |i| self.cells.borrow()[i].is_none())
    }
    /// `GetItemPos`: the first cell of an icon
    fn find(&self, icon: &Icon) -> Option<IVec2> {
        self.grid.get().find(|i| self.cells.borrow()[i].as_ref().is_some_and(|c| c.is_same(icon)))
    }
    /// `PickCell`: the cell at a place on the screen
    unsafe fn pick(&self, at: Vec2) -> Option<IVec2> {
        self.grid.get().pick(self.parts().floor.0.face().on_screen().lt(), at)
    }

    /// `SetCellsCapacity`: columns and rows
    unsafe fn resize(&self, capacity: IVec2) {
        let mut grid = self.grid.get();
        grid.capacity = capacity;
        self.grid.set(grid);
        self.cells.borrow_mut().resize(capacity.x.max(0) as usize * capacity.y.max(0) as usize, None);
        self.parts().floor.0.resize(grid.size());
        self.reset_scroll();
    }

    /// `ReinitScroll`
    unsafe fn reset_scroll(&self) {
        let ShelfParts { window, scroll: bar, floor } = self.parts();
        let grid = self.grid.get();
        let how = scroll(grid.size().y, window.size().y, self.rules.get().always_scrolls, grid.cell.y);
        bar.scroll_range(how.shown != 0, how.max, how.step);
        floor.0.place(Vec2::ZERO);
    }

    /// `FindFreeCell`: a shelf that grows gets more rows for it.
    unsafe fn make_room(&self, size: IVec2) -> IVec2 {
        let grows = self.rules.get().grows && self.grid.get().covered(size).x <= self.grid.get().capacity.x;
        loop {
            if let Some(at) = self.find_free(size) {
                return at;
            }
            if !grows {
                break;
            }
            let capacity = self.grid.get().capacity;
            self.resize(IVec2::new(capacity.x, capacity.y + 1));
        }
        self.compact();
        self.find_free(size).expect("there are no free room to place item")
    }

    // ---- what lies here ----

    fn all_icons(&self) -> Vec<Rc<Icon>> {
        self.icons.borrow().iter().map(|p| p.icon.clone()).collect()
    }

    /// `AddSimilar`: an equal icon stands for this one too.
    unsafe fn stack(&self, icon: &Rc<Icon>) -> bool {
        let lies_alone = |icon: &Icon| things::lies_alone(icon.item.get());
        if !self.rules.get().groups || icon.others() > 0 || lies_alone(icon) {
            return false;
        }
        let same = self.icons.borrow().iter().map(|p| &p.icon).find(|i| !i.is_same(&**icon) && i.equals(icon) && !lies_alone(i)).cloned();
        let Some(same) = same else { return false };
        same.push(self.all.pick_up(icon));
        *icon.on.borrow_mut() = self.me.clone();
        true
    }

    /// `PlaceItemAtPos`, and it belongs to this shelf.
    unsafe fn lay(&self, icon: &Rc<Icon>, at: IVec2) {
        let (grid, parts) = (self.grid.get(), self.parts());
        let size = grid.covered(icon.size);
        assert!(grid.has(at) && grid.has(IVec2::new(at.x + size.x - 1, at.y + size.y - 1)), "an icon would stand out of its shelf");
        for y in at.y..at.y + size.y {
            let from = grid.index(IVec2::new(at.x, y));
            self.cells.borrow_mut()[from..from + size.x as usize].fill(Some(icon.clone()));
        }
        let (pos, size) = grid.place(at, icon.size, parts.window.size());
        let window = icon.parts().window;
        window.resize(size);
        window.place(pos);
        parts.floor.0.attach(window);
        let piece = self.all.pick_up(icon);
        self.icons.borrow_mut().push(piece);
        icon.placed(grid.is_upright);
        window.set_target(parts.window);
        *icon.on.borrow_mut() = self.me.clone();
        *icon.hears.borrow_mut() = self.me.clone();
    }

    /// `SetItem`: wherever there is room
    unsafe fn put(&self, icon: &Rc<Icon>) {
        if self.stack(icon) {
            return;
        }
        let at = self.make_room(icon.size);
        self.put_in(icon, at);
    }
    unsafe fn put_in(&self, icon: &Rc<Icon>, at: IVec2) {
        if self.kind == ShelfKind::Quick {
            let sign = self.signs.borrow()[at.x as usize];
            sign.icon(icon.texture.as_deref(), icon.picture);
            sign.tint(quick_slot_color(true, true));
            if !self.cell(at).is_some_and(|old| old.is_same(&**icon)) {
                self.lay(icon, at);
            }
            return;
        }
        assert!(self.is_free(at, icon.size), "there is something in this cell");
        self.lay(icon, at);
    }
    /// At this place on the screen, if there is room
    unsafe fn put_at(&self, icon: &Rc<Icon>, place: Vec2) {
        if self.kind != ShelfKind::Quick && self.stack(icon) {
            return;
        }
        match self.pick(place) {
            Some(at) if self.is_free(at, icon.size) => self.put_in(icon, at),
            Some(at) if self.kind == ShelfKind::Quick => {
                if let Some(old) = self.cell(at) {
                    self.take(&old, false);
                    self.put_in(icon, at);
                }
            }
            None if self.kind == ShelfKind::Quick => {}
            _ => self.put(icon),
        }
    }

    /// `RemoveItem`: one of a stack, or with `whole` the icon that stands for it with all others. A quick slot forgets what
    /// it was for, and nobody gets the icon.
    pub(super) unsafe fn take(&self, icon: &Rc<Icon>, whole: bool) -> Option<Rc<Icon>> {
        if self.kind == ShelfKind::Quick {
            let slot = self.find(icon).expect("it is not in a quick slot").x as u32;
            self.clear_quick(slot);
            self.take_out(icon, whole);
            return None;
        }
        Some(self.take_out(icon, whole))
    }
    unsafe fn take_out(&self, icon: &Rc<Icon>, whole: bool) -> Rc<Icon> {
        let holder = self.icons.borrow().iter().map(|p| &p.icon).find(|i| i.stack.borrow().iter().any(|p| Rc::ptr_eq(&p.icon, icon))).cloned();
        let one = match holder {
            Some(holder) => holder.pop(Some(icon)),
            None if !whole => icon.pop(None),
            None => None,
        };
        if let Some(one) = one {
            return self.all.lay_aside(one);
        }
        for cell in self.cells.borrow_mut().iter_mut().filter(|c| c.as_ref().is_some_and(|c| Rc::ptr_eq(c, icon))) {
            *cell = None;
        }
        let i = self.icons.borrow().iter().position(|p| Rc::ptr_eq(&p.icon, icon)).expect("it does not lie on this shelf");
        let piece = self.icons.borrow_mut().remove(i);
        *icon.on.borrow_mut() = Weak::new();
        self.parts().floor.0.detach(piece.window.0);
        self.all.lay_aside(piece)
    }

    /// `ClearItems`
    unsafe fn empty(&self, delete: bool) {
        self.cells.borrow_mut().fill(None);
        loop {
            let last = self.icons.borrow_mut().pop();
            let Some(piece) = last else { return };
            *piece.icon.on.borrow_mut() = Weak::new();
            self.parts().floor.0.detach(piece.window.0);
            if !delete {
                while let Some(one) = piece.icon.pop(None) {
                    self.all.lay_aside(one);
                }
                self.all.lay_aside(piece);
            }
        }
    }
    /// `ClearAll`
    pub(super) unsafe fn clear(&self, delete: bool) {
        self.let_go();
        self.empty(delete);
        *self.selected.borrow_mut() = Weak::new();
        self.parts().floor.0.place(Vec2::ZERO);
        self.resize(self.rules.get().start);
    }
    /// `Compact`: puts everything there again. What was in stacks is lost until the shelf is filled anew.
    unsafe fn compact(&self) {
        let icons = self.all_icons();
        self.clear(false);
        for icon in &icons {
            self.put(icon);
        }
    }
    /// `CanSetItem`
    unsafe fn has_room(&self, size: IVec2) -> bool {
        self.find_free(size).is_some() || {
            self.compact();
            self.find_free(size).is_some()
        }
    }

    // ---- the mouse ----

    /// The menu only hears of the bin what is dropped from there.
    unsafe fn tell(&self, what: Event, icon: &Icon) -> bool {
        (self.kind != ShelfKind::Trash || what == Event::Drop) && self.all.tell(what, icon)
    }

    unsafe fn select(&self, icon: &Icon) {
        *self.selected.borrow_mut() = icon.me.clone();
        self.tell(Event::Selected, icon);
    }

    unsafe fn start_drag(&self, icon: &Icon) {
        self.select(icon);
        if !icon.is_same(self.selected.borrow().as_ptr()) || self.tell(Event::Drag, icon) {
            return;
        }
        assert!(self.all.dragged.borrow().is_none(), "something is dragged already");
        let lifted = icon.held().lift();
        let window = lifted.window.0;
        self.all.dragged.replace(Some(lifted));
        self.menu().capture(window, true);
    }
    fn menu(&self) -> Control {
        // SAFETY: the parts live as long as the shelf
        Control::of(Kind::Window, unsafe { self.parts().window.face().parent() })
    }

    /// `DestroyDragItem`: only if it is from here
    pub(super) unsafe fn let_go(&self) {
        let is_from_here = |l: &&Lifted| l.drag.icon.is_same(self.selected.borrow().as_ptr());
        let window = self.all.dragged.borrow().as_ref().filter(is_from_here).map(|l| l.window.0);
        if let Some(window) = window {
            self.menu().capture(window, false);
            let old = self.all.dragged.take();
            drop(old);
        }
    }

    unsafe fn dropped(&self, icon: &Rc<Icon>) {
        self.select(icon);
        if self.tell(Event::Drop, icon) {
            self.let_go();
            return;
        }
        let (from, to) = (icon.shelf(), self.all.drag().and_then(|d| d.over()));
        if self.kind == ShelfKind::Quick && !matches!((&from, &to), (Some(from), Some(to)) if !from.is(to)) {
            self.swap_quick(icon);
            return;
        }
        if let (Some(from), Some(to)) = (from, to) {
            let is_inside = from.is(&to);
            if !is_inside || self.rules.get().places_by_hand {
                if let Some(icon) = from.take(icon, is_inside) {
                    while let Some(one) = icon.pop(None) {
                        to.put_at(&self.all.lay_aside(one), cursor());
                    }
                    to.put_at(&icon, cursor());
                }
            }
        }
        self.let_go();
    }

    unsafe fn double_clicked(&self, icon: &Icon) {
        if self.kind == ShelfKind::Quick {
            return; // the signs above hear it
        }
        self.select(icon);
        if things::is_control_held() {
            for _ in 0..icon.others() {
                self.tell(Event::DoubleClick, icon);
            }
        }
        if !self.tell(Event::DoubleClick, icon) {
            if let Some(shelf) = icon.shelf().filter(|s| s.rules.get().places_by_hand) {
                if let Some(icon) = shelf.take(&icon.held(), true) {
                    shelf.put(&icon);
                }
            }
        }
        self.let_go();
    }

    // ---- how it is drawn ----

    /// `GetClientArea`: without the scroll bar
    unsafe fn client(&self) -> Rect {
        let ShelfParts { window, scroll, .. } = self.parts();
        let mut r = window.face().on_screen();
        if scroll.is_shown() || self.rules.get().always_scrolls {
            r.x2 -= scroll.size().x;
        }
        r
    }

    unsafe fn draw_floor(&self) {
        let grid = self.grid.get();
        if grid.capacity.x == 0 || grid.capacity.y == 0 {
            return;
        }
        let clip = self.client();
        let parts = self.parts();
        let range = grid.visible(parts.scroll.scroll_at(), &clip);
        let (corner, size, gap) = (parts.floor.0.face().on_screen().lt(), grid.cell, grid.spacing);
        let on = OnScreen {
            // The spacing counts twice for the rows above
            at: to_screen(Vec2::new(
                corner.x + (range.x1 * (size.x + gap.x + gap.x)) as f32,
                corner.y + (range.y1 * (size.y + gap.y + gap.y)) as f32,
            )),
            cell: to_screen(Vec2::new(size.x as f32, size.y as f32)),
            gap: to_screen(Vec2::new(gap.x as f32, gap.y as f32)),
        };
        let (quads, seen) = self.look(&range, &on);
        let shader = xr_rs_ui_shader(c"hud\\fog_of_war".as_ptr(), c"ui\\ui_grid".as_ptr(), true);
        screen::draw_quads(shader, &quads, self.rules.get().color, &clip);
        for icon in seen {
            if icon.drawn.get() != clock().frame {
                icon.parts().window.draw();
            }
        }
        screen::end_part();
        xr_rs_painter_drop_shader(shader);
    }

    /// The pictures of the cells in `range`, and the icons there, column by column. An icon may come more than once.
    fn look(&self, range: &IRect, on: &OnScreen) -> (Vec<Quad>, Vec<Rc<Icon>>) {
        // On the middle of a pixel
        let edge = |x: f32| i_floor(x) as f32 - 0.5;
        let (mut quads, mut seen) = (Vec::new(), Vec::<Rc<Icon>>::new());
        for x in range.x1..=range.x2 {
            let left = on.at.x + on.cell.x * (x - range.x1) as f32 + on.gap.x * (x - range.x1) as f32;
            for y in range.y1..=range.y2 {
                let top = on.at.y + on.cell.y * (y - range.y1) as f32 + on.gap.y * (y - range.y1) as f32;
                let icon = self.cell(IVec2::new(x, y));
                let picture = icon.as_ref().map_or(0.0, |i| i.background()) * 0.25;
                quads.push([edge(left), edge(top), edge(left + on.cell.x), edge(top + on.cell.y), picture, 0.0, picture + 0.25, 1.0]);
                if let Some(icon) = icon.filter(|i| !seen.last().is_some_and(|last| Rc::ptr_eq(last, i))) {
                    seen.push(icon);
                }
            }
        }
        (quads, seen)
    }

    // ---- quick slots ----

    /// `Initialize`
    unsafe fn make_signs(&self) {
        let grid = self.grid.get();
        for i in 0..grid.capacity.x {
            let sign = Control::new(Kind::Static, self.parts().window);
            sign.place(Vec2::new(((grid.cell.x + grid.spacing.x) * i) as f32, 0.0));
            sign.resize(Vec2::new(grid.cell.x as f32, grid.cell.y as f32));
            sign.set_target(self.parts().window);
            self.signs.borrow_mut().push(sign);
        }
    }
    unsafe fn clear_quick(&self, slot: u32) {
        things::set_quick(slot, c"");
        self.tint_sign(slot, false, false);
    }
    unsafe fn tint_sign(&self, slot: u32, is_set: bool, is_owned: bool) {
        let sign = self.signs.borrow()[slot as usize];
        sign.tint(quick_slot_color(is_set, is_owned));
    }

    /// `ReloadReferences`: shows what the slots are for
    pub(super) unsafe fn reload_quick(&self, owner: Owner) {
        if owner.is_null() {
            return;
        }
        self.let_go();
        self.empty(true);
        *self.selected.borrow_mut() = Weak::new();
        for slot in 0..self.grid.get().capacity.x {
            let name = things::quick(slot as u32);
            if name.is_empty() {
                self.tint_sign(slot as u32, false, false);
                continue;
            }
            let item = things::owned(owner, &name);
            if item.is_null() {
                let section = Settings(&name);
                let sign = self.signs.borrow()[slot as usize];
                sign.icon(texture_of(section).as_deref(), on_picture(&cells_of(section, false)));
                self.tint_sign(slot as u32, true, false);
            } else {
                let icon = self.all.lay_aside(Icon::make(&self.all, item));
                self.put_in(&icon, IVec2::new(slot, 0));
            }
        }
    }

    /// A thing from a quick slot was dropped here or beside all shelves.
    unsafe fn swap_quick(&self, icon: &Icon) {
        let player = things::player_class();
        if let (false, Some(to), Some(from)) = (player.is_null(), self.pick(cursor()), self.find(icon)) {
            let [to, from] = [to.x as u32, from.x as u32];
            let old = things::quick(to);
            things::set_quick(to, &things::quick(from));
            things::set_quick(from, &old);
            self.reload_quick(player);
            return;
        }
        self.let_go();
    }

    /// A double click on its sign empties a slot.
    unsafe fn sign_clicked(&self, slot: u32) {
        let player = things::player_class();
        if !player.is_null() && !things::owned(player, &things::quick(slot)).is_null() {
            if let Some(icon) = self.cell(IVec2::new(slot as i32, 0)) {
                self.take_out(&icon, false);
            }
        }
        self.clear_quick(slot);
    }
}

impl Icon {
    /// Which of the four pictures is behind it
    fn background(&self) -> f32 {
        if self.is_marked.get() {
            2.0
        } else if self.is_selected.get() {
            1.0
        } else if self.fits_weapon.get() {
            3.0
        } else if self.is_equipped.get() {
            2.0
        } else {
            0.0
        }
    }
}

/// Where the first cell is on the screen, how large one is and how far they are apart
struct OnScreen {
    at: Vec2,
    cell: Vec2,
    gap: Vec2,
}

impl Own for Shelf {
    unsafe fn update(&self, base: Base) {
        base.update();
        let Some(drag) = self.all.drag() else { return };
        let over = drag.over();
        if base.face().on_screen().contains(cursor()) {
            if over.is_none() {
                drag.set_over(self.me.upgrade().as_ref());
            }
        } else if over.is_some_and(|s| s.is(self)) {
            drag.set_over(None);
        }
    }

    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        let was_for_us = base.mouse(at, action);
        let bar = self.parts().scroll;
        if bar.is_shown() && (action == mouse::WHEEL_DOWN || action == mouse::WHEEL_UP) {
            for _ in 0..4 {
                bar.scroll_step(action == mouse::WHEEL_DOWN);
            }
            return true;
        }
        was_for_us
    }

    unsafe fn hear(&self, _: Base, from: Face, what: i32, _: *mut c_void) {
        let Some(parts) = self.parts.get() else { return };
        if what == own::SCROLLED && from == parts.scroll.face() {
            let floor = parts.floor.0;
            floor.place(Vec2::new(floor.pos().x, -parts.scroll.scroll_at() as f32));
        }
        if what == mouse::DOUBLE_CLICK {
            let slot = self.signs.borrow().iter().position(|s| s.face() == from);
            if let Some(slot) = slot {
                self.sign_clicked(slot as u32);
            }
        }
    }
}

impl Drop for Shelf {
    fn drop(&mut self) {
        if self.parts.get().is_some() {
            // SAFETY: its window goes after it
            unsafe { self.let_go() }
        }
    }
}

// ---- for the menu ----

impl Shelves {
    pub(super) unsafe fn new(keeper: Weak<dyn Keeper>) -> Rc<Shelves> {
        Rc::new(Shelves {
            keeper,
            layout: Layout::open(c"actor_menu_item.xml"),
            dragged: RefCell::default(),
            pressed: RefCell::default(),
            loose: RefCell::default(),
        })
    }
    /// The icon that is dragged
    pub(super) fn dragged(&self) -> Option<Rc<Icon>> {
        self.drag().map(|d| d.icon.clone())
    }
    /// The shelf under it
    pub(super) fn over(&self) -> Option<Rc<Shelf>> {
        self.drag().and_then(|d| d.over())
    }
    /// In `parent`, which deletes it, as an element of the layout file has it
    pub(super) unsafe fn shelf(self: &Rc<Self>, kind: ShelfKind, parent: Control, layout: &Layout, path: &CStr) -> Rc<Shelf> {
        Shelf::make(self, kind, parent, layout, path)
    }
    /// An icon that lies nowhere yet
    pub(super) unsafe fn icon(self: &Rc<Self>, thing: Item) -> Rc<Icon> {
        self.lay_aside(Icon::make(self, thing))
    }
    /// Deletes an icon that lies nowhere.
    pub(super) unsafe fn discard(&self, icon: &Icon) {
        let piece = self.pick_up(icon);
        drop(piece);
    }
}

impl Shelf {
    pub(super) fn window(&self) -> Control {
        self.parts().window
    }
    /// Without those in stacks
    pub(super) fn icons(&self) -> Vec<Rc<Icon>> {
        self.all_icons()
    }
    pub(super) fn count(&self) -> usize {
        self.icons.borrow().len()
    }
    pub(super) fn first(&self) -> Option<Rc<Icon>> {
        self.icons.borrow().first().map(|p| p.icon.clone())
    }
    /// Not in a stack
    pub(super) fn holds(&self, icon: &Icon) -> bool {
        self.icons.borrow().iter().any(|p| p.icon.is_same(icon))
    }
    /// Of the cell under the cursor
    pub(super) unsafe fn pointed_column(&self) -> Option<i32> {
        self.pick(cursor()).map(|at| at.x)
    }
    /// The icon under the cursor
    pub(super) unsafe fn pointed(&self) -> Option<Rc<Icon>> {
        self.pick(cursor()).and_then(|at| self.cell(at))
    }
    /// An icon that lies somewhere already stays there.
    pub(super) unsafe fn add(&self, icon: &Rc<Icon>, at_cursor: bool) {
        if icon.shelf().is_some() {
            return;
        }
        if at_cursor {
            self.put_at(icon, cursor());
        } else {
            self.put(icon);
        }
    }
    pub(super) unsafe fn has_room_for(&self, icon: &Icon) -> bool {
        self.has_room(icon.size)
    }
    pub(super) fn columns(&self) -> i32 {
        self.grid.get().capacity.x
    }
    pub(super) unsafe fn set_size(&self, columns: i32, rows: i32) {
        self.resize(IVec2::new(columns, rows));
    }
    /// Nothing lies there any more that is lit for a weapon.
    pub(super) fn darken(&self) {
        self.icons.borrow().iter().for_each(|p| p.icon.fits_weapon.set(false));
    }
}

impl Icon {
    pub(super) fn window(&self) -> Control {
        self.parts().window
    }
    pub(super) fn thing(&self) -> Item {
        self.item.get()
    }
    /// The others in its stack
    pub(super) fn stacked(&self) -> Vec<Rc<Icon>> {
        self.stack.borrow().iter().map(|p| p.icon.clone()).collect()
    }
    /// Takes one out of its stack, which lies nowhere then.
    pub(super) unsafe fn take_one(&self) -> Option<Rc<Icon>> {
        let (all, one) = (self.all.upgrade()?, self.pop(None)?);
        Some(all.lay_aside(one))
    }
    /// The cursor is on it.
    pub(super) fn select(&self, on: bool) {
        self.is_selected.set(on);
    }
    pub(super) fn light(&self) {
        self.fits_weapon.set(true);
    }
    pub(super) fn mark_equipped(&self, on: bool) {
        self.is_equipped.set(on);
    }
    /// It is the one that is shown with its upgrades.
    pub(super) fn mark_upgraded(&self, on: bool) {
        self.is_marked.set(on);
    }
}

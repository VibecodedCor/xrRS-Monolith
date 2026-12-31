//! The pictures of marks on the maps: spots, the arrows that point to them, and what is around them. They were `CMapSpot`,
//! `CMapSpotPointer`, `CMiniMapSpot` and `CComplexMapSpot`, and are `CUIStatic`s for C++ and scripts.

use super::map::{floor, is_click};
use super::map_doors::{self};
use super::native::{self, map_face, Shader};
use super::map_marks::Mark;
use super::own::{mouse, window, Base, Own, RIGHT_BUTTON};
use super::page::Kind as Class;
use super::page::{clock, cursor, is_wide, joined, narrow, Control, Layout, Owned};
use super::pda;
use super::shared::{OnceCell, Rc, RefCell, Weak};
use super::window_tree::Face;
use super::xml::Node;
use crate::math::{Rect, Vec2};
use core::cell::Cell;
use core::ffi::CStr;
use core::ptr::null_mut;
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::Mutex;

/// What a spot tells the map that it is on, of `EUIMessages`
pub mod told {
    pub const SHOW_HINT: i32 = 84;
    pub const HIDE_HINT: i32 = 85;
    pub const CHOOSE: i32 = 86;
    pub const OPEN_MENU: i32 = 88;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    /// It points to a spot that is not in view.
    Arrow,
    /// With other pictures for what is above or below the player
    Minimap,
    /// Of a task: with icons around it and the time that is left
    Task,
}

/// As [`floor`] counts them
const LEVEL: usize = 0;
const BELOW: usize = 1;
const ABOVE: usize = 2;
/// In this order they are read, so the usual one is the last.
const ICONS: [(usize, &CStr); 3] = [(ABOVE, c"texture_above"), (BELOW, c"texture_below"), (LEVEL, c"texture")];

/// One of the pictures of a `Minimap` spot
#[derive(Default)]
struct Icon {
    texture: RefCell<CString>,
    part: Cell<Rect>,
    shader: RefCell<Shader>,
}

/// What a `Task` spot has around it
#[derive(Default)]
struct Around {
    /// With their places and sizes when the spot is as large as in the layout
    parts: RefCell<Vec<(Control, Vec2, Vec2)>>,
    clock: Cell<Option<Control>>,
    until: Cell<u64>,
    /// Since the text was written, in ms
    passed: Cell<u32>,
}

/// A picture of a mark. Nothing is borrowed while a control is called.
pub struct Spot {
    mark: Weak<Mark>,
    kind: Kind,
    window: OnceCell<Owned>,
    border: Cell<Option<Control>>,
    /// Its size follows the zoom of the map.
    scales: Cell<bool>,
    /// Between these. If it does not scale, it is only there above the first
    bounds: Cell<Vec2>,
    /// As in the layout
    size: Cell<Vec2>,
    /// Those with higher ones are in front.
    layer: Cell<i32>,
    /// Where the left button went down. Moving the map starts the same way, so it only counts as a click if the cursor stays there.
    pressed: Cell<Option<Vec2>>,
    icons: [Icon; 3],
    around: Around,
}

/// All that there are, by their windows
struct Known(HashMap<usize, Weak<Spot>>);
unsafe impl Send for Known {}
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

fn known<R>(ask: impl FnOnce(&mut HashMap<usize, Weak<Spot>>) -> R) -> R {
    ask(&mut KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| Known(HashMap::new())).0)
}

/// The spot that this window is, if it is one
pub fn spot_of(window: Face) -> Option<Rc<Spot>> {
    known(|all| all.get(&(window.as_ptr() as usize)).and_then(Weak::upgrade))
}

/// The control asks this one, which would hold the control else.
struct Asked(Weak<Spot>);

impl Drop for Spot {
    fn drop(&mut self) {
        if let Some(window) = self.window.get() {
            known(|all| all.remove(&(window.0.face().as_ptr() as usize)));
        }
    }
}

impl Spot {
    pub unsafe fn new(mark: &Rc<Mark>, kind: Kind) -> Rc<Spot> {
        let spot = Rc::new(Spot {
            mark: Rc::downgrade(mark),
            kind,
            window: OnceCell::new(),
            border: Cell::default(),
            scales: Cell::default(),
            bounds: Cell::new(Vec2::new(-1.0, -1.0)),
            size: Cell::default(),
            layer: Cell::default(),
            pressed: Cell::default(),
            icons: Default::default(),
            around: Around::default(),
        });
        let window = window(Class::Static, Rc::new(Asked(Rc::downgrade(&spot))));
        known(|all| all.insert(window.0.face().as_ptr() as usize, Rc::downgrade(&spot)));
        let _ = spot.window.set(window);
        spot
    }

    pub fn control(&self) -> Control {
        self.window.get().expect("it was made with one").0
    }
    /// None when it is deleted together with it
    pub fn mark(&self) -> Option<Rc<Mark>> {
        self.mark.upgrade()
    }
    pub fn layer(&self) -> i32 {
        self.layer.get()
    }

    /// `Load`. When it is read again, what is in it comes once more.
    pub unsafe fn read(&self, file: &Layout, path: &CStr) {
        let c = self.control();
        c.read(file, path);
        if !turns(c) {
            c.set_width(c.size().x * narrow());
            c.stretch_picture(true);
        }
        let look = file.element(path);
        self.scales.set(look.int(c"scale", 0) == 1);
        let most = if self.scales.get() { look.float(c"scale_max", -1.0) } else { self.bounds.get().y };
        let bounds = Vec2::new(look.float(c"scale_min", -1.0), most);
        self.bounds.set(bounds);
        assert!(!self.scales.get() || bounds.x > 0.0 && bounds.y > 0.0, "a mark that scales needs its limits: {path:?}");
        self.layer.set(look.int(c"location_level", 0));
        self.size.set(c.size());

        let border = joined(&[path.to_bytes(), b":static_border"], 512);
        if file.has(&border) {
            let border = Control::from(file, &border, Class::Static, c);
            self.border.set(Some(border));
            border.show(false);
            if !turns(c) {
                border.set_width(border.size().x * narrow());
                if is_wide() {
                    border.picture_offset(Vec2::new(1.0, 0.0));
                } else {
                    border.set_height(border.size().y * narrow());
                }
                border.stretch_picture(true);
            }
        }
        match self.kind {
            Kind::Minimap => self.read_icons(file, path),
            Kind::Task => self.read_around(file, path),
            _ => (),
        }
    }

    pub unsafe fn show_border(&self, shown: bool) {
        if let Some(border) = self.border.get() {
            border.show(shown);
        }
    }
    pub unsafe fn swing_again(&self) {
        map_face::swing_again(self.control().face());
    }

    /// The zoom of the map has changed.
    pub unsafe fn follow_zoom(&self, zoom: f32) {
        let bounds = self.bounds.get();
        if self.scales.get() {
            self.control().resize(self.size.get().mul(super::map::spot_scale(zoom, bounds.x, bounds.y)));
        } else if bounds.x > 0.0 {
            self.control().face().set_shown(bounds.x < zoom);
        }
    }

    // ---- on the minimap ----

    unsafe fn read_icons(&self, file: &Layout, path: &CStr) {
        let c = self.control();
        let (part, whole) = (map_face::part(c.face()), file.element(path));
        for (icon, name) in ICONS {
            let look = file.element(&joined(&[path.to_bytes(), b":", name.to_bytes()], 256));
            if look.is_none() {
                continue;
            }
            let texture = file.words_of(look).unwrap_or_default();
            self.set_icon(icon, texture, None, true);
            // A file has no part of its own.
            if texture.to_bytes().contains(&b'\\') {
                let own = |name| look.float(name, whole.float(name, 0.0));
                let (x, y) = (look.float(c"x", 0.0), look.float(c"y", 0.0));
                self.icons[icon].part.set(Rect::new(x, y, x + own(c"width"), y + own(c"height")));
            }
        }
        map_face::show_part(c.face(), part);
    }

    /// Also shows it.
    unsafe fn set_icon(&self, which: usize, texture: &CStr, shader: Option<&CStr>, with_part: bool) {
        let (icon, c) = (&self.icons[which], self.control());
        *icon.texture.borrow_mut() = texture.into();
        let shader = map_face::load_icon(c.face(), texture, shader);
        if with_part {
            icon.part.set(map_face::part(c.face()));
        }
        icon.shader.replace(shader);
    }

    /// All icons are drawn with the shader of the screen that they are on.
    pub unsafe fn set_shader(&self, shader: &CStr) {
        for (icon, _) in ICONS {
            let texture = self.icons[icon].texture.borrow().clone();
            if !texture.is_empty() {
                self.set_icon(icon, &texture, Some(shader), false);
            }
        }
        map_face::show_part(self.control().face(), self.icons[LEVEL].part.get());
    }
    pub unsafe fn set_picture(&self, texture: &CStr, shader: &CStr) {
        self.set_icon(LEVEL, texture, Some(shader), true);
    }
    /// For what is above and below the player. None: as it was
    pub unsafe fn set_heights(&self, above: Option<&CStr>, below: Option<&CStr>, shader: &CStr) {
        for (icon, texture) in [(ABOVE, above), (BELOW, below)] {
            if let Some(texture) = texture {
                self.set_icon(icon, texture, Some(shader), true);
            }
        }
        self.use_icon(LEVEL);
    }
    unsafe fn use_icon(&self, which: usize) {
        let (icon, face) = (&self.icons[which], self.control().face());
        let shader = icon.shader.borrow().clone();
        if shader.is_there() {
            map_face::use_shader(face, &shader);
        }
        map_face::show_part(face, icon.part.get());
    }

    /// Which picture shows depends on how high it is.
    unsafe fn look_how_high(&self) {
        let Some(eyes) = map_doors::eyes() else { return };
        if [ABOVE, BELOW].iter().all(|&i| self.icons[i].shader.borrow().is_there()) {
            if let Some(mark) = self.mark() {
                self.use_icon(floor(eyes.at.y, mark.in_world().y) as usize);
            }
        }
    }

    // ---- of a task ----

    unsafe fn read_around(&self, file: &Layout, path: &CStr) {
        let c = self.control();
        file.within(file.element(path), || {
            let make = |name: &CStr| {
                let part = Control::from(file, name, Class::Static, c);
                self.around.parts.borrow_mut().push((part, part.pos(), part.size()));
                part
            };
            make(c"left_icon");
            make(c"right_icon");
            let top = make(c"top_icon");
            top.stretch_picture(true);
            top.set_width(top.size().x * narrow());
            if !is_wide() {
                top.set_height(top.size().y * narrow());
            }
            self.around.clock.set(Some(make(c"timer")));
        });
    }

    /// What is around it keeps its place on the picture.
    unsafe fn scale_around(&self, size: Vec2) {
        let whole = self.size.get();
        if self.kind != Kind::Task || whole.x == 0.0 || whole.y == 0.0 {
            return;
        }
        let k = size.x / whole.x;
        let parts = self.around.parts.borrow().clone();
        for (part, at, size) in parts {
            part.place(at.mul(k));
            part.resize(size.mul(k));
        }
        if let Some(clock) = self.around.clock.get() {
            clock.place(Vec2::new(0.5 * (self.control().size().x - clock.size().x), clock.pos().y));
        }
    }

    /// `until`: the game's clock in ms, 0 for no end
    pub unsafe fn set_timer(&self, until: u64) {
        self.around.until.set(until);
        if let Some(clock) = self.around.clock.get() {
            clock.show(until != 0);
        }
    }

    unsafe fn update_timer(&self) {
        const PERIOD: i32 = 310;
        let around = &self.around;
        let Some(shown) = around.clock.get() else { return };
        around.passed.set(around.passed.get().wrapping_add(clock().step));
        let (now, until) = (native::game_time(), around.until.get());
        if around.passed.get() as i32 > PERIOD {
            around.passed.set(0);
            if now <= until && until != 0 {
                shown.text(pda::time_text(until - now, pda::time_to::MINUTES, b':', false).as_text());
            }
        }
        shown.show(shown.size().x > 5.0 && now < until);
    }
}

unsafe fn turns(c: Control) -> bool {
    super::map_view::stand(c.face()).turns != 0
}

impl Own for Asked {
    unsafe fn draw(&self, base: Base) {
        if let Some(spot) = self.0.upgrade().filter(|s| s.kind == Kind::Minimap) {
            spot.look_how_high();
        }
        base.draw();
    }

    unsafe fn update(&self, base: Base) {
        const DELAY: u32 = 500;
        base.update();
        let face = base.face();
        if face.is_under_cursor() && clock().now > face.focus_time().wrapping_add(DELAY) {
            base.control().tell_target(told::SHOW_HINT, null_mut());
        }
        if let Some(spot) = self.0.upgrade().filter(|s| s.kind == Kind::Task) {
            spot.update_timer();
        }
    }

    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        if let Some(spot) = self.0.upgrade() {
            if action == mouse::LEFT_DOWN {
                spot.pressed.set(Some(cursor())); // the map has to hear of it too
            } else if action == mouse::LEFT_UP && spot.pressed.take().is_some_and(|down| is_click(down, cursor())) {
                base.control().tell_target(told::CHOOSE, null_mut());
                return true;
            }
        }
        base.mouse(at, action)
    }

    unsafe fn press(&self, base: Base, button: i32) -> bool {
        let opens = button == RIGHT_BUTTON;
        if opens {
            base.control().tell_target(told::OPEN_MENU, null_mut());
        }
        opens
    }

    unsafe fn focus(&self, base: Base, received: bool) {
        if let (false, Some(spot)) = (received, self.0.upgrade()) {
            spot.pressed.set(None);
        }
        base.focus(received);
        if !received {
            base.control().tell_target(told::HIDE_HINT, null_mut());
        }
    }

    unsafe fn resized(&self, _: Base, size: Vec2) {
        if let Some(spot) = self.0.upgrade() {
            spot.scale_around(size);
        }
    }
}

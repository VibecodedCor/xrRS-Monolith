//! The maps on which marks are: the global one in the PDA, those of the levels in it, the minimap, and the one in the minimap of scripts.
//! They were `CUICustomMap`, `CUIGlobalMap`, `CUILevelMap` and `CUIMiniMap`, and are `CUIStatic`s. The sums are in [`super::map`].

use super::map::{self, circle, Corner, Map};
use super::map_doors::{game_ini, ini_here, ini_of, level as here, Section};
use super::native::{self, map_face};
use super::screen::{self, font, pixels};
use crate::game_settings::pda_show_map_labels;
use crate::text_and_console::settings;
pub use super::native::map_face::stand;
use super::map_marks;
use super::map_spot::{spot_of, told};
use super::map_state::{Level, State};
use super::map_window::MapWindow;
use super::own::{mouse, window, Base, Own};
use super::page::{clipped, is_button_held, narrow, translated, Control, Kind, Owned};
use super::shared::{OnceCell, Rc, RefCell, Weak};
use super::window_tree::Face;
use crate::math::{Rect, Vec2, Vec3};
use core::cell::Cell;
use core::ffi::{c_void, CStr};
use std::ffi::CString;

/// The usual shader of what is on the screen
pub const SHADER: &CStr = c"hud\\default";

enum Which {
    Global {
        levels: RefCell<Vec<Weak<View>>>,
    },
    /// In the global one
    Level {
        state: Cell<Level>,
        global: Rc<View>,
        window: Weak<MapWindow>,
        label: RefCell<Option<Owned>>,
    },
    Minimap,
    /// Scripts have the minimap that it is in, which puts the marks there.
    Widget,
}

/// `CUICustomMap`. Nothing is borrowed while a control is called, except while the levels are drawn.
pub struct View {
    which: Which,
    face: OnceCell<Control>,
    state: Cell<State>,
    name: RefCell<Rc<CStr>>,
    texture: RefCell<CString>,
    shader: RefCell<CString>,
}

/// The control asks this one, which it holds as long as it is there.
struct Asked(Rc<View>);

impl Drop for Asked {
    fn drop(&mut self) {
        // It is still in the control, which goes next.
        if let Which::Level { label, .. } = &self.0.which {
            drop(label.take());
        }
    }
}

impl View {
    unsafe fn new(which: Which) -> (Owned, Rc<View>) {
        let view = Rc::new(View {
            which,
            face: OnceCell::new(),
            state: Cell::default(),
            name: RefCell::new(c"".into()),
            texture: RefCell::default(),
            shader: RefCell::default(),
        });
        let window = window(Kind::Static, Rc::new(Asked(view.clone())));
        window.0.set_name(c"map");
        let _ = view.face.set(window.0);
        (window, view)
    }

    pub unsafe fn global() -> (Owned, Rc<View>) {
        let (window, view) = View::new(Which::Global { levels: RefCell::default() });
        window.0.show(false);
        let ini = Section(game_ini(), c"global_map");
        view.read_from(c"global_map", ini, SHADER);
        let most_zoom = ini.number(c"max_zoom");
        view.change(|s| s.most_zoom = most_zoom);
        (window, view)
    }

    /// `global`: on which it is, `window`: that hears what happens with the marks
    pub unsafe fn level(window: &Rc<MapWindow>, global: &Rc<View>, name: &CStr) -> (Owned, Rc<View>) {
        let which = Which::Level { state: Cell::default(), global: global.clone(), window: Rc::downgrade(window), label: RefCell::default() };
        let (window, view) = View::new(which);
        window.0.show(false);
        if let Which::Global { levels } = &global.which {
            levels.borrow_mut().push(Rc::downgrade(&view));
        }
        view.read(name, SHADER);
        (window, view)
    }

    pub unsafe fn minimap(is_round: bool, turns: bool) -> (Owned, Rc<View>) {
        let (window, view) = View::new(Which::Minimap);
        view.change(|s| (s.is_round, s.turns) = (is_round, turns));
        (window, view)
    }

    pub unsafe fn widget() -> (Owned, Rc<View>) {
        let (window, view) = View::new(Which::Widget);
        view.change(|s| s.is_fine = true);
        (window, view)
    }

    pub fn control(&self) -> Control {
        *self.face.get().expect("it was made with one")
    }
    pub fn state(&self) -> State {
        self.state.get()
    }
    pub fn change<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        let mut state = self.state.get();
        let r = change(&mut state);
        self.state.set(state);
        r
    }
    /// The level that it shows
    pub fn name(&self) -> Rc<CStr> {
        self.name.borrow().clone()
    }
    pub fn texture(&self) -> CString {
        self.texture.borrow().clone()
    }

    // ---- settings ----

    /// `Initialize`: the map of a level
    pub unsafe fn read(&self, level: &CStr, shader: &CStr) {
        let is_here = here() == level;
        let of_other = (!is_here).then(|| ini_of(level));
        let ini = of_other.as_ref().or_else(|| ini_here()).expect("the map of a level is read without a level");
        let of_level = Section(ini, c"level_map");
        if of_level.is_there() {
            self.read_from(level, of_level, shader);
        } else {
            settings::say([b"! default LevelMap used for level[", level.to_bytes(), b"]"].concat());
            self.read_from(level, Section(game_ini(), c"def_map"), shader);
        }
    }

    unsafe fn read_from(&self, name: &CStr, ini: Section, shader: &CStr) {
        *self.name.borrow_mut() = name.into();
        let (texture, mut bound) = (CString::from(ini.text(c"texture")), ini.rect(c"bound_rect"));
        let c = self.control();
        if !self.turns() {
            bound = bound.mul(narrow(), 1.0);
        }
        self.change(|s| s.bound = bound);
        c.resize(bound.size());
        c.place(Vec2::default());
        native::load_picture(c.face(), &texture, shader);
        *self.texture.borrow_mut() = texture;
        *self.shader.borrow_mut() = shader.into();
        c.stretch_picture(true);
        if let Which::Level { state, label, .. } = &self.which {
            let ini = Section(game_ini(), name);
            let place = ini.rect(c"global_rect").mul(narrow(), 1.0);
            let mut level = Level { place, ..state.get() };
            if ini.has(c"label") {
                level.label_until = ini.number_if_there(c"label_scale_max").unwrap_or(0.0);
                level.label_offset.x = ini.number_if_there(c"label_offset_x").unwrap_or(level.label_offset.x);
                level.label_offset.y = ini.number_if_there(c"label_offset_y").unwrap_or(level.label_offset.y);
                *label.borrow_mut() = Some(make_label(c, ini));
            }
            state.set(level);
        }
    }

    /// The same map with another picture
    pub unsafe fn set_picture(&self, texture: &CStr) {
        let shader = self.shader.borrow().clone();
        native::load_picture(self.control().face(), texture, &shader);
    }

    // ---- where things are on it ----

    /// How it stands
    pub unsafe fn map(&self) -> Map {
        self.state().map(&stand(self.control().face()))
    }
    unsafe fn corner(&self) -> Vec2 {
        self.control().face().on_screen().lt()
    }
    /// It has a heading.
    pub unsafe fn turns(&self) -> bool {
        stand(self.control().face()).turns != 0
    }
    pub unsafe fn heading(&self) -> f32 {
        stand(self.control().face()).heading
    }
    /// A place in the world
    pub unsafe fn place(&self, at: Vec2, for_drawing: bool) -> Vec2 {
        self.map().place(at, for_drawing)
    }
    pub unsafe fn real(&self, at: Vec2) -> Vec2 {
        self.map().real(at, &self.state().bound)
    }
    /// Where an arrow to this place has to be, and its heading. None: it is seen
    pub unsafe fn arrow_to(&self, spot: Vec2, radius: f32) -> Option<(Vec2, f32)> {
        let (s, stand) = (self.state(), stand(self.control().face()));
        if s.is_round {
            Some(map::round_pointer_to(&s.work, stand.pivot, spot, stand.kx))
        } else {
            map::pointer_to(&s.work, &self.control().face().on_screen(), spot, radius, !s.is_fine)
        }
    }
    pub unsafe fn needs_arrow(&self, spot: &Rect) -> bool {
        let s = self.state();
        if s.is_round {
            map::round_needs_pointer(&s.work, stand(self.control().face()).pivot, spot)
        } else {
            map::needs_pointer(&s.work, self.corner(), spot, if s.is_fine { 0.02 } else { 0.0 })
        }
    }
    pub unsafe fn sees(&self, spot: &Rect) -> bool {
        let s = self.state();
        if s.is_round {
            map::round_is_visible(&s.work, stand(self.control().face()).pivot, spot)
        } else {
            map::is_visible(&s.work, self.corner(), spot)
        }
    }
    /// `SetActivePoint`: this place gets into the middle, if it is on the map.
    pub unsafe fn center_on(&self, at: Vec3) {
        let c = self.control();
        if let Some((by, pivot)) = self.map().center_on(self.corner(), Vec2::new(at.x, at.z)) {
            c.face().set_pos(c.pos().add(by));
            map_face::turn_around(c.face(), pivot);
        }
    }

    // ---- what it does ----

    unsafe fn collect(self: &Rc<Self>) {
        let c = self.control();
        match &self.which {
            Which::Minimap => {
                c.detach_all();
                for mark in map_marks::all() {
                    mark.put_on_minimap(self);
                }
            }
            Which::Level { global, .. } => {
                c.detach_all();
                if !global.state().work.intersected(&c.face().on_screen()) {
                    return;
                }
                let name = self.name();
                for mark in map_marks::all() {
                    if mark.is_actual() && mark.level() == &*name {
                        mark.put_on_level(self);
                    }
                }
                sort_by_layers(c.face());
            }
            _ => (),
        }
    }

    /// `CUIMiniMap::Draw`
    unsafe fn draw_round(&self, base: Base) {
        const CORNERS: usize = 20;
        let mut corners = [Corner::default(); CORNERS];
        let c = self.control();
        circle(&self.map(), c.size(), pixels(), &mut corners);
        map_face::draw_fan(c.face(), &corners);
        base.draw_children();
    }
}

/// The name of a level on its map
unsafe fn make_label(map: Control, ini: Section) -> Owned {
    const COLOR: u32 = 0xb4e6_dcc8;
    const WIDTH: f32 = 180.0;
    let label = Owned::new(Kind::Text);
    label.0.text_font(font(screen::Which::Letterica18));
    label.0.text_color(if ini.has(c"label_color") { ini.color(c"label_color") } else { COLOR });
    map_face::text_in_center(label.0.face());
    label.0.text(translated(ini.text(c"label")));
    label.0.set_width(WIDTH);
    label.0.grow_to_text();
    map.attach(label.0);
    label
}

/// Marks with a higher layer are drawn later. Most lists are in order already.
unsafe fn sort_by_layers(map: Face) {
    let mut all: Vec<(i32, Face)> = map.children().iter().map(|&w| (spot_of(w).map_or(0, |s| s.layer()), w)).collect();
    if !all.is_sorted_by_key(|w| w.0) {
        all.sort_by_key(|w| w.0);
        map.set_order(all.iter().map(|w| w.1));
    }
}

impl Own for Asked {
    unsafe fn update(&self, base: Base) {
        let (view, c) = (&self.0, base.control());
        match &view.which {
            Which::Global { levels } => {
                let levels = levels.borrow().clone();
                for level in levels.iter().filter_map(Weak::upgrade).map(|l| l.control()) {
                    if level.face().parent() == c.face() {
                        level.detach_all();
                    }
                }
            }
            Which::Level { state, global, .. } => {
                let rect = state.get().on_global(&global.map());
                c.face().set_pos(rect.lt());
                c.face().set_size(rect.size());
            }
            _ => (),
        }
        view.collect();
        base.update();

        if let Which::Level { state, global, window, label } = &view.which {
            let label = label.borrow().as_ref().map(|l| l.0);
            if let Some(label) = label {
                label.place(map::label(c.size(), label.size(), state.get().label_offset, global.map().zoom().x, narrow()));
                if label.parent().is_none() {
                    c.attach(label);
                }
            }
            if let (true, Some(window)) = (c.face().is_under_cursor(), window.upgrade()) {
                window.hover(c.face(), &view.name());
            }
        }
    }

    unsafe fn draw(&self, base: Base) {
        let view = &self.0;
        if let Which::Level { state, global, label, .. } = &view.which {
            let zoom = global.map().zoom().x;
            let _nobody_else = base.control().lock();
            let until = state.get().label_until;
            if let Some(label) = label.borrow().as_ref().filter(|_| until > 0.0) {
                label.0.face().set_shown(pda_show_map_labels.get() != 0 && zoom < until);
            }
            let spots: Vec<_> = base.face().children().iter().filter_map(|&w| spot_of(w)).collect();
            for spot in spots {
                spot.follow_zoom(zoom);
            }
        }
        let s = view.state();
        if s.is_round && matches!(view.which, Which::Minimap) {
            view.draw_round(base);
        } else {
            clipped(&s.work, || base.draw());
        }
    }

    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        if base.mouse(at, action) {
            return true;
        }
        let is_still = action == mouse::MOVE && !is_button_held();
        is_still && matches!(self.0.which, Which::Global { .. } | Which::Level { .. })
    }

    unsafe fn focus(&self, base: Base, received: bool) {
        base.focus(received);
        if let (Which::Level { window, .. }, false) = (&self.0.which, received) {
            if let Some(window) = window.upgrade() {
                window.hide_hint_of(base.face());
            }
        }
    }

    /// Marks tell what happens with them.
    unsafe fn hear(&self, _: Base, from: Face, what: i32, _: *mut c_void) {
        let Which::Level { window, .. } = &self.0.which else { return };
        let Some(window) = window.upgrade() else { return };
        match what {
            told::SHOW_HINT if spot_of(from).is_some() => window.hint_spot(from),
            told::HIDE_HINT => window.hide_hint_of(from),
            told::CHOOSE => window.choose(from),
            told::OPEN_MENU => window.open_menu(from),
            _ => (),
        }
    }
}

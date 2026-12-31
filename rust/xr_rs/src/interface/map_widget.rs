//! The minimap that scripts put on screens of their own (`CUIMiniMapWidget`): what they have told it, and the spots on it with their
//! arrows. The map in it never collects marks. Scripts call it as [`crate::scripts::maps`] says. The sums are in [`super::map`].
//!
//! Nothing here is borrowed while the game or a control is asked.

#![allow(clippy::missing_safety_doc)]

use super::map::{behind, on_map};
use super::map_doors::{self, game_ini, ini_here, Section};
use super::native::{self, map_face};
use super::screen::set_square;
use crate::the_level;
use crate::text_and_console::settings;
use super::map_marks::{self, Mark};
use super::map_spot::{Kind, Spot};
use super::map_view::{stand, View, SHADER};
use super::own::{Base, Held, Own};
use super::page::Kind as Class;
use super::page::{clock, joined, Control, Layout};
use super::shared::{OnceCell, Rc, RefCell, Weak};
use super::window_tree::Face;
use super::xml::Node;
use crate::math::scalar::similar;
use crate::math::{Rect, Vec2, Vec3, EPS, EPS_L};
use core::cell::Cell;
use core::ffi::CStr;
use std::collections::BTreeMap;
use std::ffi::CString;

/// No object has this number.
pub const NOBODY: u16 = u16::MAX;

/// `CUIMiniMapWidget`
pub struct Widget {
    parts: OnceCell<Parts>,
    rules: RefCell<Rules>,
    /// In the order in which the marks were made. Windows lie on the map in this order.
    spots: RefCell<BTreeMap<u64, Shown>>,
    spot_count: Cell<u32>,
    pointer_count: Cell<u32>,
    /// The number of the last search. A spot that was not found in it is gone.
    search: Cell<u32>,
}

struct Parts {
    window: Control,
    map: Rc<View>,
    /// The global map behind it
    global: Control,
}

/// A mark on the widget
#[derive(Clone)]
struct Shown {
    mark: Weak<Mark>,
    spot: Rc<Spot>,
    /// None if no arrow points to it
    arrow: Option<Rc<Spot>>,
    can_point: bool,
    own_color: u32,
    color: u32,
    found: u32,
}

/// Other pictures for a type of spots
#[derive(Clone, Default)]
struct Icon {
    /// None: its own
    texture: Option<CString>,
    size: Vec2,
    above: Option<CString>,
    below: Option<CString>,
}

/// A part of a texture
#[derive(Clone)]
struct Arrow {
    texture: CString,
    rect: Rect,
}

/// What scripts have told it: which spots are hidden or colored, to which ones an arrow points, how they look, and how the map is shown.
struct Rules {
    /// The whole global map, and the level's place on it.
    canvas: Rect,
    level: Rect,
    /// To which side the player looks, if it `rotates`.
    heading: f32,
    /// How many metres its height shows.
    zoom_span: f32,
    spot_scale: f32,
    /// 0: as large as the spots.
    pointer_scale: f32,
    /// Of the map and the global one behind it.
    texture_color: u32,
    /// It looks for spots after this time again, in milliseconds. 0: in every frame.
    interval: u32,
    last_update: u32,
    has_map: bool,
    rotates: bool,
    has_global: bool,
    shows_global: bool,

    icons: Vec<(CString, Icon)>,
    arrows: Vec<(CString, Arrow)>,
    /// For the types that have none of their own
    arrow: Option<Arrow>,
    /// Of the spots. None or empty: the map's
    shader: Option<CString>,
    map_shader: CString,
    /// Other pictures than the game's for the maps, or empty
    map_texture: CString,
    global_texture: CString,
    /// What the game has for the global one
    global_default: CString,
    hidden: Vec<CString>,
    pointing: Vec<CString>,
    colors: Vec<(u16, u32)>,
    points: bool,
    /// An arrow points to this object even from another level.
    target: u16,
}

/// Puts a name into a list or takes it out. Returns whether that changed anything.
fn put(list: &mut Vec<CString>, name: &CStr, is_in: bool) -> bool {
    match (list.iter().position(|n| n.as_c_str() == name), is_in) {
        (None, true) => list.push(name.to_owned()),
        (Some(i), false) => drop(list.swap_remove(i)),
        _ => return false,
    }
    true
}

fn find<'a, T>(list: &'a [(CString, T)], kind: &CStr) -> Option<&'a T> {
    list.iter().find(|i| i.0.as_c_str() == kind).map(|i| &i.1)
}

fn has(list: &[CString], name: &CStr) -> bool {
    list.iter().any(|n| n.as_c_str() == name)
}

/// None for an empty name
fn name(s: &CStr) -> Option<&CStr> {
    (!s.is_empty()).then_some(s)
}

/// What becomes of a spot when the rules for arrows have changed
#[derive(Clone, Copy, PartialEq, Debug)]
enum Refit {
    Keep,
    DropArrow,
    /// It needs an arrow, so it is made anew.
    Forget,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            canvas: Rect::default(),
            level: Rect::default(),
            heading: 0.0,
            zoom_span: 100.0,
            spot_scale: 1.0,
            pointer_scale: 0.0,
            texture_color: u32::MAX,
            interval: 0,
            last_update: 0,
            has_map: false,
            rotates: false,
            has_global: false,
            shows_global: true,
            icons: Vec::new(),
            arrows: Vec::new(),
            arrow: None,
            shader: None,
            map_shader: SHADER.into(),
            map_texture: CString::default(),
            global_texture: CString::default(),
            global_default: CString::default(),
            hidden: Vec::new(),
            pointing: Vec::new(),
            colors: Vec::new(),
            points: true,
            target: NOBODY,
        }
    }
}

impl Rules {
    /// The heading of the map.
    fn turned(&self) -> f32 {
        if self.rotates {
            self.heading
        } else {
            0.0
        }
    }

    /// `set_zoom_span`: how large the map is in a frame of this height.
    fn zoom(&mut self, metres: f32, frame: f32, bound: &Rect) -> Option<Vec2> {
        self.zoom_span = metres;
        (self.has_map && metres > EPS_L && frame > EPS_L).then(|| bound.size().mul(frame / metres))
    }

    /// `set_spot_scale`. Returns whether it changed.
    fn scale_spots(&mut self, scale: f32) -> bool {
        let is_new = scale > 0.0 && !similar(scale, self.spot_scale, EPS);
        if is_new {
            self.spot_scale = scale;
        }
        is_new
    }

    /// `set_pointer_scale`
    fn scale_arrows(&mut self, scale: f32) -> bool {
        let is_new = !similar(scale, self.pointer_scale, EPS);
        if is_new {
            self.pointer_scale = scale;
        }
        is_new
    }

    fn arrow_scale(&self) -> f32 {
        if self.pointer_scale > 0.0 {
            self.pointer_scale
        } else {
            self.spot_scale
        }
    }

    /// Whether it looks for spots in this frame.
    fn is_due(&mut self, now: u32) -> bool {
        if self.interval != 0 && now.wrapping_sub(self.last_update) < self.interval {
            return false;
        }
        self.last_update = now;
        true
    }

    /// Whether a spot is on this map. Only the target is followed from another level.
    fn shows(&self, kind: &CStr, object: u16, is_on_level: bool) -> bool {
        (is_on_level || self.points && object == self.target) && !has(&self.hidden, kind)
    }

    fn points_to(&self, kind: &CStr, object: u16) -> bool {
        self.points && (object == self.target || has(&self.pointing, kind))
    }

    /// `refit_pointers`: `can_point`: this kind of spot has arrows.
    fn refit(&self, kind: &CStr, object: u16, has_arrow: bool, can_point: bool) -> Refit {
        match (has_arrow, self.points_to(kind, object)) {
            (true, false) => Refit::DropArrow,
            (false, true) if can_point => Refit::Forget,
            _ => Refit::Keep,
        }
    }

    fn color(&self, object: u16, own: u32) -> u32 {
        self.colors.iter().find(|c| c.0 == object).map_or(own, |c| c.1)
    }

    /// `color` 0: its own again
    fn set_color(&mut self, object: u16, color: u32) {
        self.colors.retain(|c| c.0 != object);
        if color != 0 {
            self.colors.push((object, color));
        }
    }

    fn icon_of(&mut self, kind: &CStr) -> &mut Icon {
        let i = self.icons.iter().position(|i| i.0.as_c_str() == kind).unwrap_or_else(|| {
            self.icons.push((kind.to_owned(), Icon::default()));
            self.icons.len() - 1
        });
        &mut self.icons[i].1
    }

    fn global_picture(&self) -> CString {
        if self.global_texture.is_empty() { &self.global_default } else { &self.global_texture }.clone()
    }
}

/// `arm_spot_anim`: the pulse rests on the size that it has now.
unsafe fn swing(file: &Layout, path: &CStr, spot: &Spot) {
    let look = file.element(path);
    let animation = joined(&[look.text(c"xform_anim")], 512);
    map_face::swing(spot.control().face(), &animation, look.int(c"xform_anim_cyclic", 0) != 0);
}

unsafe fn scale(window: Control, by: f32) {
    if by > 0.0 && !similar(by, 1.0, EPS) {
        window.resize(window.size().mul(by));
    }
}

/// Without the hint of its own, and as large as its window: one with a heading would keep its size in pixels, but the screen of a script
/// has another scale.
unsafe fn make_window(mark: &Rc<Mark>, kind: Kind, file: &Layout, path: &CStr) -> Rc<Spot> {
    let spot = Spot::new(mark, kind);
    spot.read(file, path);
    map_face::forget_hint(spot.control().face());
    spot.control().stretch_picture(true);
    spot
}

impl Widget {
    /// Returns the window, `CUIMiniMapWidget`, which holds it.
    pub unsafe fn build() -> Face {
        let widget = Rc::new(Widget {
            parts: OnceCell::new(),
            rules: RefCell::default(),
            spots: RefCell::default(),
            spot_count: Cell::new(0),
            pointer_count: Cell::new(0),
            search: Cell::new(0),
        });
        let window = Control::of(Class::Window, native::make_with(Class::Window, Held::new(Class::Window, widget.clone()), 0.0));
        window.set_name(c"minimap_widget");
        let global = Control::new(Class::Static, window);
        global.show(false);
        let (map_window, map) = View::widget();
        window.attach(map_window.to_parent());
        let _ = widget.parts.set(Parts { window, map, global });
        window.face()
    }
    /// The one that a window was made with
    pub unsafe fn of(window: Face) -> Rc<Widget> {
        Held::own(native::held(window))
    }

    fn parts(&self) -> &Parts {
        self.parts.get().expect("it is built before it is used")
    }
    fn map(&self) -> &Rc<View> {
        &self.parts().map
    }
    fn map_window(&self) -> Control {
        self.map().control()
    }
    fn rule<R>(&self, ask: impl FnOnce(&mut Rules) -> R) -> R {
        ask(&mut self.rules.borrow_mut())
    }

    // ---- the maps ----

    /// The player is on the level of the map.
    unsafe fn is_ready(&self) -> bool {
        self.has_map() && the_level::is_there() && map_doors::level() == &*self.map().name()
    }

    /// Everything is drawn with the shader of the script's screen. `level`: empty for the one that is played
    pub unsafe fn init(&self, level: &CStr, shader: Option<&CStr>) -> bool {
        self.rule(|r| {
            if let Some(shader) = shader {
                r.map_shader = name(shader).unwrap_or(SHADER).into();
            }
            (r.has_map, r.has_global) = (false, false);
        });
        self.parts().global.show(false);
        self.clear();

        let here = map_doors::level();
        let of_level = ini_here();
        let name: CString = name(level).unwrap_or(here).into();
        let is_known =
            |ini| Section(game_ini(), &name).is_there() || *name == *here && Section(ini, c"level_map").is_there();
        if !of_level.is_some_and(is_known) {
            settings::say([b"! minimap widget: no map for level ", of_level.map_or(level, |_| name.as_c_str()).to_bytes()].concat());
            return false;
        }

        // It is as wide as it says itself only if it can turn already.
        let (map, window) = (self.map(), self.map_window());
        let (shader, own, color, heading, span) =
            self.rule(|r| (r.map_shader.clone(), r.map_texture.clone(), r.texture_color, r.turned(), r.zoom_span));
        map_face::let_turn(window.face(), true);
        map.read(&name, &shader);
        if !own.is_empty() {
            map.set_picture(&own);
        }
        window.tint(color);
        window.turn(heading);
        self.rule(|r| r.has_map = true);
        self.set_zoom_span(span);
        self.init_global(&name);
        true
    }

    unsafe fn init_global(&self, level: &CStr) {
        let ini = game_ini();
        let (whole, of_level) = (Section(ini, c"global_map"), Section(ini, level));
        let is_known = whole.is_there() && whole.has(c"texture") && whole.has(c"bound_rect") && of_level.is_there() && of_level.has(c"global_rect");
        if !is_known {
            return;
        }
        let (canvas, place, texture) = (whole.rect(c"bound_rect"), of_level.rect(c"global_rect"), whole.text(c"texture"));
        self.rule(|r| (r.canvas, r.level) = (canvas, place));
        let size = place.size();
        if size.x <= EPS_L || size.y <= EPS_L {
            return;
        }
        self.rule(|r| r.global_default = texture.into());
        self.show_global_picture();
        self.rule(|r| r.has_global = true);
    }
    unsafe fn show_global_picture(&self) {
        let (picture, shader, color) = self.rule(|r| (r.global_picture(), r.map_shader.clone(), r.texture_color));
        let global = self.parts().global;
        native::load_picture(global.face(), &picture, &shader);
        global.stretch_picture(true);
        global.tint(color);
    }

    /// The global map lies behind that of the level so that both fit.
    unsafe fn place_global(&self) {
        let (map, global) = (self.map_window(), self.parts().global);
        let stand = stand(map.face());
        let place = self.rule(|r| (r.has_global && r.shows_global).then(|| behind(map.size(), map.pos(), stand.pivot, &r.level, &r.canvas)));
        let Some((size, at, pivot)) = place else { return global.show(false) };
        global.resize(size);
        global.place(at);
        let turns = self.rule(|r| r.rotates);
        map_face::let_turn(global.face(), turns);
        global.turn(if turns { stand.heading } else { 0.0 });
        if turns {
            map_face::turn_around(global.face(), pivot);
        }
        global.show(true);
    }

    pub fn has_map(&self) -> bool {
        self.rule(|r| r.has_map)
    }
    pub fn map_texture(&self) -> CString {
        if self.has_map() {
            self.map().texture()
        } else {
            CString::default()
        }
    }
    /// Another picture for the map of the level. Empty: its own
    pub unsafe fn set_map_texture(&self, texture: &CStr) {
        self.rule(|r| r.map_texture = texture.into());
        if self.has_map() {
            let own = self.map().texture();
            self.map().set_picture(name(texture).unwrap_or(&own));
        }
    }
    pub unsafe fn set_global_texture(&self, texture: &CStr) {
        if self.rule(|r| {
            r.global_texture = texture.into();
            r.has_global
        }) {
            self.show_global_picture();
        }
    }
    pub unsafe fn show_global(&self, on: bool) {
        self.rule(|r| r.shows_global = on);
        if !on {
            self.parts().global.show(false);
        }
    }
    pub unsafe fn set_zoom_span(&self, metres: f32) {
        let (frame, bound) = (self.parts().window.size().y, self.map().state().bound);
        if let Some(size) = self.rule(|r| r.zoom(metres, frame, &bound)) {
            self.map_window().resize(size);
        }
    }
    /// Returns whether it is on the map. Else the nearest place there is in the middle
    pub unsafe fn center_on(&self, at: Vec3) -> bool {
        if !self.has_map() {
            return false;
        }
        let (place, is_there) = on_map(&self.map().state().bound, Vec2::new(at.x, at.z));
        self.map().center_on(Vec3::new(place.x, at.y, place.y));
        is_there
    }
    pub unsafe fn set_heading(&self, heading: f32) {
        self.rule(|r| r.heading = heading);
        self.turn();
    }
    pub unsafe fn set_rotates(&self, on: bool) {
        self.rule(|r| r.rotates = on);
        self.turn();
    }
    unsafe fn turn(&self) {
        if let (true, heading) = self.rule(|r| (r.has_map, r.turned())) {
            self.map_window().turn(heading);
        }
    }
    pub unsafe fn set_texture_color(&self, color: u32) {
        self.rule(|r| r.texture_color = color);
        self.map_window().tint(color);
        self.parts().global.tint(color);
    }
    /// Where a place in the world is in the widget
    pub unsafe fn local_of(&self, at: Vec3) -> Vec2 {
        if !self.has_map() {
            return Vec2::default();
        }
        set_square(true);
        let place = self.map().place(Vec2::new(at.x, at.z), true);
        set_square(false);
        place.add(self.map_window().pos())
    }

    // ---- the spots ----

    fn all(&self) -> Vec<(u64, Shown)> {
        self.spots.borrow().iter().map(|(&number, shown)| (number, shown.clone())).collect()
    }
    /// They are deleted when nobody holds them any more, after nothing is borrowed.
    fn take_away(&self, number: u64) {
        let gone = self.spots.borrow_mut().remove(&number);
        drop(gone);
    }
    fn change(&self, number: u64, change: impl FnOnce(&mut Shown)) {
        if let Some(shown) = self.spots.borrow_mut().get_mut(&number) {
            change(shown);
        }
    }

    /// `clear_pool`: they are all made anew.
    pub unsafe fn clear(&self) {
        self.map_window().detach_all();
        let gone = self.spots.take();
        drop(gone);
        self.spot_count.set(0);
        self.pointer_count.set(0);
    }
    unsafe fn clear_if(&self, changed: bool) {
        if changed {
            self.clear();
        }
    }

    fn begin_search(&self) {
        self.search.set(self.search.get().wrapping_add(1));
    }
    /// Spots that the last search has not found are gone.
    fn drop_lost(&self) {
        let search = self.search.get();
        let lost: Vec<u64> = self.spots.borrow().iter().filter(|s| s.1.found != search).map(|s| *s.0).collect();
        lost.into_iter().for_each(|number| self.take_away(number));
    }
    unsafe fn count_windows(&self) {
        self.spot_count.set(self.map_window().face().children().len() as u32);
    }

    /// `prune_vanished`: between two updates, only what has no mark any more goes away before it is drawn.
    unsafe fn prune(&self) {
        self.begin_search();
        let search = self.search.get();
        for mark in map_marks::all() {
            self.change(mark.number, |shown| shown.found = search);
        }
        self.drop_lost();
        self.count_windows();
    }

    /// `acquire`: makes the windows of a spot. None: there is none for its type.
    unsafe fn make(&self, mark: &Rc<Mark>) -> Option<Shown> {
        let kind = mark.looks_like();
        let file = map_marks::looks();
        let (path, arrow_path) = map_marks::minimap_look(&file, kind)?;
        let (shader, icon, own_arrow, spot_scale, arrow_scale, points) = self.rule(|r| {
            let arrow = find(&r.arrows, kind).or(r.arrow.as_ref()).cloned();
            let shader = r.shader.as_deref().and_then(name).unwrap_or(&r.map_shader).to_owned();
            (shader, find(&r.icons, kind).cloned(), arrow, r.spot_scale, r.arrow_scale(), r.points_to(kind, mark.object))
        });
        let spot = make_window(mark, Kind::Minimap, &file, &path);
        spot.set_shader(&shader);
        let (window, can_point) = (spot.control(), !arrow_path.is_empty());
        let own_color = map_face::tint(window.face());
        if let Some(icon) = icon {
            if let Some(texture) = &icon.texture {
                spot.set_picture(texture, &shader);
                window.resize(icon.size);
            }
            if icon.above.is_some() || icon.below.is_some() {
                spot.set_heights(icon.above.as_deref(), icon.below.as_deref(), &shader);
            }
        }
        scale(window, spot_scale);

        let mut arrow = None;
        if can_point && points {
            let new = make_window(mark, Kind::Arrow, &file, &arrow_path);
            let (window, face) = (new.control(), new.control().face());
            let texture = map_face::texture(face);
            if !texture.is_empty() {
                native::load_picture(face, &texture, &shader);
            }
            if let Some(own) = own_arrow {
                native::load_picture(face, &own.texture, &shader);
                map_face::show_part(face, own.rect);
                window.resize(own.rect.size());
            }
            scale(window, arrow_scale);
            arrow = Some(new);
        }
        swing(&file, &path, &spot);
        if let Some(arrow) = &arrow {
            swing(&file, &arrow_path, arrow);
        }
        Some(Shown { mark: Rc::downgrade(mark), spot, arrow, can_point, own_color, color: 0, found: 0 })
    }

    unsafe fn collect(&self) {
        if !self.is_ready() {
            return self.clear();
        }
        if !self.rule(|r| r.is_due(clock().now)) {
            return self.prune();
        }
        let map = self.map();
        let frame = self.parts().window.face().on_screen();
        map.change(|s| s.work = frame);
        if frame.x2 - frame.x1 > 0.0 && frame.y2 - frame.y1 > 0.0 {
            map_face::cut_at(self.parts().window.face(), &frame);
        }
        self.map_window().detach_all();
        set_square(true);

        self.begin_search();
        for mark in map_marks::all() {
            let is_on_level = *mark.level() == *map.name();
            if !self.rule(|r| r.shows(mark.looks_like(), mark.object, is_on_level)) {
                continue;
            }
            let known = self.spots.borrow().get(&mark.number).cloned();
            let shown = match known {
                Some(shown) => shown,
                None => {
                    let Some(new) = self.make(&mark) else { continue };
                    self.spots.borrow_mut().insert(mark.number, new.clone());
                    new
                }
            };
            let (color, search) = (self.rule(|r| r.color(mark.object, shown.own_color)), self.search.get());
            self.change(mark.number, |shown| (shown.color, shown.found) = (color, search));
            if color != shown.color {
                for window in [Some(&shown.spot), shown.arrow.as_ref()].into_iter().flatten() {
                    window.control().tint(color);
                }
            }
        }
        self.drop_lost();

        let mut arrows = 0;
        for (_, shown) in self.all() {
            let Some(mark) = shown.mark.upgrade() else { continue };
            mark.put_there(map, &shown.spot, shown.arrow.as_ref());
            arrows += u32::from(shown.arrow.is_some_and(|arrow| self.is_on_map(&arrow)));
        }
        self.pointer_count.set(arrows);
        self.count_windows();
        set_square(false);
        self.place_global();
    }
    unsafe fn is_on_map(&self, spot: &Spot) -> bool {
        spot.control().face().parent() == self.map_window().face()
    }

    /// `refit_pointers`: the rule for arrows has changed.
    unsafe fn refit(&self, changed: bool) {
        if !changed {
            return;
        }
        for (number, shown) in self.all() {
            let refit = shown
                .mark
                .upgrade()
                .map_or(Refit::Forget, |mark| self.rule(|r| r.refit(mark.looks_like(), mark.object, shown.arrow.is_some(), shown.can_point)));
            match refit {
                Refit::Keep => (),
                Refit::DropArrow => self.change(number, |shown| shown.arrow = None),
                Refit::Forget => self.take_away(number),
            }
        }
    }

    pub fn spot_count(&self) -> u32 {
        self.spot_count.get()
    }
    pub fn pointer_count(&self) -> u32 {
        self.pointer_count.get()
    }
    /// The object of the spot at a place in the widget
    pub unsafe fn spot_at(&self, at: Vec2) -> u16 {
        let corner = self.map_window().pos();
        for (_, shown) in self.all() {
            if self.is_on_map(&shown.spot) && shown.spot.control().face().rect().add(corner.x, corner.y).contains(at) {
                return shown.mark.upgrade().map_or(NOBODY, |mark| mark.object);
            }
        }
        NOBODY
    }

    // ---- what scripts tell about spots ----

    /// Another picture for a type. Empty: its own
    pub unsafe fn set_spot_texture(&self, kind: &CStr, texture: &CStr, size: Vec2) {
        self.rule(|r| {
            let icon = r.icon_of(kind);
            (icon.texture, icon.size) = (name(texture).map(CStr::to_owned), size);
        });
        self.clear();
    }
    /// The same for those that are above or below the player
    pub unsafe fn set_spot_heights(&self, kind: &CStr, above: &CStr, below: &CStr) {
        if let Some(kind) = name(kind) {
            self.rule(|r| {
                let icon = r.icon_of(kind);
                (icon.above, icon.below) = (name(above).map(CStr::to_owned), name(below).map(CStr::to_owned));
            });
            self.clear();
        }
    }
    pub unsafe fn forget_spot_textures(&self) {
        let had = !self.rule(|r| core::mem::take(&mut r.icons)).is_empty();
        self.clear_if(had);
    }
    /// A part of a texture for the arrows of a type. None: of all that have none of their own
    pub unsafe fn set_arrow_texture(&self, kind: Option<&CStr>, texture: &CStr, part: Rect) {
        let size = part.size();
        if texture.is_empty() || kind.is_some_and(CStr::is_empty) || !(size.x > 0.0 && size.y > 0.0) {
            return;
        }
        let arrow = Arrow { texture: texture.into(), rect: part };
        self.rule(|r| match kind {
            None => r.arrow = Some(arrow),
            Some(kind) => {
                r.arrows.retain(|a| a.0.as_c_str() != kind);
                r.arrows.push((kind.into(), arrow));
            }
        });
        self.clear();
    }
    pub unsafe fn forget_arrow_textures(&self) {
        let had = self.rule(|r| r.arrow.take().is_some() | !core::mem::take(&mut r.arrows).is_empty());
        self.clear_if(had);
    }
    /// Another shader for spots and arrows than the map's. Empty: the map's
    pub unsafe fn set_spot_shader(&self, shader: &CStr) {
        let shader = Some(shader.to_owned());
        let changed = self.rule(|r| core::mem::replace(&mut r.shader, shader.clone()) != shader);
        self.clear_if(changed);
    }
    pub unsafe fn scale_spots(&self, scale: f32) {
        let changed = self.rule(|r| r.scale_spots(scale));
        self.clear_if(changed);
    }
    pub unsafe fn scale_arrows(&self, scale: f32) {
        let changed = self.rule(|r| r.scale_arrows(scale));
        self.clear_if(changed);
    }
    /// Spots of a kind are hidden or not, from the next update on.
    pub fn show_kind(&self, kind: &CStr, on: bool) {
        if let Some(kind) = name(kind) {
            self.rule(|r| put(&mut r.hidden, kind, !on));
        }
    }
    pub fn show_all_kinds(&self) {
        self.rule(|r| r.hidden.clear());
    }
    pub fn set_color(&self, object: u16, color: u32) {
        self.rule(|r| r.set_color(object, color));
    }
    pub fn set_interval(&self, interval: u32) {
        self.rule(|r| r.interval = interval);
    }

    /// Arrows point to spots of a kind or not.
    pub unsafe fn point_to_kind(&self, kind: &CStr, points: bool) {
        let changed = name(kind).is_some_and(|kind| self.rule(|r| put(&mut r.pointing, kind, points)));
        self.refit(changed);
    }
    pub unsafe fn point_to_no_kind(&self) {
        let had = !self.rule(|r| core::mem::take(&mut r.pointing)).is_empty();
        self.refit(had);
    }
    pub unsafe fn show_arrows(&self, on: bool) {
        let changed = self.rule(|r| core::mem::replace(&mut r.points, on)) != on;
        self.refit(changed);
    }
    /// An arrow points to this object, even from another level, or to [`NOBODY`].
    pub unsafe fn follow(&self, object: u16) {
        let changed = self.rule(|r| core::mem::replace(&mut r.target, object)) != object;
        self.refit(changed);
    }
}

impl Own for Widget {
    unsafe fn update(&self, base: Base) {
        self.collect();
        base.update();
    }
    unsafe fn draw(&self, base: Base) {
        if self.is_ready() {
            base.draw();
        } else {
            self.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_shown() {
        let mut r = Rules::default();
        assert!(r.shows(c"task", 1, true) && !r.shows(c"door", 1, false));
        put(&mut r.hidden, c"task", true);
        assert!(!r.shows(c"task", 1, true) && r.shows(c"door", 1, true));
        r.target = 5;
        assert!(r.shows(c"door", 5, false) && r.points_to(c"door", 5) && !r.points_to(c"door", 6));
        r.points = false;
        assert!(!r.shows(c"door", 5, false) && !r.points_to(c"door", 5));
        r.set_color(3, 7);
        r.set_color(3, 8);
        assert_eq!([r.color(3, 1), r.color(4, 1)], [8, 1]);
        r.set_color(3, 0);
        assert_eq!(r.color(3, 1), 1);
    }

    #[test]
    fn arrows() {
        let mut r = Rules::default();
        assert!(put(&mut r.pointing, c"task", true) && !put(&mut r.pointing, c"task", true));
        assert_eq!(r.refit(c"task", 1, false, true), Refit::Forget);
        assert_eq!(r.refit(c"task", 1, false, false), Refit::Keep);
        assert!(put(&mut r.pointing, c"task", false) && !put(&mut r.pointing, c"task", false));
        assert_eq!([r.refit(c"task", 1, true, true), r.refit(c"task", 1, false, true)], [Refit::DropArrow, Refit::Keep]);
    }

    #[test]
    fn sizes_and_times() {
        let mut r = Rules { has_map: true, interval: 100, ..Rules::default() };
        let bound = Rect::new(0.0, 0.0, 50.0, 20.0);
        assert_eq!([r.zoom(10.0, 5.0, &bound), r.zoom(0.0, 5.0, &bound), r.zoom(10.0, 0.0, &bound)], [Some(Vec2::new(25.0, 10.0)), None, None]);
        assert_eq!([r.is_due(100), r.is_due(199), r.is_due(200)], [true, false, true]);
        assert_eq!((r.scale_spots(-1.0), r.scale_spots(2.0), r.scale_spots(2.0), r.arrow_scale()), (false, true, false, 2.0));
        assert_eq!((r.scale_arrows(3.0), r.arrow_scale(), r.turned()), (true, 3.0, 0.0));
    }
}

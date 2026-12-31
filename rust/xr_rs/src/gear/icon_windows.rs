//! Controls that show an item as a 3D model (`CUI3dStatic`). Once a frame, before any window is drawn, the models of all
//! that can be seen are drawn next to each other into one picture, and each control then only draws its part of it. Those
//! that found no place there draw their model straight to the screen. How large and where: [`super::icons`].

use crate::attached::{host, owner, place, WORLD};
use crate::engine_device::data;
use crate::graphics::showing::icons;
use crate::graphics::hands::{self as models, Look};
use crate::graphics::model_pool;
use crate::object::Object;
use crate::{the_level, whole};
use super::icons::{attached, Fit, Room, Shelf, PADDING};
use crate::graphics::kept_shaders::xr_rs_ui_shader;
use crate::graphics::painter::xr_rs_painter_drop_shader;
use crate::interface::drawing::Pic;
use crate::interface::{native, screen};
use crate::math::{Matrix, Rect, Vec2, Vec3};
use core::cell::Cell;
use core::ffi::{c_char, CStr};
use core::ptr::null_mut;
use std::sync::Mutex;

/// `UI_3D_ICON_DISTANCE`: from the eye
const DISTANCE: f32 = 10.0;
/// The size of the interface
const SCREEN: Vec2 = Vec2::new(1024.0, 768.0);
/// No object, and no frame
const NO_ID: u16 = u16::MAX;
const NEVER: u32 = u32::MAX;

/// `CUI3dStatic`
pub type Window = crate::interface::window_tree::Face;

fn now() -> u32 {
    // SAFETY: the engine has it for good.
    unsafe { (*data()).frame }
}

/// `XrRsIcon`: what is behind such a control. The game may ask again while it answers, so nothing is borrowed.
pub struct Icon {
    window: Window,
    angles: Cell<Vec3>,
    scale: Cell<f32>,
    object: Cell<Option<Object>>,
    id: Cell<u16>,
    /// Of its own, if it shows no object
    model: Cell<Look>,
    /// The frame that it has a part of the picture for
    frame: Cell<u32>,
    part: Cell<Rect>,
    margin: Cell<Vec2>,
}

/// All of them, as they were made. The addresses of [`Icon`]s
static ALL: Mutex<Vec<usize>> = Mutex::new(Vec::new());

fn all() -> std::sync::MutexGuard<'static, Vec<usize>> {
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

/// If they have a part in common, even if that is only a line
fn meet(a: &Rect, b: &Rect) -> bool {
    !(a.x1 > b.x2 || a.x2 < b.x1 || a.y1 > b.y2 || a.y2 < b.y1)
}

impl Icon {
    /// Forgets an object that is gone. Scripts may keep the control longer than the level, so the object is not touched
    /// before it is found. Returns its model, if that is loaded already.
    unsafe fn object_model(&self) -> Option<Look> {
        let object = self.object.get()?;
        if the_level::is_there() && whole::game().find_any(self.id.get()) == Some(object) && !object.goes() {
            let model: Look = object.visual().cast();
            return (!model.is_null()).then_some(model);
        }
        self.set_object(None);
        self.frame.set(NEVER);
        None
    }

    fn set_object(&self, object: Option<Object>) {
        self.object.set(object);
        self.id.set(object.map_or(NO_ID, Object::id));
    }

    unsafe fn free_model(&self) {
        model_pool::give_back_if_there(self.model.replace(null_mut()), false);
    }

    unsafe fn has_model(&self) -> bool {
        self.object_model().is_some() || !self.model.get().is_null()
    }

    unsafe fn rect(&self) -> Rect {
        self.window.on_screen()
    }

    /// Neither it nor what it is in is hidden, and it has not scrolled away.
    unsafe fn is_seen(&self) -> bool {
        let rect = self.rect();
        if !meet(&Rect::new(0.0, 0.0, SCREEN.x, SCREEN.y), &rect) {
            return false;
        }
        let mut window = self.window;
        while !window.is_none() {
            // Of a list that scrolls only a part can be seen.
            if !window.is_shown() || native::list_seen(window).is_some_and(|part| !meet(&part, &rect)) {
                return false;
            }
            window = window.parent();
        }
        true
    }

    /// Adds its model, with all that hangs on it, so that it fills `icon` of a picture.
    unsafe fn add_models(&self, icon: Rect, picture: Vec2, aspect: Option<f32>) {
        icons::no_owner();
        let of_object = self.object_model();
        let model = of_object.unwrap_or(self.model.get());
        if model.is_null() {
            return;
        }
        let camera = &(*data()).numbers;
        let mut fit = Fit {
            bounds: *models::range(model),
            radius: (*models::ball(model)).r,
            angles: self.angles.get(),
            scale: self.scale.get(),
            distance: DISTANCE,
            icon,
            picture,
            aspect: aspect.unwrap_or(camera.aspect),
            view: camera.view,
            place: Matrix::IDENTITY,
        };
        fit.decide();
        icons::add(model, &fit.place);
        if let Some(object) = self.object.get().filter(|_| of_object.is_some()) {
            add_all_on(owner::of(object.address().cast()), model, fit.place);
        }
    }

    unsafe fn draw(&self) {
        if !self.has_model() {
            return native::draw_as_kind(self.window);
        }
        let rect = self.rect();
        if self.frame.get() == now() {
            // The model is turned already, whatever the picture of the control would be.
            let margin = screen::from_screen(self.margin.get());
            let at = Vec2::new(rect.x1 - margin.x, rect.y1 - margin.y);
            let size = Vec2::new((rect.x2 - rect.x1) + margin.x * 2.0, (rect.y2 - rect.y1) + margin.y * 2.0);
            let mut part = Pic { pos: at, color: native::tint(self.window), ..Pic::default() };
            part.set_size(size);
            part.show_part(self.part.get());
            let shader = xr_rs_ui_shader(c"hud\\default".as_ptr(), c"$user$ui_3d_icons".as_ptr(), true);
            screen::draw_with(shader, |on| part.draw(None, on));
            xr_rs_painter_drop_shader(shader);
        } else {
            icons::collect(true);
            self.add_models(rect, SCREEN, None);
            icons::collect(false);
            icons::draw_direct();
        }
        native::draw_children(self.window);
    }
}

/// What scripts have attached to an object or to such a thing, whose model `on` is there in an icon, if it is not only seen in the hands
unsafe fn add_all_on(all: *const owner::Named, on: Look, place: Matrix) {
    owner::each(all, |t| unsafe {
        if (*t).whole.seen.kind != WORLD {
            return;
        }
        let bones = models::bones(on);
        let bone = (!bones.is_null()).then(|| *place::bone_of(t, bones));
        let place = attached(&place, bone.as_ref(), &(*t).whole.seen.hung.place);
        let model = host::look(t);
        icons::add(model, &place);
        add_all_on(&raw const (*t).children, model, place);
    });
}

/// `CUI3dStatic::PrepareAtlas`
unsafe fn draw_all() {
    let icons: Vec<&Icon> = all().iter().map(|&icon| &*(icon as *const Icon)).collect();
    if icons.is_empty() {
        return;
    }
    let Some((picture, resolution)) = icons::picture() else { return };
    let mut wanted = Vec::new();
    for icon in icons {
        icon.frame.set(NEVER);
        if !icon.has_model() || !icon.is_seen() {
            continue;
        }
        let size = screen::to_screen(icon.window.size());
        let mut room = Room { size, resolution, scale: icon.scale.get(), picture, content: [0; 2], margin: [0; 2], whole: [0; 2], fits: 0 };
        room.decide();
        if room.fits != 0 {
            wanted.push((icon, room));
        }
    }
    wanted.sort_by_key(|(_, room)| core::cmp::Reverse(room.whole[1]));

    let (mut x, mut y, mut height) = (PADDING, PADDING, 0);
    let mut placed = Vec::new();
    for (icon, room) in wanted {
        let mut shelf = Shelf { room, x, y, height, is_placed: 0, whole: Rect::default(), content: Rect::default(), margin: Vec2::ZERO };
        shelf.decide();
        Shelf { x, y, height, .. } = shelf;
        if shelf.is_placed != 0 {
            icon.part.set(shelf.whole);
            icon.margin.set(shelf.margin);
            placed.push((icon, shelf.content));
        }
    }
    if placed.is_empty() || !icons::begin() {
        return;
    }
    let size = Vec2::new(picture[0] as f32, picture[1] as f32);
    icons::collect(true);
    for (icon, content) in &placed {
        icon.add_models(*content, size, Some(size.y / size.x));
    }
    icons::collect(false);
    icons::end();
    for (icon, _) in placed {
        icon.frame.set(now());
    }
}

/// # Safety
/// `window` lives until [`xr_rs_icon_free`].
pub unsafe fn xr_rs_icon_new(window: Window) -> *mut Icon {
    let icon = Box::into_raw(Box::new(Icon {
        window,
        angles: Cell::new(Vec3::ZERO),
        scale: Cell::new(1.0),
        object: Cell::new(None),
        id: Cell::new(NO_ID),
        model: Cell::new(null_mut()),
        frame: Cell::new(NEVER),
        part: Cell::new(Rect::default()),
        margin: Cell::new(Vec2::ZERO),
    }));
    all().push(icon as usize);
    icon
}
/// # Safety
/// The last use of what [`xr_rs_icon_new`] has returned
pub unsafe fn xr_rs_icon_free(icon: *mut Icon) {
    all().retain(|&other| other != icon as usize);
    Box::from_raw(icon).free_model();
}
pub fn xr_rs_icon_turn(icon: &Icon, x: f32, y: f32, z: f32) {
    icon.angles.set(Vec3::new(x, y, z));
}
pub fn xr_rs_icon_scale(icon: &Icon, scale: f32) {
    icon.scale.set(scale);
}
/// Shows an object of the level, or nothing.
///
/// # Safety
/// The object is there.
pub unsafe fn xr_rs_icon_object(icon: &Icon, object: Option<Object>) {
    icon.free_model();
    icon.set_object(object);
}
/// Shows a model alone, or nothing without a name.
///
/// # Safety
/// `name` is null or a text.
pub unsafe fn xr_rs_icon_model(icon: &Icon, name: *const c_char) {
    icon.set_object(None);
    icon.free_model();
    if !name.is_null() && *name != 0 {
        let model: Look = model_pool::xr_rs_pool_create(name, false);
        assert!(!model.is_null(), "there is no model {:?}", CStr::from_ptr(name));
        let bones = models::bones(model);
        if !bones.is_null() {
            models::calculate_anew(bones);
        }
        icon.model.set(model);
    }
}
/// # Safety
/// The window is there.
pub unsafe fn xr_rs_icon_draw(icon: &Icon) {
    icon.draw();
}
/// Once a frame, before windows are drawn
///
/// # Safety
/// All windows with such an icon are there.
pub unsafe fn xr_rs_icons_draw_all() {
    draw_all();
}

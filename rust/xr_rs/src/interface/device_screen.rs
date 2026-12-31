//! What the screens of devices in the hand show: the number on the dosimeter, and the signs on the detectors of the best kinds. From
//! `CUIDeviceScreen`.

use super::native::face::xr_rs_window_load_with;
use super::page::{Control, Kind, Layout, Owned};
use super::screen::show_inside;
use super::shared::RefCell;
use super::things::condition_of;
use super::xml::Node;
use crate::anomalies::detectors::Screen as Sight;
use crate::engine_device::data;
use crate::graphics::picture_list::xr_rs_pictures_world;
use crate::math::{Matrix, Rect, Vec2, Vec3};
use crate::text_and_console::settings::say;
use crate::things::controlled;
use crate::whole::everybody;
use core::cell::Cell;
use core::ffi::CStr;
use std::collections::HashMap;
use std::ffi::CString;

// ---- the dosimeter ----

const MOST: f32 = 5000.0;
const DIGITS: [&CStr; 4] = [c"dosimeter:seg1", c"dosimeter:seg2", c"dosimeter:seg3", c"dosimeter:seg4"];
/// How long its light is on or off
const BLINK: u32 = 1000;
/// How long the last digit stays as it is without radiation
const NOISE: u32 = 3000;

struct Dosimeter {
    window: Owned,
    digits: [Control; 4],
    light: Control,
    blinked: Cell<u32>,
    /// What is added now, and since when
    noise: Cell<(f32, u32)>,
}

impl Dosimeter {
    unsafe fn new() -> Dosimeter {
        let l = Layout::open(c"ui_dosimeter.xml");
        let window = Owned::from(&l, c"dosimeter", Kind::Window);
        let part = |path| Control::from(&l, path, Kind::Static, window.0);
        part(c"dosimeter:wrk_area");
        let digits = DIGITS.map(part);
        let light = part(c"dosimeter:work");
        Dosimeter { window, digits, light, blinked: Cell::new(0), noise: Cell::new((0.0, 0)) }
    }

    unsafe fn update(&self) {
        let radiation = controlled().map_or(0.0, |player| (*condition_of(player)).body.radiation * 100.0);
        let value = radiation * 38.7 + self.noise.get().0;
        let value = if value >= MOST { MOST } else { value };
        for (digit, control) in digits(value).into_iter().zip(self.digits) {
            let picture = CString::new(format!("green_{}", digit as char)).unwrap_or_default();
            xr_rs_window_load_with(control.face(), picture.as_ptr(), c"hud\\p3d".as_ptr()); // it lies in the world
        }
        let now = (*data()).time.global_ms;
        if now > self.blinked.get().wrapping_add(BLINK) {
            self.light.show(!self.light.is_shown() || value >= MOST);
            self.blinked.set(now);
        }
        if now > self.noise.get().1.wrapping_add(NOISE) {
            self.noise.set((0.5 * everybody().random().rand_f(), now));
        }
        self.window.0.update();
    }
}

/// The last four digits of the number
fn digits(value: f32) -> [u8; 4] {
    let text = format!("{value:05.0}");
    text.as_bytes()[1..5].try_into().expect("four digits")
}

// ---- the detectors ----

struct Detector {
    window: Owned,
    area: Control,
    /// What stands for things: by their sections, or for all artefacts
    signs: HashMap<CString, Control>,
    shown: RefCell<Vec<(Control, Vec3)>>,
}

impl Detector {
    /// `tag`: the element of the layout file that is about this kind
    unsafe fn new(tag: &CStr) -> Detector {
        let l = Layout::open(c"ui_detector_artefact.xml");
        let window = Owned::from(&l, tag, Kind::Window);
        let area = CString::new([tag.to_bytes(), b":wrk_area"].concat()).expect("no zero inside");
        let area = Control::from(&l, &area, Kind::Window, window.0);
        let element = l.element(tag);
        let names = l.all_in(element, c"palette").into_iter().map(|e| CString::new(e.text(c"id")).unwrap_or_default());
        let sign = |(i, name): (usize, CString)| {
            let sign = Control::alone(Kind::Static);
            sign.read_at(&l, c"palette", i as i32);
            area.attach(sign);
            sign.face().set_custom_draw(true); // the windows above no longer draw it
            (name, sign)
        };
        let signs = l.within(element, || names.enumerate().map(sign).collect());
        Detector { window, area, signs, shown: RefCell::default() }
    }

    unsafe fn draw(&self, range: f32) {
        self.window.0.draw();
        let (corner, size) = (self.area.face().on_screen().lt(), self.area.size());
        let (eyes, looks) = ((*data()).numbers.position, (*data()).numbers.direction);
        show_inside(Some(&Rect::new(corner.x, corner.y, size.x, size.y)));
        for &(sign, item) in self.shown.borrow().iter() {
            let mut sight = Sight { eyes, looks, item, size, corner, range, at: Vec2::ZERO };
            sight.decide();
            sign.place(sight.at);
            sign.draw();
        }
        show_inside(None);
    }
}

// ---- for the devices ----

enum Kinds {
    Dosimeter(Dosimeter),
    Detector(Detector),
}

/// What a device shows, once it was in the hands
pub struct Screen(Kinds);

// SAFETY of all of these: only the main thread works on the windows, and they are there as long as this.
impl Screen {
    pub fn dosimeter() -> Screen {
        Screen(Kinds::Dosimeter(unsafe { Dosimeter::new() }))
    }

    /// `tag`: the element of the layout file that is about this kind
    pub fn detector(tag: &CStr) -> Screen {
        Screen(Kinds::Detector(unsafe { Detector::new(tag) }))
    }

    pub fn update(&self) {
        unsafe {
            match &self.0 {
                Kinds::Dosimeter(d) => d.update(),
                Kinds::Detector(d) => d.window.0.update(),
            }
        }
    }

    /// `place`: where it is in the world. `range`: how far a detector sees
    pub fn draw(&self, place: &Matrix, range: f32) {
        xr_rs_pictures_world(place);
        unsafe {
            match &self.0 {
                Kinds::Dosimeter(d) => {
                    d.window.0.draw();
                    show_inside(None);
                }
                Kinds::Detector(d) => d.draw(range),
            }
        }
    }

    /// A detector shows nothing any more.
    pub fn clear(&self) {
        if let Kinds::Detector(d) = &self.0 {
            d.shown.borrow_mut().clear();
        }
    }

    /// A detector shows a sign where something is.
    pub fn show(&self, at: Vec3, sign: &CStr) {
        let Kinds::Detector(d) = &self.0 else { return };
        match d.signs.get(sign) {
            Some(&sign) => d.shown.borrow_mut().push((sign, at)),
            None => say([b"! RegisterItemToDraw. static not found for [", sign.to_bytes(), b"]"].concat()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_are_those_of_c() {
        assert_eq!([0.0, 0.5, 1.5, 12.4, 4999.7, 5000.0].map(digits), [*b"0000", *b"0000", *b"0002", *b"0012", *b"5000", *b"5000"]);
    }
}

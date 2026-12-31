//! The PDA's page of ranking: what scripts count, the player's achievements, and a list of the best stalkers with the player below.
//! Scripts say what is shown, and every few seconds they are asked again.

#![allow(clippy::missing_safety_doc)]

use super::page::clock;
use crate::scripts::ask;
use super::own::{self, Base, Own};
use super::page::{cursor, translated, Control, Kind, Layout, Owned, Settings};
use super::pda::{after, is_update_due, row_height};
use super::shared::{OnceCell, Rc};
use super::window_tree::Face;
use super::xml::Node;
use crate::math::Vec2;
use core::cell::Cell;
use core::ffi::{c_int, CStr};
use std::ffi::CString;


const VALUE_COLOR: u32 = 0xffaa_aaaa;

/// The text is good until scripts are asked again.
unsafe fn told(function: &CStr, about: u8) -> Option<CString> {
    ask::exists(function).then(|| ask::ask_text(function, (f64::from(about),)).unwrap_or_default())
}

/// `XrRsRankingPage`
pub struct Page {
    /// When scripts were asked
    asked: Cell<u32>,
    parts: OnceCell<Parts>,
}

/// The script function of an achievement has to be there.
unsafe fn achieved(function: &CStr) -> bool {
    ask::ask::<bool>(function, ()).unwrap_or_else(|| {
        crate::configs::stop(&[b"There is no script function ", function.to_bytes()].concat());
        false
    })
}

struct Parts {
    /// Milliseconds until scripts are asked again
    delay: u32,
    counts: Vec<Control>,
    achievements: Vec<Achievement>,
    /// The best, and then the player
    people: Vec<Person>,
}

/// A line that is in its list only while it is shown
struct Row {
    list: Control,
    window: Owned,
    is_listed: Cell<bool>,
    name: Control,
    about: Control,
    icon: Control,
    hint: Owned,
}

struct Achievement {
    row: Row,
    function: CString,
    can_be_lost: bool,
}

struct Person {
    row: Row,
    place: u8,
}

impl Row {
    unsafe fn new(l: &Layout, path: &CStr, list: Control) -> Row {
        let window = Owned::from(l, path, Kind::Window);
        let w = window.0;
        let row = l.within(l.element(path), || Row {
            list,
            window,
            is_listed: Cell::new(false),
            name: Control::from(l, c"name", Kind::Text, w),
            about: Control::from(l, c"descr", Kind::Text, w),
            icon: Control::from(l, c"icon", Kind::Static, w),
            hint: Owned::from(l, c"hint_wnd", Kind::Hint),
        });
        w.show(false);
        row
    }
    unsafe fn grow(&self) {
        self.about.grow_to_text();
        let size = self.window.0.size();
        self.window.0.resize(Vec2::new(size.x, row_height(self.about.size().y, size.y)));
    }
    unsafe fn list(&self) {
        self.is_listed.set(true);
        self.list.list_add(self.window.0);
        self.window.0.show(true);
    }
    unsafe fn hide(&self) {
        if self.is_listed.replace(false) {
            self.list.list_remove(self.window.0);
            self.window.0.show(false);
        }
    }
    unsafe fn draw_hint(&self) {
        if self.window.0.is_shown() && self.window.0.face().on_screen().contains(cursor()) {
            self.hint.0.draw();
        }
    }
}

impl Achievement {
    unsafe fn new(l: &Layout, list: Control, section: &CStr) -> Achievement {
        let row = Row::new(l, c"achievements_itm", list);
        let from = Settings(section);
        row.name.named_text(from.text(c"name"));
        row.about.named_text(from.text(c"desc"));
        row.grow();
        row.hint.0.text(translated(from.text(c"hint")));
        row.icon.picture(from.text(c"icon"));
        Achievement { row, function: from.text(c"functor").into(), can_be_lost: Settings(section).is_on(c"repeatable") }
    }

    unsafe fn update(&self) {
        let row = &self.row;
        if row.is_listed.get() && !self.can_be_lost {
            return;
        }
        match achieved(&self.function) {
            false => row.hide(),
            true if !row.is_listed.get() => row.list(),
            true => {}
        }
    }
}

impl Person {
    unsafe fn new(l: &Layout, list: Control, place: u8, path: &CStr) -> Person {
        let row = Row::new(l, path, list);
        row.icon.cover_with_picture();
        Person { row, place }
    }

    unsafe fn update(&self) {
        let row = &self.row;
        match ask::ask::<bool>(c"pda.coc_rankings_can_show", (f64::from(self.place),)).map_or(-1, c_int::from) {
            0 => return row.hide(),
            1 if !row.is_listed.get() => {}
            _ => return,
        }
        if let Some(name) = told(c"pda.coc_rankings_set_name", self.place).as_deref() {
            row.name.text(name);
        }
        if let Some(about) = told(c"pda.coc_rankings_set_description", self.place).as_deref() {
            row.about.text(about);
            row.grow();
        }
        if let Some(hint) = told(c"pda.coc_rankings_set_hint", self.place).as_deref() {
            row.hint.0.text(translated(hint));
        }
        if let Some(icon) = told(c"pda.coc_rankings_set_icon", self.place).as_deref() {
            if !icon.is_empty() {
                row.icon.picture(icon);
            }
        }
        row.list();
    }
}

impl Page {
    unsafe fn build(self: &Rc<Page>, layout: &CStr) -> Control {
        let l = Layout::open(layout);
        let w = own::window(Kind::Window, self.clone()).to_owner();
        w.read(&l, c"main_wnd");
        let delay = l.element(c"main_wnd").int(c"delay", 3000) as u32;
        Control::from(&l, c"background", Kind::Frame, w);
        Control::from(&l, c"down_background", Kind::Frame, w);

        let stats = l.element(c"stat_info");
        let count = l.all_in(stats, c"stat").len();
        let counts = l.within(stats, || {
            let color = l.color(c"value", 0xffff_ffff);
            let part = |i| {
                let c = Control::new(Kind::Text, w);
                c.read_at(&l, c"stat", i as i32);
                c
            };
            let pair = |i| {
                let caption = part(i);
                caption.fit_width();
                let value = part(i);
                value.text_color(color);
                value.place(Vec2::new(after(caption.pos().x, caption.size().x, 5.0), caption.pos().y));
                value
            };
            (0..count).map(pair).collect()
        });

        Control::from(&l, c"achievements_background", Kind::Frame, w);
        let list = Control::from(&l, c"achievements_wnd", Kind::List, w);
        let achievements = Settings(c"achievements").lines().map(|section| Achievement::new(&l, list, section)).collect();

        Control::from(&l, c"coc_ranking_background", Kind::Frame, w);
        let list = Control::from(&l, c"coc_ranking_wnd", Kind::List, w);
        let places = ask::ask::<u8>(c"pda.get_rankings_array_size", ()).unwrap_or(50);
        let mut people: Vec<_> = (1..=places).map(|place| Person::new(&l, list, place, c"coc_ranking_itm")).collect();
        let list = Control::from(&l, c"coc_ranking_wnd_actor", Kind::List, w);
        people.push(Person::new(&l, list, places.wrapping_add(1), c"coc_ranking_itm_actor"));

        _ = self.parts.set(Parts { delay, counts, achievements, people });
        w
    }

    unsafe fn ask(&self) {
        let Some(p) = self.parts.get() else { return };
        for a in &p.achievements {
            a.update();
        }
        for person in &p.people {
            person.update();
        }
        for (value, i) in p.counts.iter().zip(0..) {
            if let Some(text) = told(c"pda.get_stat", i).as_deref() {
                value.text_color(VALUE_COLOR);
                value.named_text(text);
            }
        }
    }

    fn rows(&self) -> impl Iterator<Item = &Row> {
        self.parts.get().into_iter().flat_map(|p| p.achievements.iter().map(|a| &a.row).chain(p.people.iter().map(|p| &p.row)))
    }
}

impl Own for Page {
    unsafe fn show(&self, base: Base, shown: bool) {
        if shown {
            self.ask();
        }
        base.show(shown);
    }

    /// The lists arrange themselves when they are drawn.
    unsafe fn update(&self, _: Base) {
        let Some(p) = self.parts.get() else { return };
        let now = clock().now;
        if is_update_due(now, self.asked.get(), p.delay) {
            self.asked.set(now);
            self.ask();
        }
    }
}

// ---- for C++, declared in src/xrGame/xr_rs_ranking_page.h ----

/// Makes the page. Its window is the caller's, and the result lives as long as that window.
pub(super) unsafe fn new(layout: &CStr, window: &mut Face) -> *const Page {
    let page = Rc::new(Page { asked: Cell::new(clock().now), parts: OnceCell::new() });
    *window = page.build(layout).face();
    Rc::as_ptr(&page)
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ranking_page_draw_hint(page: &Page) {
    for row in page.rows() {
        row.draw_hint();
    }
}
/// Empties the lists.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ranking_page_empty(page: &Page) {
    for row in page.rows() {
        row.hide();
    }
}


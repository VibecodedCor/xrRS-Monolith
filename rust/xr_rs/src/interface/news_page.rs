//! The PDA's page of news: those of one day, newest first, with check boxes for news and talks and buttons for the days. Which news
//! are shown is in [`super::news`]. They get their lines bit by bit, because there can be thousands of them.

#![allow(clippy::missing_safety_doc)]

use super::native::game_time;
use super::news::News;
use super::own::{self, button, key, Base, Own};
use super::page::{joined, said, translated, Control, Kind, Layout, Owned};
use super::pda::{self, Key};
use super::shared::{OnceCell, Rc, RefCell};
use super::window_tree::Face;
use crate::game_logic::date_time::split_time;
use crate::creatures;
use crate::math::Vec2;
use crate::player_news;
use crate::scripts::on_level;
use core::cell::Cell;
use core::ffi::{c_void, CStr};
use std::ffi::CString;

const MONTHS: [&CStr; 12] = [
    c"month_january",
    c"month_february",
    c"month_march",
    c"month_april",
    c"month_may",
    c"month_june",
    c"month_july",
    c"month_august",
    c"month_september",
    c"month_october",
    c"month_november",
    c"month_december",
];

/// `XrRsNewsPage`
pub struct Page {
    news: RefCell<News>,
    parts: OnceCell<Parts>,
    /// In the list
    listed: RefCell<Vec<Rc<Row>>>,
    /// They come into the list with the next update.
    ready: RefCell<Vec<Rc<Row>>>,
    /// Lines that are not needed now
    spare: RefCell<Vec<Rc<Row>>>,
}

struct Parts {
    layout: Layout,
    list: Control,
    /// Check boxes
    news: Control,
    talks: Control,
    day_caption: Control,
    day: Control,
    back: Control,
    forth: Control,
}

/// One line
struct Row {
    window: Owned,
    time: Cell<u64>,
    picture: Control,
    caption: Control,
    text: Control,
    date: Control,
}

/// Nothing in a line changes by itself.
struct Still;
impl Own for Still {
    unsafe fn update(&self, _: Base) {}
}

unsafe fn date(time: u64) -> CString {
    let month = translated(MONTHS[split_time(time).months as usize - 1]);
    CString::new(pda::date_text(time, month.to_bytes(), pda::date_to::DAY, b',').as_bytes()).expect("no zero inside")
}

impl Row {
    unsafe fn new(l: &Layout) -> Row {
        let window = own::window(Kind::Window, Rc::new(Still));
        let w = window.0;
        w.read(l, c"logs_item");
        l.within(l.element(c"logs_item"), || {
            let picture = Control::from(l, c"image", Kind::Static, w);
            picture.cover_with_picture();
            let caption = Control::from(l, c"caption_static", Kind::Text, w);
            let text = Control::from(l, c"text_static", Kind::Text, w);
            let date = Control::from(l, c"date_static", Kind::Text, w);
            Row { window, time: Cell::new(0), picture, caption, text, date }
        })
    }

    unsafe fn fill(&self, news: &player_news::News) {
        let Row { picture, caption, text, date: at, .. } = *self;
        self.time.set(news.time);
        let hours = pda::time_text(news.time, pda::time_to::MINUTES, b':', true);
        at.text(&joined(&[hours.as_bytes(), b", ", date(news.time).to_bytes(), b" -"], 256));
        at.fit_width();

        caption.named_text(&news.caption);
        caption.place(Vec2::new(pda::after(at.pos().x, at.size().x, 5.0), caption.pos().y));
        caption.set_width(pda::news_caption_width(text.size().x, at.size().x, caption.size().x));

        text.named_text(&news.text);
        text.grow_to_text();

        picture.picture(&news.picture);
        self.window.0.set_height(pda::news_height(text.pos().y, text.size().y, picture.pos().y, picture.size().y));
    }
}

impl Page {
    unsafe fn build(self: &Rc<Page>, layout: &CStr) -> Control {
        let l = Layout::open(layout);
        let w = own::window(Kind::Window, self.clone()).to_owner();
        w.read(&l, c"main_wnd");
        Control::from(&l, c"background", Kind::Frame, w);
        Control::from(&l, c"center_background", Kind::Frame, w);
        let caption = Control::from(&l, c"center_caption", Kind::Text, w);
        caption.text(&joined(&[said(caption.words()).to_bytes(), translated(c"ui_logs_center_caption").to_bytes()], 256));

        let list = Control::from(&l, c"logs_list", Kind::FixedList, w);
        let news = Control::from(&l, c"filter_news", Kind::Check, w);
        let talks = Control::from(&l, c"filter_talk", Kind::Check, w);
        news.press(true);
        talks.press(true);
        let day_caption = Control::from(&l, c"period_caption", Kind::Text, w);
        let day = Control::from(&l, c"period", Kind::Text, w);
        let back = Control::from(&l, c"btn_prev_period", Kind::Button, w);
        let forth = Control::from(&l, c"btn_next_period", Kind::Button, w);
        self.news.borrow_mut().start_at(on_level::start_time());
        _ = self.parts.set(Parts { layout: l, list, news, talks, day_caption, day, back, forth });
        w
    }

    /// `ReLoadNews`
    unsafe fn reload(&self, p: &Parts) {
        if creatures::player().is_none() {
            self.news.borrow_mut().forget();
            return;
        }
        let day = self.news.borrow().day();
        p.day.text(&date(day));
        let at = pda::day_caption(p.day.pos().x, p.day_caption.size().x, p.back.size().x);
        p.day_caption.place(Vec2::new(at, p.day_caption.pos().y));

        let (times, kinds): (Vec<u64>, Vec<u32>) = player_news::all().iter().map(|news| (news.time, news.kind)).unzip();
        let mut order = vec![0; times.len()];
        let shows = [p.news.is_pressed(), p.talks.is_pressed()];
        let moves = self.news.borrow_mut().choose(&times, &kinds, shows, &mut order);
        if moves {
            player_news::arrange(&order);
        }

        p.list.list_inside().forget_children();
        let listed = self.listed.take();
        for row in &listed {
            row.window.0.face().set_parent(Face::NONE);
        }
        self.spare.borrow_mut().extend(listed);
        self.work();
    }

    /// `PerformWork`: some of those that wait get their line.
    unsafe fn work(&self) {
        let Some(p) = self.parts.get() else { return };
        let mut places = [0; 20];
        let count = self.news.borrow_mut().take(&mut places);
        let all = player_news::all();
        for &place in &places[..count as usize] {
            let spare = self.spare.borrow_mut().pop();
            let row = match spare {
                Some(row) => row,
                None => Rc::new(Row::new(&p.layout)),
            };
            row.fill(&all[place as usize]);
            self.ready.borrow_mut().push(row);
        }
    }

    unsafe fn press(&self, does: Key) -> bool {
        let Some(p) = self.parts.get() else { return false };
        match does {
            Key::Other => return false,
            Key::Control => {}
            Key::Up => p.list.list_nudge(false),
            Key::Down => p.list.list_nudge(true),
            Key::PageUp => p.list.list_step(false),
            Key::PageDown => p.list.list_step(true),
            Key::Begin => p.list.list_to_begin(),
            Key::End => p.list.list_to_end(),
        }
        true
    }
}

impl Own for Page {
    unsafe fn show(&self, base: Base, shown: bool) {
        let now = if shown { game_time() } else { 0 };
        self.news.borrow_mut().show(shown, now);
        if shown {
            self.update(base);
        }
        base.show(shown);
    }

    unsafe fn update(&self, base: Base) {
        base.update();
        let Some(p) = self.parts.get() else { return };
        if self.news.borrow().needs_reload() {
            self.reload(p);
        }
        let ready = self.ready.take();
        if ready.is_empty() {
            return;
        }
        let times: Vec<u64> = ready.iter().map(|row| row.time.get()).collect();
        let mut order = vec![0; times.len()];
        pda::sort_news(&times, true, &mut order);
        for i in order {
            let row = &ready[i as usize];
            p.list.list_add(row.window.0);
            self.listed.borrow_mut().push(row.clone());
        }
    }

    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        base.hear(from, what, data);
        let Some(p) = self.parts.get().filter(|_| what == button::CLICKED) else { return };
        if from == p.news.face() || from == p.talks.face() {
            self.news.borrow_mut().reload();
        } else if from == p.back.face() {
            self.news.borrow_mut().turn(false, 0);
        } else if from == p.forth.face() {
            let now = game_time();
            self.news.borrow_mut().turn(true, now);
        }
    }

    unsafe fn key(&self, base: Base, pressed: i32, action: i32) -> bool {
        let does = self.news.borrow_mut().key(pressed, action == key::PRESSED);
        self.press(does) || base.key(pressed, action)
    }

    unsafe fn held_key(&self, base: Base, held: i32) -> bool {
        let does = self.news.borrow().held_key(held);
        self.press(does) || base.held_key(held)
    }
}

// ---- for C++, declared in src/xrGame/xr_rs_news_page.h ----

/// Makes the page. Its window is the caller's, and the result lives as long as that window.
pub(super) unsafe fn new(layout: &CStr, window: &mut Face) -> *const Page {
    let page = Rc::new(Page {
        news: RefCell::default(),
        parts: OnceCell::new(),
        listed: RefCell::default(),
        ready: RefCell::default(),
        spare: RefCell::default(),
    });
    *window = page.build(layout).face();
    Rc::as_ptr(&page)
}
/// The player's news have changed.
#[no_mangle]
pub extern "C" fn xr_rs_news_page_changed(page: &Page) {
    page.news.borrow_mut().reload();
}
/// Goes on with what waits.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_news_page_work(page: &Page) {
    page.work();
}


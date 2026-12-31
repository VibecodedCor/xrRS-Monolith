//! The messages on the screen: news with a picture, and plain lines. They fade by themselves, and leave when they have, or when
//! others push them out of sight. `CUIMessagesWindow` stays as the window, since scripts know it by name; it asks here for
//! everything it does. Scripts hear of every piece of news and may change its controls, how long it stays, and through it what the
//! PDA lists.

#![allow(clippy::missing_safety_doc)]

use super::own::{self, Base, Held, Own, What};
use super::page::{clock, said, Control, Kind, Layout};
use super::{lights, native, pda};
use super::shared::{OnceCell, Rc, RefCell, Weak};
use super::window_tree::Face;
use crate::math::Vec2;
use crate::player_news::{self, News};
use crate::text_and_console::settings::say;
use core::cell::Cell;
use std::ffi::CString;

/// Flags of `UILanimController.h`: what the light changes
mod light {
    pub const ONLY_ALPHA: u32 = 2;
    pub const TEXT: u32 = 4;
    pub const PICTURE: u32 = 8;
}

/// Fades after `stays` milliseconds.
unsafe fn fade(w: Face, flags: u32, stays: f32) {
    native::face::xr_rs_window_set_light(w, c"ui_main_msgs_short".as_ptr(), flags, stays);
}

pub struct Messages {
    list: Cell<Control>,
    /// Read when the first news come
    layout: OnceCell<Layout>,
    /// Those that are still in the list, and some that are gone
    all: RefCell<Vec<(Face, Weak<Message>)>>,
}

/// One with a picture
struct Message {
    time: u64,
    first_text: CString,
    parts: OnceCell<Parts>,
}

/// What scripts may change
struct Parts {
    caption: Control,
    text: Control,
    picture: Control,
}

impl Own for Message {}

impl Own for Messages {
    fn what(&self) -> What {
        What::Messages
    }
    unsafe fn show(&self, _: Base, shown: bool) {
        self.list.get().show(shown);
    }
    unsafe fn update(&self, base: Base) {
        base.update();
        self.tidy();
    }
}

impl Messages {
    unsafe fn add(&self, news: &News) {
        let l = match self.layout.get() {
            Some(l) => l,
            None => {
                _ = self.layout.set(Layout::open(c"maingame_pda_msg.xml"));
                self.layout.get().expect("just read")
            }
        };
        let message = Rc::new(Message { time: news.time, first_text: news.text.clone(), parts: OnceCell::new() });
        let w = own::window(Kind::Fading, message.clone()).to_parent();
        w.resize(Vec2::new(self.list.get().list_child_width(), 10.0));
        let picture = Control::from(l, c"icon_static", Kind::Static, w);
        picture.cover_with_picture();
        let time = Control::from(l, c"time_static", Kind::Text, w);
        let caption = Control::from(l, c"caption_static", Kind::Text, w);
        let text = Control::from(l, c"msg_static", Kind::Text, w);
        _ = message.parts.set(Parts { caption, text, picture });
        self.list.get().list_add(w);
        {
            let mut all = self.all.borrow_mut();
            all.retain(|(_, message)| message.strong_count() > 0);
            all.push((w.face(), Rc::downgrade(&message)));
        }

        let hours = pda::time_text(news.time, pda::time_to::MINUTES, b':', true);
        time.text(&CString::new(hours.as_bytes()).expect("digits"));
        time.fit_width();
        caption.place(Vec2::new(pda::after(time.pos().x, time.size().x, 3.0), caption.pos().y));
        caption.named_text(&news.caption);
        text.named_text(&news.text);
        text.grow_to_text();
        fade(w.face(), light::ONLY_ALPHA | light::TEXT | light::PICTURE, news.show_time as f32);
        picture.picture(&news.picture);
        w.set_height(pda::message_height(picture.size().y, text.pos().y, text.size().y));

        crate::scripts::windows::tell_of_news([w.face(), time.face(), caption.face(), text.face(), picture.face(), self.list.get().face()]);
        self.list.get().list_changed();
    }

    /// Takes away what has faded and what is not wholly in sight.
    unsafe fn tidy(&self) {
        if !self.list.get().is_shown() {
            return;
        }
        self.remove(|w| !lights::xr_rs_light_is_lit(&mut *native::face::xr_rs_window_light(w), clock().real));
        self.list.get().list_inner_height(); // which puts the others in their places
        let view = self.list.get().face().on_screen();
        self.remove(|w| !pda::is_in_view(&view, &w.on_screen()));
        self.list.get().list_inner_height();
    }

    unsafe fn remove(&self, is_over: impl Fn(Face) -> bool) {
        let over: Vec<Face> = self.list.get().list_inside().children().iter().copied().filter(|&w| is_over(w)).collect();
        for w in over {
            self.list.get().list_remove(Control::of(Kind::Window, w));
        }
    }

    /// The one that a script means, if it is still there
    fn find(&self, w: Face) -> Option<Rc<Message>> {
        self.all.borrow().iter().find(|(face, message)| *face == w && message.strong_count() > 0).and_then(|(_, message)| message.upgrade())
    }
}

// ---- for the game and scripts ----

pub unsafe fn make() -> Face {
    let list = Cell::new(Control::of(Kind::List, Face::NONE));
    let own = Rc::new(Messages { list, layout: OnceCell::new(), all: RefCell::default() });
    let w = native::make_with(Kind::Window, Held::new(Kind::Window, own.clone()), 0.0);
    own.list.set(Control::from(&Layout::open(c"messages_window.xml"), c"sp_log_list", Kind::List, Control::of(Kind::Window, w)));
    w
}
unsafe fn it(m: Face) -> Rc<Messages> {
    Control::of(Kind::Window, m).own()
}
/// `ReceiveNews`
pub unsafe fn add(m: Face, news: &News) {
    it(m).add(news);
}
/// Scripts change how long a message stays, from now on. Nothing happens if `w` is not one.
pub(crate) unsafe fn stay(w: Face, stays: f32) {
    let Some(windows) = super::game_windows::now() else { return };
    let m = it(windows.message_window());
    if m.find(w).is_some() {
        lights::xr_rs_light_restart(&mut *native::face::xr_rs_window_light(w), clock().real);
        fade(w, light::ONLY_ALPHA | light::TEXT | light::PICTURE, stays);
    }
}
/// Scripts have changed what a message says, and the PDA shall say the same.
pub(crate) unsafe fn to_news(w: Face) {
    let Some(windows) = super::game_windows::now() else { return };
    let m = it(windows.message_window());
    let Some(message) = m.find(w) else { return };
    let Some(parts) = message.parts.get() else { return };
    let words = |control: Control| said(control.words()).to_owned();
    let picture = said(super::native::face::xr_rs_window_picture_name(parts.picture.face())).to_owned();
    if player_news::change(message.time, words(parts.caption), words(parts.text), picture) {
        super::game_windows::update_pda();
    } else {
        say([b"![update_pda_news_from_uiwindow] cannot find news by text ", message.first_text.to_bytes()].concat());
    }
}

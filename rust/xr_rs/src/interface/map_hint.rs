//! The hint on the PDA's map (`CUIMapLocationHint`, which is gone): the name of a level or a mark, or what a task is about.

use super::page::{joined, Control, Kind, Layout, Owned};
use super::pda::{text_hint, TaskHint};
use super::pda_ffi::{time_and_date, time_remains};
use super::window::place_hint_inwards;
use crate::math::{Rect, Vec2};
use crate::quests::Quest;
use core::ffi::CStr;

pub struct Hint {
    window: Owned,
    text: Control,
    icon: Control,
    caption: Control,
    time: Control,
    rest: Control,
    story: Control,
    icon_x: f32,
    caption_x: f32,
}

impl Hint {
    pub unsafe fn build(layout: &Layout, path: &CStr) -> Hint {
        let window = Owned::from(layout, path, Kind::Frame);
        let part = |name: &[u8]| Control::from(layout, &joined(&[path.to_bytes(), b":", name], 512), Kind::Static, window.0);
        let text = part(b"simple_text");
        let icon = part(b"t_icon");
        let caption = part(b"t_caption");
        let time = part(b"t_time");
        let rest = part(b"t_time_rem");
        let story = part(b"t_hint_text");
        Hint { icon_x: icon.pos().x, caption_x: caption.pos().x, window, text, icon, caption, time, rest, story }
    }

    unsafe fn show_task(&self, is_task: bool) {
        self.text.show(!is_task);
        for part in [self.icon, self.caption, self.time, self.rest, self.story] {
            part.show(is_task);
        }
    }

    /// `name`: in the table of texts, or the text itself
    pub unsafe fn say(&self, name: &CStr) {
        self.show_task(false);
        self.text.named_text(name);
        self.text.grow_to_text();
        self.window.0.resize(text_hint(self.text.pos(), self.text.size()));
    }

    /// `now` is on the game's clock, in ms.
    pub unsafe fn tell(&self, quest: &Quest, now: u64) {
        self.show_task(true);
        self.icon.picture(&quest.icon.get());
        self.icon.stretch_picture(true);
        self.caption.named_text(&quest.title.get());
        self.caption.grow_to_text();
        let (received, deadline) = (quest.received.get(), quest.deadline.get());
        self.time.text(time_and_date(received).as_text());
        let has_rest = received != deadline; // or there is no hurry
        self.rest.show(has_rest);
        if has_rest {
            self.rest.text(time_remains(now, deadline).as_text());
        }
        self.story.named_text(&quest.story.get());
        self.story.grow_to_text();

        let hint = TaskHint {
            caption_at: self.caption.pos().y,
            caption_height: self.caption.size().y,
            time_height: self.time.size().y,
            rest_height: self.rest.size().y,
            has_rest,
            icon_at: Vec2::new(self.icon_x, self.icon.pos().y),
            icon_height: self.icon.size().y,
            text: self.story.size(),
        };
        let look = hint.look();
        self.icon.place(hint.icon_at);
        self.caption.place(Vec2::new(self.caption_x, hint.caption_at));
        self.caption.set_width(self.time.size().x);
        self.time.place(Vec2::new(self.caption_x, look.time_at));
        self.rest.place(Vec2::new(self.caption_x, look.rest_at));
        self.story.place(Vec2::new(self.icon_x, look.text_at));
        self.window.0.resize(look.size);
    }

    /// Puts it beside the cursor. No if that is not in `area`
    pub unsafe fn fit(&self, area: &Rect, cursor: Vec2) -> bool {
        let place = place_hint_inwards(self.window.0.size(), area, 0.0, cursor);
        if let Some(at) = place {
            self.window.0.place(at);
        }
        place.is_some()
    }

    pub unsafe fn draw(&self) {
        self.window.0.draw();
    }
}

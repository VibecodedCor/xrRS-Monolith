//! The minimap on the display: its frame, the ring around it with the compass, the clock and the number of people near, and how the map in
//! it ([`View`]) follows the player. Scripts know it as `CUIZoneMap`.
//!
//! The layout is `zone_map.xml`.

#![allow(clippy::missing_safety_doc)]

use super::hud::{camera_heading, minimap, minimap_size};
use super::map_doors::{self, game_ini, ini_here, Section};
use super::native::{game_time, map_face};
use super::things;
use crate::num::atoi;
use super::map_view::{View, SHADER};
use super::page::{clock, narrow, Control, Kind, Layout, Owned};
use super::pda_ffi::time_of_day;
use super::shared::Rc;
use super::xml::Node;
use crate::engine_device::data;
use crate::math::{Rect, Vec2};
use core::cell::Cell;
use core::ffi::CStr;
use std::ffi::CString;

/// Counting people is only worth it once in so many frames.
const COUNT_EVERY: u32 = 20;
/// The level has no map for this place alone.
const WHOLE_LEVEL: u8 = u8::MAX;

/// `CUIZoneMap`. One that a script makes has nothing in it.
#[derive(Default)]
pub struct ZoneMap {
    /// Drawn
    pub visible: bool,
    /// Neither drawn nor updated, as scripts want
    pub disabled: bool,
    parts: Option<Parts>,
}

struct Parts {
    frame: Owned,
    ring: Owned,
    map: Rc<View>,
    turns: bool,
    compass: Control,
    time: Control,
    count: Control,
    /// Which map of the level is shown
    part: Cell<u8>,
}

impl ZoneMap {
    /// One with nothing in it, which only scripts make
    pub fn empty() -> ZoneMap {
        ZoneMap { visible: true, ..ZoneMap::default() }
    }
    pub unsafe fn build(&mut self) {
        (self.visible, self.parts) = (true, Some(Parts::new()));
    }
    fn parts(&self) -> &Parts {
        self.parts.as_ref().expect("this small map has nothing in it")
    }
    /// The window with the map
    pub fn frame(&self) -> Control {
        self.parts().frame.0
    }
    /// What is around it
    pub fn ring(&self) -> Control {
        self.parts().ring.0
    }
    pub unsafe fn draw(&self) {
        if self.visible && !self.disabled {
            self.parts().draw();
        }
    }
    pub unsafe fn update(&self) {
        if !self.disabled {
            self.parts().update();
        }
    }
    /// `SetupCurrentMap`: the player is on another level.
    pub unsafe fn read_level(&self) {
        self.parts().read_level();
    }
    /// `OnSectorChanged`: some levels have another map for places below the ground.
    pub unsafe fn enter(&self, sector: i32) {
        self.parts().enter(sector);
    }
    /// The number of people begins to blink again.
    pub unsafe fn blink(&self) {
        self.parts().count.blink_again();
    }
}

impl Parts {
    unsafe fn new() -> Parts {
        let l = Layout::open(c"zone_map.xml");
        const FRAME: &CStr = c"minimap:level_frame";
        let ring = Owned::from(&l, c"minimap:background", Kind::Static);
        let frame = Owned::from(&l, FRAME, Kind::Window);
        let time = Control::from(&l, c"minimap:clock_wnd", Kind::Static, ring.0);

        let look = l.element(FRAME);
        let is_on = |name| look.int(name, 1) != 0;
        let (turns, is_round) = (is_on(c"rotate"), is_on(c"rounded"));
        let (window, map) = View::minimap(is_round, turns);
        map_face::let_turn(window.0.face(), true);
        window.0.tint(l.color(FRAME, 0xff));
        frame.0.attach(window.to_parent());
        let compass = Control::from(&l, c"minimap:compass", Kind::Static, ring.0);
        let center = Control::from(&l, c"minimap:center", Kind::Static, frame.0);

        let kx = if is_on(c"aspect") { narrow() } else { 1.0 };
        let place = minimap(frame.0.pos(), frame.0.size(), ring.0.size().y, kx, look.int(c"ratio_mode", 0), is_round);
        frame.0.resize(place.size);
        frame.0.place(place.at);
        ring.0.set_height(place.around.y);
        ring.0.set_width(place.around.x);
        ring.0.place(Rect::new(place.at.x, place.at.y, place.at.x + place.size.x, place.at.y + place.size.y).center());
        let size = frame.0.size();
        center.place(Vec2::new(size.x / 2.0, size.y / 2.0));

        // These have their places as parts of the ring.
        let counter = Control::from(&l, c"minimap:static_counter", Kind::Static, ring.0);
        let count = Control::from(&l, c"minimap:static_counter:text_static", Kind::Text, counter);
        let around = ring.0.size();
        for part in [compass, time, counter] {
            let at = part.pos();
            part.place(Vec2::new(at.x * around.x, at.y * around.y));
        }
        Parts { frame, ring, map, turns, compass, time, count, part: Cell::new(WHOLE_LEVEL) }
    }

    unsafe fn draw(&self) {
        self.frame.0.draw();
        self.ring.0.draw();
    }

    unsafe fn update(&self) {
        let Some(player) = things::player() else { return };
        if clock().frame % COUNT_EVERY == 0 {
            let count = things::pda_of(player).map_or(0, |pda| pda.people());
            let text = if count > 0 { count.to_string() } else { String::new() };
            self.count.text(&CString::new(text).unwrap_or_default());
        }

        self.frame.0.update();
        self.ring.0.update();
        let (at, dir) = ((*data()).numbers.position, (*data()).numbers.direction);
        self.map.center_on(at);
        let heading = camera_heading(dir);
        if self.turns {
            self.map.control().turn(heading);
        }
        self.compass.turn(heading);
        self.time.text(time_of_day(game_time()).as_text());
    }

    unsafe fn read_level(&self) {
        let frame = self.frame.0;
        let level = map_doors::level();
        self.map.read(level, SHADER);
        // The level's own file is only asked if the game's says nothing about the level.
        let mut section = Section(game_ini(), level);
        let mut name = c"minimap_zoom";
        if !section.is_there() {
            (section, name) = (Section(ini_here().expect("the minimap is there without a level"), c"minimap_zoom"), c"value");
        }
        let zoom = section.number_if_there(name).unwrap_or(1.0);
        self.map.change(|s| s.work = frame.face().on_screen());
        self.map.control().resize(minimap_size(frame.size().x, zoom, &self.map.state().bound));
    }

    unsafe fn enter(&self, sector: i32) {
        // The number of the map that the level has for this place, if it says something about it
        let Some(level) = ini_here() else { return };
        let (section, line) = (Section(level, c"sub_level_map"), CString::new(sector.to_string()).unwrap_or_default());
        if !section.is_there() || !section.has(&line) {
            return;
        }
        let part = atoi(section.text(&line).to_bytes()) as u8;
        if self.part.replace(part) == part {
            return;
        }
        let mut name = self.map.texture().into_bytes();
        if part != WHOLE_LEVEL {
            name.extend_from_slice(format!("#{part}").as_bytes());
        }
        self.map.set_picture(&CString::new(name).unwrap_or_default());
    }
}

//! The two scales around the small map: how well the player is seen and heard (`CUIMotionIcon`).

#![allow(clippy::missing_safety_doc)]

use super::hud;
use super::game_host::player_seen;
use super::own::{Base, Held, Own, What};
use super::page::{narrow, Control, Kind, Layout};
use super::shared::{OnceCell, Rc};
use super::window_tree::Face;
use super::xml::Node;
use super::native;
use crate::math::Vec2;

struct Icon {
    /// Light and noise. None before it is built, as one that a script has made
    scales: OnceCell<[Control; 2]>,
}

impl Own for Icon {
    fn what(&self) -> What {
        What::Motion
    }
    unsafe fn draw(&self, base: Base) {
        if base.control().is_shown() {
            base.draw();
        }
    }
    unsafe fn update(&self, base: Base) {
        if base.control().is_shown() {
            base.update();
            let seen = player_seen();
            if let Some([light, _]) = self.scales.get() {
                native::set_scale(light.face(), seen);
            }
        }
    }
}

/// `frame`: the size of the small map
pub unsafe fn build(icon: Control, frame: Vec2) {
    let layout = Layout::open(c"motion_icon.xml");
    icon.read(&layout, c"window");
    let (at, size) = hud::scales(frame, layout.element(c"window").float(c"rel_size", 1.0), narrow());
    icon.resize(frame);
    icon.place(at);
    let scales = [c"luminosity_progress", c"noise_progress"].map(|name| {
        let scale = Control::from(&layout, name, Kind::Scale, icon);
        scale.resize(size);
        scale.place(at);
        scale
    });
    _ = icon.own::<Icon>().scales.set(scales);
}

/// How loud the player is
pub unsafe fn hear(icon: Control, loudness: f32) {
    if icon.is_shown() {
        if let Some([_, noise]) = icon.own::<Icon>().scales.get() {
            native::set_scale(noise.face(), hud::noise(loudness));
        }
    }
}

pub unsafe fn make() -> Face {
    native::make_with(Kind::Window, Held::new(Kind::Window, Rc::new(Icon { scales: OnceCell::new() })), 0.0)
}

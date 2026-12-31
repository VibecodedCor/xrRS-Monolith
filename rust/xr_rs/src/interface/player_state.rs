//! The bars and lights of the player's state in the inventory: `ui_actor_state_wnd` with its parts `ui_actor_state_item`,
//! which are gone. A part has a hint that comes when the cursor has been over it for a while (`UIHintWindow`).
//!
//! [`now`] asks the player and the clothes ([`Player`]). How that is shown is a rule of [`super::senses`].

#![allow(clippy::missing_safety_doc)]

use super::hud;
use super::own::{self, Base, Own};
use super::page::{clock, translated, Control, Kind, Layout, Owned};
use super::player_menu::{slot, Person};
use super::senses::{shown, Clothes, Player};
use crate::scripts::owners::Carrier;
use super::shared::{OnceCell, Rc};
use super::things;
use super::xml::Node;
use crate::actor_condition::zone_max_power;
use crate::items::small::Dressed;
use crate::object::{self, Object};
use core::cell::Cell;
use core::ffi::CStr;
use std::ffi::CString;

/// In the layout file: health, bleeding, radiation, the shields in the order of [`super::senses::Clothes`], bullets, rest
const PARTS: [&CStr; 11] = [
    c"health_state",
    c"bleeding_state",
    c"radiation_state",
    c"fire_sensor",
    c"radia_sensor",
    c"acid_sensor",
    c"psi_sensor",
    c"wound_sensor",
    c"shock_sensor",
    c"fire_wound_sensor",
    c"power_sensor",
];
/// How they are drawn, from the back to the front: the shield against bullets is before the one against electricity.
const ORDER: [usize; 11] = [0, 1, 2, 3, 4, 5, 6, 7, 9, 8, 10];

struct Part {
    hint: Control,
    /// The cursor is there, and nothing has taken the hint away.
    is_on: Cell<bool>,
    built: OnceCell<Built>,
}

struct Built {
    window: Control,
    bar: Option<Control>,
    /// Green, yellow, red
    lights: [Option<Control>; 3],
    text: CString,
    delay: u32,
}

/// `XrRsPlayerStatePage`
pub struct Page {
    window: OnceCell<Control>,
    hint: OnceCell<Owned>,
    parts: OnceCell<[Rc<Part>; PARTS.len()]>,
}

impl Part {
    unsafe fn build(this: &Rc<Part>, layout: &Layout, path: &CStr, window: Control) {
        window.read(layout, path);
        let built = layout.within(layout.element(path), || {
            let hint = layout.element(c"hint_text");
            let text = translated(layout.words(c"hint_text").unwrap_or(c"no hint")).to_owned();
            let bar = Control::if_there(layout, c"state_progress", Kind::Bar, window);
            // The scale and the arrow stay as the layout file has them.
            Control::if_there(layout, c"progress_shape", Kind::Scale, window);
            let has_arrow = [c"arrow", c"arrow_shadow"].map(|name| {
                let arrow = Control::if_there(layout, name, Kind::Static, window)?;
                Some((arrow, layout.element(name).float(c"begin_angle", 0.0)))
            });
            if let Some((arrow, angle)) = has_arrow[0] {
                arrow.turn(angle);
                if let Some((shadow, angle)) = has_arrow[1] {
                    shadow.turn(angle);
                }
            }
            let lights = [c"icon", c"icon2", c"icon3"].map(|name| {
                let light = Control::if_there(layout, name, Kind::Static, window)?;
                light.text(c"");
                Some(light)
            });
            Built { window, bar, lights, text, delay: hint.int(c"delay", 0) as u32 }
        });
        let _ = this.built.set(built);
    }

    unsafe fn hide_hint(&self) {
        self.hint.text(c"");
        self.is_on.set(false);
    }

    unsafe fn set_bar(&self, value: f32) {
        if let Some(bar) = self.built.get().and_then(|b| b.bar) {
            bar.bar(value);
        }
    }

    /// 0: out
    unsafe fn set_light(&self, light: u32) {
        for (i, c) in (1..).zip(self.built.get().map_or([None; 3], |b| b.lights)) {
            if let Some(c) = c {
                c.show(i == light);
            }
        }
    }
}

impl Own for Part {
    unsafe fn show(&self, base: Base, shown: bool) {
        base.show(shown);
        self.hide_hint();
    }

    unsafe fn update(&self, base: Base) {
        base.update();
        let Some(b) = self.built.get() else { return };
        let face = b.window.face();
        if face.is_under_cursor() && self.is_on.get() && clock().now >= face.focus_time().wrapping_add(b.delay) {
            self.hint.text(&b.text);
        }
    }

    unsafe fn focus(&self, base: Base, received: bool) {
        base.focus(received);
        self.hide_hint();
        self.is_on.set(received);
    }
}

impl Page {
    unsafe fn build(this: &Rc<Page>, parent: Control, layout: &Layout, path: &CStr) {
        let window = own::window(Kind::Window, this.clone()).to_parent();
        window.read(layout, path);
        layout.within(layout.element(path), || {
            let hint = Owned::from(layout, c"hint_wnd", Kind::Hint);
            let parts = PARTS.map(|_| Rc::new(Part { hint: hint.0, is_on: Cell::new(false), built: OnceCell::new() }));
            let windows = ORDER.map(|i| {
                let w = own::window(Kind::Window, parts[i].clone()).to_parent();
                window.attach(w);
                (i, w)
            });
            for (i, w) in windows {
                Part::build(&parts[i], layout, PARTS[i], w);
            }
            let _ = this.hint.set(hint);
            let _ = this.parts.set(parts);
        });
        let _ = this.window.set(window);
        parent.attach(window);
    }

    pub unsafe fn tell(&self, player: &Player) {
        let Some(parts) = self.parts.get() else { return };
        let shown = shown(player);
        parts[0].set_bar(shown.health);
        parts[1].set_light(shown.bleeding);
        parts[2].set_light(shown.radiation);
        for (part, &value) in parts[3..].iter().zip(shown.shields.iter().chain([&shown.bullets, &shown.rest])) {
            part.set_bar(value);
        }
    }
}

impl Own for Page {
    unsafe fn show(&self, base: Base, shown: bool) {
        base.show(shown);
        if let Some(window) = self.window.get() {
            window.show_children(shown);
        }
    }
    unsafe fn draw(&self, base: Base) {
        base.draw();
        if let Some(hint) = self.hint.get() {
            hint.0.draw();
        }
    }
}

/// Makes it as an element of a layout file has it, in `parent`, which deletes it. The result lives as long as that window.
impl Page {
    /// In `parent`, which deletes it
    pub unsafe fn new(parent: Control, layout: &Layout, path: &CStr) -> Rc<Page> {
        let page = Rc::new(Page { window: OnceCell::new(), hint: OnceCell::new(), parts: OnceCell::new() });
        Page::build(&page, parent, layout, path);
        page
    }
    pub unsafe fn show(&self, shown: bool) {
        if let Some(window) = self.window.get() {
            window.show(shown);
        }
    }
}

/// Fire, radiation, chemicals, mind, wounds, electricity: `ALife::EHitType`, in the order of [`Clothes::of`]
const SHIELDS: [usize; 6] = [0, 3, 2, 4, 5, 1];
const WOUNDS: usize = 4;
/// `ePowerRestoreSpeed`
const REST: u32 = 2;

unsafe fn clothes(worn: Option<Object>, player: Object, is_suit: bool) -> Clothes {
    let mut to = Clothes { of: [0.0; 6], body: 0.0, head: 0.0, condition: 0.0 };
    let Some(worn) = worn.and_then(|it| Dressed::of(it)) else { return to };
    to.of = SHIELDS.map(|hit| worn.holds_off(hit));
    to.condition = worn.condition;
    if is_suit {
        to.body = worn.at(c"bip01_spine", player);
    }
    if !is_suit || !worn.own.takes_helmet {
        to.head = worn.at(c"bip01_head", player);
    }
    to
}
/// How well the player is protected from a hit: clothes, artefacts and medicine
pub unsafe fn held_off(player: Object, hit: u32) -> f32 {
    let Some(bag) = Carrier::of(player).map(|who| who.bag()) else { return 0.0 };
    let worn = |slot, kind| {
        let worn = things::worn_in(bag, slot, kind).and_then(|it| Dressed::of(it));
        worn.map_or(0.0, |it| it.holds_off(hit as usize))
    };
    let clothes = worn(slot::OUTFIT, object::Kind::Outfit) + worn(slot::HELMET, object::Kind::Helmet);
    let medicine = hud::remedy(hit).map_or(0.0, |what| things::boosted(things::condition_of(player), what));
    clothes + bag.holds_off(hit) + medicine
}
/// How the player is, if this is the player
pub unsafe fn now(who: Person) -> Option<Player> {
    if who.is_null() {
        return None;
    }
    let me = things::body(who);
    if !me.is(object::Kind::Actor) {
        return None;
    }
    let condition = things::condition_of(me);
    let carrier = things::carrier(who);
    let bag = carrier.bag();
    let life = &(*condition).player.as_ref()?.actor;
    let took = |hit: usize| hud::remedy(hit as u32).map_or(0.0, |what| things::boosted(condition, what));
    // artefacts do not count for wounds
    let but_wounds = |of: &dyn Fn(usize) -> f32, wounds: f32| core::array::from_fn(|i| if i == WOUNDS { wounds } else { of(SHIELDS[i]) });
    Some(Player {
        health: (*condition).health,
        bleeding: (*condition).bleeding(),
        radiation: (*condition).body.radiation,
        suit: clothes(things::worn_in(bag, slot::OUTFIT, object::Kind::Outfit), me, true),
        helmet: clothes(things::worn_in(bag, slot::HELMET, object::Kind::Helmet), me, false),
        medicine: SHIELDS.map(took),
        belt: but_wounds(&|hit| bag.holds_off(hit as u32), 0.0),
        most: but_wounds(&|hit| zone_max_power(life, hit as u32), life.max_wound_protection),
        most_bullets: life.max_fire_wound_protection,
        rest: bag.gives_back(&*condition, carrier.has_info(c"actor_is_sleeping"), REST),
        most_rest: life.max_power_restore_speed,
    })
}

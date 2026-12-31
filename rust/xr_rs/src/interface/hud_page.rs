//! What is on the HUD: `CUIMainIngameWnd` (the lights of the player's state, quick slots, what medicine still works, the
//! thing to pick up) and `CUIHudStatesWnd` in it (three bars, the weapon in hands, the lights of dangerous places).
//!
//! The C++ classes are names for scripts, which reach every control by name, and answer what is asked about the player and the things.
//! The rules are in [`super::hud`], what is remembered of the player's senses in [`super::senses`].

#![allow(clippy::missing_safety_doc)]

use crate::items::{boxes, gun, stand};
use super::hud::{self, hit, ammo_colors, ammo_icon_size, disk_light, pick_up, quick_slot, vital, ZONES};
use super::game_host::opened_files;
use crate::player::{is_god, Player};
use super::player_menu::slot;
use super::{game_windows, motion_icon, native, player_state, things};
use crate::actor_condition::{tired, who, xr_rs_actorcond_set_danger, Booster};
use crate::{crews, engine_device};
use crate::items::finder::Finds;
use crate::items::guns::Gun;
use crate::items::item::Item as Carried;
use crate::mutants::beast::told::Told;
use crate::object::{Kind as Part, Object};
use crate::scripts::ask;
use crate::scripts::owners::Carrier;
use crate::scripts::rays::object_for_scripts;
use crate::weather_config::Section;
use crate::whole;
use crate::zones::anomaly_near;
use super::own::{Base, Held, Own, What};
use super::page::{clock, joined, narrow, said, translated, Control, Kind, Layout, Owned, Settings};
use super::senses::{Senses, Zone};
use super::shared::{OnceCell, Rc, RefCell};
use super::window_tree::Face;
use super::zone_map::ZoneMap;
use crate::math::color::argb;
use crate::game_sound::calls::Who;
use crate::game_sound::weapon::{Item, Request};
use crate::math::{Rect, Vec3};
use core::cell::{Cell, UnsafeCell};
use core::ffi::{c_char, c_void, CStr};
use core::mem::size_of;
use core::ptr::{null, null_mut};
use std::ffi::CString;
use std::sync::Mutex;

/// Green, yellow and red
type Pictures = [&'static CStr; 3];

const DANGERS: [Pictures; 4] = [
    [c"ui_inGame2_triangle_Radiation_green", c"ui_inGame2_triangle_Radiation_yellow", c"ui_inGame2_triangle_Radiation_red"],
    [c"ui_inGame2_triangle_Fire_green", c"ui_inGame2_triangle_Fire_yellow", c"ui_inGame2_triangle_Fire_red"],
    [c"ui_inGame2_triangle_Biological_green", c"ui_inGame2_triangle_Biological_yellow", c"ui_inGame2_triangle_Biological_red"],
    [c"ui_inGame2_triangle_Psy_green", c"ui_inGame2_triangle_Psy_yellow", c"ui_inGame2_triangle_Psy_red"],
];

/// Their elements in the layout file, and if they blink the faster the worse it is
const LIGHTS: [(&CStr, Pictures, bool); 7] = [
    (
        c"indicator_bleeding",
        [c"ui_inGame2_circle_bloodloose_green", c"ui_inGame2_circle_bloodloose_yellow", c"ui_inGame2_circle_bloodloose_red"],
        true,
    ),
    (
        c"indicator_radiation",
        [c"ui_inGame2_circle_radiation_green", c"ui_inGame2_circle_radiation_yellow", c"ui_inGame2_circle_radiation_red"],
        true,
    ),
    (c"indicator_starvation", [c"ui_inGame2_circle_hunger_green", c"ui_inGame2_circle_hunger_yellow", c"ui_inGame2_circle_hunger_red"], false),
    (
        c"indicator_weapon_broken",
        [c"ui_inGame2_circle_Gunbroken_green", c"ui_inGame2_circle_Gunbroken_yellow", c"ui_inGame2_circle_Gunbroken_red"],
        false,
    ),
    (
        c"indicator_helmet_broken",
        [c"ui_inGame2_circle_Helmetbroken_green", c"ui_inGame2_circle_Helmetbroken_yellow", c"ui_inGame2_circle_Helmetbroken_red"],
        false,
    ),
    (
        c"indicator_outfit_broken",
        [c"ui_inGame2_circle_Armorbroken_green", c"ui_inGame2_circle_Armorbroken_yellow", c"ui_inGame2_circle_Armorbroken_red"],
        false,
    ),
    // It is never green.
    (c"indicator_overweight", [c"", c"ui_inGame2_circle_Overweight_yellow", c"ui_inGame2_circle_Overweight_red"], false),
];
const BLINKS: Pictures = [c"ui_slow_blinking_alpha", c"ui_medium_blinking_alpha", c"ui_fast_blinking_alpha"];

/// In the order of [`hud::booster_icon`]
const BOOSTS: [&CStr; 8] = [
    c"indicator_booster_psy",
    c"indicator_booster_radia",
    c"indicator_booster_chem",
    c"indicator_booster_wound",
    c"indicator_booster_weight",
    c"indicator_booster_health",
    c"indicator_booster_power",
    c"indicator_booster_rad",
];

/// The elements of a quick slot, of its counter within it and of its key; and the text with the key's name
const SLOTS: [(&CStr, &CStr, &CStr, &CStr); 4] = [
    (c"quick_slot0", c"quick_slot0:counter", c"quick_slot0_text", c"quick_use_str_1"),
    (c"quick_slot1", c"quick_slot1:counter", c"quick_slot1_text", c"quick_use_str_2"),
    (c"quick_slot2", c"quick_slot2:counter", c"quick_slot2_text", c"quick_use_str_3"),
    (c"quick_slot3", c"quick_slot3:counter", c"quick_slot3_text", c"quick_use_str_4"),
];

fn of_static(face: Face) -> Control {
    Control::of(Kind::Static, face)
}
fn of_text(face: Face) -> Control {
    Control::of(Kind::Text, face)
}

/// Where the settings have an item's icon on the picture with all of them
fn icon_of(item: Settings) -> Rect {
    let [x, y, width, height] = [c"inv_grid_x", c"inv_grid_y", c"inv_grid_width", c"inv_grid_height"].map(|line| item.number(line));
    hud::icon(&Rect::new(x, y, width, height))
}
/// The picture that has an item's icon. `None`: the one with all icons
fn picture_with(item: Settings<'_>) -> Option<&CStr> {
    item.has(c"icons_texture").then(|| item.text(c"icons_texture"))
}

/// 0: out, 1: green, 2: yellow, 3: red
unsafe fn show_light(c: Control, light: u32, pictures: &Pictures) {
    c.show(light != 0);
    if light != 0 {
        c.picture(pictures[light as usize - 1]);
    }
}

// ---- the window with bars, weapon and dangers ----

/// The controls of the window, and what scripts have for them
pub struct States {
    pub back: Face,
    dangers: [Face; 4],
    /// The scripts' names for colors that nobody sets
    pub colors: [u32; 2],
    /// In the magazine, of the three kinds of ammo, and then how the weapon fires and its grenades
    pub ammo: Face,
    pub kinds: [Face; 3],
    pub fire_mode: Face,
    pub grenades: Face,
    pub weapon: Face,
    /// Health, strength, mind
    pub bars: [Face; 3],
    /// Nobody makes it, but scripts have a name for it.
    pub unused: Face,
    /// Scripts may hide a bar.
    pub is_wanted: [bool; 3],
}

/// `XrRsHudVitals`: from 0 to 1
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Vitals {
    health: f32,
    power: f32,
    mind: f32,
    can_sprint: bool,
}

/// No kind of ammunition is in use.
pub(crate) const NO_AMMO: u32 = u32::MAX;

/// What a thing in the hands tells about itself. A weapon only tells what has changed. `II_BriefInfo`
#[derive(Default)]
pub(crate) struct Weapon {
    /// The section with its icon. Empty: it has none.
    pub(crate) icon: CString,
    pub(crate) fire_mode: CString,
    pub(crate) ammo: CString,
    pub(crate) kinds: [CString; 3],
    pub(crate) grenades: CString,
    /// The kind of ammo in use, or [`NO_AMMO`]
    pub(crate) kind: u32,
    pub(crate) throws_grenades: bool,
    /// It is a gun that stands somewhere, and the player at it.
    is_mounted: bool,
}

pub(crate) fn words(number: impl core::fmt::Display) -> CString {
    CString::new(number.to_string()).unwrap_or_default()
}

impl Weapon {
    pub(crate) fn clear(&mut self) {
        *self = Weapon { kind: NO_AMMO, ..Weapon::default() };
    }

    /// How many there are of each of so many kinds. For none of them it does not matter. `now`: the section of what is in it
    pub(crate) unsafe fn tell_kinds(&mut self, count: usize, now: *const c_char, of_kind: impl Fn(usize) -> u32) {
        for (kind, to) in self.kinds.iter_mut().enumerate() {
            *to = match count {
                0 => c"--".into(),
                _ if kind < count => words(of_kind(kind)),
                _ => CString::default(),
            };
        }
        self.icon = said(now).to_owned();
    }

    /// What the player has in the hands now
    unsafe fn look(&mut self, player: Object, is_first: bool) -> InHands {
        if is_first {
            self.clear();
        }
        (self.kind, self.throws_grenades, self.is_mounted) = (NO_AMMO, false, false);
        let held = boxes::bag_of(player).map(|bag| (bag, bag.in_hands())).filter(|(_, held)| held.is_there());
        let Some((bag, held)) = held else {
            self.is_mounted = stand::tell(player, self);
            return if self.is_mounted { InHands::Mounted } else { InHands::Nothing };
        };
        let object = held.object();
        if !gun::tell(object, self, is_first) {
            self.clear();
            if crate::items::missile::grenade(object).is_some() {
                let section = object.section();
                self.icon = section.c_str().unwrap_or_default().to_owned();
                self.ammo = words(bag.count(&self.icon));
            }
        }
        InHands::Thing
    }
}

impl States {
    fn none() -> States {
        let (three, four) = ([Face::NONE; 3], [Face::NONE; 4]);
        let none = Face::NONE;
        let is_wanted = [true; 3];
        States { back: none, dangers: four, colors: [0; 2], ammo: none, kinds: three, fire_mode: none, grenades: none, weapon: none, bars: three, unused: none, is_wanted }
    }

    unsafe fn build(&mut self, layout: &Layout, window: Control) {
        window.read(layout, c"hud_states");
        layout.within(layout.element(c"hud_states"), || {
            let add = |name: &CStr, kind: Kind| Control::from(layout, name, kind, window).face();
            // Later ones are drawn over earlier ones.
            self.back = add(c"back", Kind::Static);
            self.bars = [c"progress_bar_health", c"progress_bar_stamina", c"progress_bar_psy"].map(|name| add(name, Kind::Bar));
            self.dangers = [c"indik_rad", c"indik_fire", c"indik_acid", c"indik_psi"].map(|name| add(name, Kind::Static));
            self.ammo = add(c"static_cur_ammo", Kind::Text);
            self.kinds = [c"static_fmj_ammo", c"static_ap_ammo", c"static_third_ammo"].map(|name| add(name, Kind::Text));
            self.fire_mode = add(c"static_fire_mode", Kind::Text);
            self.grenades = add(c"static_grenade", Kind::Text);
            self.weapon = add(c"static_wpn_icon", Kind::Static);
            of_static(self.weapon).picture_from(None);
        });
    }

    unsafe fn tell_vitals(&self, senses: &mut Senses, v: &Vitals) {
        for (i, bar) in self.bars.map(|face| Control::of(Kind::Bar, face)).into_iter().enumerate() {
            let is_wanted = self.is_wanted[i];
            if is_wanted {
                let (value, blinks) = match i {
                    0 => senses.health(v.health),
                    1 => (vital(v.power, true), v.can_sprint),
                    _ => (vital(v.mind, true), false),
                };
                bar.bar(value);
                if blinks {
                    bar.blink_again();
                }
            }
            if bar.is_shown() != is_wanted {
                bar.show(is_wanted);
            }
        }
    }

    /// `kind`: of the ammunition in use. `is_mounted`: it is a gun that stands somewhere, and the player at it.
    unsafe fn tell_weapon(&self, weapon: Option<&Weapon>) {
        let texts = [self.ammo, self.kinds[0], self.kinds[1], self.kinds[2], self.fire_mode].map(of_text);
        let grenades = of_text(self.grenades);
        for text in texts {
            text.show(weapon.is_some());
        }
        grenades.show(weapon.is_some_and(|w| !w.is_mounted));
        let Some(w) = weapon else {
            of_static(self.weapon).show(false);
            return;
        };
        self.tell_icon(&w.icon);
        for (text, words) in texts.into_iter().zip([&w.ammo, &w.kinds[0], &w.kinds[1], &w.kinds[2], &w.fire_mode]) {
            text.text(words);
        }
        let colors = ammo_colors(w.kind, w.throws_grenades);
        for (i, kind) in self.kinds.into_iter().enumerate() {
            // At a mounted gun, the others stay as they were.
            if !w.is_mounted || w.kind == i as u32 {
                of_text(kind).text_color(colors[i]);
            }
        }
        if !w.is_mounted {
            grenades.text(&w.grenades);
            grenades.text_color(colors[3]);
        }
    }

    unsafe fn tell_icon(&self, section: &CStr) {
        let icon = of_static(self.weapon);
        icon.show(!section.is_empty());
        if section.is_empty() {
            return;
        }
        let item = Settings(section);
        let part = icon_of(item);
        icon.picture_part(part);
        icon.picture_from(picture_with(item));
        let size = ammo_icon_size(&part, narrow());
        icon.set_width(size.x);
        icon.set_height(size.y);
    }
}

/// What is in the hands
#[derive(Clone, Copy, PartialEq)]
pub enum InHands {
    Nothing,
    Thing,
    /// The player is at a gun that stands somewhere.
    Mounted,
}

/// `TiredSprint`
const FOR_SPRINT: u32 = 1;

/// What a `CUIHudStatesWnd` holds
pub struct HudStates {
    /// The zones near the player, from the first level on
    finds: OnceCell<Box<Finds>>,
    /// Scripts change it at any time.
    states: UnsafeCell<States>,
    senses: RefCell<Senses>,
    /// Scripts say what the lights show.
    is_faked: Cell<bool>,
    /// Nothing was in the hands since the display was made.
    had_nothing: Cell<bool>,
    weapon: RefCell<Weapon>,
}

impl Own for HudStates {
    fn what(&self) -> What {
        What::States
    }
    unsafe fn update(&self, base: Base) {
        let Some(player) = things::player() else { return };
        let condition = things::condition_of(player);
        let Some(mind) = (*condition).player.as_ref().map(|life| life.actor.psy_bar) else { return };
        let vitals = Vitals {
            health: (*condition).health,
            power: (*condition).body.power,
            mind,
            can_sprint: !tired(&mut who(&mut *condition, 0), FOR_SPRINT),
        };
        (*self.states()).tell_vitals(&mut self.senses.borrow_mut(), &vitals);
        self.tell_weapon();
        self.tell_dangers();
        self.feel_zones();
        base.update();
    }
}

impl HudStates {
    pub fn states(&self) -> *mut States {
        self.states.get()
    }

    unsafe fn tell_weapon(&self) {
        let Some(player) = things::player() else { return };
        let weapon = &mut *self.weapon.borrow_mut();
        let held = weapon.look(player, self.had_nothing.get());
        if held == InHands::Thing {
            self.had_nothing.set(false);
        }
        (*self.states()).tell_weapon((held != InHands::Nothing).then_some(&*weapon));
    }

    /// The lights of all kinds of zones that have one
    unsafe fn tell_dangers(&self) {
        if !self.is_faked.get() {
            (0..DANGERS.len()).for_each(|zone| self.tell_danger(zone, None));
        }
    }
    /// `faked`: how strong it is as a script says, as a part of the most there can be
    unsafe fn tell_danger(&self, zone: usize, faked: Option<f32>) {
        let Some(player) = things::player().filter(|_| zone < DANGERS.len()) else { return };
        let hit = [hit::RADIATION, hit::BURN, hit::CHEMICAL_BURN, hit::TELEPATIC][zone];
        let danger = self.senses.borrow().danger(zone, faked, player_state::held_off(player, hit), things::most_hit(hit));
        show_light(of_static((*self.states()).dangers[zone]), danger.light, &DANGERS[zone]);
        xr_rs_actorcond_set_danger(things::condition_of(player), zone as u32, danger.harm);
    }
    unsafe fn draw_dangers(&self) {
        self.tell_dangers();
        for light in (*self.states()).dangers.map(of_static) {
            if light.is_shown() {
                light.draw();
            }
        }
    }

    /// Once in a frame
    unsafe fn feel_zones(&self) {
        let is_new = self.senses.borrow_mut().is_new(clock().frame);
        let Some(player) = things::player().filter(|_| is_new) else { return };
        // Monsters that the PDA notices sound in its detector.
        for who in things::pda_of(player).map_or(Vec::new(), |pda| pda.near()) {
            if let Some(mutant) = Told::of(who.address().cast()).filter(|_| crews::is_alive(who)) {
                mutant.is_measured((*engine_device::data()).time.delta);
            }
        }
        let harm = Player::of(player).map_or(0.0, |player| player.ground_harm());
        let radiation = (*things::condition_of(player)).body.radiation;
        self.senses.borrow_mut().radiation(radiation, harm, things::most_influence(0));
        let Some(finds) = self.finds.get() else { return };
        let step = (*engine_device::data()).time.delta;
        self.senses.borrow_mut().fade(step);
        let reach = self.senses.borrow().farthest();
        let mut at = crate::things::controlled().expect("a player is there").position();
        finds.look_around(&at, reach);
        at.y -= 0.5;
        for which in 0.. {
            let Some(found) = finds.found(which) else { break };
            let zone = Object::new(found.object).expect("a zone that was found");
            let (hit, (dist, radius), power) = anomaly_near(zone, at).expect("an anomaly that was found");
            let [fast, slow] = finds.period(found.kind);
            let tick = self.senses.borrow_mut().feel(&Zone { hit, dist, radius, power, fast, slow, since: found.time }, step);
            finds.set_time(which, tick.since, tick.period);
            if tick.is_due != 0 && ask::ask(c"_G.CZone_Touch", (object_for_scripts(found.object.cast()),)) == Some(true) {
                finds.play(found.kind, null_mut());
            }
        }
    }

    /// The player has come into a level.
    unsafe fn connected(&self) {
        let finds = self.finds.get_or_init(|| Finds::new(None));
        finds.read(&Section::new(&whole::config(), c"all_zone_detector"), c"zone");
        const DETECTORS: [&CStr; ZONES] = [c"radiation_zone_detector", c"fire_zone_detector", c"acid_zone_detector", c"psi_zone_detector", c"electra_zone_detector"];
        for (zone, section) in DETECTORS.into_iter().enumerate() {
            let [reach, limit] = [c"zone_radius", c"threshold"].map(|line| Settings(section).number(line));
            self.senses.borrow_mut().set_zone(zone, reach, limit);
        }
    }
    unsafe fn reset(&self) {
        if let Some(finds) = self.finds.get() {
            finds.clear();
        }
        self.senses.borrow_mut().forget();
    }
}

/// For scripts: the dangers show what they say.
pub unsafe fn fake_dangers(states: &HudStates, on: bool) {
    states.is_faked.set(on);
}
pub unsafe fn fake_danger(states: &HudStates, zone: u8, power: f32) {
    states.tell_danger(zone.into(), Some(power));
}

// ---- the main window ----

/// The controls on the display, which scripts know
pub struct Main {
    /// Lit while files are read
    pub disk: Face,
    /// What the player can do with what is in front
    pub hint: Face,
    pub lights: [Face; 7],
    pub boosts: [Face; 8],
    pub slots: [Face; 4],
    pub keys: [Face; 4],
    /// Nobody can hurt the player. It is in the list only while it is lit.
    invincible: Owned,
    warnings: Face,
    thing: Face,
    /// What was in front when the hint changed last, only to compare it
    seen: Cell<*const c_void>,
    /// The place for the picture of a thing to pick up: corner and size
    frame: [f32; 4],
    /// When a file was opened last
    read_at: Cell<f32>,
}

const _: () = assert!(size_of::<Vitals>() == 16 && size_of::<Meters>() == 48);

/// What the lights are about: what the lights show, asked from the player at once
#[derive(Clone, Copy, Default)]
pub struct Meters {
    pub bleeding: f32,
    pub radiation: f32,
    pub satiety: f32,
    pub critical_satiety: f32,
    pub suit: f32,
    pub helmet: f32,
    pub weapon: f32,
    /// The conditions from which on the weapon misfires, and does so most often
    pub misfires: f32,
    pub misfires_most: f32,
    pub weight: f32,
    pub most_weight: f32,
    /// What there is. Bits: 1 suit, 2 helmet, 4 weapon in hands
    pub has: u32,
}

impl Meters {
    unsafe fn of(player: Object) -> Option<Meters> {
        let condition = &*things::condition_of(player);
        let life = &condition.player.as_ref()?.actor;
        let bag = Carrier::of(player)?.bag();
        let mut to = Meters {
            bleeding: condition.bleeding(),
            radiation: condition.body.radiation,
            satiety: life.satiety,
            critical_satiety: life.satiety_critical,
            weight: bag.weight(),
            most_weight: Player::of(player)?.most_walk_weight(),
            ..Meters::default()
        };
        let mut wear = |slot, kind, bit| {
            let worn = things::worn_in(bag, slot, kind).and_then(|it| Carried::of(it)).map(|it| (*it).thing.condition);
            to.has |= if worn.is_some() { bit } else { 0 };
            worn.unwrap_or_default()
        };
        (to.suit, to.helmet) = (wear(slot::OUTFIT, Part::Outfit, 1), wear(slot::HELMET, Part::Helmet, 2));
        let active = u32::from(bag.active());
        if active == slot::SECOND || active == slot::THIRD {
            to.weapon = wear(active, Part::Weapon, 4);
            if let Some(gun) = things::worn_in(bag, active, Part::Weapon).and_then(Gun::of) {
                [to.misfires, to.misfires_most] = gun.misfires();
            }
        }
        Some(to)
    }
    /// In the order of [`LIGHTS`]: 0 out, 1 green, 2 yellow, 3 red
    fn lights(&self) -> [u32; 7] {
        let if_has = |bit: u32, light: u32| if self.has & bit != 0 { light } else { 0 };
        [
            hud::wound_light(self.bleeding),
            hud::wound_light(self.radiation),
            hud::hunger_light(self.satiety, self.critical_satiety),
            if_has(4, hud::weapon_light(self.weapon, self.misfires, self.misfires_most)),
            if_has(2, hud::wear_light(self.helmet)),
            if_has(1, hud::wear_light(self.suit)),
            hud::weight_light(self.weight, self.most_weight),
        ]
    }
}

impl Main {
    /// `states` is already made, but empty.
    unsafe fn build(layout: &Layout, window: Control, states: Control) -> Main {
        let add = |name: &CStr, kind: Kind| Control::from(layout, name, kind, window);
        let hidden = |c: Control| {
            c.show(false);
            c.face()
        };
        window.read(layout, c"main");
        window.enable(false);
        // Later ones are drawn over earlier ones.
        let thing = add(c"pick_up_item", Kind::Static);
        thing.picture_from(None);
        let (place, size) = (thing.face().rect(), thing.size());
        let hint = add(c"quick_info", Kind::Text).face();
        let warnings = Owned::from(layout, c"icons_scroll_view", Kind::List).to_parent();
        window.attach(warnings);
        let lights = LIGHTS.map(|(name, ..)| add(name, Kind::Static).face());
        let boosts = BOOSTS.map(|name| hidden(add(name, Kind::Static)));
        let disk = add(c"disk_io", Kind::Static).face();
        window.attach(states);
        (*states.own::<HudStates>().states()).build(layout, states);
        let slots = SLOTS.map(|(name, counter, ..)| {
            let slot = add(name, Kind::Static);
            Control::from(layout, counter, Kind::Static, slot);
            slot.face()
        });
        let keys = SLOTS.map(|(_, _, name, _)| add(name, Kind::Text).face());
        let invincible = Owned::from(layout, c"invincible_static", Kind::Static);
        invincible.0.show(false);
        Main {
            disk,
            hint,
            lights,
            boosts,
            slots,
            keys,
            invincible,
            warnings: warnings.face(),
            thing: thing.face(),
            seen: Cell::new(null()),
            frame: [place.x1, place.y1, size.x, size.y],
            read_at: Cell::new(0.0),
        }
    }

    unsafe fn tell_disk(&self, was_read: bool, now: f32) {
        if was_read {
            self.read_at.set(now);
        }
        let light = disk_light(self.read_at.get(), now);
        let disk = of_static(self.disk);
        disk.show(light.is_some());
        if let Some(color) = light {
            disk.tint(color);
        }
    }

    /// `action`: what the player can do, if anything. `seen`: what is in front
    unsafe fn tell_hint(&self, action: Option<&CStr>, seen: *const c_void) {
        let hint = of_text(self.hint);
        hint.show(action.is_some());
        if let Some(action) = action {
            if !action.to_bytes().eq_ignore_ascii_case(said(hint.words()).to_bytes()) {
                hint.named_text(action);
            }
        }
        if self.seen.get() != seen {
            hint.named_text(action.unwrap_or(c" "));
            hint.blink_again();
            self.seen.set(seen);
        }
    }

    unsafe fn tell_invincible(&self, is_on: bool) {
        let light = self.invincible.0;
        let warnings = Control::of(Kind::List, self.warnings);
        if is_on {
            light.tint(argb(255, 255, 255, 255));
        }
        if is_on != light.is_shown() {
            if is_on {
                warnings.list_add(light);
            } else {
                warnings.list_remove(light);
            }
            light.show(is_on);
        }
    }

    /// `cells`: corner and size on the picture with all icons
    unsafe fn tell_thing(&self, thing: Option<(&CStr, [i32; 4])>) {
        let c = of_static(self.thing);
        let Some((section, cells)) = thing else {
            c.show(false);
            return;
        };
        let icon = pick_up(cells, self.frame, narrow());
        c.picture_from(picture_with(Settings(section)));
        c.picture_part(icon.picture);
        c.set_width(icon.size.x);
        c.set_height(icon.size.y);
        c.place(icon.at);
        c.tint(argb(192, 255, 255, 255));
        c.show(true);
    }

    unsafe fn tell_lights(&self, meters: &Meters) {
        for ((face, light), (_, pictures, blinks)) in self.lights.into_iter().zip(meters.lights()).zip(LIGHTS) {
            let c = of_static(face);
            show_light(c, light, &pictures);
            match (blinks, light) {
                (false, _) => {}
                (true, 0) => c.blink_again(),
                (true, _) => c.blink(BLINKS[light as usize - 1]),
            }
        }
    }

    /// `None`: there is no player.
    unsafe fn tell_slots(&self, slots: Option<&[(CString, u32); 4]>) {
        for (face, (.., key)) in self.keys.into_iter().zip(SLOTS) {
            of_text(face).named_text(&joined(&[hud::key_name(translated(key).to_bytes())], 32));
        }
        for (face, slot) in self.slots.into_iter().zip(slots.into_iter().flatten()) {
            let icon = of_static(face);
            // The layout file gives it this name.
            let Some(counter) = icon.find_static(c"counter") else { continue };
            let (section, count) = slot;
            let is_set = !section.is_empty();
            let [of_count, of_icon] = quick_slot(is_set, *count);
            counter.show(is_set);
            if is_set {
                counter.text(&joined(&[format!("x{}", *count as i32).as_bytes()], 32));
                counter.tint(of_count);
                counter.text_color(of_count);
                icon.icon(picture_with(Settings(section)), icon_of(Settings(section)));
            }
            icon.tint(of_icon);
        }
    }

    unsafe fn tell_boosts(&self, boosts: &[Booster]) {
        for icon in self.boosts {
            of_static(icon).show(false);
        }
        for boost in boosts {
            let Some(i) = hud::booster_icon(boost.kind) else { continue };
            let icon = of_static(self.boosts[i as usize]);
            icon.show(true);
            if hud::is_ending(boost.time) {
                icon.blink(BLINKS[0]);
            } else {
                icon.blink_again();
            }
        }
    }

    /// Over the player's menu, where the rest of the HUD is hidden
    unsafe fn draw_in_menu(&self) {
        for c in self.slots.into_iter().chain(self.keys) {
            of_static(c).draw();
        }
        for icon in self.boosts.map(of_static) {
            if icon.is_shown() {
                icon.update();
                icon.draw();
            }
        }
    }
}

/// A `CInventoryItem`, or null
type Thing = *const c_void;

/// `XrRsHudGame`: what the display asks the game
/// What a `CUIMainIngameWnd` holds
pub struct Display {
    /// For scripts too
    pub map: UnsafeCell<ZoneMap>,
    parts: OnceCell<Parts>,
    /// What the player could pick up
    thing: Cell<Thing>,
    /// Somebody new is near.
    contact: RefCell<Item>,
}

/// What it is made of. The two windows belong to it.
pub struct Parts {
    pub motion: Control,
    pub states: Control,
    pub main: Main,
}

impl Display {
    pub unsafe fn feel_zones(&self) {
        self.states().feel_zones();
    }
}

impl Own for Display {
    fn what(&self) -> What {
        What::Display
    }
    unsafe fn draw(&self, base: Base) {
        let p = self.parts();
        p.main.tell_disk(opened_files(), (*engine_device::data()).time.global);
        let Some(player) = things::player().filter(|&who| (*things::condition_of(who)).health > 0.0) else { return };
        motion_icon::hear(p.motion, Player::of(player).map_or(0.0, |player| player.update().noise));
        p.motion.draw();
        (*self.map.get()).visible = true;
        self.map().draw();

        // It is not drawn a second time with the small map, which it is in.
        let is_shown = p.motion.is_shown();
        p.motion.show(false);
        base.draw();
        p.motion.show(is_shown);

        if let Some(player) = things::player().and_then(Player::of) {
            let seen = player.looks_at().map_or(null_mut(), Object::address);
            p.main.tell_hint(player.update().prompt(), seen);
        }
    }
    unsafe fn update(&self, base: Base) {
        let p = self.parts();
        base.update();
        let Some(player) = things::player() else { return };
        self.map().update();
        self.tell_thing();
        if clock().frame % 10 != 0 {
            return;
        }
        p.main.tell_invincible(is_god());
        self.tell_slots();
        // The page of the PDA with the best stalkers is kept up to date.
        if let Some(windows) = game_windows::now() {
            windows.update_ranking();
        }
        if let Some(meters) = Meters::of(player) {
            p.main.tell_lights(&meters);
        }
    }
}

impl Display {
    pub fn parts(&self) -> &Parts {
        self.parts.get().expect("made with the window")
    }
    pub fn map(&self) -> &ZoneMap {
        // SAFETY: scripts only change whether it is shown, on this thread
        unsafe { &*self.map.get() }
    }
    pub fn show_map(&self, shown: bool) {
        // SAFETY: as above
        unsafe { (*self.map.get()).visible = shown }
    }
    pub unsafe fn states(&self) -> Rc<HudStates> {
        self.parts().states.own()
    }

    unsafe fn build(&self, window: Control) {
        let map = &mut *self.map.get();
        map.build();
        let motion = Control::of(Kind::Window, motion_icon::make());
        motion.belongs_to_parent();
        let frame = map.frame();
        frame.attach(motion);
        motion_icon::build(motion, frame.size());

        let states = Control::of(Kind::Window, make_states());
        states.belongs_to_parent();
        let main = Main::build(&Layout::open(c"maingame.xml"), window, states);
        _ = self.parts.set(Parts { motion, states, main });
    }

    unsafe fn tell_thing(&self) {
        let thing = self.thing.get().cast_mut();
        let thing = (!thing.is_null()).then(|| (said(things::section(thing).c_text()), things::icon(thing, false)));
        self.parts().main.tell_thing(thing);
    }
    unsafe fn tell_slots(&self) {
        let slots = things::player().and_then(|who| Carrier::of(who)).map(|player| {
            core::array::from_fn(|i| {
                let name = things::quick(i as u32);
                let count = if name.is_empty() { 0 } else { player.bag().count(&name) };
                (name, count)
            })
        });
        self.parts().main.tell_slots(slots.as_ref());
    }

    /// What the player has taken
    unsafe fn tell_boosts(&self) {
        let life = things::player().and_then(|player| (*things::condition_of(player)).player.as_ref());
        if let Some(life) = life {
            self.parts().main.tell_boosts(life.boosters());
        }
    }

    /// Over the player's menu, where the rest of the display is hidden: the map and what is asked for most
    pub unsafe fn draw_in_menu(display: Control) {
        let own = display.own::<Display>();
        own.map().draw();
        if things::player().is_some() {
            own.tell_slots();
            own.tell_boosts();
            own.parts().main.draw_in_menu();
            own.states().draw_dangers();
        }
    }

    /// The player has come into a level.
    pub unsafe fn connected(&self) {
        self.map().read_level();
        self.states().connected();
    }
}

// ---- for C++, declared in src/xrGame/xr_rs_hud_page.h ----

pub unsafe fn make_states() -> Face {
    let blink = Settings(c"actor_condition").number(c"hud_health_blink");
    let states = Rc::new(HudStates {
        finds: OnceCell::new(),
        states: UnsafeCell::new(States::none()),
        senses: RefCell::new(Senses::new(blink)),
        is_faked: Cell::new(false),
        had_nothing: Cell::new(true),
        weapon: RefCell::default(),
    });
    native::make_with(Kind::Window, Held::new(Kind::Window, states), 0.0)
}

unsafe fn it(display: Face) -> Rc<Display> {
    Control::of(Kind::Window, display).own()
}
/// `SOUND_TYPE_IDLE`
const IDLE: i32 = 0x800;

pub unsafe fn make() -> Face {
    make_at(None)
}
/// `at`: a window that becomes it
pub unsafe fn make_at(at: Option<Face>) -> Face {
    let mut contact = Item::default();
    contact.load(c"maingame_ui", c"snd_new_contact", IDLE);
    let own = Rc::new(Display { map: UnsafeCell::default(), parts: OnceCell::new(), thing: Cell::new(null()), contact: RefCell::new(contact) });
    let held = Held::new(Kind::Window, own.clone());
    let w = match at {
        Some(w) => {
            native::begin_anew(w, Kind::Window, held);
            w
        }
        None => native::make_with(Kind::Window, held, 0.0),
    };
    own.build(Control::of(Kind::Window, w));
    w
}

impl Drop for Display {
    fn drop(&mut self) {
        self.contact.borrow_mut().destroy();
        self.contact.borrow_mut().free();
        let force = FORCE.lock().unwrap().take();
        // SAFETY: nobody else has it
        unsafe { force.map(|shape| native::delete(shape)) };
    }
}

// ---- how far a grenade will be thrown ----

static FORCE: Mutex<Option<Face>> = Mutex::new(None);

/// The shape that shows it is made as soon as it may be needed, and goes with the display.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_throw_force_make() -> Face {
    *FORCE.lock().unwrap().get_or_insert_with(|| {
        let shape = Control::of(Kind::Scale, native::make(Kind::Scale));
        shape.read(&Layout::open(c"grenade.xml"), c"progress");
        shape.face()
    })
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_throw_force_draw(force: f32) {
    let shape = Control::of(Kind::Scale, xr_rs_throw_force_make());
    shape.bar(force);
    shape.draw();
}

/// `thing`: what the player could pick up, or null
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_hud_set_thing(display: Face, thing: Thing) {
    it(display).thing.set(thing);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_hud_boosts(display: Face) {
    it(display).tell_boosts();
}
/// What there is near is forgotten.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_hud_reset(display: Face) {
    let display = it(display);
    display.thing.set(null());
    display.states().reset();
}
/// The player is in another part of the level.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_hud_enter(display: Face, sector: i32) {
    it(display).map().enter(sector);
}
/// The number of people near blinks, if the small map is in use.
pub(crate) unsafe fn xr_rs_hud_blink(display: Face, with_sound: bool) {
    let display = it(display);
    display.map().blink();
    if !display.map().disabled && with_sound {
        let hand_volume = Settings(c"hud_sound").number(c"hud_sound_vol_k");
        let request = Request { place: Vec3::ZERO, who: Who(null()), in_hand: 1, looped: 0, index: 255, hand_volume, volume: 1.0, pitch: 1.0, delay: 1.0 };
        display.contact.borrow_mut().play(&request);
    }
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_hud_feel_zones(display: Face) {
    it(display).feel_zones();
}
/// The radiation where the player is
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_hud_radiation(display: Face) -> f32 {
    let states = it(display).states();
    let radiation = states.senses.borrow().here();
    radiation
}

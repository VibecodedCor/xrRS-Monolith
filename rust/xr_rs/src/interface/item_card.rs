//! The card about the item under the cursor: `CUIItemInfo` with all its parts, for weapons, armour, artefacts, food and
//! upgrades (they were `UIWpnParams.cpp`, `UIOutfitInfo.cpp`, `ui_af_params.cpp`, `UIBoosterInfo.cpp` and
//! `UIInvUpgradeProperty.cpp`), and the card about an upgrade, `UIInvUpgradeInfo`. The rules are in [`super::items`].
//!
//! Nothing here is changed after it is built but [`Cell`]s, because scripts are asked for names and numbers and may
//! come back to the same window.

#![allow(clippy::missing_safety_doc)]

use super::things;
use crate::configs::SharedStr;
use super::hud;
use super::items::{self, Against, Property, Reason};
use super::own::{self, Base, Own};
use super::page::{is_wide, joined, narrow, said, stack, translated, Control, Font, Kind, Layout, Owned, Settings};
use super::shared::{OnceCell, Rc};
use super::xml::Node;
use crate::items::upgrades::{self, Item, Upgrade, Workshop};
use crate::math::color::argb;
use crate::math::{Rect, Vec2};
use core::cell::Cell;
use core::ffi::CStr;
use core::ptr::null_mut;
use std::ffi::CString;

// ---- a line with a caption and a value ----

/// `UIArtefactParamItem` and `UIBoosterInfoItem`
struct Line {
    window: Owned,
    caption: Control,
    value: Control,
    magnitude: f32,
    unit: CString,
    /// The caption's pictures for what is good and what is bad, if they differ
    pictures: Option<[CString; 2]>,
}

impl Line {
    /// Paths begin at the element with all lines.
    unsafe fn new(layout: &Layout, section: &CStr, caption: &CStr) -> Line {
        let window = Owned::from(layout, section, Kind::Window);
        layout.within(layout.element(section), || {
            let of_value = layout.element(c"value");
            let line = Line {
                caption: Control::from(layout, c"caption", Kind::Static, window.0),
                value: Control::from(layout, c"value", Kind::Text, window.0),
                magnitude: of_value.float(c"magnitude", 1.0),
                unit: translated(&CString::new(of_value.text(c"unit_str")).unwrap_or_default()).into(),
                pictures: layout.words(c"texture_minus").filter(|bad| !bad.is_empty()).map(|bad| {
                    let good = layout.words(c"caption:texture").unwrap_or_default();
                    [good.into(), bad.into()]
                }),
                window,
            };
            line.caption.text(translated(caption));
            line
        })
    }

    unsafe fn set(&self, property: &Property, number: String) {
        let unit = self.unit.to_bytes();
        self.value.text(&joined(&[number.as_bytes(), if unit.is_empty() { b"" } else { b" " }, unit], usize::MAX));
        self.value.text_color(property.color);
        if let Some([good, bad]) = &self.pictures {
            self.caption.picture(if property.is_good != 0 { good } else { bad });
        }
    }
}

/// The lines of `CUIArtefactParams` or `CUIBoosterInfo`, of which only some are shown at a time
struct Lines {
    window: Owned,
    ruler: Owned,
}

impl Lines {
    /// `None` if the file does not have them. `fill` makes the lines, with the element as the root.
    unsafe fn new<T>(layout: &Layout, name: &CStr, fill: impl FnOnce() -> T) -> Option<(Lines, T)> {
        if !layout.has(name) {
            return None;
        }
        let window = Owned::from(layout, name, Kind::Window);
        Some(layout.within(layout.element(name), || {
            let ruler = Owned::new(Kind::Static);
            window.0.attach(ruler.0);
            ruler.0.read(layout, c"prop_line");
            (Lines { window, ruler }, fill())
        }))
    }
    unsafe fn clear(&self) {
        self.window.0.detach_all();
        self.window.0.attach(self.ruler.0);
    }
    unsafe fn show(&self, lines: &[&Line]) {
        for line in lines {
            self.window.0.attach(line.window.0);
        }
        self.window.0.set_height(stack(below(self.ruler.0), 0.0, lines.iter().map(|line| line.window.0)));
    }
}

unsafe fn below(c: Control) -> f32 {
    c.pos().y + c.size().y
}

// ---- artefacts ----

/// `ALife::EInfluenceType`, and behind it what artefacts protect from too
const ARTEFACT: [(&CStr, &CStr); 9] = [
    (c"radiation_immunity", c"ui_inv_outfit_radiation_protection"),
    (c"burn_immunity", c"ui_inv_outfit_burn_protection"),
    (c"chemical_burn_immunity", c"ui_inv_outfit_chemical_burn_protection"),
    (c"telepatic_immunity", c"ui_inv_outfit_telepatic_protection"),
    (c"shock_immunity", c"ui_inv_outfit_shock_protection"),
    (c"wound_immunity", c"ui_inv_outfit_wound_protection"),
    (c"fire_wound_immunity", c"ui_inv_outfit_fire_wound_protection"),
    (c"explosion_immunity", c"ui_inv_outfit_explosion_protection"),
    (c"strike_immunity", c"ui_inv_outfit_strike_protection"),
];
/// `ALife::EConditionRestoreType`
const RESTORES: [(&CStr, &CStr); 5] = [
    (c"health_restore_speed", c"ui_inv_health"),
    (c"satiety_restore_speed", c"ui_inv_satiety"),
    (c"power_restore_speed", c"ui_inv_power"),
    (c"bleeding_restore_speed", c"ui_inv_bleeding"),
    (c"radiation_restore_speed", c"ui_inv_radiation"),
];

/// `CUIArtefactParams`
struct Artefact {
    lines: Lines,
    condition: ArtefactLine,
    immunities: [ArtefactLine; 9],
    restores: [ArtefactLine; 5],
    weight: ArtefactLine,
}

struct ArtefactLine {
    line: Line,
    is_less_better: bool,
}

impl ArtefactLine {
    unsafe fn new(layout: &Layout, section: &CStr, caption: &CStr) -> Self {
        let line = Line::new(layout, section, caption);
        let is_less_better = layout.within(layout.element(section), || layout.element(c"value").int(c"sign_inverse", 0) == 1);
        ArtefactLine { line, is_less_better }
    }
    unsafe fn set(&self, value: f32) {
        let p = items::artefact_property(value, self.line.magnitude, self.is_less_better);
        self.line.set(&p, if p.is_small != 0 { format!("{:+.3}", p.value) } else { format!("{:+.0}", p.value) });
    }
}

impl Artefact {
    unsafe fn new(layout: &Layout) -> Option<Artefact> {
        let line = |section: &CStr, caption: &CStr| ArtefactLine::new(layout, section, caption);
        let (lines, (condition, immunities, restores, weight)) = Lines::new(layout, c"af_params", || {
            (
                line(c"condition", c"ui_inv_af_condition"),
                ARTEFACT.map(|(section, caption)| line(section, caption)),
                RESTORES.map(|(section, caption)| line(section, caption)),
                line(c"additional_weight", c"ui_inv_weight"),
            )
        })?;
        Some(Artefact { lines, condition, immunities, restores, weight })
    }

    /// False: it is no artefact.
    unsafe fn tell(&self, item: Item) -> bool {
        let section = Settings(said(things::section(item).c_text()));
        if !section.has(c"af_actor_properties") {
            return false;
        }
        self.lines.clear();
        if things::player().is_none() {
            return true;
        }
        let condition = || things::condition(item);
        let mut shown = vec![&self.condition.line];
        self.condition.set(condition());
        for (i, (line, (name, _))) in self.immunities.iter().zip(ARTEFACT).enumerate() {
            let value = Settings(section.text(c"hit_absorbation_sect")).number(name);
            if items::has_line(value) {
                line.set(items::share(value, condition(), things::most_influence(i as u32)));
                shown.push(&line.line);
            }
        }
        let rest = self.restores.iter().zip(RESTORES.map(|(name, _)| name));
        for (line, name) in [(&self.weight, c"additional_inventory_weight")].into_iter().chain(rest) {
            let value = section.number(name);
            if items::has_line(value) {
                line.set(items::share(value, condition(), 1.0));
                shown.push(&line.line);
            }
        }
        self.lines.show(&shown);
        true
    }
}

// ---- food and medicine ----

/// `EBoostParams`: `ef_boosters_section_names` and the captions
const EFFECTS: [(&CStr, &CStr); 13] = [
    (c"boost_health_restore", c"ui_inv_health"),
    (c"boost_power_restore", c"ui_inv_power"),
    (c"boost_radiation_restore", c"ui_inv_radiation"),
    (c"boost_bleeding_restore", c"ui_inv_bleeding"),
    (c"boost_max_weight", c"ui_inv_outfit_additional_weight"),
    (c"boost_radiation_protection", c"ui_inv_outfit_radiation_protection"),
    (c"boost_telepat_protection", c"ui_inv_outfit_telepatic_protection"),
    (c"boost_chemburn_protection", c"ui_inv_outfit_chemical_burn_protection"),
    (c"boost_burn_immunity", c"ui_inv_outfit_burn_immunity"),
    (c"boost_shock_immunity", c"ui_inv_outfit_shock_immunity"),
    (c"boost_radiation_immunity", c"ui_inv_outfit_radiation_immunity"),
    (c"boost_telepat_immunity", c"ui_inv_outfit_telepatic_immunity"),
    (c"boost_chemburn_immunity", c"ui_inv_outfit_chemical_burn_immunity"),
];

/// `CUIBoosterInfo`
struct Food {
    lines: Lines,
    effects: [FoodLine; 13],
    satiety: FoodLine,
    anabiotic: FoodLine,
    time: FoodLine,
}

struct FoodLine {
    line: Line,
    has_sign: bool,
}

impl FoodLine {
    unsafe fn new(layout: &Layout, section: &CStr, caption: &CStr) -> Self {
        let line = Line::new(layout, section, caption);
        let has_sign = layout.within(layout.element(section), || layout.element(c"value").int(c"show_sign", 1) == 1);
        FoodLine { line, has_sign }
    }
    unsafe fn set(&self, value: f32) {
        let p = items::booster_property(value, self.line.magnitude);
        let decimals = if p.is_small != 0 { 2 } else { 0 };
        self.line.set(&p, if self.has_sign { format!("{:+.decimals$}", p.value) } else { format!("{:.decimals$}", p.value) });
    }
}

impl Food {
    unsafe fn new(layout: &Layout) -> Option<Food> {
        let line = |section: &CStr, caption: &CStr| FoodLine::new(layout, section, caption);
        let (lines, (effects, satiety, anabiotic, time)) = Lines::new(layout, c"booster_params", || {
            (
                EFFECTS.map(|(section, caption)| line(section, caption)),
                line(c"boost_satiety", c"ui_inv_satiety"),
                line(c"boost_anabiotic", c"ui_inv_survive_surge"),
                line(c"boost_time", c"ui_inv_effect_time"),
            )
        })?;
        Some(Food { lines, effects, satiety, anabiotic, time })
    }

    unsafe fn tell(&self, item: Item) {
        self.lines.clear();
        if things::player().is_none() {
            return;
        }
        let section = Settings(said(things::section(item).c_text()));
        let mut shown = Vec::new();
        for (i, (line, (name, _))) in self.effects.iter().zip(EFFECTS).enumerate() {
            let Some(value) = section.number_if_there(name).filter(|v| items::has_line(*v)) else { continue };
            let most = match items::booster_against(i as u32) {
                Against::Nothing => 1.0,
                Against::TurnedRound => -1.0,
                influence => things::most_influence(influence as u32),
            };
            line.set(items::share(value, 1.0, most));
            shown.push(&line.line);
        }
        let whole = |line: &FoodLine, name: &CStr| {
            let value = section.number_if_there(name).filter(|v| items::has_line(*v));
            value.inspect(|v| line.set(*v)).is_some()
        };
        if whole(&self.satiety, c"eat_satiety") {
            shown.push(&self.satiety.line);
        }
        if section.0 == c"drug_anabiotic" {
            shown.push(&self.anabiotic.line);
        }
        if whole(&self.time, c"boost_time") {
            shown.push(&self.time.line);
        }
        self.lines.show(&shown);
    }
}

// ---- armour ----

const BULLET: usize = 6;
/// `ALife::EHitType`: `immunity_names` and `immunity_st_names`
const HITS: [(&CStr, &CStr); 9] = [
    (c"burn_immunity", c"ui_inv_outfit_burn_protection"),
    (c"shock_immunity", c"ui_inv_outfit_shock_protection"),
    (c"chemical_burn_immunity", c"ui_inv_outfit_chemical_burn_protection"),
    (c"radiation_immunity", c"ui_inv_outfit_radiation_protection"),
    (c"telepatic_immunity", c"ui_inv_outfit_telepatic_protection"),
    (c"wound_immunity", c"ui_inv_outfit_wound_protection"),
    (c"fire_wound_immunity", c"ui_inv_outfit_fire_wound_protection"),
    (c"strike_immunity", c"ui_inv_outfit_strike_protection"),
    (c"explosion_immunity", c"ui_inv_outfit_explosion_protection"),
];
/// From top to bottom
const ORDER_OF_HITS: [usize; 9] = [BULLET, 5, 7, 8, 0, 1, 2, 3, 4];

/// `CUIOutfitInfo`
struct Armour {
    window: Owned,
    /// In [`ORDER_OF_HITS`]
    lines: [ArmourLine; 9],
}

/// `CUIOutfitImmunity`
struct ArmourLine {
    window: Owned,
    bars: Control,
    value: Control,
    magnitude: f32,
}

impl ArmourLine {
    unsafe fn new(layout: &Layout, base: &CStr, hit: usize) -> ArmourLine {
        let (name, caption) = HITS[hit];
        let path = |more: &[u8]| joined(&[base.to_bytes(), b":", name.to_bytes(), more], usize::MAX);
        let window = Owned::new(Kind::Window);
        let [title, bars, value] = [Kind::Static, Kind::Bars, Kind::Text].map(|kind| Control::new(kind, window.0));
        window.0.read(layout, base);
        window.0.read(layout, &path(b""));
        title.read(layout, &path(b""));
        title.named_text(caption);
        bars.read(layout, &path(b":progress_immunity"));
        value.face().set_shown(false);
        value.text_offset(Vec2::new(if is_wide() { 208.0 } else { 262.0 }, 0.0));
        value.text_color(argb(255, 170, 170, 170));
        let magnitude = layout.element(&path(b":static_value")).float(c"magnitude", 1.0);
        ArmourLine { window, bars, value, magnitude }
    }

    unsafe fn set(&self, now: f32, worn: f32) {
        let (now, worn) = (now * self.magnitude, worn * self.magnitude);
        self.bars.bars(now, worn);
        let more = items::difference(now, worn);
        if more.is_there != 0 {
            self.value.text(&percent(&more));
        }
        self.value.face().set_shown(more.is_there != 0);
    }
}

fn percent(more: &items::Difference) -> CString {
    let plus = if more.has_plus != 0 { "+" } else { "" };
    joined(&[format!("{plus}{:.1}%", more.value).as_bytes()], usize::MAX)
}

impl Armour {
    unsafe fn new(layout: &Layout) -> Armour {
        const BASE: &CStr = c"outfit_info";
        let window = Owned::from(layout, BASE, Kind::Window);
        let ruler = Control::from(layout, c"outfit_info:prop_line", Kind::Static, window.0);
        let lines = ORDER_OF_HITS.map(|hit| {
            let line = ArmourLine::new(layout, BASE, hit);
            line.window.0.place(Vec2::ZERO);
            window.0.attach(line.window.0);
            line
        });
        let bottom = stack(below(ruler), 0.0, lines.iter().map(|line| line.window.0));
        window.0.resize(Vec2::new(window.0.size().x, bottom));
        Armour { window, lines }
    }

    /// `worn` is the same kind of armour.
    unsafe fn tell(&self, item: &things::Armor, worn: Option<&things::Armor>) {
        if things::player().is_none() {
            return;
        }
        for (line, hit) in self.lines.iter().zip(ORDER_OF_HITS) {
            let is_bullet = hit == BULLET;
            let most = if is_bullet { things::most_bullet() } else { things::most_hit(hit as u32) };
            let part = |item: &things::Armor| {
                if is_bullet {
                    items::share(item.against_bullets(), item.condition, most)
                } else {
                    items::share(item.holds_off(hit as usize), 1.0, most)
                }
            };
            let now = part(item);
            line.set(now, worn.map_or(now, part));
        }
    }
}

// ---- weapons ----

/// `CUIWpnParams`
struct Weapon {
    window: Owned,
    /// In the order of [`STATS`]
    bars: [Control; 4],
    differences: [Control; 4],
    magazine: Control,
    ammo: Control,
    /// An icon for each kind of ammo, as many as the file has
    ammo_icons: Vec<Control>,
}

const WEAPON: &CStr = c"wpn_params";
/// How the layout file calls what [`Calls::weapon`] tells
const STATS: [&str; 4] = ["rpm", "accuracy", "handling", "damage"];

impl Weapon {
    unsafe fn new(layout: &Layout) -> Weapon {
        let window = Owned::new(Kind::Window);
        let make = |kind| Control::new(kind, window.0);
        // Their order is that of drawing.
        const DRAWN: [usize; 4] = [1, 3, 2, 0];
        let row = |kind| {
            let mut row = [window.0; 4];
            for i in DRAWN {
                row[i] = make(kind);
            }
            row
        };
        let ruler = make(Kind::Static);
        let icons = row(Kind::Static);
        let captions = row(Kind::Text);
        let bars = row(Kind::Bars);
        let [title, count, magazine, kinds, ammo] = [Kind::Static, Kind::Text, Kind::Text, Kind::Text, Kind::Text].map(make);
        let differences = row(Kind::Text);
        let mut ammo_icons = Vec::new();
        if layout.has(WEAPON) {
            window.0.read(layout, WEAPON);
            let read = |c: Control, name: &str| c.read_in(layout, WEAPON, &CString::new(name).unwrap_or_default());
            read(ruler, "prop_line");
            for i in DRAWN {
                let stat = STATS[i];
                read(icons[i], &format!("static_{stat}"));
                read(captions[i], &format!("cap_{stat}"));
                read(bars[i], &format!("progress_{stat}"));
                read(differences[i], &format!("cap_{stat}_inc"));
            }
            read(title, "static_ammo");
            read(count, "cap_ammo_count");
            read(magazine, "cap_ammo_count2");
            read(kinds, "cap_ammo_types");
            read(ammo, "cap_ammo_used_type");
            ammo_icons = (1..=u8::MAX)
                .map_while(|i| Control::if_there(layout, &CString::new(format!("wpn_params:static_ammo_type{i}")).unwrap_or_default(), Kind::Static, window.0))
                .collect();
        }
        Weapon { window, bars, differences, magazine, ammo, ammo_icons }
    }

    /// `CUIWpnParams::Check`
    unsafe fn has_stats(section: Settings) -> bool {
        if !section.has(c"fire_dispersion_base") {
            return false;
        }
        let magazine = section.has(c"ammo_mag_size").then(|| section.whole(c"ammo_mag_size"));
        // Without a magazine nobody asks for the class, and it need not be there.
        let class = if magazine == Some(0) { c"" } else { section.text(c"class") };
        items::has_weapon_stats(true, magazine, class.to_bytes(), section.0.to_bytes())
    }

    unsafe fn tell(&self, item: Item, other: Item) {
        let stats = |item| things::weapon(item).map(items::weapon_stat);
        let now = stats(item);
        let compared = if other.is_null() || other == item { None } else { Some(stats(other)) };
        for i in 0..4 {
            match compared {
                Some(other) => self.differences[i].text(&percent(&items::difference(now[i], other[i]))),
                None => self.differences[i].text(c""),
            }
            self.bars[i].bars(now[i], compared.unwrap_or(now)[i]);
        }

        let magazine = things::magazine(item);
        if magazine < 0 {
            return;
        }
        let other = if other.is_null() { -1 } else { things::magazine(other) };
        self.magazine.text_color(items::magazine_color(magazine, if other < 0 { magazine } else { other }));
        self.magazine.text(&joined(&[magazine.to_string().as_bytes()], usize::MAX));

        let kinds = things::gun(item).ammo();
        let Some(first) = kinds.first() else { return };
        let first = Settings(said(first.c_text())).text(c"inv_name_short");
        self.ammo.named_text(&joined(&[first.to_bytes()], 128));

        let mut good = kinds.iter().filter_map(SharedStr::c_str).filter(|a| items::is_good_ammo(a.to_bytes()));
        for icon in &self.ammo_icons {
            // One too many shows nothing
            let (texture, part) = good.next().map_or((None, Rect::new(0.0, 0.0, 1.0, 1.0)), |ammo| {
                let ammo = Settings(ammo);
                let [x1, y1, x2, y2] = [c"inv_grid_x", c"inv_grid_y", c"inv_grid_width", c"inv_grid_height"].map(|line| ammo.whole(line) as f32);
                (own_picture(ammo), hud::icon(&Rect::new(x1, y1, x2, y2)))
            });
            icon.icon(texture, part);
            icon.resize(Vec2::new((part.x2 - part.x1) * narrow(), part.y2 - part.y1));
        }
    }
}

/// The texture with the icon of something, if it is not on that with all icons
unsafe fn own_picture<'a>(section: Settings<'a>) -> Option<&'a CStr> {
    section.has(c"icons_texture").then(|| section.text(c"icons_texture"))
}

// ---- what upgrades have changed ----

/// `UIInvUpgPropertiesWnd`
struct Qualities<W> {
    window: W,
    ruler: Control,
    lines: Vec<QualityLine>,
}

/// `UIProperty`
struct QualityLine {
    window: Owned,
    text: Control,
    name: &'static CStr,
}

impl<W> Qualities<W> {
    /// The window has been made and is `of`.
    unsafe fn new(file: &CStr, window: W, of: Control) -> Self {
        let layout = Layout::open(file);
        layout.within(layout.element(c"upgrade_info"), || {
            of.read(&layout, c"properties");
            let ruler = Control::from(&layout, c"properties:upgr_line", Kind::Static, of);
            let mut lines = Vec::new();
            for name in Settings(c"upgrades_properties").lines() {
                let line = Owned::new(Kind::Window);
                let [icon, text] = [Kind::Static, Kind::Text].map(|kind| Control::new(kind, line.0));
                line.0.read(&layout, c"properties");
                line.0.place(Vec2::ZERO);
                icon.read(&layout, c"properties:icon");
                text.read(&layout, c"properties:text");
                let Some(quality) = upgrades::current().and_then(|all| all.quality(name)) else { continue };
                icon.picture(&quality.icon);
                of.attach(line.0);
                lines.push(QualityLine { window: line, text, name });
            }
            Qualities { window, ruler, lines }
        })
    }

    /// Shows what the upgrades with these names change. `of` is the window.
    unsafe fn tell(&self, of: Control, names: &[&CStr]) {
        let Some(all) = upgrades::current() else { return };
        let of_item: Vec<&Upgrade> = names.iter().filter_map(|name| Some(all.upgrade(all.find(name)?))).collect();
        let mut shown = Vec::new();
        for line in &self.lines {
            line.window.0.show(false);
            if line.tell(all, &of_item) {
                shown.push(line.window.0);
                line.window.0.show(true);
            }
        }
        let bottom = stack(self.ruler.size().y + 3.0, 0.0, shown);
        of.resize(Vec2::new(of.size().x, bottom + 10.0));
    }
}

impl QualityLine {
    unsafe fn tell(&self, all: &Workshop, of_item: &[&Upgrade]) -> bool {
        let Some(quality) = all.quality(self.name) else { return false };
        let mut sections = Vec::new();
        for upgrade in of_item {
            let times = upgrade.qualities.iter().flatten().filter(|name| name.as_c_str() == self.name).count();
            sections.extend((0..times).map(|_| upgrade.section.to_bytes()));
        }
        if sections.is_empty() {
            return false;
        }
        let changes = quality.changes(&joined(&[&sections.join(&b", "[..])], usize::MAX));
        self.text.text(changes.as_deref().unwrap_or_default());
        changes.is_some()
    }
}

// ---- the whole card ----

/// `CUIItemInfo`: a window that is in no other one
pub struct ItemCard {
    /// The item that is told about, or null
    item: Cell<Item>,
    /// How long the cursor waits on an item
    delay: u32,
    window: Control,
    background: Option<Control>,
    name: Option<Control>,
    weight: Option<Control>,
    cost: Option<Control>,
    tip: Option<Control>,
    /// Weight, cost and tip follow the height of the name.
    moves: bool,
    details: Option<Details>,
    picture: Option<Control>,
    armour: Option<Armour>,
    /// Goes last
    _owned: Owned,
}

/// What stands in the list below
struct Details {
    list: Control,
    fits_height: bool,
    has_description: bool,
    font: Font,
    color: u32,
    weapon: Weapon,
    artefact: Option<Artefact>,
    food: Option<Food>,
    upgrades: Option<Qualities<Owned>>,
}

impl ItemCard {
    pub unsafe fn new(file: &CStr, has_upgrades: bool) -> ItemCard {
        let owned = Owned::new(Kind::Window);
        let window = owned.0;
        let layout = Layout::open(file);
        let there = |path: &CStr, kind| Control::if_there(&layout, path, kind, window);
        let mut delay = 0;
        if layout.has(c"main_frame") {
            let frame = layout.element(c"main_frame");
            let [x, y, width, height] = [c"x", c"y", c"width", c"height"].map(|name| frame.float(name, 0.0));
            window.place(Vec2::new(x, y));
            window.resize(Vec2::new(width + x - x, height + y - y)); // the engine rounds like this
            delay = frame.int(c"delay", 500) as u32;
        }
        let background = there(c"background_frame", Kind::Frame);
        let name = there(c"static_name", Kind::Text);
        let moves = name.is_some() && layout.element(c"static_name").int(c"complex_desc", 0) == 1;
        let weight = there(c"static_weight", Kind::Text);
        let cost = there(c"static_cost", Kind::Text);
        let tip = there(c"static_no_trade", Kind::Text);
        let details = if layout.has(c"descr_list") { Some(Details::new(&layout, window, has_upgrades)) } else { None };
        let picture = there(c"image_static", Kind::Static);
        if let Some(picture) = picture {
            picture.show_picture(false);
        }
        let armour = if layout.has(c"outfit_info") { Some(Armour::new(&layout)) } else { None };
        window.read_extras(&layout, c"auto");
        ItemCard { item: Cell::new(null_mut()), delay, window, background, name, weight, cost, tip, moves, details, picture, armour, _owned: owned }
    }

    pub fn window(&self) -> Control {
        self.window
    }
    pub fn delay(&self) -> u32 {
        self.delay
    }
    pub unsafe fn forget(&self) {
        self.window.enable(false);
        self.item.set(null_mut());
    }
    /// `cost` and `tip` may be none. `tip` is the name of a text.
    pub unsafe fn show(&self, item: Item, other: Item, weight: f32, cost: Option<u32>, tip: Option<&CStr>) {
        self.window.enable(true);
        self.item.set(item);
        self.tell(item, other, weight, cost, tip);
    }
    /// If it is about something
    pub unsafe fn draw(&self) {
        if !self.item.get().is_null() {
            self.window.draw();
        }
    }
    pub unsafe fn update(&self) {
        if !self.item.get().is_null() {
            self.window.update();
        }
    }

    unsafe fn tell(&self, item: Item, other: Item, weight: f32, cost: Option<u32>, tip: Option<&CStr>) {
        if let Some(name) = self.name {
            name.text(&things::name(item));
            name.grow_to_text();
        }
        if let Some(line) = self.weight {
            line.text(&joined(&[format!("{weight:.2} ").as_bytes(), translated(c"st_kg").to_bytes()], 256));
        }
        if let Some(line) = self.cost {
            if let Some(cost) = cost {
                line.text(&joined(&[format!("{} RU", cost as i32).as_bytes()], usize::MAX));
            }
            line.show(cost.is_some());
        }
        if let Some(line) = self.tip {
            if let Some(tip) = tip {
                line.text(translated(tip));
                line.grow_to_text();
            }
            line.show(tip.is_some());
        }
        let rest = self.place_lines(cost.is_some(), tip.is_some());

        if let Some(details) = &self.details {
            if let Some(rest) = rest {
                details.list.place_y(rest);
            }
            self.tell_details(details, item, other);
        }
        if let Some(picture) = self.picture {
            let own = own_picture(Settings(said((*things::it(item)).section.c_text())));
            let cells = things::icon(item, false);
            let [x, y, width, height] = cells.map(|v| v as f32);
            picture.icon(own, hud::icon(&Rect::new(x, y, width, height)));
            let size = items::card_picture(Vec2::new(width, height), narrow());
            picture.picture_size(size);
            picture.set_width(size.x);
            picture.set_height(size.y);
        }
    }

    /// Now that the texts have their heights. Returns where the details go, if they move.
    unsafe fn place_lines(&self, has_cost: bool, has_tip: bool) -> Option<f32> {
        let line = |c: Option<Control>| match c {
            Some(c) => items::Line { is_there: 1, y: c.pos().y, height: c.size().y },
            None => items::Line { is_there: 0, y: 0.0, height: 0.0 },
        };
        let places = items::card(&items::Card {
            name: line(self.name),
            weight: line(self.weight),
            tip: line(self.tip),
            moves: self.moves.into(),
            is_tip_silent: (!has_tip).into(),
        });
        let mut tip_x = 0.0; // that of the line above, whatever it is
        for line in [self.weight, self.cost.filter(|_| has_cost)].into_iter().flatten() {
            tip_x = line.pos().x;
            if self.moves {
                line.place(Vec2::new(tip_x, places.weight));
            }
        }
        if let Some(tip) = self.tip.filter(|_| has_tip) {
            tip.place(Vec2::new(tip_x, places.tip));
        }
        (places.has_rest != 0).then_some(places.rest)
    }

    unsafe fn tell_details(&self, details: &Details, item: Item, other: Item) {
        let list = details.list;
        list.list_clear();
        if details.has_description {
            let text = Owned::new(Kind::Text);
            text.0.text_color(details.color);
            text.0.text_font(details.font);
            text.0.set_width(list.list_child_width());
            text.0.text_is_complex(true);
            text.0.text(&things::description(item));
            text.0.grow_to_text();
            list.list_add(text.to_parent());
        }
        if Weapon::has_stats(Settings(said(things::section(item).c_text()))) {
            details.weapon.tell(item, other);
            list.list_add(details.weapon.window.0);
        }
        if let Some(artefact) = details.artefact.as_ref().filter(|a| a.tell(item)) {
            list.list_add(artefact.lines.window.0);
        }
        if let Some((armour, worn)) = self.armour.as_ref().zip(things::Armor::of(item)) {
            let same = if other.is_null() { None } else { things::Armor::of(other).filter(|other| other.is_suit == worn.is_suit) };
            armour.tell(&worn, same.as_ref());
            list.list_add(armour.window.0);
        }
        if let Some(upgrades) = &details.upgrades {
            let all: Vec<&CStr> = things::upgrades(item).iter().map(|name| name.c_str().unwrap_or_default()).collect();
            if !all.is_empty() {
                upgrades.tell(upgrades.window.0, &all);
                list.list_add(upgrades.window.0);
            }
        }
        if let Some(food) = &details.food {
            if things::is_food(item) {
                food.tell(item);
                list.list_add(food.lines.window.0);
            }
        }
        if details.fits_height {
            list.resize(Vec2::new(list.size().x, list.list_inner_height()));
            let size = items::card_size(self.window.size().x, list.pos().y, list.size().y);
            self.window.resize(size);
            if let Some(background) = self.background {
                background.resize(size);
            }
        }
        list.list_to_begin();
    }
}

impl Details {
    unsafe fn new(layout: &Layout, window: Control, has_upgrades: bool) -> Details {
        let weapon = Weapon::new(layout);
        let artefact = Artefact::new(layout);
        let food = Food::new(layout);
        let upgrades = has_upgrades.then(|| {
            let window = Owned::new(Kind::Window);
            let of = window.0;
            Qualities::new(c"actor_menu_item.xml", window, of)
        });
        let list = Control::new(Kind::List, window);
        let element = layout.element(c"descr_list");
        let has_description = element.int(c"only_text_info", 1) != 0;
        let fits_height = element.int(c"fit_to_height", 0) != 0;
        list.read(layout, c"descr_list");
        let (font, color) = layout.font(c"descr_list:font");
        Details { list, fits_height, has_description, font, color, weapon, artefact, food, upgrades }
    }
}

// ---- the card about an upgrade ----

/// `UIInvUpgradeInfo`: what is in its window
struct UpgradeParts {
    /// The number of the upgrade that is told about
    upgrade: Cell<Option<u32>>,
    window: Control,
    background: Control,
    name: Control,
    cost: Control,
    description: Control,
    /// What is needed first
    needs: Control,
    qualities: Qualities<Control>,
}

impl UpgradeParts {
    unsafe fn new(window: Control, file: &CStr) -> UpgradeParts {
        let layout = Layout::open(file);
        layout.within(layout.element(c"upgrade_info"), || {
            window.read(&layout, c"main_frame");
            let part = |path: &CStr, kind| Control::from(&layout, path, kind, window);
            let background = part(c"background_frame", Kind::Frame);
            let [name, cost, description, needs] = [c"info_name", c"info_cost", c"info_desc", c"info_prerequisites"].map(|path| part(path, Kind::Text));
            let list = Control::new(Kind::Window, window);
            let qualities = Qualities::new(file, list, list);
            list.show(false);
            UpgradeParts { upgrade: Cell::new(None), window, background, name, cost, description, needs, qualities }
        })
    }

    /// True if the card has changed and is there
    unsafe fn tell(&self, upgrade: Option<u32>, item: Item) -> bool {
        let (Some(all), Some(upgrade), false) = (upgrades::current(), upgrade, item.is_null()) else {
            self.upgrade.set(None);
            self.window.show(false);
            return false;
        };
        if self.upgrade.replace(Some(upgrade)) == Some(upgrade) {
            return false;
        }
        self.window.show(true);
        self.name.show(true);
        self.description.show(true);
        let about = all.upgrade(upgrade);
        self.name.text(&about.title);
        self.description.text(&about.story);
        let is_known = all.is_known(upgrade);
        self.needs.show(is_known);
        self.qualities.window.show(is_known);
        if is_known {
            self.cost.text(&all.cost(upgrade));
        }
        self.cost.show(is_known);
        if is_known {
            self.tell_needs(all, upgrade, item);
        }
        let lines = [self.name, self.cost, self.description, self.needs];
        for line in lines {
            line.grow_to_text();
        }
        let list = self.qualities.window;
        list.place_y(stack(self.name.pos().y, 5.0, lines));
        if is_known {
            self.qualities.tell(list, &[&about.id]);
        } else {
            list.resize(Vec2::ZERO);
        }
        let size = Vec2::new(self.window.size().x, list.pos().y + list.size().y + 10.0);
        self.window.resize(size);
        self.background.resize(size);
        true
    }

    /// Why it can't be had
    unsafe fn tell_needs(&self, all: &Workshop, upgrade: u32, item: Item) {
        let result = all.can_install(upgrade, item, false);
        let reason = items::upgrade_reason(result, all.may_be_had(upgrade));
        self.needs.text_color(items::reason_color(reason));
        let text = |name: &CStr| translated(name).to_bytes();
        let head = |rest: &[&[u8]]| joined(&[&[text(c"st_upgr_disable"), b":\\n"], rest].concat(), 512);
        self.needs.text(&match reason {
            Reason::None => CString::default(),
            Reason::Installed => joined(&[text(c"st_upgr_installed")], 512),
            Reason::Unknown => {
                self.cost.show(false);
                head(&[b" - ", text(c"st_upgr_unknown")])
            }
            Reason::Group => head(&[b" - ", text(c"st_upgr_group")]),
            Reason::Money => head(&[b" - ", text(c"st_upgr_cant_do")]),
            Reason::Missing => head(&[all.lacks(upgrade).to_bytes()]),
            Reason::MissingAndParents => head(&[all.lacks(upgrade).to_bytes(), b"\\n - ", text(c"st_upgr_parents")]),
        });
    }
}

/// `UIInvUpgradeInfo`
#[derive(Default)]
pub struct UpgradeCard(OnceCell<UpgradeParts>);

impl Own for UpgradeCard {
    unsafe fn draw(&self, base: Base) {
        if self.parts().is_some_and(|parts| !parts.upgrade.get().is_none()) {
            base.draw();
        }
    }
}

impl UpgradeCard {
    /// In `parent`, which deletes its window
    pub unsafe fn new(parent: Control, file: &CStr) -> Rc<UpgradeCard> {
        let card = Rc::new(UpgradeCard::default());
        let window = own::window(Kind::Window, card.clone()).to_parent();
        parent.attach(window);
        _ = card.0.set(UpgradeParts::new(window, file));
        card
    }
    fn parts(&self) -> Option<&UpgradeParts> {
        self.0.get()
    }
    /// `upgrade`: its name. Returns if it is about another one now.
    pub unsafe fn show(&self, upgrade: Option<&CStr>, item: Item, left: f32) -> bool {
        let Some(parts) = self.parts() else { return false };
        let Some(upgrade) = upgrade else {
            parts.tell(None, item);
            return false;
        };
        let upgrade = upgrades::current().and_then(|all| all.find(upgrade));
        let is_new = parts.tell(upgrade, item);
        if upgrade.is_some() {
            parts.window.place_at_cursor(&Rect::new(0.0, 0.0, 1024.0, 768.0), 0.0, left);
        }
        is_new && upgrade.is_some()
    }
    pub unsafe fn hide(&self) {
        if let Some(parts) = self.parts() {
            parts.window.show(false);
        }
    }
    /// The name of the one that it is about
    pub fn upgrade(&self) -> Option<&CStr> {
        Some(&upgrades::current()?.upgrade(self.parts()?.upgrade.get()?).id)
    }
}

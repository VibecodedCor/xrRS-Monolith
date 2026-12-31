//! What the game tells about an item, which [`super::item_card`] shows, and numbers of its icon in
//! [`super::shelf`].

use crate::math::color::{argb, rgba};
use crate::math::scalar::{i_floor, is_zero, max};
use crate::math::{Rect, Vec2, EPS_S};

/// A cell of the inventory on the pictures with icons
const CELL: f32 = 50.0;
/// Nearly every text and number
const GREY: u32 = rgba(170, 170, 170, 255);

// ---- numbers of weapons, armour, artefacts and food ----

/// The steps that the bars of weapons show
pub fn weapon_stat(value: f32) -> f32 {
    i_floor(value * 53.0) as f32 / 53.0
}

/// What an item has more or less than the one that is worn
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Difference {
    pub value: f32,
    /// The text begins with a plus.
    pub has_plus: u32,
    pub is_there: u32,
}

pub fn difference(now: f32, other: f32) -> Difference {
    let value = now - other;
    Difference { value, has_plus: (value >= 0.0).into(), is_there: (now != other).into() }
}

/// The color of the size of a magazine, compared with that of the other weapon
pub fn magazine_color(size: i32, other: i32) -> u32 {
    match size.cmp(&other) {
        std::cmp::Ordering::Equal => GREY,
        std::cmp::Ordering::Less => rgba(255, 0, 0, 255),
        std::cmp::Ordering::Greater => rgba(0, 255, 0, 255),
    }
}

fn contains(text: &[u8], part: &[u8]) -> bool {
    text.windows(part.len()).any(|w| w == part)
}

/// Worn out ammo has no icon at the weapon.
pub fn is_good_ammo(section: &[u8]) -> bool {
    !contains(section, b"_bad") && !contains(section, b"_verybad")
}

/// Whether the numbers of a weapon are told. Not for knives and binoculars, which are weapons too.
/// `magazine` is none when the section does not say.
pub fn has_weapon_stats(has_dispersion: bool, magazine: Option<u32>, class: &[u8], section: &[u8]) -> bool {
    has_dispersion
        && magazine != Some(0)
        && class != b"WP_KNIFE"
        && ![&b"wpn_addon_silencer"[..], b"wpn_binoc", b"mp_wpn_binoc"].contains(&section)
}

/// A property as a part of the most there can be
pub fn share(value: f32, condition: f32, most: f32) -> f32 {
    value * condition / most
}

/// Properties of about zero have no line.
pub fn has_line(value: f32) -> bool {
    !is_zero(value, EPS_S)
}

/// What the effect of food and medicine counts against
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Against {
    /// The most of this kind of influence, `ALife::EInfluenceType`
    Radiation,
    Fire,
    Acid,
    Psi,
    Electricity,
    Nothing,
    /// Less radiation is good.
    TurnedRound,
}

/// `kind` is a `EBoostParams`.
pub fn booster_against(kind: u32) -> Against {
    match kind {
        2 => Against::TurnedRound,
        5 | 10 => Against::Radiation,
        6 | 11 => Against::Psi,
        7 | 12 => Against::Acid,
        8 => Against::Fire,
        9 => Against::Electricity,
        _ => Against::Nothing,
    }
}

/// How the value of a property is written
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Property {
    pub value: f32,
    /// Between -1 and 1, so decimals are needed
    pub is_small: u32,
    /// Good for the player: decides the icon
    pub is_good: u32,
    pub color: u32,
}

pub fn artefact_property(value: f32, magnitude: f32, is_less_better: bool) -> Property {
    let is_good = (value * magnitude >= 0.0) != is_less_better;
    let color = if is_good { argb(255, 170, 170, 170) } else { argb(255, 210, 50, 50) };
    Property { is_good: is_good.into(), color, ..booster_property(value, magnitude) }
}

pub fn booster_property(value: f32, magnitude: f32) -> Property {
    let value = value * magnitude;
    Property { value, is_small: (value > -1.0 && value < 1.0).into(), is_good: (value >= 0.0).into(), color: GREY }
}

// ---- lines of the card ----

/// A line of the window with an item
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Line {
    pub is_there: u32,
    pub y: f32,
    pub height: f32,
}

impl Line {
    fn below(&self) -> f32 {
        self.y + self.height + 4.0
    }
}

/// The window with an item: the name, then weight and price side by side, then why it can't be traded, then
/// everything else
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Card {
    pub name: Line,
    pub weight: Line,
    pub tip: Line,
    /// Only then weight, price and tip move with what is above them.
    pub moves: u32,
    /// The tip has no text now.
    pub is_tip_silent: u32,
}

/// Where weight and price, the tip and the rest go. A place only counts if the line is there.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct CardPlaces {
    pub weight: f32,
    pub tip: f32,
    /// `has_rest` is 0 if the rest stays where it is.
    pub rest: f32,
    pub has_rest: u32,
}

pub fn card(card: &Card) -> CardPlaces {
    let (mut weight, mut tip) = (card.weight, card.tip);
    let below_name = if card.name.is_there != 0 { card.name.below() } else { 0.0 };
    if card.moves != 0 {
        weight.y = below_name;
    }
    let is_told = tip.is_there != 0 && card.is_tip_silent == 0;
    if is_told && weight.is_there != 0 && card.moves != 0 {
        tip.y = weight.below();
    }
    let rest = if is_told {
        Some(tip.below())
    } else if weight.is_there != 0 {
        Some(weight.below())
    } else {
        None
    };
    CardPlaces { weight: weight.y, tip: tip.y, rest: rest.unwrap_or(0.0), has_rest: rest.is_some().into() }
}

/// The size of the window around its texts
pub fn card_size(width: f32, rest: f32, rest_height: f32) -> Vec2 {
    Vec2::new(max(105.0, width), max(105.0, rest + rest_height + 20.0))
}

/// The size of the item's picture, from its size in cells
pub fn card_picture(cells: Vec2, kx: f32) -> Vec2 {
    Vec2::new(cells.x * 40.0 * kx, cells.y * 40.0)
}

// ---- upgrades ----

/// Why an upgrade can't be had, which is a text
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Reason {
    None,
    Installed,
    Unknown,
    Group,
    Money,
    /// The list of what is missing
    Missing,
    /// The same, and another upgrade comes first
    MissingAndParents,
}

/// Both arguments are `inventory::upgrade::UpgradeStateResult`: what the upgrade says and what the script says.
pub fn upgrade_reason(result: u32, by_script: u32) -> Reason {
    const MONEY: u32 = 5;
    match result {
        2 => Reason::Installed,
        1 => Reason::Unknown,
        4 => Reason::Group,
        _ if by_script == MONEY => Reason::Money,
        0 => Reason::None,
        3 => Reason::MissingAndParents,
        MONEY => Reason::Money,
        _ => Reason::Missing,
    }
}

pub fn reason_color(reason: Reason) -> u32 {
    if reason == Reason::Installed {
        rgba(117, 255, 123, 255)
    } else {
        rgba(255, 90, 90, 255)
    }
}

/// The picture of the item that is upgraded: a corner and a size in pixels. Also returns the size on the screen.
pub fn upgrade_picture(picture: [i32; 4], is_wide: bool) -> (Rect, Vec2) {
    let [x, y, width, height] = picture.map(|v| v as f32);
    let size = Vec2::new(if is_wide { width * 0.8 } else { width }, height);
    (Rect::new(x, y, width + x, height + y), size)
}

// ---- cells ----

/// An icon that lies on that of an item: a scope, a silencer, a layer from the settings
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Addon {
    /// The item's window and its size in cells
    pub window: Vec2,
    pub cells: Vec2,
    /// Corner and size on the picture with icons, in cells
    pub icon: Rect,
    /// On the item's icon
    pub at: Vec2,
    pub scale: f32,
    pub kx: f32,
    /// The item's window is upright.
    pub is_item_turned: u32,
    pub is_turned: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct AddonPlace {
    pub picture: Rect,
    pub at: Vec2,
    pub size: Vec2,
}

pub fn addon(a: &Addon) -> AddonPlace {
    let whole = Vec2::new(CELL * a.cells.x, CELL * a.cells.y);
    let window = if a.is_item_turned != 0 { Vec2::new(a.window.y, a.window.x) } else { a.window };
    let scale = Vec2::new(window.x / whole.x * a.scale, window.y / whole.y * a.scale);
    let corner = Vec2::new(a.icon.x1 * CELL, a.icon.y1 * CELL);
    let on_picture = Vec2::new(a.icon.x2 * CELL, a.icon.y2 * CELL);
    let size = Vec2::new(on_picture.x * scale.x, on_picture.y * scale.y);
    let picture = Rect::from_corners(corner, corner.add(on_picture));
    if a.is_turned != 0 {
        let at = Vec2::new(a.at.y * scale.x * a.kx, a.window.y - a.at.x * scale.x - size.x);
        AddonPlace { picture, at, size: Vec2::new(size.y, size.x) }
    } else {
        AddonPlace { picture, at: Vec2::new(a.at.x * scale.x, a.at.y * scale.y), size }
    }
}

/// What the mouse does to a cell
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Click {
    /// It is no longer the one that was pressed.
    Forget,
    Press,
    Drag,
    Use,
    Menu,
}

/// `action` is what happened: 0: something else, 1: left button down, 2: moved, 3: double click, 4: right
/// button down. `is_held`: the left button is down and was pressed on this cell.
pub fn click(action: u32, is_held: bool) -> Click {
    match action {
        1 => Click::Press,
        2 if is_held => Click::Drag,
        3 => Click::Use,
        4 => Click::Menu,
        _ => Click::Forget,
    }
}

/// How far an item that is dragged has to move to be under the cursor again
pub fn drag(at: Vec2, cursor: Vec2, held_at: Vec2) -> Vec2 {
    let ahead = at.sub(cursor).sub(held_at);
    Vec2::new(ahead.x * -1.0, ahead.y * -1.0)
}

/// Whether two weapons of a kind can share a cell. Addons are flags; a scope is the address of its name, or 0.
pub fn same_addons<S: PartialEq>(addons: [u32; 2], scopes: [S; 2], has_scope: [bool; 2]) -> bool {
    addons[0] == addons[1] && !(has_scope == [true, true] && scopes[0] != scopes[1])
}

/// The icon in a quick slot: strong if the player has the item, weak if not, and none for an empty slot
pub fn quick_slot_color(is_set: bool, is_owned: bool) -> u32 {
    rgba(255, 255, 255, if !is_set { 0 } else if is_owned { 255 } else { 100 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(weapon_stat(50.01), 50.0);
        assert_eq!((difference(3.0, 5.0).has_plus, difference(5.0, 5.0)), (0, Difference { value: 0.0, has_plus: 1, is_there: 0 }));
        assert!(is_good_ammo(b"ammo_9x18_fmj") && !is_good_ammo(b"ammo_9x18_fmj_bad") && !is_good_ammo(b"a_verybad"));
        assert!(has_weapon_stats(true, None, b"WP_AK74", b"wpn_ak74") && !has_weapon_stats(true, Some(0), b"", b"wpn_x"));
        assert!(!has_weapon_stats(true, Some(5), b"WP_KNIFE", b"wpn_x") && !has_weapon_stats(true, Some(5), b"WP_BINOC", b"wpn_binoc"));
        let p = artefact_property(-0.02, 100.0, true);
        assert_eq!((p.is_small, p.is_good, p.color), (0, 1, 0xffaa_aaaa));
        assert_eq!(booster_property(0.5, 1.0).is_small, 1);
        assert_eq!(booster_property(-1.0, 1.0).is_small, 0);
    }

    #[test]
    fn lines() {
        let line = |y, height| Line { is_there: 1, y, height };
        let mut c = Card { name: line(5.0, 11.0), weight: line(0.0, 10.0), tip: line(1.0, 6.0), moves: 1, is_tip_silent: 0 };
        assert_eq!(card(&c), CardPlaces { weight: 20.0, tip: 34.0, rest: 44.0, has_rest: 1 });
        c.is_tip_silent = 1;
        assert_eq!(card(&c).rest, 34.0);
        assert_eq!(card_size(50.0, 100.0, 30.0), Vec2::new(105.0, 150.0));
    }

    #[test]
    fn cells() {
        let mut a = Addon {
            window: Vec2::new(100.0, 50.0), cells: Vec2::new(2.0, 1.0), icon: Rect::new(3.0, 4.0, 1.0, 2.0), at: Vec2::new(10.0, 20.0),
            scale: 1.0, kx: 1.0, is_item_turned: 0, is_turned: 0,
        };
        assert_eq!(addon(&a), AddonPlace { picture: Rect::new(150.0, 200.0, 200.0, 300.0), at: a.at, size: Vec2::new(50.0, 100.0) });
        (a.window, a.is_item_turned, a.is_turned) = (Vec2::new(50.0, 100.0), 1, 1);
        assert_eq!((addon(&a).at, addon(&a).size), (Vec2::new(20.0, 40.0), Vec2::new(100.0, 50.0)));
        assert_eq!((click(2, false), click(2, true)), (Click::Forget, Click::Drag));
        assert!(same_addons([1, 1], [5, 6], [true, false]) && !same_addons([1, 1], [5, 6], [true, true]));
    }

    #[test]
    fn upgrades() {
        assert_eq!([0, 1, 2, 3, 4, 5, 6].map(|r| upgrade_reason(r, 0)), [
            Reason::None, Reason::Unknown, Reason::Installed, Reason::MissingAndParents, Reason::Group, Reason::Money, Reason::Missing
        ]);
        assert_eq!(upgrade_reason(3, 5), Reason::Money);
        assert_eq!(upgrade_picture([10, 20, 100, 50], true), (Rect::new(10.0, 20.0, 110.0, 70.0), Vec2::new(80.0, 50.0)));
    }
}

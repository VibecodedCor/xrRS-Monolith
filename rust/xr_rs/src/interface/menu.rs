//! The player's menu: rules about lists, trade and upgrades that need no window. [`super::player_menu`] has the rest.

use super::player_menu::Place;
use crate::math::scalar::i_ceil;

// ---- lists ----

/// How often an item of this kind is in a list that shows `kinds`, a list with commas. "s_all"
/// shows everything.
pub fn times_shown(kinds: &[u8], kind: Option<&[u8]>) -> u32 {
    if kinds == b"s_all" {
        return 1;
    }
    let Some(kind) = kind else { return 0 };
    let is_space = |c: &u8| *c <= b' ';
    let matches = |field: &[u8]| {
        let field = &field[..field.len().min(255)]; // the engine's buffer
        let start = field.iter().position(|c| !is_space(c)).unwrap_or(field.len());
        let end = field.iter().rposition(|c| !is_space(c)).map_or(start, |last| last + 1);
        &field[start..end] == kind
    };
    kinds.split(|&c| c == b',').take(item_count(kinds)).filter(|field| matches(field)).count() as u32
}

/// `_GetItemCount`: a comma at the end does not count, and an empty item is the last one.
fn item_count(text: &[u8]) -> usize {
    let mut count = 0;
    let mut rest = text;
    while let Some(comma) = rest.iter().position(|&c| c == b',') {
        rest = &rest[comma + 1..];
        count += 1;
        if rest.first() == Some(&b',') {
            break;
        }
    }
    count + !rest.is_empty() as usize
}

/// What the order in the ruck depends on.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Room {
    pub width: i32,
    pub height: i32,
    /// Where the name of the section is kept
    pub section: u64,
    pub id: u32,
    /// The place in the list before
    pub place: u32,
}

/// `InventoryUtilities::GreaterRoomInRuck`: the largest first.
pub fn sort(items: &mut [Room]) {
    items.sort_by_key(|r| std::cmp::Reverse((r.width, r.height, r.section, r.id)));
}

/// Whether a thing can be dropped on a shelf that comes from another one.
pub fn drop_rule(from: Place, to: Place) -> bool {
    use Place::*;
    let allowed: &[Place] = match to {
        Trash => &[Bag, Slot, Belt, Quick],
        Slot => &[Bag, Slot, Offered, Body],
        Bag => &[Slot, Belt, Offered, Body, Bag, Quick],
        Belt => &[Bag, Offered, Body, Belt],
        Offered => &[Slot, Bag, Belt, Offered, Quick],
        PartnerBag | Wanted => &[Wanted, PartnerBag],
        Body => &[Slot, Bag, Belt, Body],
        Quick => &[Bag, Offered],
        None => &[],
    };
    allowed.contains(&from)
}

// ---- trade and repair ----

/// Whether a deal is made
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Deal {
    Made,
    PlayerIsPoor,
    TraderIsPoor,
    Refused,
}

pub fn deal(player: i32, trader: i32, price: i32, player_sells: bool) -> Deal {
    if !player_sells {
        return if player.wrapping_sub(price) < 0 { Deal::PlayerIsPoor } else { Deal::Made };
    }
    match () {
        _ if trader.wrapping_sub(price) < 0 => Deal::TraderIsPoor,
        _ if price < 0 || player.wrapping_add(price) < 0 => Deal::Refused,
        _ => Deal::Made,
    }
}

/// A thing and what the partner says to it
pub struct Offer {
    pub can_be_sold: bool,
    pub is_wanted: bool,
    /// Else it is something with a number of uses, and its condition does not count.
    pub wears_out: bool,
    pub condition: f32,
    /// The partner takes nothing that is worse.
    pub lowest: f32,
}

impl Offer {
    fn is_too_bad(&self) -> bool {
        self.wears_out && self.condition < self.lowest
    }
}

/// `XrRsTradeTip`: what the card about a thing says instead of its price
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tip {
    None,
    /// The partner does not trade such things.
    NotWanted,
    TooBad,
}

/// `CUIActorMenu::InfoCurItem`
pub fn trade_tip(offer: &Offer, is_mine: bool) -> Tip {
    if !offer.can_be_sold || !offer.is_wanted && is_mine {
        Tip::NotWanted
    } else if offer.is_too_bad() {
        Tip::TooBad
    } else {
        Tip::None
    }
}

/// `CUIActorMenu::CanMoveToPartner`, but for its weight
pub fn can_be_sold(offer: &Offer) -> bool {
    offer.can_be_sold && offer.is_wanted && !offer.is_too_bad()
}

/// `CUIActorMenu::UpdateConditionProgressBars`: in steps of a tenth
pub fn condition_bar(condition: f32) -> f32 {
    i_ceil(condition * 10.0) as f32 / 10.0
}

/// `CUIActorMenu::CheckDistance`
pub fn is_too_far(a: [f32; 3], b: [f32; 3]) -> bool {
    let d: [f32; 3] = std::array::from_fn(|i| a[i] - b[i]);
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() > 3.0
}

// ---- upgrades ----

/// `UIUpgrade::ViewState`
pub(super) mod state {
    pub const ENABLED: u32 = 0;
    pub const FOCUSED: u32 = 1;
    pub const TOUCHED: u32 = 2;
    pub const SELECTED: u32 = 3;
    pub const UNKNOWN: u32 = 4;
    pub const DISABLED_PARENT: u32 = 5;
    pub const DISABLED_GROUP: u32 = 6;
    pub const DISABLED_MONEY: u32 = 7;
    pub const DISABLED_QUEST: u32 = 8;
    pub const DISABLED_FOCUSED: u32 = 9;
}

/// `UIUpgrade::ButtonState`
pub(super) mod button {
    pub const FREE: u32 = 0;
    pub const PRESSED: u32 = 1;
    pub const PRESSED_TWICE: u32 = 2;
    pub const FOCUSED: u32 = 3;
}

/// `CUIInventoryUpgradeWnd::SelectCellState`
pub fn upgrade_state(name: &[u8]) -> u32 {
    match name {
        b"enabled" => state::ENABLED,
        b"highlight" => state::FOCUSED,
        b"touched" => state::TOUCHED,
        b"selected" => state::SELECTED,
        b"disabled_parent" => state::DISABLED_PARENT,
        b"disabled_group" => state::DISABLED_GROUP,
        b"disabled_money" => state::DISABLED_MONEY,
        b"disabled_quest" => state::DISABLED_QUEST,
        b"disabled_highlight" => state::DISABLED_FOCUSED,
        _ => state::UNKNOWN,
    }
}

/// How an upgrade is shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct UpgradeLook {
    pub state: u32,
    /// The state does not change with the mouse.
    pub is_locked: bool,
    pub color: u32,
}

/// `UIUpgrade::update_item`, from the answer to whether it can be installed (`UpgradeStateResult`).
pub fn upgrade_look(result: u32) -> Option<UpgradeLook> {
    const BRIGHT: u32 = 0xFFFF_FFFF;
    const DARK: u32 = 0xFF64_6464;
    let (state, is_locked, color) = match result {
        0 => (state::ENABLED, false, BRIGHT),
        1 => (state::UNKNOWN, true, DARK),
        2 => (state::SELECTED, true, BRIGHT),
        3 => (state::DISABLED_PARENT, false, DARK),
        4 => (state::DISABLED_GROUP, true, BRIGHT),
        5 => (state::DISABLED_MONEY, false, DARK),
        6 => (state::DISABLED_QUEST, false, DARK),
        _ => return None,
    };
    Some(UpgradeLook { state, is_locked, color })
}

/// `UIUpgrade::update_upgrade_state`, first part: what the mouse does with the button.
pub fn upgrade_button(button: u32, is_under_cursor: bool) -> u32 {
    match button {
        _ if !is_under_cursor => button::FREE,
        button::PRESSED => button::PRESSED,
        _ => button::FOCUSED,
    }
}

/// `UIUpgrade::update_upgrade_state`, second part: how that looks.
pub fn upgrade_state_under(button: u32, state: u32) -> u32 {
    let is_enabled = state == state::ENABLED || state == state::FOCUSED;
    match button {
        button::FREE if is_enabled => state::ENABLED,
        button::FOCUSED if is_enabled => state::FOCUSED,
        button::FREE | button::FOCUSED => state::DISABLED_FOCUSED,
        button::PRESSED | button::PRESSED_TWICE if is_enabled => state::TOUCHED,
        _ => state,
    }
}

/// `UIUpgrade::OnClick`: is the player asked whether to install it?
pub fn can_install(state: u32) -> bool {
    matches!(state, state::ENABLED | state::FOCUSED | state::TOUCHED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        let shown = |kinds: &str, kind: &str| times_shown(kinds.as_bytes(), Some(kind.as_bytes()));
        assert_eq!(shown("s_all", "w"), 1);
        assert_eq!(times_shown(b"s_all", None), 1);
        assert_eq!(times_shown(b"w", None), 0);
        assert_eq!(shown("w_pistol, w_rifle ,w_pistol", "w_pistol"), 2);
        assert_eq!(shown("a,,b", "b"), 0);
        assert_eq!(shown("a,,b", ""), 1);
        assert_eq!(shown("a,", ""), 0);
        assert_eq!(shown("", ""), 0);
    }

    #[test]
    fn largest_first() {
        let room = |width, height, section, id| Room { width, height, section, id, place: id };
        let mut items = [room(1, 1, 5, 1), room(2, 1, 5, 2), room(1, 2, 5, 3), room(1, 2, 9, 4), room(1, 2, 5, 5)];
        sort(&mut items);
        assert_eq!(items.map(|r| r.place), [2, 4, 5, 3, 1]);
    }

    #[test]
    fn deals() {
        assert_eq!(deal(100, 0, 100, false), Deal::Made);
        assert_eq!(deal(99, 0, 100, false), Deal::PlayerIsPoor);
        assert_eq!(deal(0, 100, 100, true), Deal::Made);
        assert_eq!(deal(0, 99, 100, true), Deal::TraderIsPoor);
        assert_eq!(deal(i32::MAX, 99, 1, true), Deal::Refused);
    }
}

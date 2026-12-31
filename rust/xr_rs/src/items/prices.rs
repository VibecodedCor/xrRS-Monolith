//! What a trader buys, sells and shows, and what it pays and asks for that. `CTradeParameters`, `CTradeActionParameters`,
//! `CTradeFactorParameters`, `CTradeBoolParameters`, `CPurchaseList` and `CTrade::GetItemPrice`. The sums are in
//! [`crate::rules::trade`].
//!
//! Scripts fill the lists from configs of their own. One [`Trader`] more is for all traders: what is not traded there is not
//! traded at all, and its factors count where a trader has none of its own.

use crate::entities::for_game;
use crate::configs::Config;
use crate::mutants::settings::needed;
use crate::object::Object;
use crate::rules::trade::{price, read_factors, read_purchase, Goods};
use crate::whole::{everybody, game};
use crate::weather_config::Section;
use core::ffi::CStr;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::sync::OnceLock;

/// Factors of the price: for friends and for enemies
pub type Factors = [f32; 2];

/// `CTradeActionParameters`
#[derive(Default)]
struct List {
    usual: Factors,
    factors: HashMap<CString, Factors>,
    not_traded: HashSet<CString>,
}

/// The lists of a [`Trader`]
pub const BUYS: usize = 0;
pub const SELLS: usize = 1;
/// Only what is not traded there counts: it is not even shown.
pub const SHOWS: usize = 2;

/// `XrRsTrader`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trader {
    /// It buys nothing in a worse condition.
    pub least_condition: f32,
    /// What the condition is raised to when it buys, and when it sells
    pub buy_exponent: f32,
    pub sell_exponent: f32,
}

/// What Rust holds of `CTradeParameters`
#[repr(C)]
pub struct TraderKept {
    pub trader: Trader,
    lists: [List; 3],
}

impl TraderKept {
    pub fn new(from: &Section) -> TraderKept {
        // The config names them the other way round.
        let list = |friend: &CStr, enemy: &CStr| List { usual: [needed(from, friend), needed(from, enemy)], ..List::default() };
        TraderKept {
            trader: Trader { least_condition: 1.0, buy_exponent: 0.75, sell_exponent: 0.75 },
            lists: [
                list(c"buy_price_factor_hostile", c"buy_price_factor_friendly"),
                list(c"sell_price_factor_hostile", c"sell_price_factor_friendly"),
                List::default(),
            ],
        }
    }

    /// `default_factors`
    pub fn set_usual(&mut self, list: usize, factors: Factors) {
        self.lists[list].usual = factors;
    }

    /// The start of `process`
    pub fn forget(&mut self, list: usize) {
        self.lists[list].factors.clear();
        self.lists[list].not_traded.clear();
    }

    /// A line of a config in `process`: a thing and its factors, or no text if it is not traded
    pub fn add(&mut self, list: usize, name: &CStr, text: &[u8]) {
        let to = &mut self.lists[list];
        if text.is_empty() {
            to.not_traded.insert(name.into());
        } else if list != SHOWS {
            to.factors.insert(name.into(), read_factors(text));
        }
    }

    /// `enabled`. `all`: the lists for all traders
    pub fn trades(&self, all: &TraderKept, list: usize, name: &CStr) -> bool {
        ![self, all].iter().any(|t| t.lists[list].not_traded.contains(name))
    }

    /// `factors`, none if the thing is not traded
    pub fn factors(&self, all: &TraderKept, list: usize, name: &CStr) -> Option<Factors> {
        let own = |t: &TraderKept| t.lists[list].factors.get(name).copied();
        self.trades(all, list, name).then(|| own(self).or_else(|| own(all)).unwrap_or(self.lists[list].usual))
    }

    /// `CTrade::GetItemPrice`, with the player
    pub fn price(&self, all: &TraderKept, name: &CStr, buys: bool, goods: &Goods, attitude: i32, discount: impl FnOnce() -> f32) -> u32 {
        let (exponent, list) = if buys { (self.trader.buy_exponent, BUYS) } else { (self.trader.sell_exponent, SELLS) };
        price(goods, exponent, self.factors(all, list, name), attitude, discount)
    }
}

/// The lists for all traders, `default_trade_parameters`. Scripts of the game change them, and every game starts with new ones.
static ALL: AtomicPtr<TraderKept> = AtomicPtr::new(null_mut());

/// `from`: the section `trade`
pub fn all(from: impl FnOnce() -> TraderKept) -> *mut TraderKept {
    if ALL.load(Ordering::Acquire).is_null() {
        ALL.store(Box::into_raw(Box::new(from())), Ordering::Release);
    }
    ALL.load(Ordering::Acquire)
}

/// Those there are: every trader who comes sees to it. After the end of a game nothing is said for all.
pub unsafe fn all_there<'a>() -> &'a TraderKept {
    static NOTHING: OnceLock<TraderKept> = OnceLock::new();
    ALL.load(Ordering::Acquire).as_ref().unwrap_or_else(|| {
        NOTHING.get_or_init(|| TraderKept { trader: Trader { least_condition: 1.0, buy_exponent: 0.75, sell_exponent: 0.75 }, lists: Default::default() })
    })
}

pub unsafe fn forget_all() {
    let all = ALL.swap(null_mut(), Ordering::AcqRel);
    if !all.is_null() {
        drop(Box::from_raw(all));
    }
}

/// `process` with a section of a script's config. False if there is none
///
/// # Safety
/// Nobody else has the trader or changes the config meanwhile.
pub unsafe fn read_goods(trader: &mut TraderKept, list: usize, config: &Config, name: &CStr) -> bool {
    let Some(section) = config.section(name.to_bytes()) else { return false };
    trader.forget(list);
    for line in section.lines() {
        let name = line.first.c_str().unwrap_or_default();
        if list == SHOWS || game().has_section(name) {
            trader.add(list, name, line.second.text());
        }
    }
    true
}

/// `CPurchaseList::process`: `who` gets some of each thing that the section names, with how many there may be and how likely each is.
///
/// # Safety
/// Nobody changes the config meanwhile.
pub unsafe fn supply(who: Object, config: &Config, name: &CStr) {
    let section = config.section(name.to_bytes()).unwrap_or_else(|| panic!("a trader has no section {}", name.to_string_lossy()));
    for line in section.lines() {
        let Some(thing) = line.first.c_str().filter(|thing| !line.second.text().is_empty() && game().has_section(thing)) else { continue };
        let (count, chance) = read_purchase(line.second.text());
        for _ in 0..count {
            if everybody().random().rand_f() > chance {
                continue;
            }
            if let Some(record) = who.make_supply(thing) {
                for_game::send(record.address());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trader(usual: Factors) -> TraderKept {
        let mut lists = [List::default(), List::default(), List::default()];
        lists[BUYS].usual = usual;
        TraderKept { trader: Trader { least_condition: 1.0, buy_exponent: 0.75, sell_exponent: 0.75 }, lists }
    }

    #[test]
    fn whose_factors_count() {
        let (mut one, mut all) = (trader([1.0, 2.0]), trader([3.0, 4.0]));
        assert_eq!(one.factors(&all, BUYS, c"bread"), Some([1.0, 2.0]));
        all.add(BUYS, c"bread", b"5, 6");
        assert_eq!(one.factors(&all, BUYS, c"bread"), Some([5.0, 6.0]));
        one.add(BUYS, c"bread", b"7");
        assert_eq!(one.factors(&all, BUYS, c"bread"), Some([7.0, 7.0]));
        all.add(BUYS, c"bread", b"");
        assert_eq!(one.factors(&all, BUYS, c"bread"), None);
        assert!(one.trades(&all, SELLS, c"bread"));
        all.forget(BUYS);
        one.forget(BUYS);
        assert_eq!(one.factors(&all, BUYS, c"bread"), Some([1.0, 2.0]));
    }

    #[test]
    fn what_is_not_shown() {
        let (mut one, all) = (trader([1.0; 2]), trader([1.0; 2]));
        one.add(SHOWS, c"bread", b"1");
        one.add(SHOWS, c"vodka", b"");
        assert_eq!([c"bread", c"vodka"].map(|name| one.trades(&all, SHOWS, name)), [true, false]);
    }
}

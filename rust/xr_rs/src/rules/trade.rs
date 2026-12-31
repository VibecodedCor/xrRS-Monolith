//! What things cost and what a trader wants, from `trade2.cpp`, `trade_parameters`
//! and `purchase_list.cpp`.

use crate::math::crt::powf;
use crate::math::scalar::{clamp, i_floor, max, min};
use crate::num::{atof, atoi};

/// `NO_GOODWILL`
const NO_GOODWILL: i32 = -i32::MAX;

/// The factor for how well the two like each other. `liking` is 0 for enemies and 1 for friends.
fn action_factor(friend: f32, enemy: f32, liking: f32) -> f32 {
    let factor = if friend <= enemy { friend + (enemy - friend) * (1.0 - liking) } else { enemy + (friend - enemy) * liking };
    clamp(factor, min(enemy, friend), max(enemy, friend))
}

/// What a thing is worth without a trader. `XrRsMenuGoods`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Goods {
    pub cost: u32,
    pub condition: f32,
    /// How often it can be used, 0 if that does not count, and how often that still is
    pub most_uses: u32,
    pub uses: u32,
}

/// What one asks of another, the player, for a thing. `attitude`: of the trader. `discount`: a factor that a script gives. `exponent`: what the condition is raised to. `factors`: those for friends and enemies, none if the
/// thing is not traded.
pub fn price(goods: &Goods, exponent: f32, factors: Option<[f32; 2]>, attitude: i32, discount: impl FnOnce() -> f32) -> u32 {
    let base = goods.cost as f32;

    let exponent = if exponent > 0.0 { exponent } else { 0.75 };
    let condition = powf(goods.condition * 0.9 + 0.1, exponent);

    let liking = if attitude == NO_GOODWILL { 0.0 } else { (attitude as f32 + 1000.0) / 2000.0 };
    let liking = clamp(liking, 0.0, 1.0);

    let Some([friend, enemy]) = factors else { return 0 };
    let action = action_factor(friend, enemy, liking);
    if action == 0.0 {
        return 0;
    }

    let price = i_floor(base * condition * action) as u32;
    let price = i_floor(price as f32 * discount()) as u32;

    let price = match goods.most_uses {
        0 => price,
        most => price.wrapping_mul(goods.uses) / most,
    };
    price.clamp(1, 1_000_000)
}

/// The fields of a line in a trader's config: the first, and the second if anything follows the
/// first comma.
fn fields(text: &[u8]) -> (&[u8], Option<&[u8]>) {
    let end_of = |text: &[u8]| text.iter().position(|&c| c == b',').unwrap_or(text.len());
    let end = end_of(text);
    let rest = text.get(end + 1..).unwrap_or(&[]);
    (trim(&text[..end]), (!rest.is_empty()).then(|| trim(&rest[..end_of(rest)])))
}

/// `_Trim`
fn trim(text: &[u8]) -> &[u8] {
    let Some(start) = text.iter().position(|&c| c > b' ') else { return &[] };
    let end = text.iter().rposition(|&c| c > b' ').map_or(start, |last| last + 1);
    &text[start..end]
}

/// `CTradeParameters::process`: the factors for friends and enemies. A single number is both.
pub fn read_factors(text: &[u8]) -> [f32; 2] {
    let (friend, enemy) = fields(text);
    [friend, enemy.unwrap_or(friend)].map(|field| atof(field) as f32)
}

/// `CPurchaseList::process`: how many the trader may get, and how likely it gets each.
pub fn read_purchase(text: &[u8]) -> (u32, f32) {
    let (count, probability) = fields(text);
    (atoi(count) as u32, probability.map_or(1.0, |field| atof(field) as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Item {
        condition: f32,
        attitude: i32,
        factors: (f32, f32),
        uses: (u32, u32),
    }

    fn price_of(item: Item) -> u32 {
        let goods = Goods { cost: 1000, condition: item.condition, most_uses: item.uses.0, uses: item.uses.1 };
        price(&goods, 1.0, Some([item.factors.0, item.factors.1]), item.attitude, || 1.0)
    }

    #[test]
    fn prices() {
        let item = |condition, attitude, uses| Item { condition, attitude, factors: (0.5, 1.5), uses };
        assert_eq!(price_of(item(1.0, 1000, (0, 0))), 500);
        assert_eq!(price_of(item(1.0, -1000, (0, 0))), 1500);
        assert_eq!(price_of(item(1.0, 0, (0, 0))), 1000);
        assert_eq!(price_of(item(1.0, NO_GOODWILL, (0, 0))), 1500);
        assert_eq!(price_of(item(1.0, 0, (4, 1))), 250);
        assert_eq!(price_of(item(1.0, 0, (4, 0))), 1);
        assert_eq!(price_of(Item { factors: (0.0, 0.0), ..item(1.0, 0, (0, 0)) }), 0);
    }

    #[test]
    fn lines() {
        assert_eq!(read_factors(b" 0.5 , 1.25"), [0.5, 1.25]);
        assert_eq!(read_factors(b"0.75"), [0.75, 0.75]);
        assert_eq!(read_factors(b"0.75,"), [0.75, 0.75]);
        assert_eq!(read_factors(b"2,,3"), [2.0, 0.0]);
        assert_eq!(read_purchase(b"3, 0.5"), (3, 0.5));
        assert_eq!(read_purchase(b"3"), (3, 1.0));
    }
}

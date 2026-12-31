//! Numbers of an inventory: money, the most that somebody carries, and which grenade comes next, from
//! `inventory_quickswitch.cpp` and `InventoryOwner.cpp`. The inventory itself is in [`crate::items::bag`].

/// `CInventoryOwner::set_money`: who has endless money does not get poorer.
pub fn money(has: u32, amount: u32, endless: bool) -> u32 {
    if endless {
        has.max(amount)
    } else {
        amount
    }
}

/// `CInventoryOwner::MaxCarryWeight`
pub fn max_weight(own: f32, outfit: Option<f32>) -> f32 {
    outfit.map_or(own, |outfit| own + outfit)
}

/// `CInventory::GetNextActiveGrenade`: the first grenade of the type after this one. Types are
/// numbers for their names, and after the last one comes the first.
pub fn next_grenade(current: u64, grenades: &[u64]) -> Option<usize> {
    let others = || grenades.iter().copied().filter(|&grenade| grenade != current);
    let next = others().filter(|&grenade| grenade > current).min().or_else(|| others().min())?;
    grenades.iter().position(|&grenade| grenade == next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_grenades() {
        assert_eq!(next_grenade(5, &[5, 9, 7, 7, 1]), Some(2));
        assert_eq!(next_grenade(9, &[5, 9, 7]), Some(0));
        assert_eq!(next_grenade(9, &[9, 9]), None);
    }

    #[test]
    fn numbers() {
        assert_eq!((money(100, 50, true), money(100, 50, false)), (100, 50));
        assert_eq!((max_weight(50.0, Some(10.0)), max_weight(50.0, None)), (60.0, 50.0));
    }
}

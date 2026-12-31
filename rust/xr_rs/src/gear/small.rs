//! Small rules of single kinds of things: bottles, explosive items, how weapons are lifted to the eye,
//! and the animations of the machine gun somebody stands at.

/// `CBottleItem::Hit`
pub fn bottle_breaks(damage: f32) -> bool {
    damage > 5.0
}

/// `CExplosiveItem::Hit`: nothing harms it while its fuse burns.
pub fn explosive_hit(power: f32, burns: bool) -> f32 {
    if burns { 0.0 } else { power }
}

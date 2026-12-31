//! Small decisions around what a weapon with a magazine shows, and its texts in the config. Port of rules of
//! `src/xrGame/Weapon.cpp`, `WeaponMagazined.cpp` and `WeaponMagazinedWGrenade.cpp`.
//! Which motion and sound fits is in [`crate::items::motions`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::math::crt::pow;
use crate::math::{Matrix, Vec3};
use crate::num::{atof, atoi};
use crate::shooting::item_count;

// ---- Numbers ----

/// The last bone of a belt that is hidden, -1 for all
pub fn belt(rounds: i32, bones: i32, hides_all: bool) -> i32 {
    match () {
        _ if hides_all && rounds == 0 => -1,
        _ if rounds >= bones => bones,
        _ => bones.wrapping_sub(rounds).wrapping_sub(1),
    }
}

/// Which place of the hands on the screen
pub fn offsets(custom: bool, lowered: bool, aims: bool, launcher: bool, zoom: u32) -> u32 {
    match () {
        _ if custom => 8,
        _ if lowered => 4,
        _ if !aims => 0,
        _ if launcher => 2,
        _ if zoom == 1 => 3,
        _ => 1,
    }
}

/// The kind of zoom after a change to the launcher or back
pub fn sights_after(launcher: bool, separate_key: bool, remembers: bool, before: u32) -> u32 {
    match launcher {
        true => 2,
        false if separate_key && remembers => before,
        false => 0,
    }
}

/// Is a cartridge on the belt seen? `hidden` is the last that is not, from [`xr_rs_gunplay_belt`]; `all` shows them all.
pub fn belt_shows(bone: i32, hidden: i32, bones: i32, all: bool) -> bool {
    all || hidden == bones || (hidden >= 0 && bone > hidden)
}

// ---- Where a weapon is ----

/// A weapon in the hands of someone else: it points from the right hand to the left. `right` and `left` are the bones of
/// `owner`, who is somewhere in the world.
pub fn held(left: &Matrix, right: &Matrix, owner: &Matrix, to: &mut Matrix) {
    let ahead = left.c.sub(right.c);
    // both hands at one place
    if ahead.magnitude().abs() < 1e-7 {
        *to = *owner;
        to.c = right.c;
        return;
    }
    let ahead = ahead.normalize();
    let side = right.j.cross(ahead);
    let up = ahead.cross(side).normalize();
    *to = owner.mul_43(&Matrix::from_axes(side, up, ahead, right.c));
}

/// What a weapon in the world shoots from. The points are its own first, then in the world: `vLastFP`, `vLastFP2`,
/// `vLastSP`, `vLastFPSilencer`.
pub fn points(place: &Matrix, points: &mut [Vec3; 4], ahead: &mut Vec3) {
    for point in points {
        *point = place.transform_tiny(*point);
    }
    *ahead = place.transform_dir(Vec3::new(0.0, 0.0, 1.0));
}

/// How wide the hands are seen. `aimed` is how far the weapon is raised, `factor` what aiming does to `width`. Raising it is
/// fast first, lowering it slow first.
pub fn view(width: f32, aims: bool, aimed: f32, factor: f32) -> f32 {
    let x = if aims { (1.0 - pow((1.0 - aimed) as f64, 4.0)) as f32 } else { aimed * aimed * aimed * aimed };
    (width * factor) * x + width * (1.0 - x)
}

/// How close to a wall the weapon is drawn back: `far` from the hip, at most `near` when it is raised
pub fn wall(far: f32, near: f32, aimed: f32) -> f32 {
    let raised = if far > near { near } else { far };
    far * (1.0 - aimed) + raised * aimed
}

// ---- Texts of the config ----

/// Item `i` as the engine cuts it into its buffer of 16
fn item(text: &[u8], i: usize) -> &[u8] {
    let word: &[u8] = text.split(|&c| c == b',').nth(i).unwrap_or(b"");
    let word = &word[..word.len().min(15)];
    let start = word.iter().position(|&c| c > b' ').unwrap_or(word.len());
    &word[start..]
}

pub(crate) fn fire_modes(text: &[u8], most: usize) -> Vec<i8> {
    (0..item_count(text).min(most)).map(|i| atoi(item(text, i)) as i8).collect()
}

/// Only three numbers are a point. Of others it says how many there are.
pub(crate) fn point(text: &[u8]) -> Result<Vec3, usize> {
    let number = |i| atof(item(text, i)) as f32;
    match item_count(text) {
        3 => Ok(Vec3 { x: number(0), y: number(1), z: number(2) }),
        count => Err(count),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts() {
        assert_eq!(fire_modes(b"1, 3,-1", 8), [1, 3, -1]);
        assert_eq!(point(b"1,2").err(), Some(2));
        assert!(point(b" 0.5, 1,-2").is_ok_and(|p| (p.x, p.y, p.z) == (0.5, 1.0, -2.0)));
    }

    #[test]
    fn numbers() {
        assert_eq!(belt(0, 5, true), -1);
        assert_eq!(belt(2, 5, true), 2);
    }
}

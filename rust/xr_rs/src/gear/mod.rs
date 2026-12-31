//! What people throw and carry about, from `src/xrGame`: grenades and bolts ([`throws`]),
//! the PDA, detectors and flashlights in the hand and how the hands sway ([`hands`]), lights,
//! zoom and the frames in binoculars ([`optics`]), what is worn, eaten and carried ([`items`]), how it is
//! upgraded ([`upgrades`]), rockets in flight ([`rockets`]), and what hangs on
//! something else ([`attachments`]) and who wears it ([`wearer`]). Also shapes that things have or leave in the level ([`shapes`]), small rules of
//! single kinds of things ([`small`]), the 3D icons of items ([`icons`]) and the controls that show them ([`icon_windows`]), and what is seen of bullets and explosions
//! ([`blasts`]).
//!
//! As in [`crate::anomalies`], the objects, their physics, animations, sounds and scripts stay in
//! C++. The code here gets numbers and says what is to happen; it never asks the game anything.

pub mod attachment;
pub mod attachments;
pub mod blasts;
pub mod ffi;
pub mod hands;
pub mod icon_windows;
pub mod icons;
pub mod items;
pub mod optics;
pub mod rockets;
pub mod shapes;
pub mod small;
pub mod throws;
pub mod upgrades;
pub mod wearer;

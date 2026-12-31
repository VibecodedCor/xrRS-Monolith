//! What flies and drives, from `src/xrGame`: the drone that is made from a car ([`drones`]), and a seat that scripts make ([`seat`]). The
//! car itself is in [`crate::cars`], the helicopter in [`crate::helicopter`]. Also what turns on a joint,
//! search lights and mounted guns ([`mounts`]), the gun on a car ([`car_gun`]), and how people look around there ([`ride`]). What they
//! all ask the game is in [`world`].

pub mod car_gun;
pub mod drones;
pub mod joints;
pub mod mounts;
pub mod ride;
pub mod seat;
pub mod seats;
pub mod trigger;
pub mod world;

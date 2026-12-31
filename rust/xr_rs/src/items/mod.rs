//! What Rust holds of weapons and items, from `src/xrGame`: the ammunition of a weapon ([`magazine`]), its states
//! ([`states`]), its numbers ([`numbers`]) what is on it ([`addons`]) and how it aims with that ([`aiming`]), what the configs say of an item in the hands ([`held`]) and the state of
//! that item ([`in_hands`]), the two hands of the player ([`both_hands`]) and what they do ([`on_screen`]), what somebody carries and where ([`bag`]), what every such thing has
//! ([`carried`]), what outfits do for each bone ([`bones`]), what traders buy and sell ([`prices`]), devices ([`device`], [`devices`]), the PDA ([`pda`]), detectors ([`gadget`], [`finder`]), torches ([`torch`], [`lamps`]), what is
//! thrown ([`thrown`]), what the game does for anything in the hands ([`hand_calls`]), the knife ([`knife`]), the machine gun on a stand ([`stand`]), what explodes ([`explosive`]) and what that does ([`explosion`]), rockets ([`rocket`]) and the launchers that hold them ([`launcher`]) and all upgrades ([`upgrades`], [`upgrade_tree`]). The rules on nothing but numbers are in [`crate::weapon`] and [`crate::gear`].

pub mod addons;
pub mod aiming;
pub mod bag;
pub mod bag_ffi;
pub mod boxes;
pub mod bones;
pub mod both_hands;
pub mod carried;
pub mod carried_ffi;
pub mod canister;
pub mod chest;
pub mod device;
pub mod devices;
pub mod explosion;
pub mod explosive;
pub mod finder;
pub mod gadget;
pub mod flare;
pub mod flash;
pub mod gun;
pub(crate) mod holder;
pub mod hand_calls;
pub mod hand_item;
pub mod hand_models;
pub mod hands_draw;
pub mod hands_game;
pub mod hands_play;
pub mod held;
pub mod held_item;
pub mod holdable;
pub mod hud_item;
pub mod in_hands;
pub use gun::asked as guns;
pub mod item;
mod asked;
pub mod knife;
pub mod lamps;
pub mod launcher;
pub mod magazine;
pub mod missile;
pub mod motions;
pub mod numbers;
pub mod owner;
pub mod on_screen;
pub mod pda;
pub mod prices;
pub mod prices_ffi;
pub mod rocket;
pub mod small;
pub mod states;
pub mod thrown;
pub mod torch;
pub mod stand;
pub mod upgrade_tree;
pub mod upgrades;
pub mod wearing;

//! Stalkers, the human NPCs, as far as Rust owns them.
//!
//! - [`states`]: `CWorldState`, what is true of the world, and `CPropertyStorage`, what a planner remembers.
//! - [`plans`]: `CActionPlanner`, which finds out what to do and has it done, with its actions and evaluators. Stalkers,
//!   what is in their hands, squads, smart covers, the map of the PDA and scripts all have such planners.
//! - [`thinking`]: planners, actions and evaluators as objects, those of scripts and those that a stalker thinks with.
//! - [`hands`]: `CObjectHandler`, what he does with the weapons and grenades that he has.
//! - [`aimers`]: how his bones have to turn at once to aim at something.
//! - [`looks`]: `CSightManager`, where he looks and how body, head and bones turn there.
//! - [`moves`]: `stalker_movement_params` and `stalker_movement_manager_base`, where he shall be and how he goes there.
//! - [`smart_covers`]: what smart covers are made of, and which loopholes one has.
//! - [`cover_tables`]: how they are read from the tables of scripts.
//! - [`level_covers`]: `CCoverManager`, all covers of the level that is played.
//! - [`routes`]: how he gets into such a cover, from one loophole to the next and out.
//! - [`in_covers`]: which loophole he takes, and what he sees and looks at from there.
//! - [`cover_plans`]: what he does there: hide, look out, fire, reload.
//! - [`cover_search`]: how he, or a monster, finds the best cover.
//! - [`squads`]: `CAgentManager`, what the stalkers of a squad do together.
//! - [`animations`]: `CStalkerAnimationManager`, which animations he plays, and which of them his model has.
//! - [`fighter`]: the data of `CAI_Stalker`: with what he fights, whom he hits, his cover, and what scripts set.
//! - [`fighting`]: how he fights: with what and at whom he shoots and throws, what a hit does, and where he takes cover.
//! - [`dealings`]: which things he takes, keeps and sells, what he touches, and what scripts order him to do with one.
//! - [`shots`]: whether it makes sense that he fires, and from where.
//! - [`hits`]: what happens when he is hit.
//! - [`walking`]: how he gets there: around things, through doors, and in and out of smart covers.
//! - [`parts`]: what he consists of, and what is asked of the game for him.
//! - [`himself`]: all of the above for the rules, which ask Rust about him before they ask the game.
//! - [`ffi`]: the C interface of the plans, declared for C++ in `src/xrGame/xr_rs_plans.h`.
//!
//! An action or evaluator is often one of a script. Those may do anything while they are asked:
//! change the planner that asks, or have another one make a plan. So nothing here is borrowed while they run.

pub mod aimers;
pub mod animations;
pub mod cover_plans;
pub mod cover_search;
pub mod cover_tables;
pub mod dealings;
pub mod deeds;
pub mod detours;
pub mod face;
pub mod ffi;
pub mod fighter;
pub mod fighting;
pub mod handling;
pub mod hands;
pub mod himself;
pub mod hits;
pub mod in_covers;
pub mod level_covers;
pub mod life;
pub mod looking;
pub mod looks;
pub mod moves;
pub mod parts;
pub mod plans;
#[cfg(not(windows))]
mod rig_covers;
pub mod routes;
pub mod shots;
pub mod smart_covers;
pub mod squads;
pub mod states;
pub mod thinking;
pub mod walking;
pub mod world;

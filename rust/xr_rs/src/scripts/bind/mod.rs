//! What lets scripts use classes and functions of the engine, after luabind by Daniel Wallin and Arvid Norberg
//! (its notice is in `THIRD-PARTY/LUABIND-LICENSE.txt`): classes and their objects as scripts see them, choosing
//! among functions of the same name, and classes that scripts make themselves and derive from the engine's.
//!
//! Each function is a [`call::Overload`]: whether the arguments on the stack fit, and the call itself ([`offer`]). What is still C++ gets
//! its arguments through `src/xrGame/xr_rs_script_deeds.h`, and a script cannot tell which is which.
//!
//! Lua reports an error by jumping, so nothing here owns memory while it calls into Lua, except what Lua frees itself.

pub mod about;
pub mod call;
pub mod class;
pub mod ffi;
pub mod object;
pub mod offer;
pub mod own;
pub mod registry;
pub mod weak;
pub mod whole;

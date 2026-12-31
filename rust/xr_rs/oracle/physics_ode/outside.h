// What a rig can hand to ODE in Rust, which else prints its messages and shuffles with random numbers of its own. Keep in
// step with rust/xr_rs/src/physics/ode/outside.rs.
#pragma once

enum XrRsOdeMessage { xr_rs_ode_gave_up, xr_rs_ode_bad_friction, xr_rs_ode_grouped_joint };
struct XrRsOdeOutside // any of them may be 0
{
	void (*say)(XrRsOdeMessage what, float value);
	void (*shuffle)(int* order, int count); // so that both sides shuffle alike
};
extern "C" void xr_rs_ode_set_outside(const XrRsOdeOutside* table); // which must stay

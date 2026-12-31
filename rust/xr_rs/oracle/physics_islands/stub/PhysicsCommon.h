// Test-rig stand-in: what PHIsland needs, with lower limits, so that small islands reach them.
#pragma once
#include "flags.h" // made by build.sh
#ifndef VERIFY2
#define VERIFY2(...) do {} while (0)
#endif
extern float fixed_step;
extern const u16 max_joint_allowed_for_exeact_integration;
extern const u16 max_joint_allowed_for_forced_exact_integration;

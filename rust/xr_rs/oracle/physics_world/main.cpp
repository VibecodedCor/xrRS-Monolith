// Does the same things to a world of objects with the C++ of PHWorld, PHObject, PHIsland and Physics, on ODE as it was, and
// with what the game has now, and compares everything after each of them: ../physics_ode/rig.h
#include "rig.h"
#include "outside.h"
#include "side.h"

const char* const type_name[TYPES] = {"those told of steps", "awake or asleep", "frozen", "what an object is", "step of one object", "groups", "the world", "frame", "shapes of a part"};

#include "../common/two_worlds.h"
#include "rig_main.h"

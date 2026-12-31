// Does the same things to objects made from the bones of a model with the C++ of CPHShell, CPHElement and what they rest on, on the world and
// ODE as they were, and with what the game has now, and compares everything after each of them: ../physics_ode/rig.h
#include "rig.h"
#include "outside.h"
#include "side.h"

// Numbers that nobody sets are 0 with the C++ as it was, and rubbish now, so that nothing goes on using them.
static bool g_is_now;
void* operator new(size_t size) { return g_is_now ? memset(malloc(size), 0xCD, size) : calloc(1, size); }
void operator delete(void* p) noexcept { free(p); }
void operator delete(void* p, size_t) noexcept { free(p); }

const char* const type_name[TYPES] = {"making an object", "pushes and hits", "speeds and limits", "placing", "waking, freezing", "mass and shapes", "joints", "animation",
	"saved states", "questions", "step", "frame"};

#define NOW(...) (g_is_now = true, __VA_ARGS__, g_is_now = false)
#include "../common/two_worlds.h"
#include "rig_main.h"

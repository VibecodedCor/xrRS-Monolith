// For classes of things in the hands with a PlayAnimIdle that writes down that they rest: what Rust and the C++ on top of it use
// instead. Which motion that is has a rig of its own, motions.
#pragma once
#ifdef XR_USE_RUST
#include "xr_rs_hand_calls.h"
#define RIG_RESTS \
	bool Play(HandAct act) { if (act != HandAct::Idle) rig_fail("it only rests"); PlayAnimIdle(); return true; }
#define RIG_IN_HANDS RIG_RESTS \
	virtual void Holding(XrRsHolding&) {} \
	struct Barrel { Fvector get_LastFP() { return Fvector(); } Fvector get_LastFP2() { return Fvector(); } }; \
	Barrel* cast_weapon() { return nullptr; }
#else
#define RIG_RESTS
#define RIG_IN_HANDS
#endif
// Rust plays this motion if the item says nothing else.
#define RIG_IDLE(motion) if (!strcmp(motion, "anm_idle")) return PlayAnimIdle();

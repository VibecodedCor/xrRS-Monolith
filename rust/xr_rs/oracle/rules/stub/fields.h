// The fields of made-up objects where Rust finds those of an engine's object (rust/xr_rs/src/object.rs): each run in one piece and in the
// order that it has there. `offer` says where the runs start.
#pragma once
template <u32 bit> struct RigBit // one of State::bits; the lowest 16 are the number
{
	u32 all;
	operator bool() const { return all >> bit & 1; }
	bool operator=(bool on) { all = on ? all | 1u << bit : all & ~(1u << bit); return on; }
};
enum { RIG_ENABLED = 24, RIG_VISIBLE, RIG_GOES, RIG_LOCAL };
struct RigSolidFields // XrRsSolid
{
	const void* game = nullptr;
	void* shell = nullptr;
	u64 rest[2]{};
};
#define RIG_FORM(Visual, visual) /* after the Fmatrix, both at a multiple of 8 */ Visual* visual = nullptr; u64 other_form[3]{}
#define RIG_STATE(...) /* id, and RigBits by name */ \
	alignas(8) union { u32 bits = 1u << RIG_ENABLED | 1u << RIG_VISIBLE | 1u << RIG_LOCAL; u16 id; __VA_ARGS__ }; \
	char names[52]{}; \
	void* holder_of_this = nullptr

#ifdef XR_USE_RUST
struct RigPlaces { u32 kind, form, shape, state, life, thing, solid, holder; };
extern "C" void xr_rs_object_offer(const RigPlaces* places, void* (*const* kinds)(CObject*));
// is_holder: whether it is a CPhysicsShellHolder. `thing`, `shape`: a pointer that is null in every object, or the ones of it
template <class O> void offer_objects(const O& one, const void* form, const void* state, const void* none, const RigSolidFields& solid, const void* holder, void* (*is_holder)(CObject*))
{
	static void* (*kinds[55])(CObject*);
	for (auto& kind : kinds) kind = [](CObject*) -> void* { return nullptr; };
	kinds[7] = is_holder;
	const auto at = [&](const void* field) { return u32((const char*)field - (const char*)static_cast<const CObject*>(&one)); };
	const RigPlaces places = {0, at(form), at(none), at(state), 0, at(none), at(&solid), at(holder)};
	xr_rs_object_offer(&places, kinds);
}
#endif

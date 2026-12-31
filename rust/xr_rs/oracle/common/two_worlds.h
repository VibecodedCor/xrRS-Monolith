// What the rigs with whole worlds do (physics_world, physics_objects): the same acts in the world of each side, and everything compared after
// each of them.
#pragma once
extern "C" void dMessage(int, const char*, ...) {}
extern "C" void dDebug(int, const char*, ...) { abort(); }

#ifndef NOW
#define NOW(...) __VA_ARGS__
#endif

static void say(XrRsOdeMessage, float) {} // the old one has told the same through dMessage
static const XrRsOdeOutside outside = {say, same_shuffle};
static const bool outside_is_set = (xr_rs_ode_set_outside(&outside), true);

enum { room = 60000 };
static float g_then[room], g_now[room], g_before[room];

static bool check(int type, const Numbers& a, const Numbers& b)
{
	const u64 found = g_differ;
	const int count = std::max(1, std::min(a.count, b.count)); // the answers of rig.h: against the last time
	compare(type, type_name[type], g_before, count, [&](Out r) { memcpy(r, g_then, count * 4); }, [&](Out r) { memcpy(r, g_now, count * 4); });
	if (a.count != b.count) printf("  DIFFERS: %d numbers, now %d\n", a.count, b.count), ++g_differ;
	memcpy(g_before, g_then, sizeof g_before);
	return g_differ == found;
}

void one_run()
{
	const u32 seed = rnd();
	then_world_begin(seed, g_style);
	NOW(world_begin(seed, g_style));
	memset(g_before, 0, sizeof g_before);
	const int acts = 5 + below(60);
	Numbers a = {g_then, 0, room}, b = {g_now, 0, room};
	for (int i = 0; i < acts; ++i)
	{
		a.count = b.count = 0;
		const int type = then_world_act(&a);
		int now;
		NOW(now = world_act(&b));
		if (now != type) puts("  DIFFERS: they do different things"), exit(1);
		if (!check(type, a, b)) printf("  act %d of %d\n", i, acts), exit(1); // all that follows differs too
	}
	a.count = b.count = 0;
	then_world_over(&a);
	NOW(world_over(&b));
	if (!check(0, a, b)) exit(1);
}

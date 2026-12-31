// One side of the comparison: whole objects, of the time and with the world of its time. Built twice, see build.sh.
#include "side_start.h"
#include "objects.h"

extern "C" void world_begin(unsigned seed, int style)
{
	begin_side(seed, style);
	Random.seed(int(seed));
	SAllDDOParams& all = worldDisablingParams.objects_params;
	const auto any_limits = [](SOneDDOParams& p) { p.velocity = unit() * 0.1f, p.acceleration = unit() * 0.1f; };
	any_limits(all.translational), any_limits(all.rotational);
	g_rest = all;
	all.L2frames = u16(1 + below(12)), g_rest.L2frames = u16(1 + below(12));
	ph_console::phBreakCommonFactor = below(2) ? 0.01f : 0.01f * powf(10.f, unit() * 2);
	ph_console::phRigidBreakWeaponFactor = below(2) ? 1.f : unit() * 4;
	any_limits(g_rest.translational), any_limits(g_rest.rotational);
	create_physics_world(false, &g_level, 0, &g_device);
	TELL_EVERYBODY(&g_everybody);
	g_shaken = new Shaken;
	for (int i = 1 + below(3); i--;) (new Body)->make();
#ifdef WHO
	puts("== run");
	for (Body* b : g_bodies)
	{
		printf("body, model of %d bones, active %d:", b->model.LL_BoneCount(), b->shell->isActive());
		for (CPHElement* e : b->shell->Elements()) printf(" part(%d shapes%s%s)", e->numberOfGeoms(), e->isBreakable() ? ", breaks" : "", e->isFixed() ? ", fixed" : "");
		for (u16 i = 0; i < b->shell->get_JointsNumber(); ++i) printf(" joint%d%s", b->shell->get_JointByStoreOrder(i)->eType, b->shell->get_JointByStoreOrder(i)->isBreakable() ? "b" : "");
		puts("");
	}
#endif
	g_out = 0;
}

extern "C" int world_act(Numbers* out)
{
	g_out = out;
	int type = FRAME;
	const int what = below(6);
#ifdef WHO
	printf("%s\n", what < 3 ? "act" : what == 3 ? "steps" : "frame");
#endif
	Body& b = *g_bodies[below(u32(g_bodies.size()))];
	if (what < 3) { if (b.shell) type = b.act(); }
	else if (what == 3)
	{
		for (int i = below(8) ? 1 + below(3) : 100; i--;) ph_world->Step();
		bool can_freeze = !below(4);
		for (Body* b : g_bodies) if (b->shell && static_cast<CPHShell*>(b->shell)->IsFreezed()) can_freeze = false;
		if (can_freeze) ph_world->Freeze(), g_shaken->look(), ph_world->UnFreeze();
		type = STEPPED;
	}
	else
	{
		g_device.fTimeDelta = unit() * 0.06f, ph_world->OnFrame();
		for (size_t i = 0, count = g_bodies.size(); i < count; ++i)
		{
			Body& each = *g_bodies[i];
			if (!each.shell || !each.shell->isActive()) continue;
			each.shell->Update();
			each.shell->InterpolateGlobalTransform(&each.place);
			if (below(3)) each.model.CalculateBones(TRUE);
		}
	}
	for (size_t i = 0, count = g_bodies.size(); i < count; ++i) g_bodies[i]->split();
	write();
	return g_out = 0, type;
}

extern "C" void world_over(Numbers* out)
{
	g_out = out;
	for (Body* b : g_bodies) if (b->shell && static_cast<CPHShell*>(b->shell)->IsFreezed()) b->shell->UnFreeze();
	for (Body* b : g_bodies) b->end();
	for (Body* b : g_bodies) delete b;
	g_bodies.clear();
	delete g_shaken;
	destroy_physics_world();
	xr_rs_cdb_model_free(g_level.model.rust);
	put(float(g_objects.all.size()));
	g_out = 0;
}

// The world tells Rust how to ask the holders of shapes. Here it is only asked where they are and told what they do.
#ifdef THEN
void tell_rust_about_holders() {}
#else
#include "xr_rs_ph_holders.h"
void tell_rust_about_holders()
{
	static XrRsPhHolders holders = {};
	holders.pose = [](IPhysicsShellHolder* o) { return (const Fmatrix*)&o->ObjectXFORM(); };
	holders.moves = [](IPhysicsShellHolder* o, bool is)
	{
		if (is) return o->ObjectProcessingActivate();
		o->ObjectProcessingDeactivate(), o->ObjectSpatialMove();
	};
	holders.falls_asleep = [](IPhysicsShellHolder* o) { o->on_physics_disable(); };
	holders.touched = [](IPhysicsShellHolder* o) { o->enable_notificate(); };
	xr_rs_ph_know_holders(&holders);
}
#endif

// Does the same things to islands with the C++ of PHIsland and with what the game has now, and compares everything
// after each of them: ../physics_ode/rig.h
#include "rig.h"
#include "outside.h"
#include "../../../physics_ode/stub/ode.h"
#include "../3rd party/ode/include/ode/collision.h"
#include "../3rd party/ode/include/ode/collision_space.h"
#include "../3rd party/ode/ode/src/objects.h"
#include "../3rd party/ode/ode/src/joint.h"
#include "../3rd party/ode/ode/src/collision_kernel.h"
#include "PhysicsCommon.h"
#define class struct // for the numbers of an island
#include "PHIsland.h"
#undef class

float fixed_step = 0.01f;
extern const u16 max_joint_allowed_for_exeact_integration = 30;
extern const u16 max_joint_allowed_for_forced_exact_integration = 96;

extern "C" void dMessage(int, const char*, ...);
void dMessage(int, const char*, ...) {}
extern "C" void dDebug(int, const char*, ...) { abort(); }

// The quick stepper works in the same order each time, for both sides use the same one.
static void shuffle(int* order, int count) { std::mt19937 random(1); std::shuffle(order, order + count, random); }
static void say(XrRsOdeMessage, float) {}
static const XrRsOdeOutside outside = {say, shuffle};
static const bool outside_is_set = (xr_rs_ode_set_outside(&outside), true);

enum { MERGE, UNMERGE, MEMBERS, STEP, REPAIR, TYPES };
const char* const type_name[TYPES] = {"merge", "unmerge", "members", "step", "repair"};

enum { max_islands = 4, max_bodies = 8, max_joints = 10, body_numbers = (offsetof(dxBody, facc) - offsetof(dxBody, pos)) / 4 };

// From its place to its speeds
static float* numbers(dxBody* b) { return (float*)((char*)b + offsetof(dxBody, pos)); }

// ---- what is gone stays in the lists as 0
struct Scene
{
	const bool cpp;
	CPHIsland islands[max_islands];
	dxBody* bodies[max_bodies];
	dxGeom* shapes[max_bodies];
	dxSpace* space;
	dxJoint* joints[max_joints] = {};
	int body_home[max_bodies], joint_home[max_joints]; // the island they belong to, or -1
	bool contact[max_joints] = {}; // for one step
	bool merged = false;

	explicit Scene(bool cpp) : cpp(cpp)
	{
		space = dSimpleSpaceCreate(0);
		for (int i = 0; i < max_bodies; ++i)
		{
			bodies[i] = dBodyCreate(0);
			shapes[i] = dCreateSphere(space, 1);
			dGeomSetBody(shapes[i], bodies[i]);
			body_home[i] = -1;
		}
		for (int& h : joint_home) h = -1;
		for (CPHIsland& i : islands)
		{
			memset((void*)&i, 0, sizeof i);
			cpp ? i.InitCpp() : i.Init();
		}
		// None without a body: after a merge such an island does not know where its list of bodies ends, and the next
		// merge loses them. The game has no islands without bodies when it merges.
		for (int i = 0; i < max_islands; ++i)
		{
			body_home[i] = i;
			cpp ? islands[i].AddBodyCpp(bodies[i]) : islands[i].AddBody(bodies[i]);
		}
	}
	Scene(const Scene&) = delete;
	~Scene()
	{
		apart();
		for (int i = 0; i < max_joints; ++i) if (joints[i]) remove_joint(i);
		for (int i = 0; i < max_bodies; ++i)
		{
			if (body_home[i] >= 0) dWorldRemoveBody(&islands[body_home[i]], bodies[i]);
			dGeomDestroy(shapes[i]);
			dBodyDestroy(bodies[i]);
		}
		dGeomDestroy((dxGeom*)space);
	}

	CPHIsland* active(CPHIsland& i) { return cpp ? i.DActiveIslandCpp() : i.DActiveIsland(); }
	void apart() // the end of a step: islands first, then the joints of contacts go
	{
		for (CPHIsland& i : islands) cpp ? i.UnmergeCpp() : i.Unmerge();
		for (int i = 0; i < max_joints; ++i)
			if (joints[i] && contact[i]) joints[i]->world = 0, dJointDestroy(joints[i]), joints[i] = 0, contact[i] = false;
		merged = false;
	}
	void remove_joint(int i)
	{
		CPHIsland& home = islands[joint_home[i]];
		cpp ? home.RemoveJointCpp(joints[i]) : home.RemoveJoint(joints[i]);
		dJointDestroy(joints[i]);
		joints[i] = 0;
		joint_home[i] = -1;
	}

	// Pointers as numbers
	float id(const void* p) const
	{
		if (!p) return 0;
		for (int i = 0; i < max_islands; ++i)
		{
			if (p == &islands[i]) return float(1000 + i); // also the place of its first body
			if (p == &islands[i].firstjoint) return float(1100 + i);
		}
		for (int i = 0; i < max_bodies; ++i)
		{
			if (p == bodies[i]) return float(100 + i);
			if (p == &bodies[i]->next) return float(200 + i);
			if (p == shapes[i]) return float(500 + i);
		}
		for (int i = 0; i < max_joints; ++i)
		{
			if (!joints[i]) continue;
			if (p == joints[i]) return float(300 + i);
			if (p == &joints[i]->next) return float(400 + i);
		}
		return -1;
	}
	enum { count = max_islands * 12 + max_bodies * (body_numbers + 6) + max_joints * 3 + 1 };
	void write(Out to) const
	{
		Out const start = to;
		for (const CPHIsland& i : islands)
		{
			*to++ = id(i.firstbody), *to++ = id(i.firstjoint), *to++ = float(i.nb), *to++ = float(i.nj), *to++ = float(i.m_flags.flags.flags);
			*to++ = id(i.m_first_body), *to++ = id(i.m_first_joint), *to++ = id(i.m_joints_tail), *to++ = id(i.m_bodies_tail), *to++ = id(i.m_self_active);
			*to++ = float(i.m_nj), *to++ = float(i.m_nb);
		}
		for (int i = 0; i < max_bodies; ++i)
		{
			const dxBody* const b = bodies[i];
			*to++ = id(b->world), *to++ = id(b->next), *to++ = id(b->tome), *to++ = float(b->flags), *to++ = float(shapes[i]->gflags), *to++ = id(shapes[i]->next);
			memcpy(to, b->pos, body_numbers * 4), to += body_numbers;
		}
		for (const dxJoint* j : joints) *to++ = j ? id(j->world) : 0, *to++ = j ? id(j->next) : 0, *to++ = j ? id(j->tome) : 0;
		*to++ = id(space->first);
		if (to != start + count) abort();
	}
};

// ---- the same random act on both
static int act(Scene& s)
{
	const bool cpp = s.cpp;
	const int which = below(max_islands), second = below(max_islands), b = below(max_bodies), other = below(max_bodies), j = below(max_joints);
	CPHIsland& island = s.islands[which];
	const int what = below(20);
	const bool shifted = below(4) != 0;
	if (what < 2)
	{
		// Now and then numbers that make no sense
		dxBody* const body = s.bodies[b];
		for (int i = 0; i < body_numbers; ++i)
			if (!below(30) && (i < 8 || i >= 20)) // not the matrix: that is only repaired with the quaternion
				numbers(body)[i] = below(3) ? NAN : below(2) ? INFINITY : 1e-41f;
		if (below(2)) for (CPHIsland& i : s.islands) cpp ? i.RepairCpp() : i.Repair();
		else cpp ? island.RepairCpp() : island.Repair();
		dSpaceClean(s.space);
		return REPAIR;
	}
	if (!s.merged)
	{
		if (what < 6)
		{
			if (s.body_home[b] < 0) s.body_home[b] = which, cpp ? island.AddBodyCpp(s.bodies[b]) : island.AddBody(s.bodies[b]);
			else
			{
				CPHIsland& home = s.islands[s.body_home[b]];
				if (s.bodies[b]->firstjoint || home.nb == 1) return MEMBERS; // its joints would be of another island
				cpp ? home.RemoveBodyCpp(s.bodies[b]) : home.RemoveBody(s.bodies[b]);
				s.body_home[b] = -1;
			}
			return MEMBERS;
		}
		if (what < 12)
		{
			if (s.joints[j]) return s.remove_joint(j), MEMBERS;
			if (s.body_home[b] < 0) return MEMBERS;
			CPHIsland& home = s.islands[s.joint_home[j] = s.body_home[b]];
			s.joints[j] = dJointCreateBall(0, 0);
			dJointAttach(s.joints[j], s.bodies[b], other != b && s.body_home[other] == s.body_home[b] ? s.bodies[other] : 0);
			cpp ? home.AddJointCpp(s.joints[j]) : home.AddJoint(s.joints[j]);
			return MEMBERS;
		}
		if (what == 12) return below(2) ? island.SetPrefereExactIntegration() : island.SetForceExactIntegration(), MEMBERS;
	}
	if (what < 15)
	{
		s.merged = true;
		// The game merges the active ones or the islands themselves.
		CPHIsland* const first = shifted ? s.active(island) : &island;
		CPHIsland* const into = shifted ? s.active(s.islands[second]) : &s.islands[second];
		cpp ? first->MergeCpp(into) : first->Merge(into);
		return MERGE;
	}
	if (what < 17)
	{
		if (s.joints[j] || s.body_home[b] < 0) return MEMBERS;
		// A contact, for one step
		s.merged = true;
		CPHIsland* const home = s.active(s.islands[s.body_home[b]]);
		s.joints[j] = dJointCreateBall(0, 0);
		s.contact[j] = true;
		dJointAttach(s.joints[j], s.bodies[b], 0);
		cpp ? home->ConnectJointCpp(s.joints[j]) : home->ConnectJoint(s.joints[j]);
		return MEMBERS;
	}
	if (what == 17)
	{
		for (dObject* o = island.firstbody; o; o = o->next)
			for (int i = 0; i < body_numbers; ++i) if (!(fabsf(numbers((dxBody*)o)[i]) < 1e6f)) return STEP;
		if (cpp)
		{
			const int stepper = island.StepperCpp();
			if (stepper == 1) dWorldStep(&island, fixed_step);
			else if (stepper == 2) dWorldQuickStep(&island, fixed_step);
		}
		else island.Step(fixed_step);
		return STEP;
	}
	return s.apart(), UNMERGE;
}

void one_run()
{
	Scene a(true), b(false);
	for (int i = 0; i < max_bodies; ++i)
		for (int k = 0; k < 3; ++k)
		{
			a.bodies[i]->pos[k] = b.bodies[i]->pos[k] = num(3);
			a.bodies[i]->lvel[k] = b.bodies[i]->lvel[k] = num(3);
			a.bodies[i]->avel[k] = b.bodies[i]->avel[k] = num(3);
		}
	const int acts = 30 + below(150);
	std::vector<float> before(Scene::count), ra(Scene::count), rb(Scene::count);
	for (int i = 0; i < acts; ++i)
	{
		const u64 state = g_state;
		a.write(before.data());
		const int type = act(a); // done before it is known what it is
		a.write(ra.data());
		g_state = state;
		if (act(b) != type) abort();
		b.write(rb.data());
		const u64 found = g_differ;
		compare(type, type_name[type], before.data(), Scene::count, [&](Out r) { memcpy(r, ra.data(), Scene::count * 4); },
		        [&](Out r) { memcpy(r, rb.data(), Scene::count * 4); });
		if (g_differ != found) return;
	}
}
#include "rig_main.h"

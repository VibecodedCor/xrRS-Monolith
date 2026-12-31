// Does the same things to bodies, joints and worlds in ODE as it was and in what the game has now, and
// compares everything after each of them: ../physics_ode/rig.h
#include "rig.h"
#include "../../../physics_ode/stub/ode.h"
#include <map>
#include "../3rd party/ode/ode/src/objects.h"
#include "../3rd party/ode/ode/src/joint.h"
#include "../3rd party/ode/ode/src/collision_kernel.h"
#include "outside.h"

#define NAMES(DO) \
	DO(dxGeom*, dCreateSphere, (dxSpace*, float)) \
	DO(void, dGeomSetBody, (dxGeom*, dxBody*)) \
	DO(void, dGeomDestroy, (dxGeom*)) \
	DO(dxWorld*, dWorldCreate, ()) \
	DO(void, dWorldDestroy, (dxWorld*)) \
	DO(void, dWorldAddBody, (dxWorld*, dxBody*)) \
	DO(void, dWorldRemoveBody, (dxWorld*, dxBody*)) \
	DO(void, dWorldAddJoint, (dxWorld*, dxJoint*)) \
	DO(void, dWorldRemoveJoint, (dxWorld*, dxJoint*)) \
	DO(void, dWorldQuickStep, (dxWorld*, float)) \
	DO(dxBody*, dBodyCreate, (dxWorld*)) \
	DO(void, dBodyDestroy, (dxBody*)) \
	DO(void, dBodySetPosition, (dxBody*, float, float, float)) \
	DO(void, dBodySetRotation, (dxBody*, const float*)) \
	DO(void, dBodySetQuaternion, (dxBody*, const float*)) \
	DO(void, dBodySetMass, (dxBody*, const dMass*)) \
	DO(void, dBodySetFiniteRotationMode, (dxBody*, int)) \
	DO(void, dBodySetFiniteRotationAxis, (dxBody*, float, float, float)) \
	DO(void, dBodySetLinearVel, (dxBody*, float, float, float)) \
	DO(void, dBodySetAngularVel, (dxBody*, float, float, float)) \
	DO(void, dBodySetForce, (dxBody*, float, float, float)) \
	DO(void, dBodySetTorque, (dxBody*, float, float, float)) \
	DO(void, dBodyAddForce, (dxBody*, float, float, float)) \
	DO(void, dBodyAddTorque, (dxBody*, float, float, float)) \
	DO(const float*, dBodyGetPosition, (const dxBody*)) \
	DO(const float*, dBodyGetRotation, (const dxBody*)) \
	DO(const float*, dBodyGetQuaternion, (const dxBody*)) \
	DO(const float*, dBodyGetLinearVel, (const dxBody*)) \
	DO(const float*, dBodyGetAngularVel, (const dxBody*)) \
	DO(const float*, dBodyGetForce, (const dxBody*)) \
	DO(const float*, dBodyGetTorque, (const dxBody*)) \
	DO(void, dBodyGetMass, (dxBody*, dMass*)) \
	DO(void, dBodySetData, (dxBody*, void*)) \
	DO(void*, dBodyGetData, (dxBody*)) \
	DO(int, dBodyGetNumJoints, (dxBody*)) \
	DO(dxJoint*, dBodyGetJoint, (dxBody*, int)) \
	DO(void, dBodyEnable, (dxBody*)) \
	DO(void, dBodyDisable, (dxBody*)) \
	DO(int, dBodyIsEnabled, (dxBody*)) \
	DO(void, dBodySetGravityMode, (dxBody*, int)) \
	DO(int, dBodyGetGravityMode, (dxBody*)) \
	DO(void, dJointSetData, (dxJoint*, void*)) \
	DO(void*, dJointGetData, (dxJoint*)) \
	DO(int, dJointGetType, (dxJoint*)) \
	DO(void, dBodyAddRelForce, (dxBody*, float, float, float)) \
	DO(void, dBodyAddRelTorque, (dxBody*, float, float, float)) \
	DO(void, dBodyAddForceAtPos, (dxBody*, float, float, float, float, float, float)) \
	DO(void, dBodyAddForceAtRelPos, (dxBody*, float, float, float, float, float, float)) \
	DO(void, dBodyAddRelForceAtPos, (dxBody*, float, float, float, float, float, float)) \
	DO(void, dBodyAddRelForceAtRelPos, (dxBody*, float, float, float, float, float, float)) \
	DO(void, dBodyGetRelPointPos, (dxBody*, float, float, float, float*)) \
	DO(void, dBodyGetRelPointVel, (dxBody*, float, float, float, float*)) \
	DO(void, dBodyGetPointVel, (dxBody*, float, float, float, float*)) \
	DO(void, dBodyGetPosRelPoint, (dxBody*, float, float, float, float*)) \
	DO(void, dBodyVectorToWorld, (dxBody*, float, float, float, float*)) \
	DO(void, dBodyVectorFromWorld, (dxBody*, float, float, float, float*)) \
	DO(void, dJointAttach, (dxJoint*, dxBody*, dxBody*)) \
	DO(void, dJointDestroy, (dxJoint*)) \
	DO(dxJoint*, dJointCreateBall, (dxWorld*, dxJointGroup*)) \
	DO(dxJoint*, dJointCreateHinge, (dxWorld*, dxJointGroup*)) \
	DO(dxJointGroup*, dJointGroupCreate, (int)) \
	DO(void, dJointGroupDestroy, (dxJointGroup*)) \
	DO(void, dJointGroupEmpty, (dxJointGroup*))
#define DECLARE(result, name, args) result name args; result then_##name args;
extern "C" { NAMES(DECLARE) }
struct Api
{
#define FIELD(result, name, args) result(*name) args;
	NAMES(FIELD)
};
#define THEN(result, name, args) then_##name,
#define NOW(result, name, args) name,
static const Api then_api = {NAMES(THEN)}, now_api = {NAMES(NOW)};

extern "C" void dMessage(int, const char*, ...);
void dMessage(int, const char*, ...) {}
extern "C" void dDebug(int, const char*, ...) { abort(); }
static const XrRsOdeOutside outside = {0, same_shuffle};
static const bool outside_is_set = (xr_rs_ode_set_outside(&outside), true);

enum { POSE, MASS, FORCE, POINT, LISTS, DESTROY, STEP, TYPES };
const char* const type_name[TYPES] = {"pose", "mass", "force", "point or direction", "lists", "destroying", "step"};

enum { max_bodies = 7, max_joints = 12, body_numbers = (sizeof(dxBody) - offsetof(dxBody, mass)) / 4 };

// ---- two worlds with bodies and joints. What is gone stays in the lists as 0.
struct Scene
{
	const Api& api;
	dxWorld* worlds[2];
	dxBody* bodies[max_bodies] = {};
	dxJoint* joints[max_joints] = {};
	bool grouped[max_joints] = {};
	dxJointGroup* group;
	dxGeom* shapes[2 * max_bodies]; // two for each body, if it has any
	float point[3] = {}, before_point = 0;

	explicit Scene(const Api& api) : api(api)
	{
		for (dxWorld*& w : worlds) w = api.dWorldCreate();
		group = api.dJointGroupCreate(0);
		for (dxGeom*& g : shapes) g = api.dCreateSphere(0, 1);
	}
	Scene(const Scene&) = delete;
	~Scene()
	{
		for (int i = 0; i < max_joints; ++i)
			if (joints[i])
			{
				if (!grouped[i]) api.dJointDestroy(joints[i]);
				else if (joints[i]->world) empty_out(joints[i]);
				else joints[i]->world = worlds[0];
			}
		api.dJointGroupDestroy(group);
		for (dxBody* b : bodies) if (b) api.dBodyDestroy(b);
		for (dxGeom* g : shapes) api.dGeomDestroy(g);
		for (dxWorld* w : worlds) api.dWorldDestroy(w);
	}

	// Before a group is emptied the game takes its joints out of the world's list. Their world must stay set, or
	// they are not taken off their bodies.
	void empty_out(dxJoint* j)
	{
		dxWorld* const w = j->world;
		api.dWorldRemoveJoint(w, j);
		j->world = w;
	}

	// Pointers as numbers
	float id(const void* p) const
	{
		if (!p) return 0;
		for (int i = 0; i < 2; ++i) if (p == worlds[i]) return float(1000 + i);
		for (int i = 0; i < max_bodies; ++i) if (p == bodies[i]) return float(100 + i);
		for (int i = 0; i < max_joints; ++i)
			if (joints[i])
			{
				if (p == joints[i]) return float(200 + i);
				if (p == &joints[i]->node[0]) return float(300 + i);
				if (p == &joints[i]->node[1]) return float(400 + i);
			}
		return -1;
	}
	// What a "tome" leads to
	float where(dObject** p) const
	{
		if (!p) return 0;
		for (int i = 0; i < 2; ++i)
		{
			if ((void*)p == &worlds[i]->firstbody) return float(1 + i);
			if ((void*)p == &worlds[i]->firstjoint) return float(3 + i);
		}
		return id((char*)p - offsetof(dObject, next));
	}

	enum { count = 2 * 4 + max_bodies * (body_numbers + 8) + max_joints * 8 + 8 * max_bodies + 3 };
	void write(Out to) const
	{
		Out const start = to;
		const auto header = [&](const dObject* o) { *to++ = id(o->world), *to++ = id(o->next), *to++ = where(o->tome); };
		for (dxWorld* w : worlds) *to++ = id(w->firstbody), *to++ = id(w->firstjoint), *to++ = float(w->nb), *to++ = float(w->nj);
		for (dxBody* b : bodies)
		{
			if (!b) { for (int k = 0; k < body_numbers + 8; ++k) *to++ = 0; continue; }
			header(b);
			*to++ = id(b->firstjoint), *to++ = float(b->flags), *to++ = float(b->geom != 0), *to++ = float(b->tag), *to++ = 1;
			memcpy(to, &b->mass, body_numbers * 4), to += body_numbers;
		}
		for (dxJoint* j : joints)
		{
			if (!j) { for (int k = 0; k < 8; ++k) *to++ = 0; continue; }
			header(j);
			*to++ = float(j->flags);
			for (const dxJointNode& n : j->node) *to++ = id(n.body), *to++ = id(n.next);
		}
		for (const dxGeom* g : shapes) *to++ = float(g->gflags), *to++ = id(g->body), *to++ = g->pos[1], *to++ = g->R[5];
		for (float p : point) *to++ = p;
		if (to != start + count) abort();
	}
};

// ---- the same random act on both
static int act(Scene& s)
{
	const Api& api = s.api;
	const int which = below(max_bodies), other = below(max_bodies), which_joint = below(max_joints), world = below(2);
	dxBody*& b = s.bodies[which];
	dxJoint*& j = s.joints[which_joint];
	const float x = num(3), y = num(3), z = num(3), u = num(3), v = num(3), w = num(3);
	for (float& p : s.point) p = 7;
	for (dxGeom* g : s.shapes) g->gflags &= ~(GEOM_DIRTY | GEOM_AABB_BAD); // so that it shows which are told that they moved
	const int what = below(48);
	if (!b)
	{
		b = api.dBodyCreate(below(4) ? s.worlds[world] : 0);
		for (int k = 0; k < 3; ++k) b->pos[k] = num(5), b->lvel[k] = num(5), b->avel[k] = num(5), b->facc[k] = num(5), b->tacc[k] = num(5);
		if (below(4)) api.dGeomSetBody(s.shapes[2 * which], b);
		if (below(2)) api.dGeomSetBody(s.shapes[2 * which + 1], b);
		return LISTS;
	}
	if (what < 3)
	{
		float q[4] = {num(1), num(1), num(1), num(1)}, R[12] = {};
		if (what == 0) return api.dBodySetQuaternion(b, q), POSE;
		// A rotation, or only nearly one
		const float l = 1 / sqrtf(q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]);
		for (float& k : q) k *= l;
		const float a = q[0], i = q[1], m = q[2], n = q[3];
		const float r[12] = {1 - 2 * (m * m + n * n), 2 * (i * m - a * n), 2 * (i * n + a * m), 0, 2 * (i * m + a * n), 1 - 2 * (i * i + n * n), 2 * (m * n - a * i), 0,
			2 * (i * n - a * m), 2 * (m * n + a * i), 1 - 2 * (i * i + m * m), 0};
		for (int k = 0; k < 12; ++k) R[k] = below(20) ? r[k] : num(1);
		return api.dBodySetRotation(b, R), POSE;
	}
	if (what < 5) return api.dBodySetFiniteRotationMode(b, below(2)), POSE;
	if (what < 7) return below(3) ? api.dBodySetFiniteRotationAxis(b, x, y, z) : api.dBodySetFiniteRotationAxis(b, 0, below(2) ? 0.f : -0.f, below(2) ? 0.f : z), POSE;
	if (what < 10)
	{
		dMass m = {};
		m.mass = above_zero(50);
		for (int k = 0; k < 3; ++k) m.c[k] = num(1);
		for (int k = 0; k < 12; ++k) m.I[k] = num(0.1f); // the gaps, too
		for (int k = 0; k < 3; ++k)
			for (int n = 0; n <= k; ++n) m.I[k * 4 + n] = m.I[n * 4 + k] = k == n && below(20) ? above_zero(5) : num(0.4f); // now and then impossible
		return api.dBodySetMass(b, &m), MASS;
	}
	switch (what)
	{
	case 10: return api.dBodyAddRelForce(b, x, y, z), FORCE;
	case 11: return api.dBodyAddRelTorque(b, x, y, z), FORCE;
	case 12: return api.dBodyAddForceAtPos(b, x, y, z, u, v, w), FORCE;
	case 13: return api.dBodyAddForceAtRelPos(b, x, y, z, u, v, w), FORCE;
	case 14: return api.dBodyAddRelForceAtPos(b, x, y, z, u, v, w), FORCE;
	case 15: return api.dBodyAddRelForceAtRelPos(b, x, y, z, u, v, w), FORCE;
	case 16: return api.dBodyGetRelPointPos(b, x, y, z, s.point), POINT;
	case 17: return api.dBodyGetRelPointVel(b, x, y, z, s.point), POINT;
	case 18: return api.dBodyGetPointVel(b, x, y, z, s.point), POINT;
	case 19: return api.dBodyGetPosRelPoint(b, x, y, z, s.point), POINT;
	case 20: return api.dBodyVectorToWorld(b, x, y, z, s.point), POINT;
	case 21: return api.dBodyVectorFromWorld(b, x, y, z, s.point), POINT;
	case 22:
	case 23:
	case 24:
		return b->world ? api.dWorldRemoveBody(b->world, b) : api.dWorldAddBody(s.worlds[world], b), LISTS;
	case 25:
	case 26:
		if (!j) break;
		return j->world ? api.dWorldRemoveJoint(j->world, j) : api.dWorldAddJoint(s.worlds[world], j), LISTS;
	case 27:
		// Their world is 0 if they are not in one: then they stay attached. The game never does that.
		for (int i = 0; i < max_joints; ++i) if (s.grouped[i] && s.joints[i] && !s.joints[i]->world) return LISTS;
		for (int i = 0; i < max_joints; ++i) if (s.grouped[i] && s.joints[i]) s.empty_out(s.joints[i]);
		api.dJointGroupEmpty(s.group);
		for (int i = 0; i < max_joints; ++i) if (s.grouped[i]) s.joints[i] = 0, s.grouped[i] = false;
		return DESTROY;
	case 28:
		if (!below(3)) return api.dBodyDestroy(b), b = 0, DESTROY;
		break;
	case 29:
		if (j && !s.grouped[which_joint]) return api.dJointDestroy(j), j = 0, DESTROY;
		break;
	case 32: return api.dBodySetPosition(b, x, y, z), POSE;
	case 30:
		return below(3) ? api.dBodyDisable(b) : api.dBodyEnable(b), POSE;
	case 33: return api.dBodySetLinearVel(b, x, y, z), POSE;
	case 34: return api.dBodySetAngularVel(b, x, y, z), POSE;
	case 35: return below(2) ? api.dBodySetForce(b, x, y, z) : api.dBodySetTorque(b, x, y, z), FORCE;
	case 36: return below(2) ? api.dBodyAddForce(b, x, y, z) : api.dBodyAddTorque(b, x, y, z), FORCE;
	case 37: return api.dBodySetGravityMode(b, below(3)), POSE;
	case 38:
	{
		s.point[0] = float(api.dBodyIsEnabled(b) + 2 * api.dBodyGetGravityMode(b) + 4 * api.dBodyGetNumJoints(b));
		s.point[1] = s.id(api.dBodyGetJoint(b, below(5) - 1));
		int at = 0;
		api.dBodySetData(b, &at), s.point[2] = api.dBodyGetData(b) == &at;
		if (j) api.dJointSetData(j, &at), s.point[2] += 2.f * (api.dJointGetData(j) == &at) + 4.f * api.dJointGetType(j);
		return POINT;
	}
	case 39:
	{
		const auto get = below(7);
		const float* const from = (get == 0 ? api.dBodyGetPosition : get == 1 ? api.dBodyGetRotation : get == 2 ? api.dBodyGetQuaternion : get == 3 ? api.dBodyGetLinearVel
			: get == 4 ? api.dBodyGetAngularVel : get == 5 ? api.dBodyGetForce : api.dBodyGetTorque)(b);
		dMass m;
		api.dBodyGetMass(b, &m);
		s.point[0] = from[0], s.point[1] = from[2], s.point[2] = m.mass + m.c[1] + m.I[10];
		return POINT;
	}
	case 31:
	{
		// The joints of a world must have bodies of that world.
		for (dxJoint* k : s.joints)
			if (k && k->world == s.worlds[world] && (!k->node[0].body || k->node[0].body->world != k->world || (k->node[1].body && k->node[1].body->world != k->world)))
				return STEP;
		return api.dWorldQuickStep(s.worlds[world], 0.01f), STEP;
	}
	}
	// All other cases: joints
	if (!j)
	{
		s.grouped[which_joint] = below(2);
		dxJointGroup* const group = s.grouped[which_joint] ? s.group : 0;
		j = (below(2) ? api.dJointCreateBall : api.dJointCreateHinge)(s.worlds[world], group);
	}
	dxBody* const second = other != which && below(4) ? s.bodies[other] : 0;
	const bool swapped = below(2);
	return api.dJointAttach(j, swapped ? second : b, swapped ? b : second), LISTS;
}

void one_run()
{
	Scene a(then_api), b(now_api);
	const int acts = 20 + below(100);
	std::vector<float> before(Scene::count);
	for (int i = 0; i < acts; ++i)
	{
		const u64 state = g_state;
		int type = 0;
		a.write(before.data());
		// The act is done before it is known what it is.
		static std::vector<float> ra, rb;
		ra.assign(Scene::count, 0), rb.assign(Scene::count, 0);
		type = act(a), a.write(ra.data());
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

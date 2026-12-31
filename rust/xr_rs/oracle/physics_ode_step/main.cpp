// Lets ODE as it was and what the game has now move the same bodies and joints, and compares:
// ../physics_ode/rig.h
#include "rig.h"
#include "../../../physics_ode/stub/ode.h"
#include <cstdarg>
#include "../3rd party/ode/ode/src/objects.h"
#include "../3rd party/ode/ode/src/joint.h"
#include "../3rd party/ode/include/ode/contact.h"
#include "../3rd party/ode/ode/src/collision_kernel.h"
#include "outside.h"

// Every function twice, once as it was
#define NAMES(DO) \
	DO(dxGeom*, dCreateSphere, (dxSpace*, float)) \
	DO(void, dGeomSetBody, (dxGeom*, dxBody*)) \
	DO(void, dGeomDestroy, (dxGeom*)) \
	DO(dxWorld*, dWorldCreate, ()) \
	DO(void, dWorldDestroy, (dxWorld*)) \
	DO(void, dWorldSetGravity, (dxWorld*, float, float, float)) \
	DO(void, dWorldSetERP, (dxWorld*, float)) \
	DO(void, dWorldSetCFM, (dxWorld*, float)) \
	DO(void, dWorldSetQuickStepNumIterations, (dxWorld*, int)) \
	DO(void, dWorldSetQuickStepW, (dxWorld*, float)) \
	DO(void, dWorldStep, (dxWorld*, float)) \
	DO(void, dWorldQuickStep, (dxWorld*, float)) \
	DO(void, dxStepBody, (dxBody*, float)) \
	DO(dxBody*, dBodyCreate, (dxWorld*)) \
	DO(int, dJointGetType, (dxJoint*)) \
	DO(void, dJointAttach, (dxJoint*, dxBody*, dxBody*)) \
	DO(dxJoint*, dJointCreateContact, (dxWorld*, dxJointGroup*, const dContact*)) \
	DO(dxJoint*, dJointCreateBall, (dxWorld*, dxJointGroup*)) \
	DO(dxJoint*, dJointCreateHinge, (dxWorld*, dxJointGroup*)) \
	DO(dxJoint*, dJointCreateHinge2, (dxWorld*, dxJointGroup*)) \
	DO(dxJoint*, dJointCreateSlider, (dxWorld*, dxJointGroup*)) \
	DO(dxJoint*, dJointCreateFixed, (dxWorld*, dxJointGroup*)) \
	DO(dxJoint*, dJointCreateAMotor, (dxWorld*, dxJointGroup*)) \
	DO(void, dJointSetBallAnchor, (dxJoint*, float, float, float)) \
	DO(void, dJointSetHingeAnchor, (dxJoint*, float, float, float)) \
	DO(void, dJointSetHingeAxis, (dxJoint*, float, float, float)) \
	DO(void, dJointSetHingeParam, (dxJoint*, int, float)) \
	DO(void, dJointSetHinge2Anchor, (dxJoint*, float, float, float)) \
	DO(void, dJointSetHinge2Axis1, (dxJoint*, float, float, float)) \
	DO(void, dJointSetHinge2Axis2, (dxJoint*, float, float, float)) \
	DO(void, dJointSetHinge2Param, (dxJoint*, int, float)) \
	DO(void, dJointSetSliderAxis, (dxJoint*, float, float, float)) \
	DO(void, dJointSetSliderParam, (dxJoint*, int, float)) \
	DO(void, dJointSetFixed, (dxJoint*)) \
	DO(void, dJointSetAMotorNumAxes, (dxJoint*, int)) \
	DO(void, dJointSetAMotorAxis, (dxJoint*, int, int, float, float, float)) \
	DO(void, dJointSetAMotorParam, (dxJoint*, int, float)) \
	DO(void, dJointSetAMotorMode, (dxJoint*, int)) \
	DO(void, dJointSetFixedQuaternionPos, (dxJoint*, const float*, const float*)) \
	DO(dxJoint*, dJointCreateContactSpecial, (dxWorld*, dxJointGroup*, const dContact*)) \
	DO(void, dWorldSetContactMaxCorrectingVel, (dxWorld*, float)) \
	DO(void, dWorldSetContactSurfaceLayer, (dxWorld*, float)) \
	DO(void, dJointGetBallAnchor, (dxJoint*, float*)) \
	DO(void, dJointGetHingeAnchor, (dxJoint*, float*)) \
	DO(void, dJointGetHingeAxis, (dxJoint*, float*)) \
	DO(float, dJointGetHingeAngle, (dxJoint*)) \
	DO(float, dJointGetHingeAngleRate, (dxJoint*)) \
	DO(void, dJointGetSliderAxis, (dxJoint*, float*)) \
	DO(float, dJointGetSliderPosition, (dxJoint*)) \
	DO(float, dJointGetSliderPositionRate, (dxJoint*)) \
	DO(void, dJointGetHinge2Axis1, (dxJoint*, float*)) \
	DO(void, dJointGetHinge2Axis2, (dxJoint*, float*)) \
	DO(float, dJointGetHinge2Angle1, (dxJoint*)) \
	DO(float, dJointGetHinge2Angle1Rate, (dxJoint*)) \
	DO(float, dJointGetHinge2Angle2Rate, (dxJoint*)) \
	DO(void, dJointSetFeedback, (dxJoint*, dJointFeedback*)) \
	DO(dJointFeedback*, dJointGetFeedback, (dxJoint*)) \
	DO(float, dJointGetAMotorAngle, (dxJoint*, int)) \
	DO(void, dJointGetAMotorAxis, (dxJoint*, int, float*))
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

// What ODE tells the rest of the game
static float g_messages_said, g_message;
extern "C" void dMessage(int, const char*, ...);
void dMessage(int, const char* format, ...)
{
	va_list args;
	va_start(args, format);
	g_messages_said += 1;
	g_message = float(va_arg(args, double));
	va_end(args);
}
extern "C" void dDebug(int, const char*, ...) { abort(); }
static void say(XrRsOdeMessage, float value) { g_messages_said += 1, g_message = value; }
static const XrRsOdeOutside outside = {say, same_shuffle};
static const bool outside_is_set = (xr_rs_ode_set_outside(&outside), true);

enum { EXACT, QUICK, ONE_BODY, SET_UP, MEASURED, TYPES };
const char* const type_name[TYPES] = {"exact step", "quick step", "one body", "joints set up", "joints measured"};

// ---- a group of bodies and joints, made on both sides from the same random numbers -------
struct Group
{
	const Api& api;
	dxWorld* world;
	std::vector<dxBody*> bodies;
	std::vector<dxJoint*> joints;
	std::vector<dxGeom*> shapes; // two for each body, if it has any
	std::vector<dJointFeedback> feedback;

	Group(const Api& api, int nb, int nj) : api(api), feedback(nj)
	{
		for (int i = 0; i < 2 * nb; ++i) shapes.push_back(api.dCreateSphere(0, 1));
		world = api.dWorldCreate();
		api.dWorldSetGravity(world, num(1), below(3) ? -19.62f : num(20), num(1));
		api.dWorldSetERP(world, unit());
		api.dWorldSetCFM(world, below(2) ? 1e-5f : unit() * 0.01f);
		api.dWorldSetQuickStepNumIterations(world, 1 + below(20));
		api.dWorldSetQuickStepW(world, below(2) ? 1.3f : 0.5f + unit());
		api.dWorldSetContactMaxCorrectingVel(world, below(2) ? INFINITY : unit() * 5);
		api.dWorldSetContactSurfaceLayer(world, below(2) ? 0.001f : unit() * 0.1f);
		for (int i = 0; i < nb; ++i) bodies.push_back(body(i));
		for (int i = 0; i < nj; ++i) joints.push_back(joint(i));
	}
	Group(const Group&) = delete;
	~Group()
	{
		for (dxGeom* g : shapes) api.dGeomDestroy(g);
		api.dWorldDestroy(world);
	}

	dxBody* body(int i)
	{
		dxBody* b = api.dBodyCreate(world);
		const float mass = above_zero(50);
		b->mass.mass = mass;
		b->invMass = g_style == NASTY ? num(1) : 1 / mass;
		for (int k = 0; k < 3; ++k)
			for (int n = 0; n <= k; ++n)
			{
				b->mass.I[k * 4 + n] = b->mass.I[n * 4 + k] = k == n ? above_zero(9) : num(0.2f);
				b->invI[k * 4 + n] = b->invI[n * 4 + k] = k == n ? above_zero(2) : num(0.05f);
			}
		float l = 0;
		for (float& q : b->q) q = num(1), l += q * q;
		l = l > 0 ? 1 / sqrtf(l) : 1;
		for (float& q : b->q) q *= l;
		const float w = b->q[0], x = b->q[1], y = b->q[2], z = b->q[3];
		const float r[12] = {1 - 2 * (y * y + z * z), 2 * (x * y - w * z), 2 * (x * z + w * y), 0, 2 * (x * y + w * z), 1 - 2 * (x * x + z * z),
			2 * (y * z - w * x), 0, 2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y), 0};
		memcpy(b->R, r, sizeof r);
		const float fast = below(4) ? 5.f : 60.f;
		for (int k = 0; k < 3; ++k)
			b->pos[k] = num(2), b->lvel[k] = num(fast), b->avel[k] = below(8) ? num(fast) : num(1e-5f), b->facc[k] = num(100), b->tacc[k] = num(100);
		b->facc[3] = num(1), b->tacc[3] = num(1); // only one of the steppers clears these
		if (!below(6)) b->flags |= dxBodyNoGravity;
		if (!below(4)) b->flags |= dxBodyFlagFiniteRotation;
		if (!below(2)) b->flags |= dxBodyFlagFiniteRotationAxis;
		const float axis[3] = {num(1), num(1), num(1)}, a = 1 / sqrtf(axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]);
		for (int k = 0; k < 3; ++k) b->finite_rot_axis[k] = axis[k] * a;
		if (below(5)) api.dGeomSetBody(shapes[2 * i], b);
		if (below(2)) api.dGeomSetBody(shapes[2 * i + 1], b);
		return b;
	}

	// With limits, motors or neither
	template <typename Set>
	void params(dxJoint* j, const Set& set)
	{
		if (below(2)) set(j, dParamLoStop, -above_zero(1.5f)), set(j, dParamHiStop, above_zero(1.5f));
		else if (!below(6)) set(j, dParamLoStop, below(2) ? 0.f : num(3)); // only one, or beyond the other one
		if (!below(12)) set(j, dParamLoStop, 0.2f), set(j, dParamHiStop, 0.2f); // locked
		if (!below(3)) set(j, dParamFudgeFactor, unit() * 1.2f);
		if (!below(3)) set(j, dParamVel, num(3)), set(j, dParamFMax, above_zero(40));
		if (!below(3)) set(j, dParamBounce, unit());
		if (!below(3)) set(j, dParamCFM, unit() * 0.01f), set(j, dParamStopCFM, unit() * 0.01f), set(j, dParamStopERP, unit());
	}

	dxJoint* joint(int i)
	{
		const int n = int(bodies.size()), first = below(n);
		dxBody* const b1 = bodies[first];
		dxBody* const b2 = n > 1 && below(3) ? bodies[(first + 1 + below(n - 1)) % n] : 0;
		const float x = b1->pos[0] + num(0.5f), y = b1->pos[1] + num(0.5f), z = b1->pos[2] + num(0.5f), u = num(1), v = num(1), w = num(1);
		dxJoint* j;
		const bool swapped = !below(4); // without a second body this one is then in front, with a flag
		const auto attach = [&](dxJoint* j) { api.dJointAttach(j, swapped ? b2 : b1, swapped ? b1 : b2); };
		const bool at_end = i == 0 || i == int(feedback.size()) - 1;
		switch (at_end ? 99 : below(13))
		{
		case 0:
			j = api.dJointCreateBall(world, 0);
			attach(j);
			api.dJointSetBallAnchor(j, x, y, z);
			break;
		case 1:
		case 2:
			j = api.dJointCreateHinge(world, 0);
			attach(j);
			api.dJointSetHingeAnchor(j, x, y, z);
			if (below(8)) api.dJointSetHingeAxis(j, u, v, w);
			params(j, api.dJointSetHingeParam);
			break;
		case 3:
			j = api.dJointCreateSlider(world, 0);
			attach(j);
			api.dJointSetSliderAxis(j, u, v, w);
			params(j, api.dJointSetSliderParam);
			break;
		case 4:
			if (b2)
			{
				j = api.dJointCreateHinge2(world, 0);
				api.dJointAttach(j, b1, b2);
				api.dJointSetHinge2Anchor(j, x, y, z);
				api.dJointSetHinge2Axis1(j, u, v, w);
				api.dJointSetHinge2Axis2(j, v, -u, 0.3f);
				if (below(3)) api.dJointSetHinge2Anchor(j, x, y, z); // now that the axes are known
				params(j, api.dJointSetHinge2Param);
				params(j, [&](dxJoint* j, int what, float value) { api.dJointSetHinge2Param(j, what + dParamGroup, value); });
				if (below(2)) api.dJointSetHinge2Param(j, dParamSuspensionERP, unit()), api.dJointSetHinge2Param(j, dParamSuspensionCFM, unit() * 0.1f);
				break;
			}
		case 5:
			j = api.dJointCreateFixed(world, 0);
			attach(j);
			api.dJointSetFixed(j);
			if (!below(3))
			{
				const float q[4] = {b1->q[0], b1->q[1], b1->q[2], num(1)}, pos[4] = {x, y, z, u};
				api.dJointSetFixedQuaternionPos(j, q, pos);
			}
			break;
		case 6:
			j = api.dJointCreateAMotor(world, 0);
			attach(j);
			api.dJointSetAMotorNumAxes(j, 1 + below(3));
			if (below(2)) for (int k = 0; k < 3; ++k) api.dJointSetAMotorAxis(j, k, below(3), num(1), num(1), num(1));
			else
			{
				// Euler angles: the first axis is of one body, the last one of the other, and across.
				if (below(2)) api.dJointSetAMotorMode(j, 1);
				api.dJointSetAMotorAxis(j, 0, 1, u, v, w);
				api.dJointSetAMotorAxis(j, 2, 2, v, -u, 0);
				if (below(2)) api.dJointSetAMotorMode(j, 1);
			}
			for (int k = 0; k < 3; ++k) params(j, [&](dxJoint* j, int what, float value) { api.dJointSetAMotorParam(j, what + 0x100 * k, value); });
			break;
		default:
			dContact c = {};
			c.surface.mode = dContactApprox1 & (below(2) ? -1 : 0);
			if (below(2)) c.surface.mode |= dContactSoftERP | dContactSoftCFM;
			if (!below(4)) c.surface.mode |= dContactBounce;
			if (!below(4)) c.surface.mode |= dContactMotion1;
			if (!below(4)) c.surface.mode |= dContactMotion2;
			if (!below(4)) c.surface.mode |= dContactSlip1;
			if (!below(4)) c.surface.mode |= dContactSlip2;
			c.surface.mu = !below(8) ? 0.f : !below(8) ? INFINITY : unit() * 3;
			c.surface.bounce = unit(), c.surface.bounce_vel = unit(), c.surface.soft_erp = unit(), c.surface.soft_cfm = unit() * 0.01f;
			c.surface.motion1 = num(1), c.surface.motion2 = num(1), c.surface.slip1 = unit() * 0.1f, c.surface.slip2 = unit() * 0.1f;
			const float l = 1 / sqrtf(u * u + v * v + w * w);
			c.geom.pos[0] = x, c.geom.pos[1] = y, c.geom.pos[2] = z;
			c.geom.normal[0] = u * l, c.geom.normal[1] = v * l, c.geom.normal[2] = w * l;
			c.geom.depth = unit() * 0.1f;
			if (!below(3)) c.surface.mode |= dContactFDir1;
			if (!below(3)) c.surface.mode |= dContactMu2;
			c.surface.mu2 = !below(6) ? 0.f : !below(6) ? -1.f : !below(6) ? INFINITY : unit() * 3;
			for (int k = 0; k < 3; ++k) c.fdir1[k] = num(1);
			// One of these is the last joint in a stepper. A hinge whose limits are gone can write a row too many,
			// over that of the next joint. After the last one the C++ would write over its own lists, and it crashed.
			if (at_end) c.surface.mode &= ~dContactMu2, c.surface.mu = 0.5f;
			j = !below(4) ? api.dJointCreateContactSpecial(world, 0, &c) : api.dJointCreateContact(world, 0, &c);
			((dxJointContact*)j)->the_m = 0; // set by the first step
			attach(j);
		}
		for (float& f : j->lambda) f = num(20);
		if (!below(8)) api.dJointSetFeedback(j, &feedback[i]);
		if (api.dJointGetFeedback(j) != (j->feedback ? &feedback[i] : 0)) abort();
		return j;
	}

	// Between two steps the game sets motors and takes limits away.
	void change()
	{
		for (dxJoint* j : joints)
		{
			const int type = api.dJointGetType(j);
			const auto set = type == dJointTypeHinge ? api.dJointSetHingeParam : type == dJointTypeSlider ? api.dJointSetSliderParam
				: type == dJointTypeHinge2 ? api.dJointSetHinge2Param : type == dJointTypeAMotor ? api.dJointSetAMotorParam : 0;
			if (!set || below(3)) continue;
			if (below(2)) set(j, dParamLoStop, -INFINITY), set(j, dParamHiStop, INFINITY);
			set(j, dParamVel, num(3)), set(j, dParamFMax, below(2) ? above_zero(40) : 0);
		}
	}

	// What each kind of joint has of its own, up to 61 numbers
	enum { own = 61, measures = 10 };
	void write_joints(Out to) const
	{
		for (dxJoint* j : joints)
		{
			const int type = api.dJointGetType(j);
			const float* from = (const float*)((const char*)j + sizeof(dxJoint));
			const int count = type == dJointTypeBall || type == dJointTypeFixed ? 8 : type == dJointTypeHinge ? 31 : type == dJointTypeSlider ? 23
				: type == dJointTypeHinge2 ? 50 : type == dJointTypeAMotor ? 61 : type == dJointTypeContact ? 32 : 0;
			for (int k = 0; k < own; ++k) to[k] = k < count && !(type == dJointTypeContact && k == 1) ? from[k] : 0; // 1: a gap
			to += own;
		}
	}
	void measure(Out to) const
	{
		for (dxJoint* j : joints)
		{
			for (int k = 0; k < measures; ++k) to[k] = 0;
			switch (api.dJointGetType(j))
			{
			case dJointTypeBall: api.dJointGetBallAnchor(j, to); break;
			case dJointTypeHinge:
				api.dJointGetHingeAnchor(j, to), api.dJointGetHingeAxis(j, to + 3);
				to[6] = api.dJointGetHingeAngle(j), to[7] = api.dJointGetHingeAngleRate(j);
				break;
			case dJointTypeSlider:
				api.dJointGetSliderAxis(j, to);
				to[3] = api.dJointGetSliderPosition(j), to[4] = api.dJointGetSliderPositionRate(j);
				break;
			case dJointTypeHinge2:
				api.dJointGetHinge2Axis1(j, to), api.dJointGetHinge2Axis2(j, to + 3);
				to[6] = api.dJointGetHinge2Angle1(j), to[7] = api.dJointGetHinge2Angle1Rate(j), to[8] = api.dJointGetHinge2Angle2Rate(j);
				break;
			case dJointTypeAMotor:
				for (int k = 0; k < 3; ++k) api.dJointGetAMotorAxis(j, k, to + 3 * k);
				for (int k = 0; k < 3; ++k) to[9] = to[9] * 3 + api.dJointGetAMotorAngle(j, k);
			}
			to += measures;
		}
	}

	int count() const { return int(bodies.size() * 39 + joints.size() * (23 + own)) + 2; }
	void write(Out to) const
	{
		const auto put = [&](const float* from, int count) { memcpy(to, from, count * sizeof(float)), to += count; };
		for (size_t i = 0; i < bodies.size(); ++i)
		{
			const dxBody& b = *bodies[i];
			put(b.pos, 4), put(b.q, 4), put(b.R, 12), put(b.lvel, 4), put(b.avel, 4), put(b.facc, 4), put(b.tacc, 4);
			*to++ = float(b.tag);
			*to++ = float(shapes[2 * i]->gflags), *to++ = float(shapes[2 * i + 1]->gflags);
		}
		for (size_t i = 0; i < joints.size(); ++i)
		{
			const dJointFeedback& f = feedback[i];
			put(joints[i]->lambda, 6), put(f.f1, 4), put(f.t1, 4), put(f.f2, 4), put(f.t2, 4);
			*to++ = float(joints[i]->tag);
		}
		*to++ = g_messages_said, *to++ = g_message;
		write_joints(to);
	}
};

void one_run()
{
	const int nb = 1 + below(below(4) ? 4 : 14), nj = below(3) ? below(2 * nb + 3) : below(4 * nb);
	const u64 state = g_state;
	Group a(then_api, nb, nj);
	g_state = state;
	Group b(now_api, nb, nj);

	if (nj)
	{
		std::vector<float> none(nj * Group::own);
		compare(SET_UP, type_name[SET_UP], none.data(), nj * Group::own, [&](Out r) { a.write_joints(r); }, [&](Out r) { b.write_joints(r); });
	}

	const float h = below(4) ? 0.01f : below(2) ? 0.02f : 0.001f + unit() * 0.05f;
	const int steps = 1 + below(3);
	for (int i = 0; i < steps; ++i)
	{
		if (i)
		{
			const u64 state = g_state;
			a.change();
			g_state = state;
			b.change();
		}
		std::vector<float> before(a.count());
		a.write(before.data());
		const int type = below(8) == 0 ? ONE_BODY : below(2) ? EXACT : QUICK;
		const int which = below(nb);
		const u64 found = g_differ;
		const auto run = [&](Group& g, Out to)
		{
			g_messages_said = g_message = 0;
			for (dxGeom* s : g.shapes) s->gflags &= ~(GEOM_DIRTY | GEOM_AABB_BAD);
			if (type == EXACT) g.api.dWorldStep(g.world, h);
			else if (type == QUICK) g.api.dWorldQuickStep(g.world, h);
			else g.api.dxStepBody(g.bodies[which], h);
			g.write(to);
		};
		compare(type, type_name[type], before.data(), int(before.size()), [&](Out r) { run(a, r); }, [&](Out r) { run(b, r); });
		if (g_differ != found) return;
		if (nj)
		{
			std::vector<float> none(nj * Group::measures);
			compare(MEASURED, type_name[MEASURED], none.data(), nj * Group::measures, [&](Out r) { a.measure(r); }, [&](Out r) { b.measure(r); });
		}
	}
}
#include "rig_main.h"

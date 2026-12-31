// Whole objects and what the game does with them, for one side of the comparison: side.cpp
#pragma once
#include "DisablingParams.cpp"
#ifdef THEN
#include "PHDisabling.cpp"
#include "PHInterpolation.cpp"
#include "PHElementNetState.cpp"
#include "PHJointDestroyInfo.cpp"
#include "PHFracture.cpp"
#include "PHShellSplitter.cpp"
#endif
#include "PHElement.cpp"
#include "PHJoint.cpp"
#include "PHShell.cpp"
#ifdef THEN
#include "PHShellActivate.cpp"
#include "PHShellNetState.cpp"
#include "ShellHit.cpp"
#endif
#ifdef THEN
#include "PHSplitedShell.cpp"
#endif
#include "PhysicsShell.cpp"
#include "PhysicsShellAnimator.cpp"

#ifndef THEN // one class now where there were two
using CPHShell = CPhysicsShell;
using CPHElement = CPhysicsElement;
#endif

CRandom Random;
Fmatrix Fidentity = Fmatrix().identity();
float ph_console::phBreakCommonFactor = 0.01f;
float ph_console::phRigidBreakWeaponFactor = 1.f;

// ---- the things that have objects ----

// Shapes that have left with a part are not its fast ones any more. The C++ kept them, a crash once they were gone.
static void forget_traced(CPhysicsShell& s)
{
#ifdef THEN
	auto& all = static_cast<CPHShell&>(s).MoveStorage()->m_trace_geometries;
	const auto stays = [&](CODEGeom* g)
	{
		for (CPHElement* e : static_cast<CPHShell&>(s).Elements()) for (u16 i = 0; i < e->numberOfGeoms(); ++i) if (e->Geom(i) == g) return true;
		return false;
	};
	all.erase(std::remove_if(all.begin(), all.end(), [&](CODEGeom* g) { return !stays(g); }), all.end());
#endif
}

// Whether the bones keep what the animation says
static void overwrite_bones(CPhysicsShell& s, bool is)
{
	for (u16 i = 0; i < s.get_ElementsNumber(); ++i) s.PKinematics()->LL_GetBoneInstance(s.get_ElementByStoreOrder(i)->m_SelfID).set_callback_overwrite(is);
}

// Any setting of a joint, also while it is active, and what it says about itself
static void set_any(CPhysicsJoint& j)
{
	const int axes = int(std::min<u32>(j.GetAxesNumber(), 3)); // it says five for some, but may do anything for the last two
	if (!axes) return;
	const int axis = int(below(axes)), one_or_all = below(3) ? axis : int(below(6)) - 3; // more than it has means its last one
	const int any = j.eType == CPhysicsJoint::full_control ? axis : int(below(4));
	const Fmatrix way = any_pose(0.4f);
	const Fvector to = below(6) ? way.i : Fvector().set(below(2) ? 1.f : -1.f, 0, 0); // along the first axis it is a case of its own
	float x = 0, y = 0;
	switch (below(10))
	{
	case 0: j.SetAnchor(way.c); break;
	case 1: below(2) ? j.SetAnchorVsFirstElement(way.c) : j.SetAnchorVsSecondElement(way.c); break;
	case 2: if (j.bActive) j.SetAxisDir(to, axis); break; // a crash before
	case 3: below(2) ? j.SetAxisDirVsFirstElement(to, axis) : j.SetAxisDirVsSecondElement(to, axis); break;
	case 4: x = span(4), j.SetLimits(x, below(6) ? x + unit() * 4 : x - unit(), any); break;
	case 5: j.SetAxisSDfactors(unit() * 3, unit() * 3, one_or_all); break;
	case 6: j.SetJointSDfactors(unit() * 3, unit() * 3); break;
	case 7: below(8) ? j.SetForce(below(4) ? unit() * 90 : below(2) ? -1.f : 0.f, one_or_all) : j.SetForce(nanf(""), axis); break;
	case 8: j.SetVelocity(span(5), one_or_all); break;
	default: if (j.bActive) j.SetJointFudgefactorActive(unit()); break;
	}
	j.GetJointSDfactors(x, y), put(x), put(y), j.GetAxisSDfactors(x, y, any), put(x), put(y);
	Fvector v;
}

struct Body;
static std::vector<Body*> g_bodies;
static void (*g_let_go)(Body&); // of the rig for characters: nobody carries it any longer
static SAllDDOParams g_rest; // of the config files

static ICollisionDamageReceiver* g_receiver; // told about crashes, if any
struct Holder : IPhysicsShellHolder, CObject
{
	int id;
	Fmatrix place;
	CPhysicsShell* shell = 0;
	IKinematics model;
	bool is_carried = false;

	Fmatrix& ObjectXFORM() override { return place; }
	Fvector& ObjectPosition() { return place.c; }
	LPCSTR ObjectName() const override { return ""; }
	LPCSTR ObjectNameVisual() const override { return ""; }
	LPCSTR ObjectNameSect() const override { return ""; }
	bool ObjectGetDestroy() const override { return false; }
	ICollisionHitCallback* ObjectGetCollisionHitCallback() override { return 0; }
	u16 ObjectID() const override { return u16(id); }
	ICollisionForm* ObjectCollisionModel() override { return 0; }
	IKinematics* ObjectKinematics() override { return &model; }
	IDamageSource* ObjectCastIDamageSource() override { return 0; }
	void ObjectProcessingDeactivate() override { note(50, {float(id)}); }
	void ObjectProcessingActivate() override { note(51, {float(id)}); }
	void ObjectSpatialMove() override { note(52, {float(id)}); }
	CPhysicsShell*& ObjectPPhysicsShell() override { return shell; }
	CPhysicsShell* PPhysicsShell() const { return shell; }
	std::string* cName() const { static std::string none; return &none; }
	void enable_notificate() override { note(53, {float(id)}); }
	bool has_parent_object() override { return is_carried; }
	void on_physics_disable() override { note(54, {float(id)}); }
	IPHCapture* PHCapture() override { return 0; }
	bool IsInventoryItem() override { return false; }
	bool IsActor() override { return false; }
	bool IsStalker() override { return false; }
	void HideAllWeapons(bool) override {}
	void MovementCollisionEnable(bool) override {}
	CPHSoundPlayer* ObjectPhSoundPlayer() override { return 0; }
	ICollisionDamageReceiver* ObjectPhCollisionDamageReceiver() override { return g_receiver; }
	void BonceDamagerCallback(float&) override {}
};

static void touches_level(CDB::TRI* t, dContactGeom* c) { note(60, {float(t->material), c->depth}); }
static void touches_object(bool& does, bool first, dContact& c, SGameMtl* a, SGameMtl* b)
{
	note(61, {float(does), float(first), c.geom.depth, float(a->ID), float(b->ID)});
	if (!below(6)) does = false;
}
#include "physics_everybody.h"
struct Everybody : RigEverybody
{
	void update_step() override; // writes the speeds, so that the step that makes a difference shows
	void phys_shell_relcase(CPhysicsShell*) override { note(41, {}); }
} g_everybody;

// A model of up to nine bones. Bones come after those they hang on, as in the game's files.
static void any_model(IKinematics& k)
{
	memset((void*)k.bones, 0, sizeof k.bones);
	const int count = 1 + (below(4) ? below(MOST_BONES) : 0);
	const bool is_chain = below(2), breaks = below(2);
	k.data.resize(count);
	k.visible = (u64(1) << count) - 1;
	k.root = 0;
	k.box.set(-0.3f, -0.2f, -0.4f, 0.3f, 0.4f, 0.2f);
	for (int i = 0; i < count; ++i)
	{
		CBoneData& b = k.data[i];
		b.id = u16(i), b.game_mtl_idx = u16(i % 8);
		b.parent = i ? u16(is_chain ? i - 1 : below(i)) : u16(BI_NONE);
		if (i) k.data[b.parent].children.push_back(&b);
		b.bind_transform = any_pose(i ? 0.5f : 0.1f);
		if (!below(4)) b.bind_transform.identity();
		b.shape = any_shape();
		b.shape.flags.set(SBoneShape::sfNoPhysics, FALSE);
		if (i && !below(8)) b.shape.type = SBoneShape::stNone;
		if (i && !below(12)) b.shape.flags.set(SBoneShape::sfNoPhysics, TRUE);
		b.obb.m_rotate.identity(), b.obb.m_translate.set(0, 0, 0), b.obb.m_halfsize.set(0.1f, 0.2f, 0.3f);
		b.center_of_mass.set(span(0.2f), span(0.2f), span(0.2f));
		b.mass = 0.5f + unit() * 30;
		SJointIKData& j = b.IK_data;
		static const EJointType types[] = {jtRigid, jtRigid, jtCloth, jtJoint, jtJoint, jtJoint, jtWheel, jtSlider};
		j.type = types[below(8)];
		for (SJointLimit& l : j.limits)
		{
			const float a = span(2.5f), c = span(2.5f);
			l.limit.set(std::min(a, c), below(5) ? std::max(a, c) : std::min(a, c));
			l.spring_factor = below(3) ? 1.f : unit() * 4, l.damping_factor = below(3) ? 1.f : unit() * 4;
		}
		j.spring_factor = below(3) ? 1.f : unit() * 4, j.damping_factor = below(3) ? 1.f : unit() * 4;
		j.friction = unit() * 50;
		j.ik_flags.set(SJointIKData::flBreakable, breaks && i && below(2));
		const float strength = below(2) ? 1.f : powf(10.f, -unit() * 4);
		j.break_force = unit() * 4000 * strength, j.break_torque = unit() * 1000 * strength;
		if (!below(3)) j.break_torque *= 1e-7f; // the game multiplies it with that
		if (!below(3)) (below(2) ? j.break_force : j.break_torque) = 1e30f; // only the other one counts
		if (i && !below(15)) k.visible &= ~(u64(1) << i);
		k.animated[i] = b.bind_transform;
		k.bones[i].mTransformHidden = any_pose(0.3f);
	}
	k.CalculateBones(TRUE);
}

struct Body : Holder
{
	bool is_broken = false; // its joints may lead to shapes of the other half, a crash once that was gone
	Body() { id = int(g_bodies.size()), place = any_pose(3), place.c.y = 0.3f + unit() * 2, g_bodies.push_back(this); }

	void make()
	{
		any_model(model);
		const bool sleeps = !below(5);
		const int how = below(12);
		put(float(how));
#ifdef WHO
		printf("how %d\n", how);
#endif
		switch (how)
		{
		case 0: shell = P_build_Shell(this, sleeps, (LPCSTR)(below(2) ? "0" : 0)); break;
		case 1:
		{
			U16Vec fixed;
			for (u16 i = 0; i < model.LL_BoneCount(); ++i) if (!below(4)) fixed.push_back(i);
			shell = P_build_Shell(this, sleeps, fixed);
			break;
		}
		case 2: shell = P_build_SimpleShell(this, 1 + unit() * 50, sleeps), shell->get_ElementByStoreOrder(0)->m_SelfID = 0; break; // it had none
		case 3: shell = by_hand(), start(sleeps); break;
		case 4:
			shell = P_create_Shell();
			shell->preBuild_FromKinematics(&model);
			shell->set_PhysicsRefObject(this), shell->mXFORM.set(place);
			shell->Build(sleeps);
			shell->RunSimulation();
			shell->set_Kinematics(&model), shell->SetCallbacks();
			break;
		case 5: case 6: case 7:
			shell = below(3) ? P_create_Shell() : P_create_splited_Shell();
			shell->build_FromKinematics(&model);
			shell->set_PhysicsRefObject(this);
			start(sleeps);
			break;
		default: shell = P_build_Shell(this, sleeps, 0, !below(5)); shell->set_Kinematics(&model);
		}
		if (!below(3)) shell->set_DisableParams(g_rest);
		if (!below(4)) shell->set_ContactCallback(touches_level);
		if (!below(4)) shell->set_ObjectContactCallback(touches_object);
		if (!below(4)) shell->SetPrefereExactIntegration();
	}
	void loosen()
	{
		// Most joints of things that are fixed were a crash
		for (u16 i = 0; i < shell->get_JointsNumber(); ++i)
		{
			CPhysicsJoint& j = *shell->get_JointByStoreOrder(i);
			CPhysicsElement &one = *j.PFirst_element(), &two = *j.PSecond_element();
			if (j.eType > CPhysicsJoint::hinge || (one.isFixed() && two.isFixed())) one.ReleaseFixed(), two.ReleaseFixed();
		}
	}
	void start(bool sleeps)
	{
		loosen();
		Fmatrix there = place;
		there.c.add(Fvector().set(span(0.3f), span(0.3f), span(0.3f)));
		switch (below(3))
		{
		case 0: shell->Activate(place, Fvector().set(span(5), span(5), span(5)), Fvector().set(span(5), span(5), span(5)), sleeps); break;
		case 1: shell->Activate(place, unit() * 0.1f, there, sleeps); break;
		default: shell->mXFORM.set(place), shell->Activate(sleeps);
		}
	}
	// As the engine makes those without a model of their own
	CPhysicsShell* by_hand()
	{
		CPhysicsShell* s = P_create_Shell();
		CPhysicsElement* before = 0;
		for (int i = 0, count = 1 + below(4); i < count; ++i)
		{
			CPhysicsElement* e = P_create_Element();
			const Fmatrix at = any_pose(0.6f);
			e->mXFORM.set(at);
			for (int n = count > 1 || below(4) ? 1 + below(3) : 0; n--;) // one without shapes is fixed, and with joints that was a crash
			{
				const SBoneShape shape = any_shape();
				switch (below(4))
				{
				case 0: e->add_Box(shape.box); break;
				case 1: e->add_Sphere(shape.sphere); break;
				case 2: e->add_Cylinder(shape.cylinder); break;
				default: e->add_Shape(shape, any_pose(0.3f));
				}
			}
			switch (below(4))
			{
			case 0: e->setMass(1 + unit() * 40); break;
			case 1: e->setDensity(100 + unit() * 900); break;
			case 2: e->setMassMC(1 + unit() * 40, Fvector().set(span(0.2f), span(0.2f), span(0.2f))); break;
			default: e->setDensityMC(100 + unit() * 900, Fvector().set(span(0.2f), span(0.2f), span(0.2f)));
			}
			e->m_SelfID = u16(i), e->SetMaterial(u16(below(8)));
			e->set_ParentElement(before);
			s->add_Element(e);
			if (before)
			{
				CPhysicsJoint* j = P_create_Joint(CPhysicsJoint::enumType(below(5)), before, e);
				if (below(2)) j->SetAnchorVsSecondElement(span(0.3f), span(0.3f), span(0.3f)); else j->SetAnchorVsFirstElement(span(0.3f), span(0.3f), span(0.3f));
				for (int axis = 0; axis < j->GetAxesNumber(); ++axis)
				{
					const Fmatrix way = any_pose(0);
					if (below(2)) j->SetAxisDirVsSecondElement(way.i, axis); else j->SetAxisDirVsFirstElement(way.i, axis);
					j->SetLimits(-unit() * 2, unit() * 2, axis);
				}
				if (!below(3)) j->SetForceAndVelocity(unit() * 100, span(2));
				if (below(2)) for (int n = 6; n--;) set_any(*j);
				j->SetBoneID(u16(i));
				s->add_Joint(j);
			}
			before = e;
		}
		s->set_PhysicsRefObject(this);
		return s;
	}
	// A body can lead to what slowed it down long ago, which is that of another body by now, or of one that is gone
	static void forget_effectors()
	{
		for (Body* b : g_bodies) if (b->shell && b->shell->isActive()) for (CPHElement* e : b->shell->Elements()) dBodySetData(e->get_body(), 0);
	}
	void end()
	{
		if (!shell) return;
		forget_effectors();
		shell->Deactivate();
		shell->ZeroCallbacks();
		xr_delete(shell);
	}

	// As the game does with what has broken off: CPHSkeleton::PHSplit and UnsplitSingle
	void split()
	{
		if (!shell || !shell->isFractured() || !_valid(shell->mXFORM)) return; // the old C++ stops at one that is nowhere,
		for (u16 i = 0; i < shell->get_ElementsNumber(); ++i) // or gets there while it splits
		{
			Fmatrix at;
			shell->get_ElementByStoreOrder(i)->GetGlobalTransformDynamic(&at);
			if (!_valid(at)) return;
		}
		loosen();
		PHSHELL_PAIR_VECTOR parts;
		shell->SplitProcess(parts);
		forget_traced(*shell);
		note(70, {float(id), float(parts.size())});
		for (auto& part : parts)
		{
			Body* other = new Body;
			is_broken = other->is_broken = true;
			other->shell = part.first;
			part.first->mXFORM.identity(); // nobody has set it
			put(float(part.second));
			IKinematics &from = model, &to = other->model;
			to.data = from.data; // whose children are the bones of the first, which are the same
			memcpy(to.animated, from.animated, sizeof to.animated), memcpy((void*)to.bones, (void*)from.bones, sizeof to.bones);
			to.visible = from.visible, to.box = from.box, to.root = from.root;
			for (CBoneInstance& b : to.bones) b.reset_callback();
			const u64 before = from.visible;
			hide(from, part.second);
			from.CalculateBones(TRUE);
			Flags64 mask;
			mask.assign(before & ~from.visible);
			to.LL_SetBoneRoot(part.second);
			to.LL_SetBonesVisible(mask.flags);
			to.CalculateBones(TRUE);
			part.first->set_Kinematics(&to);
			part.first->ResetCallbacks(part.second, mask);
			part.first->ObjectInRoot().identity();
			put(part.first->isEnabled());
			part.first->set_PhysicsRefObject(other);
		}
	}
	static void hide(IKinematics& k, u16 bone)
	{
		k.visible &= ~(u64(1) << bone);
		for (CBoneData* child : k.data[bone].children) hide(k, child->id);
	}

	int act();
	void write();
};

static Fvector any_vector(float size) { return Fvector().set(span(size), span(size), span(size)); }
static Fvector any_way() { return any_pose(0).k; }
static inline __attribute__((always_inline)) void put(const Fvector& v) { put(&v.x, 3); }
static inline __attribute__((always_inline)) void put(const Fmatrix& m) { put(&m._11, 16); }
static motion_history_state any_history() { return motion_history_state(below(3)); }

int Body::act()
{
	CPhysicsShell& s = *shell;
	CPhysicsElement& e = *s.get_ElementByStoreOrder(u16(below(s.get_ElementsNumber())));
	CPhysicsJoint* j = s.get_JointsNumber() ? s.get_JointByStoreOrder(u16(below(s.get_JointsNumber()))) : 0;
	if (j && !j->GetAxesNumber()) j = 0;
	const u16 bone = u16(e.numberOfGeoms() ? e.geometry(u16(below(e.numberOfGeoms())))->bone_id() : 0);
	const bool is_whole = !below(2);
#define ONE(what) if (is_whole) s.what; else e.what
	const bool active = s.isActive(), has_model = s.PKinematics() != 0;
	const int what = below(78);
	put(float(id)), put(float(what)), put(float(is_whole));
#ifdef WHO
	printf("act %d on %d\n", what, id);
#endif
	if (!active) // carried in a bag
	{
		if (!below(3)) { ONE(setMass(1 + unit() * 30)); return SHAPED; }
		if (!below(4)) { ONE(TransformPosition(any_pose(0.5f), any_history())); }
		place = any_pose(3), place.c.y = 0.3f + unit() * 2;
		return start(!below(4)), MADE;
	}
	switch (what)
	{
	case 0: ONE(applyForce(any_way(), unit() * 3000)); return PUSHED;
	case 1: ONE(applyForce(span(900), span(900), span(900))); return PUSHED;
	case 2: ONE(applyTorque(any_way(), unit() * 100)); return PUSHED;
	case 3: ONE(applyTorque(span(90), span(90), span(90))); return PUSHED;
	case 4: ONE(applyRelForce(any_way(), unit() * 3000)); return PUSHED;
	case 5: ONE(applyRelTorque(any_way(), unit() * 90)); return PUSHED;
	case 6: ONE(applyRelForce(span(900), span(900), span(900))); ONE(applyRelTorque(span(90), span(90), span(90))); return PUSHED;
	case 7: ONE(applyImpulse(any_way(), unit() * 100)); return PUSHED;
	case 8: ONE(setForce(any_vector(900))); return PUSHED;
	case 9: ONE(setTorque(any_vector(90))); return PUSHED;
	case 10: ONE(applyGravityAccel(any_vector(10))); return PUSHED;
	case 11: e.applyImpulseVsMC(any_vector(1), any_way(), unit() * 100); return PUSHED;
	case 12: e.applyImpulseVsGF(place.c, any_way(), unit() * 100); return PUSHED;
	case 13: case 14: if (has_model) s.applyImpulseTrace(any_vector(0.5f), any_way(), unit() * 200, bone); return PUSHED;
	case 15: s.applyImpulseTrace(any_vector(0.5f), any_way(), unit() * 200); return PUSHED;
	case 16: case 17: if (has_model) s.applyHit(any_vector(0.5f), any_way(), unit() * 200, bone, below(3) ? ALife::eHitTypeFireWound : ALife::eHitTypeExplosion); return PUSHED;
	case 18: e.applyImpulseTrace(any_vector(0.5f), any_way(), unit() * 200, bone); return PUSHED;
	case 19: ONE(set_LinearVel(any_vector(12))); return SPEED;
	case 20: ONE(set_AngularVel(any_vector(12))); return SPEED;
	case 21: ONE(SetAirResistance(unit() * 0.01f, unit())); return SPEED;
	case 22: ONE(set_DynamicLimits(1 + unit() * 20, 1 + unit() * 20)); return SPEED;
	case 23: ONE(set_DynamicScales(0.9f + unit() * 0.1f, 0.9f + unit() * 0.1f)); return SPEED;
	case 24: ONE(set_ApplyByGravity(below(2))); return SPEED;
	case 25: static_cast<CPHShell&>(s).CutVelocity(unit() * 5, unit() * 5); return SPEED;
	case 26: case 27: s.TransformPosition(any_pose(0.5f), any_history()); return PLACED;
	case 28: s.SetTransform(any_pose(3), any_history()); return PLACED;
	case 29: s.SetGlTransformDynamic(any_pose(3)); return PLACED;
	case 30: { Fquaternion q; q.set(any_pose(0)), e.setQuaternion(q); return PLACED; }
	case 31: static_cast<CPHElement&>(e).SetGlobalPositionDynamic(any_vector(3)); return PLACED;
	case 32: e.SetTransform(any_pose(3), any_history()); return PLACED;
	case 33: s.SetTransform(any_pose(1), any_history()); return PLACED;
	case 34: e.TransformPosition(any_pose(0.5f), any_history()); return PLACED;
	case 35: below(2) ? s.Enable() : static_cast<CPHElement&>(e).Enable(); return WAKING;
	case 36: s.Disable(); return WAKING;
	case 37: if (!ph_world->IsFreezed()) s.Freeze(); return WAKING;
	case 38: s.UnFreeze(); return WAKING;
	case 39: below(2) ? s.DisableCollision() : s.EnableCollision(); return WAKING;
	case 40:
		if (is_broken) return WAKING;
		for (Body* b : g_bodies) if (b->shell && static_cast<CPHShell*>(b->shell)->IsFreezed()) b->shell->UnFreeze();
		forget_effectors();
		if (g_let_go) g_let_go(*this);
		s.SplitterHolderDeactivate(); // it went on without bodies
		s.Deactivate();
		return WAKING;
	case 41: ONE(set_DisableParams(g_rest)); return WAKING;
	case 42: e.isFixed() ? e.ReleaseFixed() : e.Fix(); return WAKING;
	case 43: s.SetDeadBody(), below(2) ? s.NetInterpolationModeON() : s.NetInterpolationModeOFF(); return WAKING;
	case 44: ONE(setMass(1 + unit() * 50)); return SHAPED;
	case 45: s.setMass1(1 + unit() * 50); return SHAPED;
	case 46: ONE(setDensity(100 + unit() * 900)); return SHAPED;
	case 47: s.SmoothElementsInertia(unit()); return SHAPED;
	case 48: below(2) ? s.setEquelInertiaForEls(*e.getMassTensor()) : s.addEquelInertiaToEls(*e.getMassTensor()); return SHAPED;
	case 49: s.MassAddBox(unit() * 10, Fvector().set(0.1f + unit(), 0.1f + unit(), 0.1f + unit())); return SHAPED;
	case 50: s.SetScale(0.5f + unit()); return SHAPED;
	case 51: e.SetScale(Fvector().set(0.5f + unit(), 0.5f + unit(), 0.5f + unit())); return SHAPED;
	case 52: ONE(SetMaterial(u16(below(8)))); return SHAPED;
	case 53:
		switch (below(5))
		{
		case 0: case 1: s.SetAllGeomTraced(); break;
		case 2: put(float(s.HasTracedGeoms())); break;
		case 3: s.DisableGeomTrace(); break;
		default: s.EnableGeomTrace();
		}
		return SHAPED;
	case 54: e.setMassMC(1 + unit() * 30, any_vector(0.2f)); return SHAPED;
	case 76: case 77: if (j) for (int n = 4; n--;) set_any(*j); return JOINTS;
	case 55: s.set_JointResistance(unit() * 50); return JOINTS;
	case 56: if (j) j->SetForceAndVelocity(unit() * 300, span(5), int(below(j->GetAxesNumber() + 1)) - 1); return JOINTS;
	case 57:
		if (j)
		{
			const int axis = int(below(std::min<u32>(j->GetAxesNumber(), 3))); // it says five for some, but may do anything for the last two
			j->SetLoLimitDynamic(axis, -unit() * 2), j->SetHiLimitDynamic(axis, unit() * 2);
		}
		return JOINTS;
	case 58: if (j) j->SetJointSDfactors(unit() * 3, unit() * 3); return JOINTS;
	case 59: case 60: s.IsBreakingBlocked() ? s.UnblockBreaking() : s.BlockBreaking(); return JOINTS;
	case 61: below(2) ? s.SplitterHolderActivate() : s.SplitterHolderDeactivate(); return JOINTS;
	case 62: if (has_model) model.CalculateBones(TRUE), s.ToAnimBonesPositions(any_history()); return ANIMATED;
	case 63: case 64:
		if (has_model)
		{
			for (int i = 0; i < model.LL_BoneCount(); ++i) if (below(2)) model.animated[i].mulB_43(any_pose(0.05f));
			overwrite_bones(s, false);
			model.CalculateBones(TRUE);
			put(s.AnimToVelocityState(0.01f + unit() * 0.05f, 5 + unit() * 50, 5 + unit() * 50));
			overwrite_bones(s, below(2));
		}
		return ANIMATED;
	case 65: if (has_model) s.EnabledCallbacks(below(2)); return ANIMATED;
	case 66: s.SetAnimated(below(2)), s.SetIgnoreAnimated(); return ANIMATED;
	case 67:
		if (has_model) // whichever bone: also one without a part, or that is not seen
		{
			const u16 any = u16(below(model.LL_BoneCount()));
			u16 top = any;
			while (top != model.root && top != BI_NONE) top = model.data[top].parent;
			// The C++ looks at bone 65535 on the way up from one that is not below the root.
			CPhysicsElement* const found[2] = {s.get_Element(any), any && top == BI_NONE ? 0 : s.get_PhysicsParrentElement(any)};
			for (CPhysicsElement* one : found) put(float(one ? one->m_SelfID : -1));
			CPhysicsJoint* of = s.get_Joint(any);
			put(float(of ? of->BoneID() : -1)), put(float(s.get_GeomByID(any) != 0));
		}
		return ANIMATED;
	case 68:
		if (has_model && !s.PPhysicsShellAnimator() && !s.isBreakable() && !s.IsBreakingBlocked())
		{
			const CInifile ini = {!below(2)};
			s.CreateShellAnimator(&ini, "");
		}
		return ANIMATED;
	case 69: if (s.PPhysicsShellAnimator()) s.AnimatorOnFrame(below(2)); return ANIMATED;
	case 70: case 71:
		for (u16 i = 0; i < s.get_ElementsNumber(); ++i)
		{
			SPHNetState state;
			memset((void*)&state, 0, sizeof state);
			CPHSynchronize& sync = *s.get_ElementSync(i);
			sync.get_State(state);
			state.previous_position = state.position, state.previous_quaternion = state.quaternion;
			if (below(2)) state.position.add(any_vector(0.3f)), state.linear_vel = any_vector(3);
			if (!below(3)) state.enabled = below(2);
			sync.set_State(state);
		}
		return SAVED;
	case 73:
		if (!static_cast<CPHShell&>(s).IsFreezed()) s.PureStep(0.01f);
		for (Body* b : g_bodies) if (b->shell) static_cast<CPHShell*>(b->shell)->Island().Unmerge(); // as in ../physics_world
		return STEPPED;
	case 74: s.CollideAll(); static_cast<CPHShell&>(s).Island().Unmerge(); return STEPPED;
	default:
		{
			Fvector v, w;
			float a, b;
			e.GetPointVel(v, any_vector(1)), put(v);
			ONE(get_Extensions(any_way(), unit(), a, b)); put(a), put(b);
			if (is_whole) get_box(&s, s.mXFORM, v, w); else e.get_Box(v, w); put(v), put(w);
			e.get_MaxAreaDir(v), put(v), put(e.getRadius());
			if (CPhysicsElement* near_it = s.NearestToPoint(any_vector(3))) put(float(((CPHElement*)near_it)->m_SelfID));
			return ASKED;
		}
	}
}

void Body::write()
{
	put(-2);
	if (!shell) return;
	CPHShell& s = static_cast<CPHShell&>(*shell);
	put(float(s.isActive() | s.isFullActive() << 1 | s.isEnabled() << 2 | s.IsFreezed() << 3 | s.isBreakable() << 4 | s.isFractured() << 5 | s.HasTracedGeoms() << 6));
	put(s.mXFORM), put(s.ObjectInRoot()), put(s.getMass()), put(s.getVolume());
	put(float(s.Island().nb)), put(float(s.Island().nj)), put(float(s.collide_class_bits().flags)), put(float(s.collide_bits()));
	put(s.SpatialComponent->spatial.sphere.P), put(s.SpatialComponent->spatial.sphere.R);
	for (u16 i = 0; i < s.get_ElementsNumber(); ++i)
	{
		CPHElement& e = *static_cast<CPHElement*>(s.get_ElementByStoreOrder(i));
		put(e.mXFORM), put(float(e.m_SelfID)), put(e.getMassTensor()->mass), put(e.getMassTensor()->I, 12), put(e.getMassTensor()->c, 3);
		put(e.local_mass_Center()), put(e.getVolume()), put(float(e.numberOfGeoms()));
		put(float(e.isActive() | e.isFullActive() << 1 | e.isFixed() << 2 | e.isBreakable() << 3));
		for (u16 g = 0; g < e.numberOfGeoms(); ++g)
		{
			CODEGeom& geom = *e.geometry(g);
			put(float(geom.bone_id()));
			if (dGeomID id = e.isActive() ? geom.geom() : 0) put(dGeomGetPosition(id), 3), put(dGeomGetRotation(id), 11);
		}
		if (!e.isActive()) continue;
		dBodyID b = e.get_body();
#ifdef WHO
		printf("bb %d.%d fixed%d frozen%d active%d force %g awake%d nb%d steps%d\n", id, i, e.isFixed(), s.IsFreezed(), ((CPHObject&)s).is_active(), dBodyGetForce(b)[0], dBodyIsEnabled(b), s.Island().nb, (int)ph_world->StepsNum());
#endif
		put(dBodyGetPosition(b), 3), put(dBodyGetQuaternion(b), 4), put(dBodyGetLinearVel(b), 3), put(dBodyGetAngularVel(b), 3), put(dBodyGetForce(b), 3);
		put(dBodyGetTorque(b), 3), put(float(dBodyIsEnabled(b) | dBodyGetGravityMode(b) << 1));
		Fvector v;
		float x, y;
		e.get_LinearVel(v), put(v), e.get_AngularVel(v), put(v), e.InterpolateGlobalPosition(&v), put(v), e.GetAirResistance(x, y), put(x), put(y);
		SPHNetState state;
		memset((void*)&state, 0, sizeof state);
		s.get_ElementSync(i)->get_State(state);
		put(state.position), put(state.previous_position), put(&state.quaternion.x, 4), put(&state.previous_quaternion.x, 4), put(state.linear_vel), put(state.enabled);
		Fmatrix m;
		e.InterpolateGlobalTransform(&m), put(m), e.GetGlobalTransformDynamic(&m), put(m);
	}
	for (u16 i = 0; i < s.get_JointsNumber(); ++i)
	{
		CPhysicsJoint& j = *s.get_JointByStoreOrder(i);
		put(float(j.BoneID())), put(float(j.isBreakable())), put(float(j.eType));
		put(float(((CPHElement*)j.PFirst_element())->m_SelfID)), put(float(((CPHElement*)j.PSecond_element())->m_SelfID));
		for (int axis = 0; axis < std::min<int>(j.GetAxesNumber(), 3); ++axis) // the ODE as it was reads past the end for more
		{
			float x, y;
			j.GetLimits(x, y, axis), put(x), put(y), j.GetMaxForceAndVelocity(x, y, axis), put(x), put(y);
			if (!s.isActive()) continue;
			Fvector v = {0, 0, 0};
#ifdef WHO
			printf("joint %d axis %d kind %d\n", i, axis, j.eType);
#endif
			put(j.GetAxisAngle(axis)), put(j.eType == CPhysicsJoint::hinge || j.eType == CPhysicsJoint::hinge2 ? j.GetAxisAngleRate(axis) : 0), j.GetAxisDirDynamic(axis, v), put(v);
			if (!axis && j.eType != CPhysicsJoint::hinge2 && j.eType != CPhysicsJoint::slider) j.GetAnchorDynamic(v), put(v);
		}
	}
	for (int i = 0; i < model.LL_BoneCount(); ++i)
	{
		CBoneInstance& b = model.bones[i];
		put(b.mTransform), put(float((b.callback() != 0) | (b.callback_overwrite() != 0) << 1 | (b.callback_param() != 0) << 2)), put(float(b.callback_type()));
	}
}

static void write()
{
	put(-1), put(float(ph_world->StepsNum()));
	for (Body* b : g_bodies) b->write();
}

// A body outside of the world that is shaken and pushed until it rests, as those of objects seldom are
#ifdef THEN
struct Rests : CPHDisablingFull
{
	dBodyID body;
	bool stops;
	dBodyID get_body() override { return body; }
	void Disable() override { stops = true; }
	void ReEnable() override {}
	void begin(dBodyID b) { body = b, CPHDisablingTranslational::Reinit(); }
	bool step() { return stops = false, Disabling(), stops; }
};
#else
extern "C" void xr_rs_ph_rest_start(XrRsPhRest* rest, dBodyID body);
extern "C" bool xr_rs_ph_rest_step(XrRsPhRest* rest, dBodyID body);
struct Rests
{
	XrRsPhRest rest;
	dBodyID body;
	Rests() { CPhysicsElement* e = P_create_Element(); rest = ((CPHElement*)e)->m_part.rest; xr_delete(e); }
	void begin(dBodyID b) { body = b, xr_rs_ph_rest_start(&rest, body); }
	bool step() { return xr_rs_ph_rest_step(&rest, body); }
};
#endif
struct Shaken
{
	Rests rests;
	dBodyID body = dBodyCreate(0);
	float shake = 0;
	Shaken() { if (below(2)) dBodyDisable(body); rests.begin(body); }
	~Shaken() { dBodyDestroy(body); }
	void look()
	{
		if (!below(12)) shake = below(3) ? powf(10.f, span(3) - 3) : 0;
		const float* p = dBodyGetPosition(body);
		dBodySetPosition(body, p[0] + span(shake), p[1] + span(shake), p[2] + span(shake));
		dBodySetLinearVel(body, span(shake), span(shake), span(shake)), dBodySetAngularVel(body, span(shake), span(shake), span(shake));
		if (!below(20)) dBodySetForce(body, span(1), span(1), span(1)); else dBodySetForce(body, 0, 0, 0);
		if (!below(20)) dBodySetTorque(body, span(1), span(1), span(1)); else dBodySetTorque(body, 0, 0, 0);
		if (!below(6)) dBodyEnable(body);
		put(rests.step());
		if (!below(5)) put(rests.step());
	}
};
static Shaken* g_shaken;
static void (*g_each_step)(); // of the rig for characters

void Everybody::update_step()
{
	note(40, {});
	if (g_shaken) g_shaken->look();
	if (g_each_step) g_each_step();
	for (Body* b : g_bodies)
		if (b->shell && b->shell->isActive())
			for (CPHElement* e : b->shell->Elements())
			{
				const dBodyID body = e->get_body();
#ifdef WHO
				printf("  s bb %d force %g data %d awake%d active%d v %g\n", b->id, dBodyGetForce(body)[0], dBodyGetData(body) != 0, dBodyIsEnabled(body), ((CPHObject&)(CPHShell&)*b->shell).is_active(), dBodyGetLinearVel(body)[1]);
#endif
				put(dBodyGetPosition(body), 3), put(dBodyGetLinearVel(body), 3), put(dBodyGetAngularVel(body), 3), put(float(dBodyIsEnabled(body)));
			}
}

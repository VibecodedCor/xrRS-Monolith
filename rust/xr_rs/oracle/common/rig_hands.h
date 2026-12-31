#pragma once
// What Rust does with the bodies of things (rust/xr_rs/src/physics/hands.rs), done with the made-up shells, parts and joints of a rig: what C++
// did when Rust asked it. A rig names what it needs, as only that has to compile:
//     HAND(wake) HAND(speed)
// and with HAND_BY what it does itself.
#ifdef XR_USE_RUST
#include <cstring>
extern "C" void xr_rs_ph_rig_hand(const char* name, const void* act);
struct XrRsGrip { float spring, damping, friction; }; // of a wheel
extern "C" void xr_rs_ph_rig_grip(const XrRsGrip& grip, float& friction, float& softness);

class CPhysicsElement;
class CPhysicsJoint;
class CODEGeom;
template <class S, class E, class J>
struct RigHands
{
	// ---- a shell
	static bool is_active(S* s) { return s->isActive(); }
	static bool is_full_active(S* s) { return s->isFullActive(); }
	static bool is_awake(S* s) { return s->isEnabled(); }
	static bool is_fractured(S* s) { return s->isFractured(); }
	static void wake(S* s, bool on) { on ? s->Enable() : s->Disable(); }
	static void collide(S* s, bool on) { on ? s->EnableCollision() : s->DisableCollision(); }
	static Fmatrix* frame(S* s) { return &s->mXFORM; }
	static void place(S* s, Fmatrix& place) { s->GetGlobalTransformDynamic(&place); }
	static void shown(S* s, Fmatrix& place) { s->InterpolateGlobalTransform(&place); }
	static void put(S* s, const Fmatrix& place) { s->SetGlTransformDynamic(place); }
	static void bounds(S* s, const Fmatrix& place, Fvector& size, Fvector& center) { get_box(s, place, size, center); }
	static void activate(S* s, const Fmatrix& from, const Fmatrix& to) { s->Activate(from, 0, to); }
	static void set_scale(S* s, float scale) { s->SetScale(scale); }
	static void stretch(S* s, const Fvector& scale) { s->SetScale(scale); }
	template <class Call> static void hear_touch(S* s, bool on, Call whom) { on ? s->add_ObjectContactCallback(whom) : s->remove_ObjectContactCallback(whom); }
	static void look_around(S* s) { s->CollideAll(); }
	static void lead_bones(S* s, bool on) { s->EnabledCallbacks(on); }
	static void forget_forces(S* s)
	{
		s->setForce(Fvector().set(0, 0, 0));
		s->setTorque(Fvector().set(0, 0, 0));
	}
	static const void* bones_call(S* s) { return (const void*)s->GetBonesCallback(); }
	static void update(S* s) { s->Update(); }
	static void speed(S* s, Fvector& speed) { s->get_LinearVel(speed); }
	static void spin(S* s, Fvector& spin) { s->get_AngularVel(spin); }
	static void set_speed(S* s, const Fvector& speed) { s->set_LinearVel(speed); }
	static void set_spin(S* s, const Fvector& spin) { s->set_AngularVel(spin); }
	static float shell_mass(S* s) { return s->getMass(); }
	static void set_mass(S* s, float mass) { s->setMass(mass); }
	static void share_mass(S* s, float mass) { s->setMass1(mass); }
	static void smooth(S* s, float share) { s->SmoothElementsInertia(share); }
	static void resist_air(S* s, float speed, float turn) { s->SetAirResistance(speed, turn); }
	static void fall(S* s, bool on) { s->set_ApplyByGravity(on); }
	static void stop(S* s)
	{
		const Fvector none = Fvector().set(0, 0, 0);
		s->setTorque(none), s->setForce(none), s->set_LinearVel(none), s->set_AngularVel(none);
	}
	static void hit(S* s, const Fvector& dir, float impulse) { s->applyImpulse(dir, impulse); }
	static void hit_bone(S* s, const Fvector& at, const Fvector& dir, float impulse, u16 bone) { s->applyImpulseTrace(at, dir, impulse, bone); }
	static void force(S* s, const Fvector& v) { s->applyForce(v.x, v.y, v.z); }
	static void torque(S* s, const Fvector& v) { s->applyTorque(v.x, v.y, v.z); }
	static void own_torque(S* s, const Fvector& v) { s->applyRelTorque(v.x, v.y, v.z); }
	static void set_small(S* s) { s->SetSmall(); }
	static void ignore_small(S* s) { s->SetIgnoreSmall(); }
	static void group(S* s, S* with)
	{
		if (!with) s->RegisterToCLGroup(RegisterGroup());
		else if (with->IsGroupObject()) s->RegisterToCLGroup(with->GetCLGroup());
	}
	static u16 part_count(S* s) { return s->get_ElementsNumber(); }
	static E* part(S* s, u16 i) { return s->get_ElementByStoreOrder(i); }
	static E* part_of_bone(S* s, u16 bone) { return s->get_Element(bone); }
	static E* built_part(S* s, u16 bone) { return s->get_BuiltElement(bone); }
	static E* part_above(S* s, u16 bone) { return s->get_PhysicsParrentElement(bone); }
	static J* joint_of_bone(S* s, u16 bone) { return s->get_Joint(bone); }

	// ---- a part
	static bool is_part_active(E* e) { return e->isActive(); }
	static bool is_part_awake(E* e) { return e->isEnabled(); }
	static void wake_part(E* e) { e->Enable(); }
	static Fmatrix* part_frame(E* e) { return &e->mXFORM; }
	static void part_shown(E* e, Fmatrix& place) { e->InterpolateGlobalTransform(&place); }
	static float mass(E* e) { return e->getMass(); }
	static const Fvector* center(E* e)
	{
		static Fvector center;
		center = e->mass_Center();
		return &center;
	}
	static float radius(E* e) { return e->getRadius(); }
	static void reach(E* e, const Fvector& dir, float from, Fvector2& reach) { e->get_Extensions(dir, from, reach.x, reach.y); }
	static void largest_side(E* e, Fvector& side) { e->get_MaxAreaDir(side); }
	static void part_speed(E* e, Fvector& speed) { e->get_LinearVel(speed); }
	static void part_spin(E* e, Fvector& spin) { e->get_AngularVel(spin); }
	static void set_part_speed(E* e, const Fvector& speed) { e->set_LinearVel(speed); }
	static void set_part_spin(E* e, const Fvector& spin) { e->set_AngularVel(spin); }
	static void speed_at(E* e, const Fvector& at, Fvector& speed) { e->GetPointVel(speed, at); }
	static void part_force(E* e, const Fvector& v) { e->applyForce(v.x, v.y, v.z); }
	static void part_own_force(E* e, const Fvector& v) { e->applyRelForce(v.x, v.y, v.z); }
	static void set_part_torque(E* e, const Fvector& v) { e->setTorque(v); }
	static void hit_part(E* e, const Fvector& dir, float impulse) { e->applyImpulse(dir, impulse); }
	static void hit_part_at(E* e, const Fvector& at, const Fvector& dir, float impulse) { e->applyImpulseVsGF(at, dir, impulse); }
	static void hit_part_in(E* e, const Fvector& at, const Fvector& dir, float impulse) { e->applyImpulseTrace(at, dir, impulse, 0); }
	static void start_part(E* e, const Fmatrix& shell_at) { e->Activate(shell_at, false); }
	static void stop_part(E* e) { e->Deactivate(); }
	static u16 bone_of(E* e) { return e->m_SelfID; }
	static const Fvector* own_center(E* e) { return &e->local_mass_Center(); }

	// ---- the solids of a part, by their CODEGeom
	static u16 solid_count(E* e) { return e->numberOfGeoms(); }
	static void* solid(E* e, u16 i) { return e->geometry(i); }
	static void take_solid(E* e, CODEGeom* g) { e->remove_geom(g); }
	static void* solid_face(void* g) { return g; }
	static const Fvector* solid_center(CODEGeom* g) { return &g->local_center(); }
	static void put_solid(CODEGeom* g, const Fvector& to) { dGeomSetPosition(g->geom(), to.x, to.y, to.z); }

	// ---- a joint
	static void tell_when_gone(J* j, J** whom) { j->SetBackRef(whom); }
	static bool is_wheel(J* j) { return j->IsWheelJoint(); }
	static bool is_hinge(J* j) { return j->IsHingeJoint(); }
	static bool is_joint_active(J* j) { return !!j->bActive; }
	static void start_joint(J* j) { j->Activate(); }
	static void stop_joint(J* j) { j->Deactivate(); }
	static E* first_part(J* j) { return j->PFirst_element(); }
	static E* second_part(J* j) { return j->PSecond_element(); }
	static void set_force(J* j, int axis, float force) { j->SetForce(force, axis); }
	static void set_joint_speed(J* j, int axis, float speed) { j->SetVelocity(speed, axis); }
	static void drive(J* j, int axis, float force, float speed) { j->SetForceAndVelocity(force, speed, axis); }
	static void set_end(J* j, bool is_high, float end) { is_high ? j->SetHiLimitDynamic(0, end) : j->SetLoLimitDynamic(0, end); }
	static void limits(J* j, Fvector2& limits) { j->GetLimits(limits.x, limits.y, 0); }
	static void set_limits(J* j, const Fvector2& limits) { j->SetLimits(limits.x, limits.y, 0); }
	static float angle(J* j) { return j->GetAxisAngle(0); }
	static float rate(J* j) { return j->GetAxisAngleRate(1); }
	static void springs(J* j, Fvector2& sd) { j->GetJointSDfactors(sd.x, sd.y); }
	static void set_springs(J* j, const Fvector2& sd) { j->SetJointSDfactors(sd.x, sd.y); }
	static void axis_springs(J* j, Fvector2& sd) { j->GetAxisSDfactors(sd.x, sd.y, 0); }
	static void set_axis_springs(J* j, const Fvector2& sd) { j->SetAxisSDfactors(sd.x, sd.y, 0); }
	static void axis(J* j, int axis, Fvector& dir) { j->GetAxisDirDynamic(axis, dir); }
	static void set_axis(J* j, int axis, const Fvector& dir) { j->SetAxisDir(dir, axis); }
	static void anchor(J* j, Fvector& anchor) { j->GetAnchorDynamic(anchor); }
	static void set_leaving(J* j, float factor) { j->SetJointFudgefactorActive(factor); }
};

#define HAND_BY(a, act) static const bool g_hand_##a = (xr_rs_ph_rig_hand(#a, (const void*)act), true);
#define HAND(a) HAND_BY(a, (RigHands<CPhysicsShell, CPhysicsElement, CPhysicsJoint>::a))
#endif

// People who die the way an animation shows until they meet something, and objects that animations lead.
#include "game.h"
#include "imotion_position.h"
#include "interactive_animation.h"
#include "animation_movement_controller.h"
#include "main.h"
#ifdef XR_USE_RUST
#include "../common/rig_hands.h"
#include "../common/rig_models.h"
#include "xr_rs_follow.h"
HAND(wake) HAND(frame) HAND(shown) HAND(lead_bones) HAND(look_around) HAND(forget_forces)
static void to_bones(CPhysicsShell* s) { s->ToAnimBonesPositions(mh_unspecified); }
HAND_BY(to_bones, to_bones)
static bool follow_bones(CPhysicsShell* s, float seconds, float times) { return s->AnimToVelocityState(seconds, default_l_limit * times, default_w_limit * times); }
HAND_BY(follow_bones, follow_bones)
HAND_BY(hear_touch, (RigHands<CPhysicsShell, CPhysicsElement, CPhysicsJoint>::hear_touch<ObjectContactCallbackFun*>))
MODEL_HAND(bone_count) MODEL_HAND(root) MODEL_HAND(set_root) MODEL_HAND(find) MODEL_HAND(bone_now) MODEL_HAND(show) MODEL_HAND(untie)
MODEL_HAND(tie_of) MODEL_HAND(hold) MODEL_HAND(branch) MODEL_HAND(forget) MODEL_HAND(calculate) MODEL_HAND(on_ready)
MODEL_HAND_BY(set_on_ready, (RigModels<IKinematics, void, IKinematicsAnimated>::set_on_ready<UpdateCallback>))
MODEL_HAND_BY(tie, (RigModels<IKinematics, void, IKinematicsAnimated>::tie_with<CBoneInstance::Fn*>))
MOTION_HAND(step) MOTION_HAND(play_told)
static void tie_as(IKinematics* K, u16 bone, const XrRsTie& tie)
{
	if (tie.call == (void*)anim_bone_fix::callback) note("held again");
	RigModels<IKinematics, void, IKinematicsAnimated>::tie_as(K, bone, tie);
}
MODEL_HAND_BY(tie_as, tie_as)
static IKinematicsAnimated* moves(IKinematics* K) { return dynamic_cast<IKinematicsAnimated*>(K); }
MODEL_HAND_BY(moves, moves)
static void set_instead(IKinematicsAnimated* K, IUpdateTracksCallback* whom) { K->SetUpdateTracksCalback(whom); }
MODEL_HAND_BY(set_instead, set_instead)
static void each_blend(IKinematicsAnimated* K, void (*call)(void*, CBlend*), void* whom) { for (CBlend* b : K->blends) call(whom, b); }
MODEL_HAND_BY(each_blend, each_blend)
static void turned(IKinematicsAnimated* K, CBoneInstance* bone, u16 id, const CBlend* blend, const Fquaternion& turn)
{
	SKeyTable keys;
	K->LL_BuldBoneMatrixDequatize(nullptr, u8(-1), keys);
	for (int i = 0; i < keys.chanel_blend_conts[0]; ++i) if (keys.blends[0][i] == blend) keys.keys[0][i].Q = turn;
	K->LL_BoneMatrixBuild(id, *bone, &Fidentity, keys);
}
MODEL_HAND_BY(turned, turned)
static void set_ended(IKinematicsAnimated* K, IBlendDestroyCallback* whom) { K->SetBlendDestroyCallback(whom); }
MODEL_HAND_BY(set_ended, set_ended)
static void alone_with(IKinematicsAnimated* K, u16 id, CBlend* blend, Fmatrix& out)
{
	SKeyTable keys;
	K->LL_BuldBoneMatrixDequatize(nullptr, u8(1 << 0), keys);
	for (int i = 0; i < keys.chanel_blend_conts[0]; ++i) if (keys.blends[0][i] == blend) keys.keys[0][0] = keys.keys[0][i];
	keys.blends[0][0] = blend;
	keys.chanel_blend_conts[0] = 1;
	const float amount = blend->blendAmount;
	blend->blendAmount = 1;
	CBoneInstance bone = dynamic_cast<IKinematics*>(K)->LL_GetBoneInstance(id);
	K->LL_BoneMatrixBuild(id, bone, &Fidentity, keys);
	out = bone.mTransform;
	blend->blendAmount = amount;
}
MODEL_HAND_BY(alone_with, alone_with)
#endif

Fmatrix Fidentity;
static Fvector place(float r) { return Fvector().set(real(-r, r), real(-r, r), real(-r, r)); }
static Fmatrix pose(float r)
{
	Fmatrix m;
	m.setHPB(real(-3, 3), real(-1.5f, 1.5f), real(-3, 3));
	m.c = place(r);
	if (chance(5)) m.i.mul(real(-2.f, 2.f));
	return m;
}

// The model
static CBlend* new_blend()
{
	auto* b = new CBlend;
	b->timeTotal = chance(5) ? .05f : real(.2f, 4);
	b->timeCurrent = chance(70) ? 0.f : real(0, b->timeTotal);
	b->speed = chance(60) ? 1.f : real(.3f, 2);
	b->blendAmount = chance(20) ? 1.f : real(0, 1);
	b->blend = chance(80) ? CBlend::eAccrue : CBlend::eFalloff;
	b->bone_or_part = chance(80) ? 0 : 1;
	b->goes = place(2);
	b->turns = place(3);
	return b;
}
CBlend* IKinematicsAnimated::PlayCycle(const MotionID&, BOOL, PlayCallback c, void* p)
{
	CBlend* b = new_blend();
	b->bone_or_part = 0;
	b->Callback = c;
	b->CallbackParam = p;
	blends.push_back(b);
	return b;
}
void IKinematicsAnimated::LL_UpdateTracks(float dt, bool, bool)
{
	note("animations by %08x", hx(dt));
	for (auto* b : blends)
	{
		b->timeCurrent += dt * b->speed;
		b->blendAmount = _min(b->blendAmount + dt, b->blendPower);
		if (b->timeCurrent >= b->timeTotal)
		{
			b->timeCurrent = b->timeTotal;
			if (b->Callback) b->Callback(b);
		}
	}
}
void IKinematicsAnimated::LL_BuldBoneMatrixDequatize(const CBoneData*, u8, SKeyTable& t)
{
	for (auto* b : blends)
	{
		const int i = t.chanel_blend_conts[0]++;
		t.blends[0][i] = b;
		Fmatrix m;
		m.setHPB(b->turns.x * b->timeCurrent, b->turns.y * b->timeCurrent, b->turns.z * b->timeCurrent);
		t.keys[0][i].Q.set(m);
		t.keys[0][i].T.mul(b->goes, b->timeCurrent);
	}
}
void IKinematicsAnimated::LL_BoneMatrixBuild(u16, CBoneInstance& bi, const Fmatrix* parent, SKeyTable& t)
{
	bi.mTransform = *parent;
	for (int i = 0; i < t.chanel_blend_conts[0]; ++i)
	{
		const CKey& k = t.keys[0][i];
		note("key %08x %08x %08x %08x", HX3(k.Q), hx(k.Q.w));
		Fmatrix m;
		m.rotation(k.Q);
		m.c.mul(k.T, t.blends[0][i]->blendAmount);
		bi.mTransform.mulB_43(m);
	}
}
void RigModel::CalculateBones(BOOL)
{
	if (!tracks || !(*tracks)(Device.fTimeDelta, *this)) LL_UpdateTracks(Device.fTimeDelta, false, false);
	Bone_Calculate(&data, &Fidentity);
	if (updated) updated(this);
}
void RigModel::Bone_Calculate(CBoneData*, const Fmatrix* parent)
{
	if (!poses[0].overwrite)
	{
		SKeyTable keys;
		LL_BuldBoneMatrixDequatize(&data, u8(-1), keys);
		LL_BoneMatrixBuild(0, poses[0], parent, keys);
	}
	if (poses[0].callback()) poses[0].callback()(&poses[0]);
}
static void was_updated(IKinematics* K) { note("bones are ready, from %d", K->LL_GetBoneRoot()); }
static RigModel* new_model()
{
	auto* m = new RigModel;
	m->poses.resize(4);
	for (auto& p : m->poses) p.mTransform.identity();
	if (chance(70)) m->updated = was_updated;
	if (chance(30)) m->root = 2;
	if (chance(50)) m->poses[3].set_callback(1, anim_bone_fix::callback, new anim_bone_fix{&m->poses[3]});
	for (u32 i = pick(3); i; --i) m->blends.push_back(new_blend());
	return m;
}

// The body
static CPhysicsShellHolder other;
static bool in_wall;
void CPhysicsShell::CollideAll()
{
	if (chance(in_wall ? 35 : 6)) in_wall = !in_wall;
	for (u32 i = in_wall ? 1 + pick(3) : pick(2); i; --i)
	{
		dxGeomUserData a{part.of}, b{chance(20) ? part.of : &other};
		dGeom ga{&a}, gb{&b};
		const bool first = chance(50);
		dContact c{};
		c.geom.g1 = first ? &ga : &gb, c.geom.g2 = first ? &gb : &ga;
		c.geom.depth = chance(10) ? .01f : chance(3) ? .05f : real(0, !in_wall ? .009f : chance(20) ? .12f : .03f);
		bool collides = true;
		if (contact) contact(collides, first, c, nullptr, nullptr);
	}
}
static bool keeps_up;
bool CPhysicsShell::AnimToVelocityState(float dt, float l, float w)
{
	note("speed of the animation in %08x, up to %08x %08x", hx(dt), hx(l), hx(w));
	return keeps_up;
}
CPhysicsShell* P_build_Shell(IPhysicsShellHolder* o, bool, BONE_P_MAP*, bool)
{
	auto* holder = static_cast<CPhysicsShellHolder*>(o);
	auto* s = new CPhysicsShell;
	s->mXFORM = holder->xform;
	s->part.of = holder;
	s->model = holder->shell->model;
	return s;
}
static CPhysicsShellHolder* new_body()
{
	auto* o = new CPhysicsShellHolder;
	o->xform = pose(20);
	o->shell = new CPhysicsShell;
	o->shell->mXFORM = pose(20);
	o->shell->part.of = o;
	o->shell->model = new_model();
	return o;
}

// Where the engine has what the rig looks at
#ifdef XR_USE_RUST
extern "C" float xr_rs_death_left(const XrRsDeath*);
static float left(const imotion_position& m) { return xr_rs_death_left(m.m_rust); }
extern "C" const float* xr_rs_leader_peek(const XrRsLeader*, CBlend** blend);
static CBlend* leading;
static const float* path(const animation_movement_controller& c) { return xr_rs_leader_peek(c.m_rust, &leading); }
#define control_blend(c) (path(*c), leading)
#else
static float left(const imotion_position& m) { return m.time_to_end; }
static const float* path(const animation_movement_controller& c) { return (const float*)&c.m_poses_blending; }
#define control_blend(c) c->m_control_blend
#endif
static float path_time(const animation_movement_controller& c) { return path(c)[14]; }

// The dying
static interactive_motion* dying;
static void new_death()
{
	auto* o = new_body();
	in_wall = chance(10);
	note("dies");
	dying = new imotion_position;
	dying->setup(MotionID(), o->shell, chance(10) ? 0.f : real(-3.2f, 3.2f));
	dying->play();
}

// An animation that is no death but can be blocked
static CPhysicsShellHolder* blocked_body;
static interactive_animation* blocked;

// Who is led
static CPhysicsShellHolder* led;
static animation_movement_controller* leads;
static void new_leader()
{
	led = new_body();
	led->shell->model->root = 0;
	led->shell->model->blends.push_back(new_blend());
	note("is led");
	leads = new animation_movement_controller(&led->xform, chance(40) ? led->xform : pose(20), led->shell->model, led->shell->model->blends.back());
}

void set_up()
{
	Fidentity.identity();
	other.xform.identity();
	Device.fTimeDelta = .03f;
	new_death();
	new_leader();
}

void step()
{
	Device.dwTimeDelta = chance(5) ? 100 + pick(300) : chance(10) ? 20 : 3 + pick(60);
	Device.fTimeDelta = Device.dwTimeDelta / 1000.f;
	keeps_up = chance(90);

	if (!dying->is_enabled() || chance(1)) { destroy(dying); new_death(); }
	if (dying->is_enabled()) dying->update();
	if (auto* m = dynamic_cast<imotion_position*>(dying)) note("left %08x", hx(left(*m)));
	note("led %d", dying->is_enabled());

	if (!blocked)
	{
		blocked_body = new_body();
		CBlend* b = new_blend();
		b->Callback = [](CBlend*) { note("blocked"); };
		blocked = new interactive_animation(blocked_body, b);
		// The game never gets here: the constructor of the base class calls its own create_shell.
		blocked->physics_shell->add_ObjectContactCallback(interactive_animation::contact_callback);
		in_wall = false;
	}
	CBlend* b = blocked->blend;
	if (!blocked->update(blocked_body->xform)) blocked = nullptr;
	note("goes on %d, power %08x", !!blocked, hx(b->blendPower));

	auto* model = led->shell->model;
	model->LL_UpdateTracks(Device.fTimeDelta, false, false);
	if (chance(3)) leads->stop();
	if (control_blend(leads)->timeCurrent >= control_blend(leads)->timeTotal ? chance(40) : chance(4))
	{
		const bool local = chance(70);
		note("another one leads, %d", local);
		model->blends.push_back(new_blend());
		leads->NewBlend(model->blends.back(), pose(20), local);
		if (model->blends.size() > 5) { delete model->blends.front(); model->blends.erase(model->blends.begin()); }
	}
	if (chance(30)) led->xform = pose(20);
	if (chance(5) && path_time(*leads) > 0) control_blend(leads)->timeCurrent = path_time(*leads);
	leads->OnFrame();
	note_pose("led to", led->xform);
	note_pose("from", leads->start_transform());
	std::string text;
	for (int i = 0; i < 15; ++i) { char s[12]; sprintf(s, " %08x", hx(path(*leads)[i])); text += s; }
	note("path%s, starts %d", text.c_str(), leads->IsBlending());
	if (chance(2))
	{
		if (chance(50)) leads->BlendDestroy(*control_blend(leads));
		delete leads;
		new_leader();
	}
}

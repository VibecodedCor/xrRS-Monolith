// A person with two legs who walks, stands and turns on uneven ground, among things and other people.
#include "game.h"
#include "IKLimbsController.h"
#ifdef XR_USE_RUST
#include "xr_rs_legs.h"
#endif
#undef Msg
#include "main.h"
#include "noise.h"

RigDeviceWithCamera DeviceWithCamera;
Fmatrix Fidentity;
extern const float phInfinity = INFINITY;
RigMaterials GMLib;
static RigRender render;
RigRender* Render = &render;
static RigLevel level;
RigLevel* g_pGameLevel = &level;
RigLevel& Level() { return level; }
static CActor player;
CActor* Actor() { return &player; }
extern int ik_allign_free_foot, ik_blend_free_foot, ik_local_blending, ik_collide_blend, ik_shift_object;
extern BOOL print_ik_warnings;

#ifdef XR_USE_RUST
#include "../common/rig_models.h"
MODEL_HAND(bone_count) MODEL_HAND(root) MODEL_HAND(find) MODEL_HAND(bone_name) MODEL_HAND(parent) MODEL_HAND(bone) MODEL_HAND(bone_drawn)
MODEL_HAND(bind) MODEL_HAND(binds) MODEL_HAND(limits) MODEL_HAND(tie_of) MODEL_HAND(tie_as) MODEL_HAND(call) MODEL_HAND(branch) MODEL_HAND(alone)
static IKinematicsAnimated* moves(IKinematics* K) { return dynamic_cast<IKinematicsAnimated*>(K); }
MODEL_HAND_BY(moves, moves) MODEL_HAND(settings)
MODEL_HAND_BY(tie, (RigModels<IKinematics, IRenderVisual, IKinematicsAnimated>::tie_with<CBoneInstance::Fn*>))
MODEL_HAND_BY(corners, (RigModels<IKinematics, IRenderVisual, IKinematicsAnimated>::corners_by<SEnumVerticesCallback>))
MOTION_HAND(has_motion) MOTION_HAND(stands) MOTION_HAND(marked_feet) MOTION_HAND(marks) MOTION_HAND(motion_name)
MOTION_HAND(has_blend) MOTION_HAND(blend_count) MOTION_HAND(blend)
static bool go_on_alone(CBlend* blend, float dt) { return blend->update(dt, nullptr); } // the rig's animations are its own
MODEL_HAND_BY(go_on_alone, go_on_alone)
#endif

static Fvector place(float r) { return Fvector().set(real(-r, r), real(-r, r), real(-r, r)); }

// ---- the model: root, pelvis, and thigh, calf, foot and toe twice ----
static LPCSTR const names[] = {"root", "bip01_pelvis", "bip01_l_thigh", "bip01_l_calf", "bip01_l_foot", "bip01_l_toe0",
                               "bip01_r_thigh", "bip01_r_calf", "bip01_r_foot", "bip01_r_toe0"};
u16 IKinematics::LL_BoneID(LPCSTR n) const
{
	for (u16 i = 0; i < 10; ++i) if (!strcmp(n, names[i])) return i;
	return BI_NONE;
}
void IKinematics::LL_GetBindTransform(xr_vector<Fmatrix>& all)
{
	all.resize(bones.size());
	for (u32 i = 0; i < bones.size(); ++i)
		if (bones[i].parent == BI_NONE) all[i] = bones[i].bind_transform;
		else all[i].mul_43(all[bones[i].parent], bones[i].bind_transform);
}
Fmatrix RigModel::local(u16 bone)
{
	float swing = 0, bend = 0, toe = 0;
	const float side = bone > 5 ? PI : 0.f;
	for (auto* b : blends)
	{
		if (!(b->blendAmount * b->timeCurrent * b->timeTotal < INFINITY)) continue; // no bones that are nowhere
		const float t = (b->timeTotal > 0 ? b->timeCurrent / b->timeTotal : 0.f) * PI_MUL_2 + b->phase + side;
		swing += b->blendAmount * b->swing * sinf(t);
		bend += b->blendAmount * b->bend * (1 - cosf(t));
		toe += b->blendAmount * b->bend * _max(0.f, sinf(t + 1));
	}
	Fmatrix turn = Fidentity;
	switch (bone < 2 ? -1 : (bone - 2) % 4)
	{
	case 0: turn.rotateZ(swing); break;
	case 1: turn.rotateZ(-bend * .6f); break;
	case 2: turn.rotateZ(swing * .3f); break;
	case 3: turn.rotateZ(toe * .5f); break;
	}
	return Fmatrix().mul_43(bones[bone].bind_transform, turn);
}
void IKinematics::Bone_Calculate(CBoneData* bd, Fmatrix* parent)
{
	auto& p = poses[bd->id];
	if (!p.overwrite) p.mTransform.mul_43(*parent, local(bd->id));
	if (p.call) p.call(&p);
	p.mRenderTransform = p.mTransform;
	for (auto& b : bones) if (b.parent == bd->id) Bone_Calculate(&b, &p.mTransform);
}
void IKinematics::Bone_GetAnimPos(Fmatrix& pos, u16 id, u8, bool ignore_callbacks)
{
	std::vector<u16> chain;
	for (u16 i = id; i != BI_NONE; i = bones[i].parent) chain.insert(chain.begin(), i);
	pos = Fidentity;
	for (u16 i : chain)
	{
		CBoneInstance p = poses[i];
		p.mTransform.mul_43(pos, local(i));
		if (p.call && !ignore_callbacks) p.call(&p);
		pos = p.mTransform;
	}
}
bool IKinematics::PickBone(const Fmatrix&, pick_result& r, float dist, const Fvector& start, const Fvector& dir, u16)
{
	const float down = top.n.dotproduct(dir);
	if (down > -.01f) return false;
	r.dist = -(top.n.dotproduct(start) + top.d) / down;
	if (r.dist < 0 || r.dist > dist) return false;
	r.normal.invert(top.n); // the game turns it round
	const Fvector p = Fvector().mad(start, dir, r.dist);
	for (auto& v : r.tri) v = Fvector().add(p, place(1));
	return true;
}
static Fmatrix bone_at(float x, float y, float z, float turn)
{
	Fmatrix m;
	m.setHPB(real(-.1f, .1f), real(-.1f, .1f), turn + real(-.1f, .1f));
	m.c.set(x, y, z);
	return m;
}
static RigModel* new_model()
{
	auto* m = new RigModel;
	m->bones.resize(10);
	m->poses.resize(10);
	m->vertices.resize(10);
	const float thigh = real(.4f, .5f), calf = real(.4f, .5f), foot = real(.1f, .16f);
	m->bones[0].bind_transform = Fidentity;
	m->bones[1].bind_transform = bone_at(0, thigh + calf + .08f, 0, 0);
	for (u16 i = 0; i < 10; ++i)
	{
		auto& b = m->bones[i];
		b.id = i;
		b.parent = i < 2 ? u16(i - 1) : i == 2 || i == 6 ? 1 : u16(i - 1);
		if (i >= 2)
			switch ((i - 2) % 4) // the bones look along x, the knees bend about z
			{
			case 0:
				b.bind_transform.setHPB(0, 0, 0);
				b.bind_transform.i.set(0, -1, 0);
				b.bind_transform.j.set(0, 0, 1);
				b.bind_transform.k.set(-1, 0, 0);
				b.bind_transform.mulB_43(bone_at(0, 0, 0, 0));
				b.bind_transform.c.set(i == 2 ? -.1f : .1f, 0, 0);
				break;
			case 1: b.bind_transform = bone_at(thigh, 0, 0, 0); break;
			case 2: b.bind_transform = bone_at(calf, 0, 0, 0); break;
			case 3: b.bind_transform = bone_at(.06f, foot, 0, 0); break;
			}
		for (auto& l : b.IK_data.limits) l.limit.set(real(-2.5f, 0), real(0, 2.5f));
		if (i >= 2 && (i - 2) % 4 >= 2)
		{
			xr_vector<Fmatrix> binds;
			m->LL_GetBindTransform(binds);
			for (u32 n = 5 + pick(20); n; --n)
				m->vertices[i].push_back(Fvector().set(binds[i].c).add(Fvector().set(real(-.04f, .04f), real(-.08f, .02f), real(-.1f, .1f))));
		}
	}
	m->data.on = chance(50);
	m->data.align_toe = chance(50);
	m->data.normal = m->data.align_toe ? Fvector().set(1, real(-.2f, .2f), 0) : Fvector().set(1, 0, real(-.2f, .2f));
	m->data.direction = Fvector().set(0, 1, 0);
	if (chance(80)) { m->data.normal.normalize(); }
	const u32 count = 3 + pick(4);
	for (u32 i = 0; i < count; ++i)
	{
		CMotionDef d;
		d.flags = chance(40) ? esmIdle : 0;
		d.marks.resize(chance(8) ? pick(2) : 2);
		for (auto& k : d.marks)
		{
			float t = 0;
			for (u32 n = d.flags && chance(70) ? 1 : pick(3); n; --n)
			{
				const float from = d.flags || (t == 0 && chance(15)) ? 0.f : t + real(.05f, .6f), to = d.flags ? 9.f : from + real(.05f, .6f);
				k.intervals.push_back({from, chance(1) ? NAN : to});
				t = to;
			}
		}
		m->motions.defs.push_back(d);
		m->motions.names[std::to_string(i).c_str()] = u16(i);
	}
	return m;
}

// ---- the level ----
static std::vector<CGameObject*> things;
BOOL RigSpace::RayPick(const Fvector& start, const Fvector& dir, float range, int, collide::rq_result& R, CObject* ignore)
{
	R = collide::rq_result();
	R.range = range;
	if (!(range > 0)) return false; // a foot that is nowhere
	bool any = false;
	for (u32 i = 0; i < tris.size(); ++i)
	{
		const Fvector &a = verts[tris[i].verts[0]], &b = verts[tris[i].verts[1]], &c = verts[tris[i].verts[2]];
		Fvector n = Fvector().crossproduct(Fvector().sub(b, a), Fvector().sub(c, a));
		const float down = n.dotproduct(dir);
		if (_abs(down) < 1e-6f) continue;
		const float t = Fvector().sub(a, start).dotproduct(n) / down;
		if (t <= 0 || t >= R.range) continue;
		const Fvector p = Fvector().mad(start, dir, t);
		auto side = [&](const Fvector& u, const Fvector& v) { return Fvector().crossproduct(Fvector().sub(v, u), Fvector().sub(p, u)).dotproduct(n) >= 0; };
		if (!side(a, b) || !side(b, c) || !side(c, a)) continue;
		R.range = t;
		R.element = int(i);
		any = true;
	}
	for (auto* o : things)
	{
		if (o == ignore || _abs(o->xform.c.x - start.x) > .3f || _abs(o->xform.c.z - start.z) > .3f) continue;
		const float t = start.y - o->xform.c.y - .3f; // the box around it
		if (t <= 0 || t >= R.range) continue;
		R.O = o;
		R.range = t;
		R.element = 0;
		any = true;
	}
	return any;
}
static void new_level()
{
	auto& s = level.ObjectSpace;
	const float rough = chance(20) ? 0.f : real(0, .25f), size = real(.15f, 1.f);
	const int n = 12;
	const int holes = chance(30) ? 15 : 0; // nothing but a bush may be over them
	s.verts.clear();
	s.tris.clear();
	for (int x = 0; x <= n; ++x) for (int z = 0; z <= n; ++z)
		s.verts.push_back(Fvector().set((x - n / 2) * size, real(-rough, rough), (z - n / 2) * size));
	for (int x = 0; x < n; ++x) for (int z = 0; z < n; ++z)
	{
		const u32 a = x * (n + 1) + z, b = a + n + 1;
		if (!chance(holes)) s.tris.push_back({{a, a + 1, b}, pick(3)});
		if (!chance(holes)) s.tris.push_back({{b, a + 1, b + 1}, pick(3)});
	}
	for (int i = 0; i < 12; ++i) // bushes, ladders and what else feet go through, and some that they do not
	{
		const u32 first = u32(s.verts.size());
		const Fvector c = Fvector().set(real(-2, 2), real(0, .5f), real(-2, 2));
		for (int v = 0; v < 3; ++v) s.verts.push_back(Fvector().add(c, Fvector().mul(place(1), 1.5f)));
		s.tris.push_back({{first, first + 1, first + 2}, pick(8)});
	}
}

#ifdef XR_USE_RUST
struct Peek // `Peek` in legs.rs
{
	Fvector toe; u32 toe_bone; Fvector heel; u32 heel_bone; Fvector normal; u32 normal_bone; Fvector direction; u32 direction_bone;
	Fmatrix link; float width; u32 bone;
	float least[7], most[7], length;
	u32 point; Fplane plane; Fvector pick; u32 collided;
	struct { bool step, glue, idle, blending; const void* current; u32 current_motion; };
	float next_time, next_shift;
	struct Place { u32 state; Fmatrix m; };
	u32 time, unstuck_time; Place goal, blend_to; Fmatrix anim; Place stands; Fmatrix toe_in_foot; Fvector pick_before;
	float speed, turn_speed; u32 foot_step, is_idle, is_blending, state_bone;
	float current_shift, target, target_time, shift_time, shift_speed, accel, jerk; u32 freeze;
};
extern "C" bool xr_rs_legs_peek(const XrRsLegs* legs, size_t leg, Peek* out);
#endif
static CPhysicsShellHolder* person;
static CIKLimbsController* feet;
static RigModel* model;
static float heading;
static Fvector2 tilt; // mutants lean on slopes
static Fvector walk;

// Animations with numbers that the game should not have, and times far after their end
static void make_strange(CBlend& b)
{
	b.timeCurrent = chance(70) ? real(0, 5 * b.timeTotal) : real(-1, b.timeTotal);
	switch (pick(6))
	{
	case 0: b.blendAmount = NAN; break;
	case 1: b.blendAmount = real(-.1f, 1); break;
	case 2: b.speed = NAN; break;
	case 3: b.blendPower = chance(50) ? NAN : real(-.1f, 1); break;
	case 4: b.timeTotal = NAN; break;
	}
}

static void new_blend()
{
	auto* b = new CBlend;
	b->motionID.slot = 0;
	b->motionID.idx = u16(pick(u32(model->motions.defs.size())));
	b->timeTotal = chance(1) ? 0.f : real(.4f, 2);
	b->timeCurrent = chance(60) ? 0.f : real(0, b->timeTotal);
	b->blendPower = chance(80) ? 1.f : real(.2f, 1);
	b->speed = chance(80) ? 1.f : real(.5f, 1.5f);
	const bool idle = model->motions.defs[b->motionID.idx].flags != 0;
	const bool still = chance(60);
	b->swing = idle ? (still ? 0.f : real(0, .05f)) : real(.1f, .7f);
	b->bend = idle ? (still ? 0.f : real(0, .1f)) : real(0, .7f);
	b->phase = real(0, 6);
	if (chance(3)) make_strange(*b);
	if (chance(1)) b->motionID.idx = 99;
	if (chance(1)) b->blendAmount = -1.f;
	for (auto* o : model->blends) o->blend = CBlend::eFalloff;
	model->blends.push_back(b);
	feet->PlayLegs(b);
	walk.set(0, 0, 0);
	if (!idle) walk.set(real(-1, 1), 0, real(-1, 1));
}
static void new_person()
{
	person = chance(20) ? &player : new CPhysicsShellHolder;
	person->callbacks.clear();
	if (chance(30)) person->callbacks.push_back([](IKinematics*) { note("other callback"); });
	person->alive = true;
	person->visual = model = new_model();
	person->xform = Fidentity;
	model->param = (CGameObject*)person;
	feet = new CIKLimbsController;
	person->feet = feet;
	feet->Create(person);
	new_blend();
	model->Bone_Calculate(&model->bones[0], &Fidentity);
#ifdef XR_USE_RUST
	Peek f;
	for (u32 i = 0; xr_rs_legs_peek(feet->m_legs, i, &f); ++i)
	{
		note("toe %08x %08x %08x of %d, heel %08x %08x %08x of %d, width %08x", HX3(f.toe), f.toe_bone, HX3(f.heel), f.heel_bone, hx(f.width));
		note_pose("toe in foot", f.link);
		for (u32 j = 0; j < 7; ++j) note("limit %08x %08x", hx(f.least[j]), hx(f.most[j]));
		note("leg %08x", hx(f.length));
	}
#else
	for (auto& limb : feet->_bone_chains)
	{
		const auto& f = limb.m_foot;
		note("toe %08x %08x %08x of %d, heel %08x %08x %08x of %d, width %08x", HX3(f.m_toe_position.v), f.m_toe_position.bone, HX3(f.m_heel_position.v), f.m_heel_position.bone, hx(f.m_foot_width));
		note_pose("toe in foot", f.m_bind_b2_to_b3);
		for (u32 j = 0; j < 7; ++j) note("limit %08x %08x", hx(limb.m_limb.min[j]), hx(limb.m_limb.max[j]));
		note("leg %08x", hx(limb.m_limb.Length()));
	}
#endif
}

void set_up()
{
	Fidentity.identity();
	for (u32 i = 3; i < 8; ++i) GMLib.all[i].Flags.assign(i == 7 ? 3 : 1 << (i % 3));
	for (u32 i = 0; i < 3; ++i) GMLib.all[i].Flags.assign(0);
	Device.dwTimeGlobal = 1000 + pick(100000);
	Device.fTimeGlobal = real(0, 1000);
	ik_allign_free_foot = chance(40);
	ik_blend_free_foot = chance(80);
	ik_local_blending = chance(50);
	ik_collide_blend = chance(40);
	ik_shift_object = chance(90);
	print_ik_warnings = chance(80);
	new_level();
	for (int i = 0; i < 6; ++i)
	{
		auto* o = new CGameObject;
		o->alive = chance(25);
		if (chance(85))
		{
			o->visual = new RigModel;
			o->visual->top.n = Fvector().add(Fvector().set(0, 1, 0), place(.3f)).normalize();
		}
		things.push_back(o);
	}
	new_person();
}

void step()
{
	Device.dwTimeDelta = chance(3) ? 150 + pick(300) : chance(5) ? 1 : 5 + pick(35);
	Device.dwTimeGlobal += Device.dwTimeDelta;
	Device.fTimeDelta = Device.dwTimeDelta / 1000.f;
	Device.fTimeGlobal += Device.fTimeDelta;
	Device.paused = chance(3);
	Device.vCameraPosition = person->xform.c;
	if (chance(1)) Device.vCameraPosition.x += 60;
	player.cam = chance(50) ? 0 : 1;

	if (chance(1)) { feet->Destroy(person); new_person(); }
	if (chance(1)) new_level();
	if (chance(walk.x == 0 ? 2 : 4)) new_blend();
	for (u32 i = 0; i < model->blends.size();)
	{
		if (!model->blends[i]->update(Device.fTimeDelta, nullptr)) { ++i; continue; }
		model->blends[i]->blend = CBlend::eFREE_SLOT;
		model->blends.erase(model->blends.begin() + i);
	}
	if (chance(1)) model->blends.back()->blend = CBlend::eFREE_SLOT;
	else if (chance(1)) model->blends.back()->blend = CBlend::ECurvature(7);
	else if (chance(1)) feet->PlayLegs(new CBlend); // not this model's
	else if (model->blends.back()->blend == CBlend::eFREE_SLOT) { model->blends.back()->blend = CBlend::eAccrue; feet->PlayLegs(model->blends.back()); }

	// What the update above would have hidden or ended, for both the newest animation and the one it takes over from
	CBlend& newest = *model->blends.back();
	if (chance(1)) newest.speed = NAN;
	if (chance(3)) newest.timeCurrent += newest.timeTotal * (1 + pick(3)); // played more than once
	if (chance(5) && newest.blend == CBlend::eAccrue) newest.blendAmount = newest.blendPower - real(0, .002f); // nearly there
	if (model->blends.size() > 1)
	{
		CBlend& older = *model->blends[model->blends.size() - 2];
		if (chance(2)) older.blend = CBlend::eFREE_SLOT;
		if (chance(2)) older.motionID.idx = u16(pick(u32(model->motions.defs.size()))); // another one in its place
		if (chance(2)) make_strange(older);
	}

	auto& at = person->xform;
	Fvector pos = at.c;
	pos.mad(walk, Device.fTimeDelta);
	if (_abs(pos.x) > 1.5f || _abs(pos.z) > 1.5f) { walk.invert(); pos.mul(.9f); }
	if (chance(2)) pos.y = real(-.4f, .4f);
	if (chance(5)) pos.x += real(0, .025f);
	pos.y *= .97f;
	if (chance(3)) tilt.set(chance(50) ? 0.f : real(-.2f, .2f), chance(50) ? 0.f : real(-.2f, .2f));
	heading += chance(walk.x == 0 ? 1 : 10) ? real(-.5f, .5f) : 0.f;
	at.setHPB(heading, tilt.x, tilt.y);
	at.c = pos;
	for (auto* o : things) if (chance(5))
	{
		o->xform = Fidentity;
		o->xform.c.set(pos).add(place(.4f));
		if (o->visual) o->visual->top.d = -o->visual->top.n.dotproduct(o->xform.c);
	}

	model->Bone_Calculate(&model->bones[0], &Fidentity);
	for (auto* c : person->visual_callbacks()) c(model);

	for (u16 i = 0; i < 10; ++i) note_pose(names[i], model->LL_GetTransform(i));
	note("shift %08x", hx(feet->Shift()));
#ifdef XR_USE_RUST
	Peek p;
	for (u32 i = 0; xr_rs_legs_peek(feet->m_legs, i, &p); ++i)
	{
		note("shift %08x %08x %08x %08x %08x %08x %08x %d", hx(p.current_shift), hx(p.target), hx(p.target_time), hx(p.shift_time), hx(p.shift_speed), hx(p.accel), hx(p.jerk), p.freeze);
		note("foot %d collided %d with %d, plane %08x %08x %08x %08x", p.bone, p.collided, p.point, HX3(p.collided ? p.plane.n : Fidentity.c), hx(p.collided ? p.plane.d : 0.f));
		note("animation: step %d glue %d idle %d blending %d, next step in %08x by %08x", p.step, p.glue, p.idle, p.blending, hx(p.next_time), hx(p.next_shift));
		note("foot step %d idle %d blending %d bone %d until %u at %u, speeds %08x %08x, ground %d %d %d", p.foot_step, p.is_idle, p.is_blending, p.state_bone, p.unstuck_time, p.time,
		     hx(p.speed), hx(p.turn_speed), p.goal.state, p.blend_to.state, p.stands.state);
		note_pose("goal", p.goal.m);
		note_pose("to", p.blend_to.m);
		note_pose("stands", p.stands.m);
		note_pose("animation", p.anim);
	}
#else
	for (auto& limb : feet->_bone_chains)
	{
		const auto& s = feet->_object_shift;
		const auto& c = limb.collide_data;
		const auto& p = limb.sv_state.state;
		note("shift %08x %08x %08x %08x %08x %08x %08x %d", hx(s.current), hx(s.taget), hx(s.taget_time), hx(s.current_time), hx(s.speed), hx(s.accel), hx(s.aaccel), s.b_freeze);
		note("foot %d collided %d with %d, plane %08x %08x %08x %08x", limb.ref_bone(), c.collided, c.m_collide_point, HX3(c.collided ? c.m_plane.n : Fidentity.c), hx(c.collided ? c.m_plane.d : 0.f));
		note("animation: step %d glue %d idle %d blending %d, next step in %08x by %08x", limb.anim_state.is_step, limb.anim_state.do_glue, limb.anim_state.is_idle, limb.anim_state.is_blending,
		     hx(limb.state_predict.time_to_footstep), hx(limb.state_predict.footstep_shift));
		note("foot step %d idle %d blending %d bone %d until %u at %u, speeds %08x %08x, ground %d %d %d", p.foot_step, p.idle, p.blending, p.ref_bone, p.unstuck_time, p.calc_time,
		     hx(p.speed_blend_l), hx(p.speed_blend_a), p.goal.collide_state(), p.blend_to.collide_state(), p.collide_pos.collide_state());
		note_pose("goal", p.goal.get());
		note_pose("to", p.blend_to.get());
		note_pose("stands", p.collide_pos.get());
		note_pose("animation", p.anim_pos);
	}
#endif
}

#pragma once
// What Rust does with the models of things (rust/xr_rs/src/graphics/hands.rs), done with the made-up models of a rig: what C++ did when
// Rust asked it. A rig names what it needs, as only that has to compile, and what it does itself:
//     MODEL_HAND(find) MODEL_HAND_BY(bone, my_bone)
extern "C" void xr_rs_model_rig_hand(const char* name, const void* act);
struct XrRsTie { u32 kind; void* call; void* whom; bool overwrites; }; // `Tie`: who is called for a bone

struct CBlend;
struct IRenderVisual;
template <class B, class V, class M>
struct RigModels
{
	// ---- bones
	static u16 bone_count(B* b) { return b->LL_BoneCount(); }
	static u16 root(B* b) { return b->LL_GetBoneRoot(); }
	static void set_root(B* b, u16 bone) { b->LL_SetBoneRoot(bone); }
	static u16 find(B* b, LPCSTR name) { return b->LL_BoneID(name); }
	static LPCSTR bone_name(B* b, u16 bone) { return b->LL_BoneName_dbg(bone); }
	static u16 parent(B* b, u16 bone) { return b->LL_GetData(bone).GetParentID(); }
	static u16 by_name(B* b, u16 place) { return b->LL_ByName(place).GetSelfID(); }
	static const void* shape(B* b, u16 bone) { return &b->LL_GetData(bone).shape; }
	static const auto* cube(B* b, u16 bone) { return &b->LL_GetBox(bone); }
	static bool is_seen(B* b, u16 bone) { return !!b->LL_GetBoneVisible(bone); }
	static u64 seen(B* b) { return b->LL_GetBonesVisible(); }
	static Fmatrix* bone(B* b, u16 bone) { return const_cast<Fmatrix*>(&b->LL_GetTransform(bone)); }
	static Fmatrix* bone_now(B* b, u16 bone) { return &b->LL_GetBoneInstance(bone).mTransform; }
	static Fmatrix* bone_before(B* b, u16 bone) { return &b->LL_GetBoneInstance(bone).mTransformHidden; }
	static void show(B* b, u16 bone, bool on, bool all) { b->LL_SetBoneVisible(bone, on, all); }
	static void show_only(B* b, u64 bones) { b->LL_SetBonesVisible(bones); }
	template <class Call> static void tie_with(B* b, u16 bone, u32 kind, Call call, void* whom, bool overwrites) { b->LL_GetBoneInstance(bone).set_callback(kind, call, whom, overwrites); }
	static void untie(B* b, u16 bone) { b->LL_GetBoneInstance(bone).reset_callback(); }
	static void tie_of(B* b, u16 bone, XrRsTie& tie)
	{
		auto& i = b->LL_GetBoneInstance(bone);
		tie = {i.callback_type(), (void*)i.callback(), i.callback_param(), !!i.callback_overwrite()};
	}
	static void tie_as(B* b, u16 bone, const XrRsTie& tie)
	{
		auto& i = b->LL_GetBoneInstance(bone);
		i.set_callback(tie.kind, (decltype(i.callback()))tie.call, tie.whom, tie.overwrites);
	}
	static void hold(B* b, u16 bone, bool on) { b->LL_GetBoneInstance(bone).set_callback_overwrite(on); }
	static void call(B* b, u16 bone)
	{
		auto& i = b->LL_GetBoneInstance(bone);
		if (i.callback()) i.callback()(&i);
	}
	static Fmatrix* bone_drawn(B* b, u16 bone) { return &b->LL_GetTransform_R(bone); }
	static const Fmatrix* bind(B* b, u16 bone) { return &b->LL_GetData(bone).bind_transform; }
	static void binds(B* b, Fmatrix* out)
	{
		xr_vector<Fmatrix> all;
		b->LL_GetBindTransform(all);
		std::copy(all.begin(), all.end(), out);
	}
	static void limits(B* b, u16 bone, Fvector2* out) { for (u32 i = 0; i < 3; ++i) out[i] = b->LL_GetData(bone).IK_data.limits[i].limit; }
	template <class Each> static void corners_by(B* b, u16 bone, void (*give)(void*, const Fvector*), void* whom)
	{
		struct Give : Each
		{
			void (*give)(void*, const Fvector*);
			void* whom;
			void operator()(const Fvector& p) override { give(whom, &p); }
		} each;
		each.give = give, each.whom = whom;
		b->EnumBoneVertices(each, bone);
	}
	static void branch(B* b, u16 bone, Fmatrix* above) { b->Bone_Calculate(&b->LL_GetData(bone), above); }
	static void alone(B* b, u16 bone, u8 channels, bool without_calls, Fmatrix& out) { b->Bone_GetAnimPos(out, bone, channels, without_calls); }
	static void calculate(B* b, bool exact) { b->CalculateBones(exact); }
	static void forget(B* b) { b->CalculateBones_Invalidate(); }
	static const void* on_ready(B* b) { return (const void*)b->GetUpdateCallback(); }
	template <class Call> static void set_on_ready(B* b, Call call) { b->SetUpdateCallback(call); }
	static const void* settings(B* b) { return b->LL_UserData(); }
	static bool is_solid(B* b) { return has_physics_collision_shapes(*b); }

	// ---- the model
	static V* look(B* b) { return b->dcast_RenderVisual(); }
	static M* moves(B* b) { return b->dcast_PKinematicsAnimated(); }
	static B* bones(V* v) { return v->dcast_PKinematics(); }
	static auto* range(V* v) { return &v->getVisData().box; }
	static auto* ball(V* v) { return &v->getVisData().sphere; }
	static void seen_in(V* v, u32 frame) { v->getVisData().hom_frame = frame; }
	static void draws_often(V* v, bool on) { v->getVisData().skip_marker = on; }
	static V* const* parts(V* v, bool hidden, u32& count)
	{
		static V* const none = nullptr;
		const auto* all = hidden ? v->get_children_invisible() : v->get_children();
		if (!all) return nullptr;
		count = u32(all->size());
		return all->empty() ? &none : &*all->begin();
	}
	static u32 number(V* v) { return v->getID(); }
	static LPCSTR text(V* v, u32 which) { return which == 1 ? v->getDebugShader() : which == 2 ? v->getDebugTexture() : which == 3 ? v->getDebugShaderDef() : v->getDebugTextureDef(); }
	static void set_shader(V* v, LPCSTR shader, LPCSTR texture) { v->SetShaderTexture(shader, texture); }
	static void reset_shader(V* v) { v->ResetShaderTexture(); }
	static void set_hud(V* v, bool on) { v->SetHudShaders(on); }
	static void keep_near(V* v, bool on) { v->MarkIgnoreOptimization(on); }
};

template <class M, class Number>
struct RigMotions
{
	static u32 of(Number m) { return *(const u32*)&m; }
	static Number id(u32 n) { Number m; *(u32*)&m = n; return m; }
	static u32 motion(M* m, LPCSTR name) { return of(m->ID_Cycle_Safe(name)); }
	static u16 part_count(M* m) { return m->LL_PartCount(); }
	static void play(M* m, u16 part, u32 motion, bool mixes, float speed) { m->PlayCycle(part, id(motion), mixes, 0, 0, 0, speed); }
	static void play_needed(M* m, LPCSTR name) { m->PlayCycle(name); }
	static void play_told(M* m, u32 motion, bool mixes, void (*call)(CBlend*), void* whom) { m->PlayCycle(id(motion), mixes, call, whom); }
	static void go_on(M* m) { m->UpdateTracks(); }
	static bool stops(M* m, u32 motion) { return !!(m->LL_GetMotionDef(id(motion))->flags & 1 << 1) /* esmStopAtEnd */; }
	static bool has_motion(M* m, u32 motion) { return motion != u32(-1) && id(motion).slot < m->LL_MotionsSlotCount() && m->LL_HasMotion(id(motion)); }
	static bool stands(M* m, u32 motion) { return !!(m->LL_GetMotionDef(id(motion))->flags & 1 << 6) /* esmIdle */; }
	static u32 marked_feet(M* m, u32 motion) { return u32(m->LL_GetMotionDef(id(motion))->marks.size()); }
	static const void* marks(M* m, u32 motion, u32 foot, u32& count)
	{
		static const float none[2] = {};
		const auto& all = m->LL_GetMotionDef(id(motion))->marks;
		if (foot >= all.size()) return nullptr;
		count = u32(all[foot].intervals.size());
		return count ? (const void*)all[foot].intervals.data() : none;
	}
	static LPCSTR motion_name(M* m, u32 motion, LPCSTR& file)
	{
		if (id(motion).slot >= m->LL_MotionsSlotCount()) return file = nullptr;
		const auto name = m->LL_MotionDefName_dbg(id(motion));
		file = name.second;
		return name.first;
	}
	static bool has_blend(M* m, const CBlend* blend) { return m->LL_IsBlendInPool(blend); }
	static u32 blend_count(M* m, u32 part) { return m->LL_PartBlendsCount(part); }
	static CBlend* blend(M* m, u32 part, u32 i) { return m->LL_PartBlend(part, i); }
	static void step(M* m, float seconds, bool always, bool leaves) { m->LL_UpdateTracks(seconds, always, leaves); }
	static float usual_speed(M* m, u32 motion) { const auto* how = m->LL_GetMotionDef(id(motion)); return how->Dequantize(how->speed); }
	static float length(M* m, u32 motion) { return m->LL_GetRootMotion(id(motion))->GetLength(); }
};

#define MODEL_HAND_BY(a, act) static const bool g_model_##a = (xr_rs_model_rig_hand(#a, (const void*)act), true);
#define MODEL_HAND(a) MODEL_HAND_BY(a, (RigModels<IKinematics, IRenderVisual, IKinematicsAnimated>::a))
#define MOTION_HAND(a) MODEL_HAND_BY(a, (RigMotions<IKinematicsAnimated, MotionID>::a))

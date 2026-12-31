// The parts of CKinematicsAnimated that the old C++ uses, around that code itself.
#include "instance.inc"
#include "Animation.h"

class CKinematicsAnimated : public IKinematicsAnimated
{
public:
	vecBones* bones;
	CBlendInstance* blend_instances;
	struct SMotionsSlot { shared_motions motions; std::vector<MotionVec*> bone_motions; };
	std::vector<SMotionsSlot> m_Motions;
	struct SCycleIndexEntry { shared_str name; MotionID motion_ID; };
	std::shared_ptr<const xr_vector<SCycleIndexEntry>> m_cycle_index;
	void BuildCycleIndex();
	MotionID FindCycle(LPCSTR N) const;
	CPartition* m_Partition;
	u32 Update_LastTime = 0;
	svector<CBlend, MAX_BLENDED_POOL> blend_pool;
	BlendSVec blend_cycles[MAX_PARTS];
	BlendSVec blend_fx;
	animation::channels channels;
	u16 iRoot = 0;
	shared_str dbg_name;
	Destroyed destroyed;

	u16 LL_GetBoneRoot() const { return iRoot; }
	shared_str getDebugName() const { return dbg_name; }
	CBlendInstance& LL_GetBlendInstance(u16 bone) { return blend_instances[bone]; }
	const BlendSVec& blend_cycle(u32 part) const { return blend_cycles[part]; }
	IBlendDestroyCallback* GetBlendDestroyCallback() { return &destroyed; }
	IUpdateTracksCallback* m_update_tracks_callback = nullptr;
	IUpdateTracksCallback* GetUpdateTracksCalback() { return m_update_tracks_callback; }

	template <typename Cpp> MotionID FindName(u32 kind, LPCSTR N, const Cpp& cpp);
	MotionID MotionIDCpp(LPCSTR B);
	MotionID CycleIDCpp(LPCSTR N);
	MotionID CycleIDCpp(shared_str N);
	MotionID FxIDCpp(LPCSTR N);
	void FadeCycleCpp(u16 part, float falloff, u8 mask_channel);
	void CloseCycleCpp(u16 part, u8 mask_channel);
	CBlend* StartCycleCpp(u16 part, MotionID motion_ID, BOOL bMixing, float blendAccrue, float blendFalloff, float Speed,
	                      BOOL noloop, PlayCallback Callback, LPVOID CallbackParam, u8 channel);
	CBlend* StartFxCpp(u16 bone, MotionID motion_ID, float blendAccrue, float blendFalloff, float Speed, float Power);
	void StopCycleCpp(CBlend& B);
	void StopFx(CBlend* B);
	CBlend* FreeBlend();
	CBlend* IBlend_Create(); // before the hook-up
	void IBlend_Startup();
	void ChannelFactorsStartup();
	void LL_SetChannelFactor(u16 channel, float factor);

	void Bone_Motion_Start(CBoneData* bd, CBlend* handle);
	void Bone_Motion_Stop(CBoneData* bd, CBlend* handle);
	void Bone_Motion_Start_IM(CBoneData* bd, CBlend* handle);
	void Bone_Motion_Stop_IM(CBoneData* bd, CBlend* handle);
	void IBlendSetup(CBlend& B, u16 part, u8 channel, MotionID motion_ID, BOOL bMixing, float blendAccrue,
	                 float blendFalloff, float Speed, BOOL noloop, PlayCallback Callback, LPVOID CallbackParam);
	void IFXBlendSetup(CBlend& B, MotionID motion_ID, float blendAccrue, float blendFalloff, float Power, float Speed, u16 bone);
	u32 LL_PartBlendsCount(u32 bone_part_id);
	CBlend* LL_PartBlend(u32 bone_part_id, u32 n);
	void LL_IterateBlends(IterateBlendsCallback& callback);
	bool LL_IsBlendInPool(const CBlend* blend) const;
	MotionID LL_MotionID(LPCSTR B);
	u16 LL_PartID(LPCSTR B);
	CBlend* LL_PlayFX(u16 bone, MotionID motion, float blendAccrue, float blendFalloff, float Speed, float Power);
	CBlend* LL_PlayCycle(u16 partition, MotionID motion, BOOL bMixing, float blendAccrue, float blendFalloff,
	                     float Speed, BOOL noloop, PlayCallback Callback, LPVOID CallbackParam, u8 channel = 0);
	CBlend* LL_PlayCycle(u16 partition, MotionID motion, BOOL bMixIn, PlayCallback Callback, LPVOID CallbackParam, u8 channel = 0);
	void LL_FadeCycle(u16 partition, float falloff, u8 mask_channel = (1 << 0));
	void LL_CloseCycle(u16 partition, u8 mask_channel = (1 << 0));
	void UpdateTracks();
	void LL_UpdateTracks(float dt, bool b_force, bool leave_blends);
	void LL_UpdateFxTracks(float dt);
	void DestroyCycle(CBlend& B);
	MotionID ID_Cycle(LPCSTR N);
	MotionID ID_Cycle_Safe(LPCSTR N);
	MotionID ID_Cycle(shared_str N);
	MotionID ID_Cycle_Safe(shared_str N);
	CBlend* PlayCycle(LPCSTR N, BOOL bMixIn = TRUE, PlayCallback Callback = 0, LPVOID CallbackParam = 0, u8 channel = 0);
	CBlend* PlayCycle(MotionID M, BOOL bMixIn = TRUE, PlayCallback Callback = 0, LPVOID CallbackParam = 0, u8 channel = 0);
	CBlend* PlayCycle(u16 partition, MotionID M, BOOL bMixIn = TRUE, PlayCallback Callback = 0, LPVOID CallbackParam = 0,
	                  u8 channel = 0, float speed = 1.f);
	MotionID ID_FX(LPCSTR N);
	MotionID ID_FX_Safe(LPCSTR N);
	CBlend* PlayFX(LPCSTR N, float power_scale);
	CBlend* PlayFX(MotionID M, float power_scale);
	float get_animation_length(MotionID motion_ID);
};
using namespace animation;
#include "methods.inc"

struct TheSide : Side
{
	std::vector<CBoneData> bone_data;
	vecBones bone_list;
	std::unique_ptr<CBlendInstance[]> instances;
	CPartition partition;
	CKinematicsAnimated k;
	TheSide(const ModelData& data)
	{
		const u32 n = data.parents.size();
		bone_data.resize(n);
		instances.reset(new CBlendInstance[n]);
		for (u32 i = 0; i < n; ++i)
		{
			bone_data[i].id = i;
			bone_list.push_back(&bone_data[i]);
			if (i) bone_data[data.parents[i]].children.push_back(&bone_data[i]);
		}
		k.bones = &bone_list;
		k.blend_instances = instances.get();
		for (auto& p : data.parts) partition.create()->bones.assign(p.begin(), p.end());
		k.m_Partition = &partition;
		for (auto& f : data.files) k.m_Motions.push_back({{&f}, std::vector<MotionVec*>(n, const_cast<MotionVec*>(&f.motions))});
		k.destroyed.side = this;
		k.BuildCycleIndex();
		restart();
	}
	void restart() override
	{
		k.IBlend_Startup();
		for (u32 i = 0; i < bone_data.size(); ++i) instances[i].construct();
	}
	u32 playing(int part) override { return k.blend_cycles[part].size(); }
	CBlend* pool() override { return k.blend_pool.begin(); }
	template <class F> int run(F f)
	{
		try { CBlend* b = f(); return b ? int(b - pool()) : -1; }
		catch (Fatal) { return -2; }
	}
	int play_name(const char* name, bool mix, PlayCallback c, u8 channel) override { return run([&] { return k.PlayCycle(name, mix, c, (Side*)this, channel); }); }
	int play_part(int part, MotionID id, bool mix, PlayCallback c, u8 channel) override
	{
		return run([&] { return part < 0 ? k.PlayCycle(id, mix, c, (Side*)this, channel) : part & 8 ? k.PlayCycle(part & 7, id, mix, c, (Side*)this, channel, 1.25f) : k.LL_PlayCycle(part, id, mix, c, (Side*)this, channel); });
	}
	int play_own(int part, MotionID id, bool mix, float accrue, float falloff, float speed, bool once, PlayCallback c, u8 channel) override
	{
		return run([&] { return k.LL_PlayCycle(part, id, mix, accrue, falloff, speed, once, c, (Side*)this, channel); });
	}
	int play_fx(MotionID id, float power) override { return run([&] { return k.PlayFX(id, power); }); }
	int play_fx_at(int bone, MotionID id, float power) override { return run([&] { return k.LL_PlayFX(bone, id, 3, 2, 1, power); }); }
	void fade(int part, float falloff, u8 channels) override { k.LL_FadeCycle(part, falloff, channels); }
	void close(int part, u8 channels) override { k.LL_CloseCycle(part, channels); }
	Moved moved;
	void update(float dt, bool force, bool leave, bool done) override
	{
		moved.done = done;
		moved.step = [&] { k.LL_UpdateTracks(dt, force, leave); };
		k.m_update_tracks_callback = &moved;
		k.UpdateTracks();
		k.m_update_tracks_callback = nullptr;
		events.push_back(int(moved.seconds * 1000));
	}
	u32 find(int kind, const char* name) override
	{
		switch (kind)
		{
		case 0: return k.LL_MotionID(name).val;
		case 1: return k.ID_Cycle_Safe(name).val;
		case 2: return k.ID_FX_Safe(name).val;
		default: return k.ID_Cycle_Safe(shared_str(name)).val;
		}
	}
	template <class L> void add(State& s, const L& list)
	{
		s.lists.emplace_back();
		for (CBlend* b : list) s.lists.back().push_back(int(b - pool()));
	}
	State state() override
	{
		State s;
		s.pool.assign((u8*)pool(), (u8*)k.blend_pool.end());
		tidy(s);
		for (auto& c : k.blend_cycles) add(s, c);
		add(s, k.blend_fx);
		for (u32 i = 0; i < bone_data.size(); ++i) add(s, instances[i].blend_vector());
		s.events = events;
		return s;
	}
};

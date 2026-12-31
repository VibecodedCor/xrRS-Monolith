// The parts of CKinematicsAnimated that the old C++ uses, around that code itself.
struct CBoneData { u16 id; Fobb obb; u16 GetSelfID() const { return id; } };
struct CBlendInstance
{
	typedef svector<CBlend*, MAX_BLENDED> BlendSVec;
	xrSRWLock blend_lock;
	BlendSVec Blend;
	BlendSVec& blend_vector() { return Blend; }
};
struct PartitionStub { const void* part(u16 id) const { return id == 4 ? nullptr : this; } }; // the last part is missing

class CKinematicsAnimated
{
public:
	const ModelData* data;
	std::vector<CBoneData> bone_data;
	std::vector<CBoneData*> bone_list;
	std::vector<CBoneData*>* bones = &bone_list;
	std::vector<CBoneInstance> instances;
	std::deque<CBlendInstance> blend_instances;
	std::vector<CBlend> blend_pool;
	BlendSVec blend_cycles[MAX_PARTS];
	BlendSVec blend_fx;
	PartitionStub partition_stub;
	PartitionStub* m_Partition = &partition_stub;
	animation::channels channels;
	Flags64 visimask;
	u32 Visibox_frame = 0;
	struct { Fbox box; Fsphere sphere; } vis;
	std::vector<int> stopped;

	BOOL LL_GetBoneVisible(u16 bone) { return visimask.is(u64(1) << (bone & 63)); }
	CBoneInstance& LL_GetBoneInstance(u16 bone) { return instances[bone]; }
	CBlendInstance& LL_GetBlendInstance(u16 bone) { return blend_instances[bone]; }
	CMotion* LL_GetMotion(MotionID id, u16 bone) { return const_cast<CMotion*>(&data->motions[id.idx][bone]); }
	void DestroyCycle(CBlend& B) { B.set_free_state(); stopped.push_back(B.bone_or_part); take(&B); }
	void StopFx(CBlend* B) { take(B, B->bone_or_part); }
	bool is_below(int bone, int top) const { while (bone != top && bone) bone = data->parents[bone]; return bone == top; }
	void take(CBlend* B, int top = 0)
	{
		for (size_t i = 0; i < blend_instances.size(); ++i)
		{
			if (!is_below(i, top)) continue;
			auto& b = blend_instances[i];
			CBlend** at = std::find(b.Blend.begin(), b.Blend.end(), B);
			if (at != b.Blend.end()) b.Blend.erase(at);
		}
	}

	void LL_UpdateTracks(float dt, bool b_force, bool leave_blends);
	void LL_UpdateFxTracks(float dt);
	void LL_BuldBoneMatrixDequatize(const CBoneData* bd, u8 channel_mask, SKeyTable& keys);
	void LL_BoneMatrixBuild(u16 bone_id, CBoneInstance& bi, const Fmatrix* parent, const SKeyTable& keys);
	void DequatizeCpp(const CBoneData* bd, u8 channel_mask, SKeyTable& keys);
	void BoneMatrixBuildCpp(u16 bone_id, Fmatrix& transform, Fmatrix& hidden, const Fmatrix* parent, const SKeyTable& keys);
	void BuildBoneMatrix(const CBoneData* bd, CBoneInstance& bi, const Fmatrix* parent, u8 channel_mask);
#include "box.inc"
};
using namespace animation;
#include "methods.inc"

struct TheSide : Side
{
	CKinematicsAnimated k;
	TheSide(const ModelData& data)
	{
		const size_t n = data.boxes.size();
		k.data = &data;
		k.bone_data.resize(n);
		k.instances.resize(n);
		k.blend_instances.resize(n);
		for (size_t i = 0; i < n; ++i)
		{
			k.bone_data[i] = {u16(i), data.boxes[i]};
			k.bone_list.push_back(&k.bone_data[i]);
			k.instances[i].mTransform = k.instances[i].mTransformHidden = Fidentity;
		}
		k.blend_pool.resize(POOL);
		memset((void*)k.blend_pool.data(), 0, POOL * sizeof(CBlend));
		k.visimask.assign(~u64(0));
		memset((void*)&k.vis, 0, sizeof k.vis);
	}
	CBlend* pool() override { return k.blend_pool.data(); }
	void play_cycle(int part, int blend) override { k.blend_cycles[part].push_back(pool() + blend); }
	void play_fx(int blend) override { k.blend_fx.push_back(pool() + blend); }
	void give(int bone, int blend) override { if (k.blend_instances[bone].Blend.size() < MAX_BLENDED) k.blend_instances[bone].Blend.push_back(pool() + blend); }
	void factor(int channel, float f) override { k.channels.set_factor(channel, f); }
	void show(u64 mask) override { k.visimask.assign(mask); }
	void update(float dt, bool force, bool leave) override { k.LL_UpdateTracks(dt, force, leave); }
	void bones(u8 mask) override
	{
		for (size_t i = 0; i < k.bone_list.size(); ++i)
			k.BuildBoneMatrix(k.bone_list[i], k.instances[i], i ? &k.instances[k.data->parents[i]].mTransform : &Fidentity, mask);
	}
	void keys(int bone, u8 mask, SKeyTable& t) override { k.LL_BuldBoneMatrixDequatize(k.bone_list[bone], mask, t); }
	void matrix(int bone, const SKeyTable& t, const Fmatrix& parent) override { k.LL_BoneMatrixBuild(bone, k.instances[bone], &parent, t); }
	void box() override { k.CalculateBBox(TRUE); }
	State state() override
	{
		State s;
		s.pool = k.blend_pool;
		for (u32 p = 0; p < MAX_PARTS; ++p) for (CBlend* b : k.blend_cycles[p]) s.cycles[p].push_back(b - pool());
		for (CBlend* b : k.blend_fx) s.fx.push_back(b - pool());
		s.stopped = k.stopped;
		for (auto& i : k.instances) { s.transforms.push_back(i.mTransform); s.hidden.push_back(i.mTransformHidden); }
		s.box = k.vis.box;
		s.sphere = k.vis.sphere;
		return s;
	}
};

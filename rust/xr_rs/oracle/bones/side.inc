// The parts of the two classes that the old C++ uses, around that code itself.
struct CBlendInstance
{
	typedef svector<CBlend*, MAX_BLENDED> BlendSVec;
	xrSRWLock blend_lock;
	BlendSVec Blend;
	BlendSVec& blend_vector() { return Blend; }
};

class CKinematics
{
public:
	CBoneInstance* bone_instances = nullptr;
	const vecBones* bones = nullptr;
	u16 iRoot;
	Flags64 visimask;
	virtual ~CKinematics() { free((void*)bone_instances); }
	int UCalc_Mutex;

	virtual void BuildBoneMatrix(const CBoneData* bd, CBoneInstance& bi, const Fmatrix* parent, u8 mask_channel = (1 << 0));
	void Bone_Calculate(CBoneData* bd, Fmatrix* parent);
	void BoneCalculateCpp(CBoneData* bd, Fmatrix* parent);
	void CLBone(const CBoneData* bd, CBoneInstance& bi, const Fmatrix* parent, u8 mask_channel = (1 << 0));
	void BoneChain_Calculate(const CBoneData* bd, CBoneInstance& bi, u8 channel_mask, bool ignore_callbacks);
	void Bone_GetAnimPos(Fmatrix& pos, u16 id, u8 channel_mask, bool ignore_callbacks);

	void HideBone(CBoneInstance* I, u16 bone_id);
	BOOL LL_GetBoneVisible(u16 bone_id) { return visimask.is(u64(1) << bone_id); }
	CBoneInstance& LL_GetBoneInstance(u16 bone) { return bone_instances[bone]; }
	CBoneData& LL_GetData(u16 bone) { return *(*bones)[bone]; }
	u16 LL_BoneCount() const { return u16(bones->size()); }
	u16 LL_GetBoneRoot() { return iRoot; }
};

class CKinematicsAnimated : public CKinematics
{
public:
	struct SMotionsSlot { void* motions; std::vector<MotionVec*> bone_motions; };
	std::vector<SMotionsSlot> m_Motions;
	CBlendInstance* blend_instances = nullptr;
	std::vector<CBlend> blend_pool;
	animation::channels channels;

	CBlendInstance& LL_GetBlendInstance(u16 bone) { return blend_instances[bone]; }
	CMotion* LL_GetMotion(MotionID id, u16 bone_id) { return &m_Motions[id.slot].bone_motions[bone_id]->at(id.idx); }
	void LL_BuldBoneMatrixDequatize(const CBoneData* bd, u8 channel_mask, SKeyTable& keys);
	void LL_BoneMatrixBuild(u16 bone_id, CBoneInstance& bi, const Fmatrix* parent, const SKeyTable& keys);
	void DequatizeCpp(const CBoneData* bd, u8 channel_mask, SKeyTable& keys);
	void BoneMatrixBuildCpp(u16 bone_id, Fmatrix& transform, Fmatrix& hidden, const Fmatrix* parent, const SKeyTable& keys);
	void BuildBoneMatrix(const CBoneData* bd, CBoneInstance& bi, const Fmatrix* parent, u8 channel_mask) override;
};
using namespace animation;
#include "methods.inc"

struct TheSide : Side
{
	std::unique_ptr<CKinematics> k;
	CKinematicsAnimated* a = nullptr;
	TheSide(const ModelData& data)
	{
		if (data.rigid) k.reset(new CKinematics);
		else k.reset(a = new CKinematicsAnimated);
		const size_t n = data.bones.size();
		k->bones = &data.bones;
		k->iRoot = data.root;
		k->bone_instances = (CBoneInstance*)calloc(n, sizeof(CBoneInstance));
		for (size_t i = 0; i < n; ++i) memset((void*)&k->bone_instances[i], 0, sizeof(CBoneInstance)), k->bone_instances[i].mTransform = k->bone_instances[i].mTransformHidden = k->bone_instances[i].mRenderTransform = Fidentity;
		k->visimask.assign(~u64(0));
		if (!a) return;
		a->blend_instances = (CBlendInstance*)calloc(n, sizeof(CBlendInstance));
		a->blend_pool.resize(32);
		memset((void*)a->blend_pool.data(), 0, 32 * sizeof(CBlend));
		for (const MotionSet* s : data.sets) a->m_Motions.push_back({nullptr, s->bones});
	}
	~TheSide()
	{
		if (a) free(a->blend_instances);
	}
	u32 count() override { return u32(k->bones->size()); }
	CBlend* pool() override { return a->blend_pool.data(); }
	std::vector<CBlend*> playing(u16 bone) override { auto& v = a->blend_instances[bone].Blend; return {v.begin(), v.end()}; }
	void play(u16 bone, const std::vector<CBlend*>& list) override
	{
		auto& v = a->blend_instances[bone].Blend;
		v.clear();
		for (CBlend* b : list) v.push_back(b);
	}
	void change(u16 bone, CBlend* b, bool add) override
	{
		CBlendInstance& i = a->blend_instances[bone];
		xrSRWLockGuard guard(&i.blend_lock, false);
		if (!add) { auto it = std::find(i.Blend.begin(), i.Blend.end(), b); if (it != i.Blend.end()) i.Blend.erase(it); }
		else if (i.Blend.size() < MAX_BLENDED) i.Blend.push_back(b);
	}
	void factor(int channel, float f) override { a->channels.set_factor(channel, f); }
	void show(u64 mask) override { k->visimask.assign(mask); }
	void hide(u64 mask) override // LL_SetBonesVisible
	{
		*(volatile u64*)&k->visimask.flags = mask;
		for (u32 i = 0; i < count(); ++i)
			if (!(mask >> i & 1)) k->HideBone(k->bone_instances, u16(i));
	}
	u64 visible() override { return k->visimask.flags; }
	void root(u16 bone) override { k->iRoot = bone; }
	CBoneInstance* instances() override { return k->bone_instances; }
	void all() override { k->Bone_Calculate((*k->bones)[k->iRoot], &Fidentity); }
	void branch(u16 bone, Fmatrix* parent) override { k->Bone_Calculate((*k->bones)[bone], parent); }
	void one(u16 bone, u8 mask, bool ignore, Fmatrix& out) override 
	{
		// The game only asks for bones below the root.
		u16 b = bone;
		while (b != k->iRoot && b != BI_NONE) b = (*k->bones)[b]->ParentID;
		if (b == BI_NONE) out = Fidentity; else k->Bone_GetAnimPos(out, bone, mask, ignore);
	}
};

// As the game has it: all in Rust.
#define NOW
#include "model.h"

struct TheSide : Side, IBlendDestroyCallback
{
	IKinematics* K;
	IKinematicsAnimated* A;
	std::vector<int> stopped;
	void BlendDestroy(CBlend& b) override { stopped.push_back(b.bone_or_part); }

	TheSide(const ModelData& data)
	{
		boned::begin();
		static u32 number; // all have other names
		std::vector<u32> all;
		for (u32 i = 0; i < data.boxes.size(); ++i) all.push_back(i);
		Bytes chunks = bones_file(data.parents, data.boxes.data());
		const Bytes motions = motions_file(all, {all, all, all, all}, nullptr, u32(data.motions.size()), // the last part is missing
		                                   [&](u32 m, u32 bone) -> const CMotion& { return data.motions[m][bone]; });
		chunks.add(motions.data(), motions.size());
		K = boned::load("model" + std::to_string(++number), chunks, true), A = K->dcast_PKinematicsAnimated();
		A->SetBlendDestroyCallback(this);
		memset((void*)&vis().box, 0, sizeof(Fbox)), memset((void*)&vis().sphere, 0, sizeof(Fsphere));
	}
	~TheSide() { boned::give_back(K), boned::end(); }
	vis_data& vis() { return K->dcast_RenderVisual()->getVisData(); }
	CBlend* pool() override { return A->pool; }
	void play_cycle(int part, int blend) override { A->parts[part].push_back(pool() + blend); }
	void play_fx(int blend) override { A->effects.push_back(pool() + blend); }
	void give(int bone, int blend) override
	{
		CBlend* list[MAX_BLENDED];
		u32 count = xr_rs_plays_of_bone(A, bone, list);
		if (count == MAX_BLENDED) return;
		list[count++] = pool() + blend;
		xr_rs_plays_set_bone(A, bone, list, count);
	}
	void factor(int channel, float f) override { A->LL_SetChannelFactor(channel, f); }
	void show(u64 mask) override { K->body.visible = mask; } // not LL_SetBonesVisible, which writes matrices
	void update(float dt, bool force, bool leave) override
	{
		models::the_models.now.frame = Device.dwFrame;
		A->LL_UpdateTracks(dt, force, leave);
	}
	void bones(u8 mask) override
	{
		if (mask == 0xff) return K->Bone_Calculate(&K->LL_GetData(0), &Fidentity);
		for (int i = 0; i < K->LL_BoneCount(); ++i)
		{
			SKeyTable t;
			keys(i, mask, t);
			matrix(i, t, i ? K->LL_GetBoneInstance(K->LL_GetData(i).GetParentID()).mTransform : Fidentity);
		}
	}
	void keys(int bone, u8 mask, SKeyTable& t) override { A->LL_BuldBoneMatrixDequatize(&K->LL_GetData(bone), mask, t); }
	void matrix(int bone, const SKeyTable& t, const Fmatrix& parent) override { A->LL_BoneMatrixBuild(bone, K->LL_GetBoneInstance(bone), &parent, t); }
	void box() override { K->CalculateBBox(TRUE); }
	State state() override
	{
		State s;
		s.pool.assign(pool(), pool() + POOL);
		for (u32 p = 0; p < MAX_PARTS; ++p) for (CBlend* b : A->parts[p]) s.cycles[p].push_back(b - pool());
		for (CBlend* b : A->effects) s.fx.push_back(b - pool());
		s.stopped = stopped;
		for (u16 i = 0; i < K->LL_BoneCount(); ++i) s.transforms.push_back(K->LL_GetBoneInstance(i).mTransform), s.hidden.push_back(K->LL_GetBoneInstance(i).mTransformHidden);
		s.box = vis().box, s.sphere = vis().sphere;
		return s;
	}
};
Side* new_side_engine(const ModelData& data) { return new TheSide(data); }

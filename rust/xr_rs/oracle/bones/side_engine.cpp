// As the game has it: all in Rust.
#define NOW
#include "model.h"

std::vector<BoneRead> read_bones(const Bytes& file, u16& root)
{
	boned::begin();
	IKinematics* K = boned::load("bones", file, false);
	std::vector<BoneRead> all;
	for (u16 i = 0; i < K->LL_BoneCount(); ++i)
	{
		const auto& B = K->LL_GetData(i);
		all.push_back({B.GetParentID(), B.bind_transform, B.m2b_transform});
	}
	root = models::root_in_file("bones");
	boned::give_back(K);
	return all;
}

struct TheSide : Side
{
	IKinematics* K;
	IKinematicsAnimated* A = nullptr;
	XrRsModelBody* body;
	TheSide(const ModelData& data)
	{
		boned::begin();
		static u32 files; // each has another name
		const std::string name = "model" + std::to_string(++files);
		Bytes chunks = data.file;
		std::vector<IKinematics*> others;
		if (!data.rigid)
		{
			std::vector<std::string> sets;
			for (const MotionSet* s : data.sets)
			{
				// The file was read for another model of the kind, which may lack some of the bones.
				std::vector<u32> there, all;
				for (u32 b = 0; b < s->bones.size(); ++b) if (s->bones[b]) there.push_back(b);
				Names names;
				for (u32 b : there) all.push_back(u32(names.size())), names.push_back(bone_name(b));
				const Bytes motions = motions_file(there, {all}, nullptr, s->count, [&](u32 m, u32 bone) -> const CMotion& { return (*s->bones[bone])[m]; });
				sets.push_back("file" + std::to_string(++files));
				rust_files()[sets.back() + ".omf"].assign((const char*)motions.data(), motions.size());
				Bytes other = bones_file(names, std::vector<int>(there.size()), nullptr);
				const Bytes from = boned::motions_from({sets.back()});
				other.add(from.data(), from.size());
				others.push_back(boned::load("other" + sets.back(), other, true));
			}
			const Bytes from = boned::motions_from(sets);
			chunks.add(from.data(), from.size());
		}
		K = boned::load(name, chunks, !data.rigid), A = K->dcast_PKinematicsAnimated(), body = &K->body;
		for (IKinematics* other : others) boned::give_back(other);
		body->root = data.root;
		for (u32 i = 0; i < body->count; ++i) memset((void*)&body->bones[i].mRenderTransform_prev, 0, 2 * sizeof(Fmatrix));
	}
	~TheSide() { boned::give_back(K), boned::end(); }
	u32 count() override { return body->count; }
	CBlend* pool() override { return A->pool; }
	std::vector<CBlend*> playing(u16 bone) override
	{
		std::vector<CBlend*> list(MAX_BLENDED);
		list.resize(xr_rs_plays_of_bone(A, bone, list.data()));
		return list;
	}
	void play(u16 bone, const std::vector<CBlend*>& list) override { xr_rs_plays_set_bone(A, bone, list.data(), u32(list.size())); }
	void change(u16 bone, CBlend* b, bool add) override
	{
		std::vector<CBlend*> list = playing(bone);
		if (!add) { auto it = std::find(list.begin(), list.end(), b); if (it != list.end()) list.erase(it); }
		else if (list.size() < MAX_BLENDED) list.push_back(b);
		play(bone, list);
	}
	void factor(int channel, float f) override { A->LL_SetChannelFactor(channel, f); }
	void show(u64 mask) override { body->visible = mask; } // without what LL_SetBonesVisible does to the matrices
	void hide(u64 mask) override { K->LL_SetBonesVisible(mask); }
	u64 visible() override { return body->visible; }
	void root(u16 bone) override { K->LL_SetBoneRoot(bone); }
	CBoneInstance* instances() override { return body->bones; }
	void all() override { K->Bone_Calculate(&K->LL_GetData(K->LL_GetBoneRoot()), &Fidentity); }
	void branch(u16 bone, Fmatrix* parent) override { K->Bone_Calculate(&K->LL_GetData(bone), parent); }
	void one(u16 bone, u8 mask, bool ignore, Fmatrix& out) override { if (!boned::alone(K, bone, mask, ignore, out)) out = Fidentity; }
};
Side* new_side_engine(const ModelData& data) { return new TheSide(data); }

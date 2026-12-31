// The little of bone.h, Kinematics.h and SkeletonCustom.h that the motions use: a model that knows its bones.
#pragma once
#define BI_NONE (u16(-1))
struct CBoneData { shared_str name; };
typedef xr_vector<CBoneData*> vecBones;
struct XrRsModelBody;
class IKinematics
{
public:
	vecBones* bones;
	const XrRsModelBody* body;
	u16 LL_BoneID(const char* name)
	{
		for (u32 i = 0; i < bones->size(); ++i) if (!strcmp(*(*bones)[i]->name, name)) return u16(i);
		return BI_NONE;
	}
	void Load(const char*, IReader*, u32) {}
	void LoadBones(const char*, IReader*) {}
};

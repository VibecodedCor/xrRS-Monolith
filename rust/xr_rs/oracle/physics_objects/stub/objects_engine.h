// Test-rig stand-in: what objects need of the engine, besides ../physics_world/stub/engine.h: the bones of a model, the thing that has an
// object, saved games and config files.
#pragma once
#include <list>
#include <map>
#include <string>
#define ENGINE_API
#define IC inline
#define ICF inline
#define DEFINE_MAP(K, T, N, I) typedef std::map<K, T> N; typedef std::map<K, T>::iterator I;
#define mk_pair std::make_pair
typedef xr_vector<u16> U16Vec;
typedef U16Vec::iterator U16It;
struct shared_str : std::string { using std::string::string; };
typedef char string64[64], string256[256], string1024[1024];
struct IReader { u32 r_u32() { return 0; } float r_float() { return 0; } void r(void*, int) {} };
struct IWriter { void w_u32(u32) {} void w_float(float) {} };
inline std::string make_string(const char* s, ...) { return s; }
inline int _GetItemCount(const char* s) { return *s ? 1 + int(std::count(s, s + strlen(s), ',')) : 0; }
inline char* _GetItem(const char* s, int i, char* out)
{
	while (i--) s = strchr(s, ',') + 1;
	const size_t n = strcspn(s, ",");
	return memcpy(out, s, n), out[n] = 0, out;
}
template <size_t n> void xr_strcpy(char (&out)[n], const char* s) { strncpy(out, s, n - 1), out[n - 1] = 0; }
constexpr u64 operator""ui64(unsigned long long v) { return v; }
inline int xr_strcmp(const char* a, const char* b) { return strcmp(a, b); }
namespace ALife { enum EHitType { eHitTypeBurn, eHitTypeShock, eHitTypeChemicalBurn, eHitTypeRadiation, eHitTypeTelepatic, eHitTypeWound,
	eHitTypeFireWound, eHitTypeStrike, eHitTypeExplosion, eHitTypeWound_2, eHitTypeLightBurn, eHitTypeMax }; }

#include "bone_excerpt.h" // made by build.sh
enum { bctDummy, bctPhysics, bctCustom };
class CPhysicsShell;
struct CBoneData : IBoneData
{
	u16 id, parent;
	std::vector<CBoneData*> children;
	SJointIKData IK_data;
	Fmatrix bind_transform;
	SBoneShape shape;
	Fobb obb;
	Fvector center_of_mass;
	float mass;
	u16 game_mtl_idx = 0;
	IBoneData& GetChild(u16 i) override { return *children[i]; }
	const IBoneData& GetChild(u16 i) const override { return *children[i]; }
	u16 GetSelfID() const override { return id; }
	u16 GetNumChildren() const override { return u16(children.size()); }
	const SJointIKData& get_IK_data() const override { return IK_data; }
	const Fmatrix& get_bind_transform() const override { return bind_transform; }
	const SBoneShape& get_shape() const override { return shape; }
	const Fobb& get_obb() const override { return obb; }
	const Fvector& get_center_of_mass() const override { return center_of_mass; }
	float get_mass() const override { return mass; }
	u16 get_game_mtl_idx() const override { return game_mtl_idx; }
	u16 GetParentID() const override { return parent; }
	float lo_limit(u8 k) const override { return IK_data.limits[k].limit.x; }
	float hi_limit(u8 k) const override { return IK_data.limits[k].limit.y; }
};
enum { MOST_BONES = 9 };
struct CInifile
{
	bool leave = false;
	const char* bone = "all";
	std::map<std::string, float> numbers; // of [capture]
	bool section_exist(const char* s) const { return strcmp(s, "capture") || !numbers.empty(); }
	bool line_exist(const char*, const char* line) const { return leave && !strcmp(line, "leave_joints"); }
	const char* r_string(const char*, const char*) const { return bone; }
	float r_float(const char*, const char* line) const { const auto i = numbers.find(line); return i == numbers.end() ? 0 : i->second; }
	u32 r_u32(const char* s, const char* line) const { return u32(r_float(s, line)); }
	s8 r_s8(const char*, const char*) const { return 0; }
};
struct XrRsModelBody // as in Kinematics.h
{
	CBoneInstance* bones;
	u64 visible;
	u32 count;
	u16 root;
	const u16* parents;
};
struct IKinematics
{
	XrRsModelBody body;
	std::vector<u16> parents;
	const XrRsModelBody* Body() // as it is now
	{
		parents.clear();
		for (const CBoneData& b : data) parents.push_back(b.parent);
		body = {bones, visible, u32(data.size()), root, parents.data()};
		return &body;
	}
	CInifile* user = 0;
	CInifile* LL_UserData() { return user; }
	std::vector<CBoneData> data;
	CBoneInstance bones[MOST_BONES];
	Fmatrix animated[MOST_BONES]; // relative to the bone before
	Fbox box;
	u64 visible;
	u16 root = 0;

	u16 LL_BoneCount() const { return u16(data.size()); }
	u16 LL_BoneID(const char* name) { return u16(atoi(name)); }
	u16 LL_BoneID(const shared_str& name) { return LL_BoneID(name.c_str()); }
	const char* LL_BoneName_dbg(u16) { return ""; }
	u16 LL_GetBoneRoot() { return root; }
	void LL_SetBoneRoot(u16 id) { root = id; }
	CBoneInstance& LL_GetBoneInstance(u16 id) { return bones[id]; }
	CBoneData& LL_GetData(u16 id) { return data[id]; }
	const IBoneData& GetBoneData(u16 id) const { return data[id]; }
	Fmatrix& LL_GetTransform(u16 id) { return LL_GetBoneVisible(id) ? bones[id].mTransform : bones[id].mTransformHidden; }
	const Fbox& GetBox() const { return box; }
	u64 LL_GetBonesVisible() { return visible; }
	void LL_SetBonesVisible(u64 v) { visible = v; }
	BOOL LL_GetBoneVisible(u16 id) { return BOOL(visible >> id & 1); }
	void LL_SetBoneVisible(u16 id, BOOL on, BOOL) { visible = on ? visible | u64(1) << id : visible & ~(u64(1) << id); }
	void LL_GetBindTransform(xr_vector<Fmatrix>& out)
	{
		out.resize(data.size());
		for (u16 i = 0; i < data.size(); ++i) out[i].mul_43(i == root || !i ? Fmatrix().identity() : out[data[i].parent], data[i].bind_transform); // from the root on
	}
	Fmatrix of_animation(u16 id) const { return id ? Fmatrix().mul_43(of_animation(data[id].parent), animated[id]) : animated[0]; }
	void Bone_GetAnimPos(Fmatrix& out, u16 id, u8, bool) { out = of_animation(id); }
	void CalculateBones_Invalidate() {}
	void CalculateBones(BOOL = FALSE)
	{
		for (u16 i = 0; i < data.size(); ++i)
		{
			CBoneInstance& b = bones[i];
			if (!b.callback_overwrite()) b.mTransform = i ? Fmatrix().mul_43(bones[data[i].parent].mTransform, animated[i]) : animated[0];
			if (b.callback()) b.callback()(&b);
		}
	}
	struct IKinematicsAnimated* dcast_PKinematicsAnimated() { return 0; }
	std::string getDebugName() { return ""; }
};

struct NET_Packet
{
	std::vector<char> all;
	size_t at = 0;
	void w(const void* p, size_t n) { all.insert(all.end(), (const char*)p, (const char*)p + n); }
	void r(void* p, size_t n) { memcpy(p, all.data() + at, n), at += n; }
};

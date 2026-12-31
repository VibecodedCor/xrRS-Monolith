// The original. In a namespace, so that it can live next to side_engine.cpp.
#include "side.h"
namespace plain
{
class CBlend;
class CKinematicsAnimated;
#include "skeletonmotiondefs.h"
#include "gen/cpp/plain/SkeletonMotions.h"
bool force_hands_bone_parts = false;
#include "gen/cpp/plain/SkeletonMotions.cpp"
const u32 MAX_ANIM_SLOT = 48;

class CKinematicsAnimated : public IKinematics
{
public:
	typedef IKinematics inherited;
	struct SMotionsSlot { shared_motions motions; xr_vector<MotionVec*> bone_motions; };
	typedef std::vector<SMotionsSlot> MotionsSlotVec;
	typedef MotionsSlotVec::iterator MotionsSlotVecIt;
	struct : MotionsSlotVec { void reserve(size_t n) { if (n < 70000) MotionsSlotVec::reserve(n); } } m_Motions;
	void* blend_instances;
	CPartition* m_Partition;
	u32 Update_LastTime;
	void BuildCycleIndex() {}
	void IBlend_Startup() {}
	void Load(const char* N, IReader* data, u32 dwFlags);
};
#include "gen/cpp/plain/load.inc"

static motions_container& container = *new motions_container;
static Ending load(void*& model, const std::string& name, std::string& chunks, Bones& bones)
{
	g_file_begin = chunks.data(), g_file_end = chunks.data() + chunks.size() - 16;
	IReader file(&chunks[0], int(chunks.size()) - 16);
	g_pMotionsContainer = &container;
	auto* k = new CKinematicsAnimated;
	model = k;
	k->bones = &bones.list;
	return ending_of([&] { k->Load(name.c_str(), &file, 0); });
}
static void free_model(void* model) { delete (CKinematicsAnimated*)model; }

// MotionIDCpp and the like: the last file counts
static s64 find(CKinematicsAnimated& k, const std::string& name, accel_map motions_value::* map)
{
	for (int i = int(k.m_Motions.size()) - 1; i >= 0; --i)
	{
		accel_map& m = k.m_Motions[i].motions.p_->*map;
		const auto it = m.find(name.c_str());
		if (it != m.end()) return i << 16 | it->second;
	}
	return -1;
}
static std::string describe(void* model, const std::vector<std::string>& names)
{
	CKinematicsAnimated& k = *(CKinematicsAnimated*)model;
	std::string s = "files " + number(k.m_Motions.size());
	for (auto& n : names) s += "\n" + text(n.c_str()) + number(find(k, n, &motions_value::m_motion_map)) + number(find(k, n, &motions_value::m_cycle)) + number(find(k, n, &motions_value::m_fx));
	s += "\nparts " + number(k.m_Partition->count());
	for (u16 i = 0; i < k.m_Partition->count(); ++i)
	{
		s += "\npart ";
		for (u32 b : k.m_Partition->part(i)->bones) s += number(b);
	}
	for (auto& n : names) if (!n.empty()) // the old C++ cannot look at a part without a name
	{
		int found = -1;
		for (int i = MAX_PARTS - 1; i >= 0; --i)
			if (const CPartDef* p = k.m_Partition->part(i)) if (p->Name.c_str() && !strcasecmp(p->Name.c_str(), n.c_str())) found = i;
		if (found >= 0) s += "\npart " + text(n.c_str()) + number(found);
	}
	for (auto& slot : k.m_Motions)
	{
		motions_value& v = *slot.motions.p_;
		s += "\nfile " + text(v.m_id.c_str());
		for (u32 i = 0; i < v.m_mdefs.size(); ++i)
		{
			CMotionDef& d = v.m_mdefs[i];
			const char* name = nullptr;
			for (auto& n : v.m_motion_map) if (n.second == i) { name = n.first.c_str(); break; }
			s += "\ndefinition " + text(name) + hex(&d.bone_or_part, 14);
			for (auto& m : d.marks)
			{
				s += text(m.name.c_str());
				for (auto& t : m.get_intervals()) s += hex(&t, 8);
			}
		}
		for (u32 b = 0; b < k.bones->size(); ++b)
		{
			MotionVec* all = slot.bone_motions[b];
			s += "\nbone " + number(b);
			if (all) for (CMotion& m : *all)
			{
				s += "\n  " + number(m.get_count()) + number(m.test_flag(0xff));
				s += hex(m._keysR.bytes().data(), m._keysR.bytes().size());
				if (m.test_flag(flTKeyPresent)) s += (m.test_flag(flTKey16IsBit) ? hex(m._keysT16.bytes().data(), m._keysT16.bytes().size()) : hex(m._keysT8.bytes().data(), m._keysT8.bytes().size())) + hex(&m._sizeT, 12);
				s += hex(&m._initT, 12);
			}
		}
	}
	return s;
}
static void replace(void* model, u32 motion, const std::vector<Mark>& marks)
{
	MotionDefVec& all = *((CKinematicsAnimated*)model)->m_Motions[motion >> 16].motions.motion_defs();
	if (u16(motion) >= all.size()) return;
	auto& to = all[u16(motion)].marks;
	to.clear();
	for (auto& m : marks)
	{
		motion_marks one;
		one.name = m.name.c_str();
		one.intervals.assign(m.list.begin(), m.list.end());
		to.push_back(one);
	}
}
static void clean() { container.clean(false); }
static void finish() { container.container.clear(); }
static void hands(bool on) { force_hands_bone_parts = on; }
static motion_marks marks(const Intervals& m) { motion_marks r; r.intervals.assign(m.begin(), m.end()); return r; }
static bool between(const Intervals& m, float t0, float t1) { return marks(m).is_mark_between(t0, t1); }
}
const Side plain_side = {plain::load, plain::free_model, plain::describe, plain::replace, plain::clean, plain::finish, plain::hands, plain::between};

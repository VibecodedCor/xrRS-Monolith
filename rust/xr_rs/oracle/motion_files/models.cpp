// The models of today, with the engine's own headers.
#include "stdafx.h"
#include "../common/boned.h"
#include "engine.h"
#include <sys/mman.h>
extern "C" void xr_rs_motion_store_clean();
DeviceStub Device;
Fmatrix Fidentity;
CRandom Random;

namespace engine
{
static void (*g_say)(const char*);
static struct Said { u32 size; char text[1 << 20]; }* g_said; // what the other process says
static bool g_is_other = false;
static thread_local models::Bytes g_file; // of the model that is being loaded
static void tell(const char* line);
void begin(void (*say)(const char* line))
{
	boned::begin(tell);
	models::the_models.file = [](LPCSTR, const auto& read) { return read(g_file.data(), u32(g_file.size())), true; };
	models::the_models.hands.section = "arms";
	g_say = say;
	g_said = (Said*)mmap(nullptr, sizeof(Said), PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
}
static void tell(const char* line)
{
	if (!g_is_other) return g_say(line);
	const u32 size = u32(strlen(line));
	if (g_said->size + size + 1 > sizeof(Said::text)) return;
	memcpy(g_said->text + g_said->size, line, size), g_said->size += size, g_said->text[g_said->size++] = '\n';
}
static ::Bytes file_of(const std::string& chunks, const Names& bones)
{
	::Bytes all = bones_file(bones, std::vector<int>(bones.size()), nullptr);
	all.add(chunks.data(), chunks.size());
	return all;
}
void* load(const std::string& name, const std::string& chunks, const Names& bones)
{
	g_file = boned::file(file_of(chunks, bones), true);
	return xr_rs_pool_create(name.c_str(), false)->dcast_PKinematics();
}
int try_to_load(const std::string& name, const std::string& chunks, const Names& bones, std::string& said)
{
	g_said->size = 0;
	fflush(nullptr);
	const pid_t child = fork();
	if (!child) g_is_other = true, freopen("/dev/null", "w", stderr), load(name, chunks, bones), _exit(0);
	int status;
	waitpid(child, &status, 0);
	if (!status) return 0;
	said.assign(g_said->text, g_said->size);
	return WIFSIGNALED(status) && WTERMSIG(status) == SIGABRT ? 1 : 2;
}
void free(void* model) { boned::give_back((IKinematics*)model); }

static const XrRsMoves* moves(void* model) { return ((IKinematics*)model)->dcast_PKinematicsAnimated()->moves; }
static std::string hex(const void* p, size_t n)
{
	std::string s;
	for (size_t i = 0; i < n; ++i) { const u8 b = ((const u8*)p)[i]; s += "0123456789abcdef"[b >> 4]; s += "0123456789abcdef"[b & 15]; }
	return s + " ";
}
static std::string text(const char* s) { return s ? "\"" + std::string(s) + "\" " : "- "; }
static std::string number(long long n) { return std::to_string(n) + " "; }
std::string describe(void* model, const std::vector<std::string>& names)
{
	IKinematics& K = *(IKinematics*)model;
	IKinematicsAnimated& k = *K.dcast_PKinematicsAnimated();
	std::string s = "files " + number(k.LL_MotionsSlotCount());
	const auto id = [](MotionID id) { return number(id.valid() ? (long long)id.val : -1); };
	for (auto& n : names) s += "\n" + text(n.c_str()) + id(k.LL_MotionID(n.c_str())) + id(k.ID_Cycle_Safe(n.c_str())) + id(k.ID_FX_Safe(n.c_str()));
	s += "\nparts " + number(k.LL_PartCount());
	for (u16 i = 0; i < k.LL_PartCount(); ++i)
	{
		s += "\npart ";
		u32 count;
		const u32* bones = xr_rs_moves_part(k.moves, i, &count);
		for (u32 b = 0; b < count; ++b) s += number(bones[b]);
	}
	for (auto& n : names) if (!n.empty()) // the old C++ cannot look at a part without a name
	{
		const u16 found = k.LL_PartID(n.c_str());
		if (found != BI_NONE) s += "\npart " + text(n.c_str()) + number(found);
	}
	for (u16 f = 0; f < k.LL_MotionsSlotCount(); ++f)
	{
		s += "\nfile " + text(k.LL_MotionDefName_dbg(MotionID(f, 0)).second);
		for (u32 i = 0; i < 0xffff && k.LL_HasMotion(MotionID(f, i)); ++i)
		{
			const auto* d = k.LL_GetMotionDef(MotionID(f, i));
			s += "\ndefinition " + text(k.LL_MotionDefName_dbg(MotionID(f, i)).first) + hex(&d->bone_or_part, 14);
			for (auto& m : d->marks)
			{
				s += text(m.name);
				for (auto& t : m.get_intervals()) s += hex(&t, 8);
			}
		}
		MotionID bad;
		bad.val = 0xffff0000;
		const auto* const none = k.LL_GetMotion(bad, 0);
		for (u16 b = 0; b < K.LL_BoneCount(); ++b)
		{
			s += "\nbone " + number(b);
			for (u32 i = 0; i < 0xffff; ++i)
			{
				const auto* m = k.LL_GetMotion(MotionID(f, i), b);
				if (m == none) break;
				const u32 count = m->get_count(), flags = m->_flags;
				s += "\n  " + number(count) + number(flags);
				s += flags & 2 ? hex(&m->_turns, 8) : hex((void*)m->_turns, count * 8); // flRKeyAbsent
				if (flags & 1) s += hex((void*)m->_places, count * (flags & 4 ? 6 : 3)) + hex(&m->_sizeT, 12); // flTKeyPresent, flTKey16IsBit
				s += hex(&m->_initT, 12);
			}
		}
	}
	return s;
}
void replace(void* model, u32 motion, const std::vector<Marks>& marks)
{
	std::vector<MarksNow> list; // only for the call
	for (auto& m : marks) list.push_back({m.name.c_str(), {m.list.data(), u32(m.list.size())}});
	MotionID id;
	id.val = motion;
	((IKinematics*)model)->dcast_PKinematicsAnimated()->LL_ReplaceMarks(id, list.data(), u32(list.size()));
}
bool between(const std::vector<std::pair<float, float>>& marks, float t0, float t1) { return MarksNow{nullptr, {marks.data(), u32(marks.size())}}.is_mark_between(t0, t1); }
void hands(bool have_one_file) { models::the_models.hands.share_parts = have_one_file; }
void clean() { xr_rs_motion_store_clean(); }
void end() { xr_rs_pool_end(); }
const u32* bones_of_part(void* model, u16 part, u32& count) { return xr_rs_moves_part(moves(model), part, &count); }
const void* file(void* model, u16 number) { return xr_rs_moves_set(moves(model), number); }
}

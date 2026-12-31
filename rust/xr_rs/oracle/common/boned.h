// Models with bones as the engine has them, for rigs that make the files: Rust reads those as in the game. Goes with
// the old C++ in the same file, whose motions have the same names. Include after the engine's maths. The rig's build.sh
// calls common/visuals.sh.
#pragma once
#define RIG_BONED
#include <memory>
#include <set>
#include "game_files.h"
#include "../animation/files.h"
#ifndef ZeroMemory
#define ZeroMemory(p, n) memset((void*)(p), 0, n)
#endif
typedef const char* LPCSTR;
struct IWriter { void w_u32(u32) {} void w_float(float) {} };
#ifndef RIG_SHARED_STR // the rig has its own
struct shared_str // equal strings are the same string in memory
{
	const char* p = nullptr;
	shared_str() {}
	shared_str(const char* s) { static std::set<std::string> all; if (s && *s) p = all.insert(s).first->c_str(); }
	const char* operator*() const { return p; }
	const char* c_str() const { return p; }
};
#endif
#define CMotion MotionNow
#define CMotionDef MotionDefNow
#define motion_marks MarksNow
#define fQuantizerRangeExt RangeNow
#include "visuals.h"
#undef CMotion
#undef CMotionDef
#undef motion_marks
#undef fQuantizerRangeExt
#include "models.h"
extern "C"
{
	u32 xr_rs_plays_of_bone(const IKinematicsAnimated* K, u16 bone, CBlend** out);
	void xr_rs_plays_set_bone(IKinematicsAnimated* K, u16 bone, CBlend* const* list, u32 count);
	const u32* xr_rs_moves_part(const XrRsMoves* moves, u16 part, u32* count);
	void xr_rs_motion_store_size(u32* files, u32* keys);
}
extern "C" int psSkeletonUpdate;

struct XrRsConfigEngine { const u8* lead_bytes; void (*log)(LPCSTR); void (*missing)(LPCSTR, LPCSTR, bool); void (*stop)(LPCSTR); void *strings, *container; }; // xr_rs_configs.h
extern "C" void* xr_rs_strings_new(u32 node_size, void (*make)(void* node, char* text, u64 hash, u32 len));
extern "C" void xr_rs_configs_engine(const XrRsConfigEngine* engine);

namespace boned
{
inline void begin(void (*log)(LPCSTR) = [](LPCSTR) {})
{
	static bool begun = false;
	if (begun) return;
	begun = true;
	models::begin(), rust_files();
	// For the text file beside a model
	struct Node { u32 used; const char* text; u64 hash; u32 length; };
	void* strings = xr_rs_strings_new(sizeof(Node), [](void* to, char* text, u64 hash, u32 len) { *(Node*)to = {0, text, hash, len}; });
	static const u8 lead_bytes[256] = {};
	static const auto stop = [](LPCSTR why) { printf("DIFFERS: a config: %s\n", why), exit(1); };
	static const XrRsConfigEngine engine = {lead_bytes, log, [](LPCSTR, LPCSTR line, bool) { stop(line); }, [](LPCSTR why) { stop(why); }, strings, strings};
	xr_rs_configs_engine(&engine);
}
// The file of a model without anything to see. chunks: bones, and motions or motions_from
inline models::Bytes file(const ::Bytes& chunks, bool is_moving)
{
	models::Header h;
	h.kind = is_moving ? 3 : 10;
	models::Bytes all = models::without_parts(h);
	all.insert(all.end(), chunks.begin(), chunks.end());
	return all;
}
// The chunk with the names of its files with motions, which are in rust_files() with .omf behind them
inline ::Bytes motions_from(const std::vector<std::string>& files)
{
	::Bytes text, all;
	std::string list;
	for (auto& f : files) list += (list.empty() ? "" : ",") + f;
	text.text(list), all.chunk(19, text);
	return all;
}
inline u32 alive = 0; // models
inline IKinematics* load(const std::string& name, const ::Bytes& chunks, bool is_moving)
{
	models::the_models.files[name] = file(chunks, is_moving), ++alive;
	return xr_rs_pool_create(name.c_str(), false)->dcast_PKinematics();
}
inline void give_back(IKinematics* K) { --alive, xr_rs_pool_give_back(K->dcast_RenderVisual(), true); }
// Nothing may be left when nobody has a model any more.
inline void end()
{
	if (alive) return;
	xr_rs_pool_end();
	auto& all = models::the_models;
	u32 files, keys;
	xr_rs_motion_store_size(&files, &keys);
	if (all.settings_alive || all.locks || files || keys) printf("DIFFERS: something of a model is left: %d %d %u %u\n", all.settings_alive, all.locks, files, keys), exit(1);
	all.files.clear(), rust_files().clear();
}
// Bone_GetAnimPos, but for bones that are not below the root: the engine stops there.
inline bool alone(IKinematics* K, u16 bone, u8 channels, bool without_calls, Fmatrix& out)
{
	u16 b = bone;
	while (b != K->LL_GetBoneRoot() && b != BI_NONE) b = K->Body()->parents[b];
	if (b == BI_NONE) return false;
	K->Bone_GetAnimPos(out, bone, channels, without_calls);
	return true;
}
}

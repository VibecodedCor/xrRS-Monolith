// What main.cpp asks both sides.
#pragma once
#include "xrCore.h"
#include "bone.h"
#include "motion_excerpt.h"

typedef std::vector<std::pair<float, float>> Intervals;
struct Mark { std::string name; Intervals list; };
struct Bones // of a kind of model
{
	std::vector<std::string> names;
	std::vector<CBoneData> data;
	vecBones list;
};
// How loading a model ended. Out of its bounds: it read or wrote what is not there.
enum Ending { Loaded, StoppedWithMessage, OutOfBounds };
struct Side
{
	// as the engine does it. chunks: all of its file but the bones, with 16 zeros after the end
	Ending (*load)(void*& model, const std::string& name, std::string& chunks, Bones& bones);
	void (*free)(void* model);
	// Everything a model can do, in words and numbers: which motions have these names, the parts, how motions are played, keys
	std::string (*describe)(void* model, const std::vector<std::string>& names);
	void (*replace)(void* model, u32 motion, const std::vector<Mark>& marks);
	void (*clean)(); // forgets the files that no model uses
	void (*finish)(); // forgets all, also what a game that stopped has left
	void (*hands)(bool on); // force_hands_bone_parts
	bool (*between)(const Intervals& m, float t0, float t1);
};
extern const Side plain_side, engine_side;

// The same words for both sides
inline std::string hex(const void* p, size_t n)
{
	std::string s;
	for (size_t i = 0; i < n; ++i) { const u8 b = ((const u8*)p)[i]; s += "0123456789abcdef"[b >> 4]; s += "0123456789abcdef"[b & 15]; }
	return s + " ";
}
inline std::string text(const char* s) { return s ? "\"" + std::string(s) + "\" " : "- "; }
inline std::string number(s64 n) { return std::to_string(n) + " "; }
inline std::string g_why; // it stopped the last time
template <class F> Ending ending_of(F load)
{
	try { load(); return Loaded; }
	catch (const Stopped& e) { g_why = e.why; return e.said ? StoppedWithMessage : OutOfBounds; }
	catch (const std::exception& e) { g_why = e.what(); return OutOfBounds; }
}

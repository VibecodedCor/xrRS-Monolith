// What the rigs for ODE (physics_ode_*) share: random numbers, comparing, main(). A rig's main.cpp
// includes this first, then sets up:
//     TYPES, type_name     what it compares, in the order of its enum
//     void one_run()       gives both sides the same input, with COMPARE
//     #include "rig_main.h"
//
//     rig <thousands> <seed> [command line of the game, such as -xr_rs_ph_check] [first]
#pragma once
#include "stdafx.h"
#include "../xrCore/xr_rs.h"
#include <algorithm>
#include <cfloat>
#include <random>
#include <xmmintrin.h>

// Every function twice: ODE as it was has "then_" before its names.
#define BOTH(result, name, ...) extern "C" result name(__VA_ARGS__); extern "C" result then_##name(__VA_ARGS__)
typedef float* Out;
typedef const float* In;

CoreStub Core;
unsigned xr_rs_abi_version() { return XR_RS_ABI_VERSION; }
static std::vector<void (*)()> g_reports;
void xr_rs_add_exit_report(void (*report)()) { g_reports.push_back(report); }

// The quick stepper puts its work in a random order. For rigs that step the world, like ODE did it with the random
// numbers of stub/ode.h
inline void same_shuffle(int* order, int count)
{
	static std::mt19937 random(1);
	std::shuffle(order, order + count, random);
}

// ---- random input ------------------------------------------------------------------------
static u64 g_state;
static u32 rnd()
{
	g_state += 0x9E3779B97F4A7C15ull;
	u64 z = g_state;
	z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ull;
	z = (z ^ (z >> 27)) * 0x94D049BB133111EBull;
	return u32((z ^ (z >> 31)) >> 32);
}
static u32 below(u32 n) { return rnd() % n; }
static float unit() { return float(rnd() >> 8) / 16777216.f; }
static float span(float a) { return (unit() * 2 - 1) * a; }

enum Style
{
	SMOOTH, // ordinary numbers
	GRID, // multiples of 1/8: exact ties
	NASTY, // now and then zeros of both signs, denormals, infinities, NaN, huge and tiny numbers
};
static Style g_style;
static float num(float size)
{
	static const float special[] = {0.f, -0.f, 1e-40f, -1e-40f, 1e-7f, -1e-5f, 1e19f, -1e19f, FLT_MAX, INFINITY, -INFINITY, NAN};
	if (g_style == NASTY && !below(12)) return special[below(12)];
	if (g_style == GRID || (g_style == NASTY && below(2))) return floorf(span(size) * 8) / 8;
	return span(size);
}
static float above_zero(float size) { return g_style == NASTY ? num(size) : g_style == GRID ? float(1 + below(u32(size * 8))) / 8 : unit() * size + 0.001f; }

// ---- comparing ---------------------------------------------------------------------------
// NaN is compared as "both NaN": its sign and payload are up to the compiler, not to the code.
static bool same(const float* a, const float* b, int n)
{
	for (int i = 0; i < n; ++i)
		if (memcmp(a + i, b + i, 4) && (a[i] == a[i] || b[i] == b[i])) return false;
	return true;
}

extern const char* const type_name[];
void one_run();

static u64 g_count[32], g_answers[32][3], g_differ, g_run;
static bool g_first;

// Both work on the same "count" numbers, more than they are meant to write.
template <typename Then, typename Now>
static void compare(int type, const char* name, const float* start, int count, Then then, Now now)
{
	static std::vector<float> va, vb;
	va.assign(start, start + count);
	vb.assign(start, start + count);
	float *const a = va.data(), *const b = vb.data();
	then(a);
	now(b);
	g_count[type]++;
	int answer = 0; // 0: nothing changed, 1: numbers, 2: with NaN or infinity
	for (int i = 0; i < count; ++i) if (memcmp(a + i, start + i, 4)) answer = std::max(answer, a[i] - a[i] == 0 ? 1 : 2);
	g_answers[type][answer]++;
	if (same(a, b, count)) return;
	if (g_differ++ < 8)
	{
		printf("  DIFFERS: %s, input %d, run %llu\n", name, g_style, (unsigned long long)g_run);
		for (int i = 0; i < count; ++i) if (!same(a + i, b + i, 1)) printf("  number %d: C++ %.9g (%08x), now %.9g (%08x)\n", i, a[i], ((u32*)a)[i], b[i], ((u32*)b)[i]);
	}
	if (g_first) exit(1);
}
#define COMPARE(type, start, count, name, ...) compare(type, #name, start, count, [&](float* r) { then_##name(__VA_ARGS__); }, [&](float* r) { name(__VA_ARGS__); })

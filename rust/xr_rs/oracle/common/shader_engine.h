#pragma once
// XrRsShaderEngine (src/Layers/xrRender/xr_rs_shaders.h) for a rig that needs only a part of it. Whoever calls anything
// that the rig did not give crashes.
#include <cstddef>
struct RigShaderEngine
{
	const void *screen = nullptr, *options = nullptr;
	void* not_given_1[5] = {};
	int (*reflect)(const void* code, size_t size, void** to) = nullptr;
	void* (*signature)(const void* code, size_t size) = nullptr;
	void* compile = nullptr;
	void (*show)(unsigned kind, const char* name, const void* code, size_t size) = nullptr;
	void* not_given_2[7] = {};
	void (*log)(const char* text) = nullptr;
	void (*fatal)(const char* what, int answer) = nullptr;
	void (*quit)(const char* why) = nullptr;
};
static_assert(sizeof(RigShaderEngine) == 168 && offsetof(RigShaderEngine, log) == 18 * 8, "as in engine.rs");
extern "C" void xr_rs_shader_engine(const RigShaderEngine* engine);
// What the game was started with, without the -
extern "C" void xr_rs_rig_option(const char* option, bool given);

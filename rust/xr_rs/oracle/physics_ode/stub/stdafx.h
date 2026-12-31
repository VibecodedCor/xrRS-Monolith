// Test-rig stand-in for xrPhysics' stdafx.h.
#pragma once
#include "math/xrCore.h"
#include <atomic>
#include <cstdarg>
#include <cstring>
#include <mutex>
#include <string>
#include <vector>
#define xr_vector std::vector

inline std::vector<std::string> g_messages; // the engine's log
inline void Msg(const char* format, ...)
{
	char text[1024];
	va_list args;
	va_start(args, format);
	vsnprintf(text, sizeof text, format, args);
	va_end(args);
	g_messages.push_back(text);
}

// Test-rig stand-in for xrPhysics' stdafx.h. The maths (xrCore/vector.h), the ODE headers and the
// colliders are the engine's own files.
#pragma once
#include "math/xrCore.h"
#include <cstdarg>
#include <malloc.h>
#include <string>
#include <vector>

#define __stdcall
#define _cdecl
#define XRPHYSICS_API
#define XRPHYSICS_EXPORTS
#define dSINGLE
#define VERIFY2(...) do {} while (0)
#define R_ASSERT(e) do { if (!(e)) abort(); } while (0)
#undef M_SQRT1_2 // vector.h has it as a float, and ODE makes a macro of it if there is none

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

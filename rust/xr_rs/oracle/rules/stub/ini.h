#pragma once
#include "common.h"
// Like the engine's, it has no text for a line that is there without a value
struct RealIni : RigConfig
{
	LPCSTR r_string(LPCSTR s, LPCSTR l) const { LPCSTR text = RigConfig::r_string(s, l); return *text ? text : nullptr; }
	LPCSTR r_string(const shared_str& s, LPCSTR l) const { return r_string(*s, l); }
};
#undef CInifile
#define CInifile RealIni
#define pSettings ((RealIni*)pSettings)

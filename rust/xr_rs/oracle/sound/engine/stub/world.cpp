// The parts of the engine that xrSound leans on, as small as they can be.
#include "stdafx.h"
#include "../xrEngine/XR_IOConsole.h"
#include "../rig.h"
#include <stdarg.h>

CRandom Random;
DeviceStub Device;
RigFS FS;
RigCore Core;
RigMemory Memory;
double rig_clock = 0;
namespace CPU { IdStub ID = {_CPU_FEATURE_SSE, 1}; }
CConsole* Console = nullptr;
void CConsole::Execute(const char* c) { say("console %s", c); }

shared_str& shared_str::operator=(const char* s)
{
	static std::set<std::string> pool;
	static std::mutex busy;
	std::lock_guard<std::mutex> own(busy);
	p = s ? &*pool.insert(s).first : nullptr;
	return *this;
}

IReader* RigFS::r_open(const char* name)
{
	auto f = files.find(name);
	if (f == files.end()) return nullptr;
	++opened;
	return xr_new<IReader>(f->second.data(), int(f->second.size()), 0);
}

int RigFS::file_list(FS_FileSet& out, const char* folder, u32, const char*)
{
	const std::string start = folder + std::string("/");
	for (auto& f : files)
		if (f.first.size() > 4 && f.first.substr(f.first.size() - 4) == ".ogg" && !f.first.compare(0, start.size(), start))
			out.insert({f.first.substr(start.size())});
	return int(out.size());
}

void _decompressLZ(u8**, unsigned*, void*, unsigned) { rig_fail("compressed chunk"); }
#include "_open_chunk.inc"
#include "_reader.inc"

// ---- log ----
void Msg(const char* format, ...)
{
	char text[2048];
	va_list args;
	va_start(args, format);
	vsnprintf(text, sizeof(text), format, args);
	va_end(args);
	if (strstr(text, "xr_rs:")) fprintf(stderr, "%s\n", text); // differs between the versions on purpose
	else say("log %s", text);
}
void Log(const char* a) { Msg("%s", a); }
void Log(const char* a, const char* b) { Msg("%s %s", a, b); }
void Log(const char* a, unsigned b) { Msg("%s %u", a, b); }

#ifdef XR_USE_RUST
static void (*reports[16])();
static int report_count;
void xr_rs_add_exit_report(void (*r)()) { reports[report_count++] = r; }
void rig_reports() { for (int i = 0; i < report_count; ++i) reports[i](); }
#else
void rig_reports() {}
#endif

// ---- devices ----
u32 rig_devices = 7, rig_max_sources = 1000;

// As the game has it.
#define XR_USE_RUST
#include "side.h"
#include "xr_rs_check.h"
#include "../common/config_engine.h"
#define private public
#include "gen/cpp/engine/side.inc"
#include "_reader.inc" // the one copy of the engine's reader
const Side engine_side = {load};

CoreStub Core = {""};
void set_engine_mode(const char* params) { Core.Params = params; }
static std::vector<void (*)()> g_reports;
void xr_rs_add_exit_report(void (*report)()) { g_reports.push_back(report); }
void engine_report() { for (auto r : g_reports) r(); }

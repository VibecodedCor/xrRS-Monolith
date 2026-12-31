// Test-rig stand-in for what the zones of scripts include, on top of the one for anomalies.
#pragma once
#define RIG_LEVEL
#define RIG_SCRIPTS
#include "zone.h"

namespace GameGraph { typedef u16 _GRAPH_ID; }
struct CPatrolPoint { Fvector p; const Fvector& position() const { return p; } };
struct RigVertex { CPatrolPoint point; const CPatrolPoint& data() const { return point; } };
struct SPatrolPoint { Fvector position; };
struct CPatrolPath { RigVertex points[2]; const RigVertex* vertex(u32 i) const { return points + i; } const SPatrolPoint* point(u32 i) const { return (const SPatrolPoint*)(points + i); } };
struct RigPaths { CPatrolPath path; const CPatrolPath* safe_path(LPCSTR, bool, bool) const { return &path; } };
struct RigAi { RigPaths paths; RigPaths& patrol_paths() { return paths; } };
RigAi& ai();
inline const CPatrolPath* xr_rs_ways_find_mended(LPCSTR, bool) { return &ai().paths.path; }

namespace GameObject { enum { eZoneEnter, eZoneExit }; }
struct RigCallback { int kind; void operator()(CScriptGameObject* zone, CScriptGameObject* who) { note("callback %d: %d %d", kind, zone->id, who->id); } };
inline RigCallback callback(int kind) { return {kind}; }

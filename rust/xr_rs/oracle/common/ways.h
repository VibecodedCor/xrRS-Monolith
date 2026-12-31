#pragma once
// Gives Rust the patrol paths of a rig: rust/xr_rs/src/navigation/paths.rs has all of the game. No level is played, so points
// keep the cells that they have.
#include "config_engine.h"
#include <cstring>
#include <string>
#include <vector>

struct RigWayPoint { unsigned id; std::string name; float place[3]; unsigned flags, cell; unsigned short crossing; std::vector<unsigned> links; };
struct RigWay { std::string name; std::vector<RigWayPoint> points; };
class CGameGraph;
class CPatrolPath;
extern "C"
{
	CGameGraph* xr_rs_map_open(const void* data, size_t size);
	void xr_rs_map_close(CGameGraph* map);
	bool xr_rs_ways_load(const void* data, size_t size, const CGameGraph& map);
	const CPatrolPath* xr_rs_ways_find(const char* name);
}
class RigWayFile
{
	std::string all;
	template <class T> RigWayFile& put(const T& what) { all.append((const char*)&what, sizeof what); return *this; }
	RigWayFile& text(const std::string& what) { all.append(what.c_str(), what.size() + 1); return *this; }
	RigWayFile& chunk(unsigned id, const RigWayFile& what) { put(id).put(unsigned(what.all.size())).all += what.all; return *this; }

public:
	static void give(const std::vector<RigWay>& ways, void (*log)(const char*) = nullptr)
	{
		RigWayFile file, list;
		for (unsigned i = 0; i < ways.size(); ++i)
		{
			RigWayFile points, links;
			for (const auto& p : ways[i].points)
			{
				RigWayFile point;
				point.text(p.name).put(p.place).put(p.flags).put(p.cell).put(p.crossing);
				points.chunk(unsigned(&p - ways[i].points.data()), RigWayFile().chunk(0, RigWayFile().put(p.id)).chunk(1, point));
				if (p.links.empty()) continue;
				links.put(p.id).put(unsigned(p.links.size()));
				for (unsigned to : p.links) links.put(to).put(1.f);
			}
			RigWayFile way;
			way.chunk(0, RigWayFile().put(unsigned(ways[i].points.size()))).chunk(1, points).chunk(2, links);
			list.chunk(i, RigWayFile().chunk(0, RigWayFile().text(ways[i].name)).chunk(1, way));
		}
		file.chunk(0, RigWayFile().put(unsigned(ways.size()))).chunk(1, list);
		give_rust_configs(nullptr, nullptr, log);
		static const char empty[1 + 2 + 4 + 4 + 16 + 1] = {10};
		static const CGameGraph* const map = xr_rs_map_open(empty, sizeof empty);
		if (!map || !xr_rs_ways_load(file.all.data(), file.all.size(), *map)) fprintf(stderr, "Rust does not take the paths\n"), abort();
	}
};

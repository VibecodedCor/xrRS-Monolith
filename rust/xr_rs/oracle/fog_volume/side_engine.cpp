// As the game has it
#include "scene.h"
namespace engine
{
#include "gen/cpp/new.inc"
#include "drawn.inc"
	struct TheSide : Side
	{
		std::vector<dxRender_Visual*> volumes;
		void create() override { xr_rs_fog_watched(drawn::drawer), fog_volumes::create(); }
		void screen() override { fog_volumes::new_screen(); }
		void destroy() override { fog_volumes::destroy(); }
		bool load(IReader& r) override
		{
			// As graphics/level_load.rs reads it
			std::string profile;
			r.r_string(profile);
			const Fmatrix* place = (const Fmatrix*)r.pointer();
			r.advance(sizeof(Fmatrix));
			const u32 count = r.r_u32();
			const Fmatrix* obstacles = (const Fmatrix*)r.pointer();
			r.advance(count * sizeof(Fmatrix));
			dxRender_Visual* v = fog_volumes::load(profile.c_str(), place, obstacles, count);
			if (v) volumes.push_back(v), note_visual(*v);
			return v;
		}
		void draw(u32 n) override { fog_volumes::draw(*volumes[n]); }
		void clear() override { for (auto v : volumes) delete v; volumes.clear(); }
	};
}
Side* new_side_engine() { return new engine::TheSide; }

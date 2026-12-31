// As it was
#include "scene.h"
namespace plain
{
#include "gen/cpp/old.inc"
	struct TheSide : Side
	{
		std::vector<dxRender_Visual*> volumes;
		void create() override { FluidManager.Initialize(70, 70, 70); FluidManager.SetScreenSize(Device.dwWidth, Device.dwHeight); }
		void screen() override { FluidManager.SetScreenSize(Device.dwWidth, Device.dwHeight); }
		void destroy() override { FluidManager.Destroy(); }
		bool load(IReader& r) override
		{
			auto v = new dx103DFluidVolume;
			v->Load("", &r, 0);
			volumes.push_back(v), note_visual(*v);
			return true;
		}
		void draw(u32 n) override { volumes[n]->Render(1.f); }
		void clear() override { for (auto v : volumes) delete v; volumes.clear(); }
	};
}
Side* new_side_plain() { return new plain::TheSide; }

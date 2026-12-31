// As the game has it: all in Rust.
#define NOW
#include "model.h"

struct TheSide : Side
{
	IKinematics* K;
	IKinematicsAnimated* A;
	std::string name;
	Destroyed destroyed;
	TheSide(const ModelData& data)
	{
		boned::begin();
		static u32 number; // all have other names
		name = "model" + std::to_string(++number);
		std::vector<u32> all;
		for (u32 i = 0; i < data.parents.size(); ++i) all.push_back(i);
		std::vector<std::string> files;
		for (auto& f : data.files)
		{
			Bytes defs;
			defs.half(u16(f.defs.size()));
			for (size_t i = 0; i < f.defs.size(); ++i)
			{
				const auto& d = f.defs[i];
				defs.text(f.names[i].c_str());
				defs.number(d.flags), defs.half(d.bone_or_part), defs.half(d.motion);
				for (u16 x : {d.speed, d.power, d.accrue, d.falloff}) { const float real = (x + 0.5f) / 655.35f; defs.add(&real, 4); }
				defs.number(0); // marks
			}
			const Bytes file = motions_file(all, data.parts, &defs, u32(f.motions.size()), [&](u32 m, u32) -> const auto& { return f.motions[m]; });
			files.push_back("file" + std::to_string(++number));
			rust_files()[files.back() + ".omf"].assign((const char*)file.data(), file.size());
		}
		Bytes chunks = bones_file(data.parents, nullptr);
		const Bytes from = boned::motions_from(files);
		chunks.add(from.data(), from.size());
		K = boned::load(name, chunks, true), A = K->dcast_PKinematicsAnimated();
		destroyed.side = this;
		A->SetBlendDestroyCallback(&destroyed);
	}
	~TheSide() { boned::give_back(K), boned::end(); }
	void restart() override // the game gives it back, and gets the same one again
	{
		xr_rs_pool_give_back(K->dcast_RenderVisual(), false);
		if (xr_rs_pool_create(name.c_str(), false)->dcast_PKinematics() != K) printf("DIFFERS: another model\n"), exit(1);
		now();
	}
	void now()
	{
		models::the_models.now = {Device.dwTimeGlobal, Device.dwFrame};
	}
	u32 playing(int part) override { return A->LL_PartBlendsCount(part); }
	CBlend* pool() override { return A->pool; }
	int number(CBlend* b) { return b ? int(b - pool()) : -1; }
	int play_name(const char* name, bool mix, PlayCallback c, u8 channel) override { return now(), number(A->PlayCycle(name, mix, c, (Side*)this, channel)); }
	int play_part(int part, MotionID id, bool mix, PlayCallback c, u8 channel) override
	{
		now();
		return number(part < 0 ? A->PlayCycle(id, mix, c, (Side*)this, channel) : part & 8 ? A->PlayCycle(part & 7, id, mix, c, (Side*)this, channel, 1.25f) : A->LL_PlayCycle(part, id, mix, c, (Side*)this, channel));
	}
	int play_own(int part, MotionID id, bool mix, float accrue, float falloff, float speed, bool once, PlayCallback c, u8 channel) override
	{
		return now(), number(A->LL_PlayCycle(part, id, mix, accrue, falloff, speed, once, c, (Side*)this, channel));
	}
	int play_fx(MotionID id, float power) override { return now(), number(A->PlayFX(id, power)); }
	int play_fx_at(int bone, MotionID id, float power) override
	{
		now();
		const XrRsStart start = {id.val, 3, 2, power, 1, FALSE, FALSE, nullptr, nullptr, u16(bone), 0};
		return number(xr_rs_plays_effect(A, &start));
	}
	void fade(int part, float falloff, u8 channels) override // the game only does this by starting another one
	{
		for (CBlend* b : A->parts[part])
			if (channels >> b->channel & 1)
			{
				b->blend = CBlend::eFalloff, b->blendFalloff = falloff;
				if (b->stop_at_end) b->stop_at_end_callback = FALSE;
			}
	}
	void close(int part, u8 channels) override { A->LL_CloseCycle(part, channels); }
	Moved moved;
	void update(float dt, bool force, bool leave, bool done) override
	{
		now();
		moved.done = done;
		moved.step = [&] { A->LL_UpdateTracks(dt, force, leave); };
		A->SetUpdateTracksCalback(&moved);
		A->UpdateTracks();
		A->SetUpdateTracksCalback(nullptr);
		events.push_back(int(moved.seconds * 1000));
	}
	u32 find(int kind, const char* name) override
	{
		switch (kind)
		{
		case 0: return A->LL_MotionID(name).val;
		case 1: return A->ID_Cycle_Safe(name).val;
		case 2: return A->ID_FX_Safe(name).val;
		default: return A->ID_Cycle_Safe(shared_str(name)).val;
		}
	}
	template <class L> void add(State& s, const L& list)
	{
		s.lists.emplace_back();
		for (CBlend* b : list) s.lists.back().push_back(int(b - pool()));
	}
	State state() override
	{
		State s;
		s.pool.assign((u8*)pool(), (u8*)(pool() + MAX_BLENDED_POOL));
		tidy(s);
		for (auto& c : A->parts) add(s, c);
		add(s, A->effects);
		for (u16 i = 0; i < K->LL_BoneCount(); ++i)
		{
			CBlend* list[MAX_BLENDED];
			const u32 count = xr_rs_plays_of_bone(A, i, list);
			add(s, std::vector<CBlend*>(list, list + count));
		}
		s.events = events;
		return s;
	}
};
Side* new_side_engine(const ModelData& data) { return new TheSide(data); }

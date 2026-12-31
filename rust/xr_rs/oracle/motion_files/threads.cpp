// Several threads load models with the same motions at once: the model prefetch thread and the main thread do that
// in the game. Others start motions meanwhile, which goes through the bones of a part.
#include "side.h"
#include "engine.h"
extern "C" void xr_rs_motion_store_size(u32* files, u32* keys);
#include "../animation/files.h"
#include <thread>

const u32 Count = 40, Files = 12, Loaders = 4, Readers = 2;

// All have the same keys, but for a few of their own.
static std::string motion_file(u32 number)
{
	Bytes params, motions, count, one, file;
	params.half(4), params.half(1);
	params.text("all"), params.half(Count);
	for (u32 i = 0; i < Count; ++i) params.text("bone_" + std::to_string(i)), params.number(i);
	params.half(1);
	params.text("walk");
	for (u32 i = 0; i < 7; ++i) params.number(0);
	count.number(1);
	motions.chunk(0, count);
	one.text("walk"), one.number(2);
	for (u32 i = 0; i < Count; ++i)
	{
		const u8 flags = 0;
		one.add(&flags, 1), one.number(i); // checksum
		for (u32 k = 0; k < 4; ++k) one.number(i ? i : number);
		for (u32 k = 0; k < 3; ++k) one.number(0);
	}
	motions.chunk(1, one);
	file.chunk(OGF_S_SMPARAMS, params), file.chunk(OGF_S_MOTIONS, motions);
	return std::string((const char*)file.data(), file.size()) + std::string(16, '\0');
}

static std::string refs(u32 from)
{
	std::string list;
	for (u32 i = 0; i < Files; ++i) list += (i ? ",t" : "t") + std::to_string((from + i) % Files);
	Bytes file;
	Bytes text;
	text.text(list);
	file.chunk(OGF_S_MOTION_REFS, text);
	return std::string((const char*)file.data(), file.size());
}

bool threads(u32 rounds)
{
	engine_begin();
	CInifile::Sections beside;
	auto& part = beside["part_0"];
	part.Data.push_back({"partition_name", "body"});
	Bones bones;
	std::vector<CBoneData> data(Count);
	for (u32 i = 0; i < Count; ++i)
	{
		bones.names.push_back("bone_" + std::to_string(i));
		data[i].name = bones.names[i].c_str();
		bones.list.push_back(&data[i]);
		part.Data.push_back({bones.names[i].c_str(), ""});
	}
	CInifile::files["$game_meshes$model.ltx"] = beside;
	for (u32 i = 0; i < Files; ++i) FS.files["$game_meshes$t" + std::to_string(i) + ".omf"] = motion_file(i);

	std::atomic<u64> loads{0}, looks{0}, short_parts{0}, wrong{0};
	for (u32 round = 0; round < rounds; ++round)
	{
		const auto load = [&](u32 from)
		{
			static std::atomic<u32> number;
			++loads;
			return engine::load("model" + std::to_string(++number), refs(from), bones.names);
		};
		std::atomic<u32> ready{0};
		auto together = [&] { ++ready; while (ready < Loaders + Readers) {} };
		std::atomic<void*> playing{nullptr}; // a model that is there
		std::vector<void*> got(Loaders);
		std::vector<std::thread> all;
		for (u32 t = 0; t < Loaders; ++t)
			all.emplace_back([&, t]
			{
				together();
				// One that goes away again while the files are forgotten that nobody uses
				engine::free(load(t * 5));
				engine::clean();
				got[t] = load(t * 7);
				void* none = nullptr;
				playing.compare_exchange_strong(none, got[t]);
			});
		std::atomic<bool> stop{false};
		for (u32 t = 0; t < Readers; ++t)
			all.emplace_back([&]
			{
				together();
				do
				{
					void* const k = playing;
					if (!k) continue;
					u32 count, sum = 0;
					const u32* list = engine::bones_of_part(k, 0, count);
					for (u32 i = 0; i < count; ++i) sum += list[i] + 1;
					if (sum != Count * (Count + 1) / 2) ++short_parts;
					++looks;
				}
				while (!stop);
			});
		for (u32 t = 0; t < Loaders; ++t) all[t].join();
		stop = true;
		for (u32 t = Loaders; t < all.size(); ++t) all[t].join();
		u32 files, keys;
		xr_rs_motion_store_size(&files, &keys);
		if (files != Files || keys != Count - 1 + Files) ++wrong;
		for (u32 t = 1; t < Loaders; ++t)
			for (u32 f = 0; f < Files; ++f)
				if (engine::file(got[t], (f + Files * 7 - t * 7) % Files) != engine::file(got[0], f)) ++wrong; // the file is there twice
		for (auto* k : got) engine::free(k);
		engine::clean();
		xr_rs_motion_store_size(&files, &keys);
		if (files || keys) ++wrong;
	}
	printf("threads: %llu models loaded, %llu looks at a part, %llu found bones missing, %llu wrong\n", (u64)loads, (u64)looks,
	       (u64)short_parts, (u64)wrong);
	return !short_parts && !wrong;
}

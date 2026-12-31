#pragma once
// Measures where the time goes from the start of the program to the main menu, and from there into a level. Only
// with -xr_rs_load_parts on the command line; the table comes to the log when the game closes. Changes nothing else.
// Without the option each place costs one look at a bool. Works with the C++ too (-xr_rs_..._off), to compare.
//
// Steps are kept one by one, with the steps inside them. What happens thousands of times (files, configs, models)
// is only counted. Keep in step with rust/xr_rs/src/load_parts.rs.
#include <atomic>

namespace xr_rs_load_parts
{
	struct Step
	{
		const char* name; // text that stays
		u64 begin, end; // 0 if it never ended
		u32 thread, depth; // depth is Moment for a mark
	};

	enum Kind
	{
		FilesOpened, FilesUnpacked, // the second is inside the first
		XmlFiles, ScriptsRead, ScriptsRun, // reading a script turns it into bytecode
		Models, Textures, Shaders, ShaderChecksums, ShadersCompiled, // the last two are inside Shaders
		KindCount
	};

	enum : u32 { Room = 4096, Moment = ~0u };

	struct Count
	{
		std::atomic<u64> times, ticks, bytes;
	};

	inline bool on = false; // set before there is a second thread
	inline Step steps[Room];
	inline std::atomic<u32> count{0};
	inline Count counts[KindCount];
	enum : u32 { MarkRoom = 16 };
	inline u64 counts_at[MarkRoom][KindCount][3]; // as they were at each mark
	inline std::atomic<u32> marks{0};
	inline thread_local u32 depth = 0;
	inline thread_local u32 inside[KindCount]; // so that a model within a model counts its time once

#ifdef _WIN32
	inline u64 now()
	{
		LARGE_INTEGER t;
		QueryPerformanceCounter(&t);
		return u64(t.QuadPart);
	}
	inline u32 this_thread() { return GetCurrentThreadId(); }
#else // the test rigs, which never measure
	inline u64 now() { return 0; }
	inline u32 this_thread() { return 0; }
#endif

	inline Step* add(const char* name, u32 _depth)
	{
		const u32 at = count.fetch_add(1, std::memory_order_relaxed);
		if (at >= Room) return nullptr;
		Step& s = steps[at];
		s.name = name;
		s.thread = this_thread();
		s.depth = _depth;
		s.begin = now();
		return &s;
	}

	// One step, until end() or the end of the block
	class Scope
	{
		Step* step;

	public:
		explicit Scope(const char* name) : step(nullptr)
		{
			if (on && (step = add(name, depth)) != nullptr) ++depth;
		}
		void end()
		{
			if (!step) return;
			step->end = now();
			--depth;
			step = nullptr;
		}
		~Scope() { end(); }
		Scope(const Scope&) = delete;
	};

	// One of many of a kind
	class Tally
	{
		const Kind kind;
		const bool counts_here;
		u64 begin;

	public:
		explicit Tally(Kind _kind) : kind(_kind), counts_here(on), begin(0)
		{
			if (counts_here && !inside[kind]++) begin = now();
		}
		void bytes(u64 size)
		{
			if (counts_here) counts[kind].bytes.fetch_add(size, std::memory_order_relaxed);
		}
		~Tally()
		{
			if (!counts_here) return;
			--inside[kind];
			counts[kind].times.fetch_add(1, std::memory_order_relaxed);
			if (begin) counts[kind].ticks.fetch_add(now() - begin, std::memory_order_relaxed);
		}
		Tally(const Tally&) = delete;
	};

	// The end of a part of the table, such as "the main menu is there"
	inline void mark(const char* name)
	{
		if (!on) return;
		const u32 at = marks.fetch_add(1, std::memory_order_relaxed);
		if (at >= MarkRoom) return;
		for (u32 i = 0; i < KindCount; ++i)
		{
			counts_at[at][i][0] = counts[i].times.load(std::memory_order_relaxed);
			counts_at[at][i][1] = counts[i].ticks.load(std::memory_order_relaxed);
			counts_at[at][i][2] = counts[i].bytes.load(std::memory_order_relaxed);
		}
		if (Step* s = add(name, Moment)) s->end = s->begin;
	}
}

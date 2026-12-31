#pragma once
// What Rust gets before the first config is made, for rigs whose Rust opens configs by itself (configs.rs, Config::of_file).
// Call give_rust_configs() first. The files are those of game_files.h: rust_files()["name"] = text.
#include "game_files.h"
#include <cstdint>
#include <cstdio>
#include <cstdlib>

extern "C"
{
	struct XrRsStrings* xr_rs_strings_new(unsigned node_size, void (*make)(void* node, char* text, uint64_t hash, unsigned len));
	void xr_rs_configs_engine(const struct XrRsConfigEngine* engine);
	void xr_rs_configs_forget(const char* name); // null: all
}
// stop: for a rig in which the game may stop. What it was in goes on, so the rig has to remember it.
// The same for missing, which hears of a line that has to be there. log: gets what Rust writes to the log.
inline void give_rust_configs(void (*stop)(const char*) = nullptr, void (*missing)(const char* section, const char* name, bool has_section) = nullptr,
	void (*log)(const char*) = nullptr)
{
	struct Value { unsigned used; const char* text; uint64_t hash; unsigned length; }; // str_value
	struct Engine // XrRsConfigEngine
	{
		const unsigned char* lead_bytes;
		void (*log)(const char*);
		void (*missing)(const char* section, const char* name, bool has_section);
		void (*stop)(const char*);
		const void *strings, *container;
	};
	static const unsigned char none[256] = {};
	static const void* const strings = xr_rs_strings_new(sizeof(Value), [](void* to, char* text, uint64_t hash, unsigned len) { *(Value*)to = {0, text, hash, len}; });
	static Engine engine = {
		none, [](const char*) {}, [](const char* s, const char* n, bool) { fprintf(stderr, "no %s in %s\n", n, s), abort(); },
		[](const char* why) { fprintf(stderr, "a config: %s\n", why), abort(); }, strings, strings};
	if (stop) engine.stop = stop;
	if (log) engine.log = log;
	if (missing) engine.missing = missing;
	xr_rs_configs_engine((const XrRsConfigEngine*)&engine);
}

// Gives a setting of the console a value: the rig's own variable, which the C++ from before reads, and the one that Rust
// reads itself.
#pragma once
#ifdef XR_USE_RUST
extern "C" void* xr_rs_setting(size_t table, size_t at, char* name, size_t* size);
static void* rust_setting(const char* wanted)
{
	char name[64];
	size_t size;
	for (size_t table = 0; table < 3; ++table)
		for (size_t i = 0; void* const at = xr_rs_setting(table, i, name, &size); ++i)
			if (!strcmp(name, wanted) && size == 4)
				return at;
	rig_fail(wanted);
	return nullptr;
}
#define SET(setting, value) do { static void* const rust = rust_setting(#setting); setting = value; memcpy(rust, &setting, 4); } while (false)
#else
#define SET(setting, value) setting = value
#endif

#pragma once
// A setting that Rust owns (settings! in its tables), where Rust itself has it. Outside the game C++ has others of the same names:
// common/settings.sh gives a rig variables of its own.
#include <cstdio>
#include <cstdlib>
#include <cstring>
extern "C" void* xr_rs_setting(size_t table, size_t at, char* name, size_t* size);
static void* rust_setting(const char* wanted, size_t bytes)
{
	char name[64];
	size_t size;
	for (size_t table = 0; table < 3; ++table)
		for (size_t at = 0; void* value = xr_rs_setting(table, at, name, &size); ++at)
			if (!strcmp(name, wanted) && size == bytes) return value;
	printf("DIFFERS: Rust has no setting %s of %zu bytes\n", wanted, bytes), exit(1);
}
template <class T> static T& rust_setting(const char* name) { return *(T*)rust_setting(name, sizeof(T)); }
template <class T> static void set_rust_setting(const char* name, const T& value) { rust_setting<T>(name) = value; }

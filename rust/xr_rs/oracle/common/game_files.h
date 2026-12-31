#pragma once
// Gives Rust the files of a rig: in the game it asks the file system itself (rust/xr_rs/src/file_system/game.rs).
// A side of Rust calls give_rust_files(FS) once, before anything reads a file. FS stays.
#include <cstring>
#include <map>
#include <string>

struct XrRsRigFiles
{
	int (*exists)(const char* folder, const char* name); // folder: null for a whole path
	void (*path_in)(const char* folder, const char* name, char* to); // to: a string_path
	void* (*open)(const char* path, const unsigned char** data, unsigned* size); // null: there is no such file
	void (*close)(void* file);
	void (*list)(const char* folder, const char* mask, void (*each)(void* to, const char* name), void* to);
};
extern "C" void xr_rs_rig_files(const XrRsRigFiles* files);

template <class Set, class Files>
void give_rust_files(Files& all)
{
	static Files* fs;
	fs = &all;
	static const XrRsRigFiles files = {
		[](const char* folder, const char* name) -> int { return folder ? !!fs->exist(folder, name) : !!fs->exist(name); },
		[](const char* folder, const char* name, char* to) { fs->update_path(*(char(*)[520])to, folder, name); },
		[](const char* path, const unsigned char** data, unsigned* size) -> void*
		{
			auto* file = fs->r_open(path);
			if (file) *data = (const unsigned char*)file->pointer(), *size = unsigned(file->length());
			return file;
		},
		[](void* file)
		{
			decltype(fs->r_open("")) reader = (decltype(reader))file;
			fs->r_close(reader);
		},
		[](const char* folder, const char* mask, void (*each)(void* to, const char* name), void* to)
		{
			Set found;
			fs->file_list(found, folder, 1, mask);
			for (auto& f : found) each(to, f.name.c_str());
		}};
	xr_rs_rig_files(&files);
}

// For a rig whose files are only bytes: Rust finds what is in the map, whatever folder it asks for. Lists are empty.
inline std::map<std::string, std::string>& rust_files()
{
	static std::map<std::string, std::string> all;
	static const XrRsRigFiles files = {
		[](const char*, const char* name) -> int { return all.count(name) != 0; },
		[](const char*, const char* name, char* to) { strcpy(to, name); },
		[](const char* path, const unsigned char** data, unsigned* size) -> void*
		{
			const auto file = all.find(path);
			if (file == all.end()) return nullptr;
			*data = (const unsigned char*)file->second.data(), *size = unsigned(file->second.size());
			return &file->second;
		},
		[](void*) {},
		[](const char*, const char*, void (*)(void*, const char*), void*) {}};
	xr_rs_rig_files(&files);
	return all;
}

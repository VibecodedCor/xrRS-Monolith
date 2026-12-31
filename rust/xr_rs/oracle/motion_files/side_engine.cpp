// As the game has it: all in Rust, see models.cpp. Here are its files, which the stand-in for the core has.
#include "side.h"
#include "engine.h"
#include "_reader.inc" // the one copy of the engine's reader
#include "../common/game_files.h"

struct Files // as the engine's file system, for game_files.h
{
	// A text file with the lines of one that main.cpp made
	std::map<std::string, std::string> texts;
	bool exist(const char* path) { return FS.files.count(path) || CInifile::files.count(path); }
	bool exist(const char* folder, const char* name) { return exist((std::string(folder) + name).c_str()); }
	void update_path(string_path& to, const char* folder, const char* name) { sprintf(to, "%s%s", folder, name); }
	IReader* r_open(const char* path)
	{
		if (FS.files.count(path)) return FS.r_open(path);
		const auto ini = CInifile::files.find(path);
		if (ini == CInifile::files.end()) return nullptr;
		std::string& text = texts[path];
		text.clear();
		for (auto& section : ini->second)
		{
			text += "[" + section.first + "]\r\n";
			for (auto& line : section.second.Data)
			{
				text += *line.first;
				if (*line.second) text += std::string(" = ") + *line.second;
				text += "\r\n";
			}
		}
		return new IReader(&text[0], int(text.size()));
	}
	void r_close(IReader*& r) { FS.r_close(r); }
	void file_list(FS_FileSet& to, const char* folder, u32 flags, const char* mask) { FS.file_list(to, folder, flags, mask); }
};
extern "C" void xr_rs_configs_forget(const char* name);

void engine_begin()
{
	static Files files;
	static bool begun = false;
	if (begun) return;
	begun = true;
	engine::begin([](const char* line) { Msg("%s", line); });
	give_rust_files<FS_FileSet>(files);
}
static Ending load(void*& model, const std::string& name, std::string& chunks, Bones& bones)
{
	engine_begin();
	xr_rs_configs_forget(nullptr);
	const std::string file(chunks, 0, chunks.size() - 16);
	std::string said;
	// Rust ends the game when it cannot go on, so that is tried in another process.
	switch (engine::try_to_load(name, file, bones.names, said))
	{
	case 0: break;
	case 1:
		for (size_t at = 0, end; (end = said.find('\n', at)) != std::string::npos; at = end + 1) Msg("%s", said.substr(at, end - at).c_str());
		return StoppedWithMessage;
	default: return OutOfBounds;
	}
	model = engine::load(name, file, bones.names);
	return Loaded;
}
static void replace(void* model, u32 motion, const std::vector<Mark>& marks)
{
	std::vector<engine::Marks> list;
	for (auto& m : marks) list.push_back({m.name, m.list});
	engine::replace(model, motion, list);
}
const Side engine_side = {load, engine::free, engine::describe, replace, engine::clean, engine::end, engine::hands, engine::between};

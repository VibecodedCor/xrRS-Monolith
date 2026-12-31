// Folders of files, and what main.cpp asks both sides about them.
#pragma once
#include "xrCore.h"
#include <strings.h>
template <class T> T _min(T a, T b) { return a < b ? a : b; }

struct Ini // an .ltx file, already read
{
	bool section;
	std::map<std::string, std::string> lines;
};
struct Folder
{
	std::map<std::string, std::string> thm; // the bytes by name
	std::map<std::string, Ini> ltx;
};
typedef std::map<std::string, Folder> Disk;

struct Side
{
	// Loads all descriptions, and says all there is to ask about the textures, and what the log got.
	std::string (*load)(const Disk& disk, const std::vector<std::string>& textures);
};
extern const Side plain_side, engine_side;
void set_engine_mode(const char* params);
void engine_report();

// The models of today. side_engine.cpp and threads.cpp have a stand-in for the engine's core, models.cpp has its real headers.
#pragma once
#include <string>
#include <vector>
namespace engine
{
struct Marks { std::string name; std::vector<std::pair<float, float>> list; };
void begin(void (*say)(const char* line));
// chunks: all of the model's file but the bones, of which only the names count
void* load(const std::string& name, const std::string& chunks, const std::vector<std::string>& bones);
int try_to_load(const std::string& name, const std::string& chunks, const std::vector<std::string>& bones, std::string& said); // 0: well, 1: it stops the game, 2: it crashes
void free(void* model);
std::string describe(void* model, const std::vector<std::string>& names);
void replace(void* model, unsigned motion, const std::vector<Marks>& marks);
bool between(const std::vector<std::pair<float, float>>& marks, float t0, float t1);
void hands(bool have_one_file);
void clean();
void end(); // all go
const unsigned* bones_of_part(void* model, unsigned short part, unsigned& count);
const void* file(void* model, unsigned short number);
}
void engine_begin();

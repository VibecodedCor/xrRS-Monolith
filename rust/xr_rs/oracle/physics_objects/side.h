// What main.cpp asks of the two sides
#pragma once
enum { MADE, PUSHED, SPEED, PLACED, WAKING, SHAPED, JOINTS, ANIMATED, SAVED, ASKED, STEPPED, FRAME, TYPES };

struct Numbers
{
	float* v;
	int count, room;
};
#define SIDE(result, name, ...) extern "C" result name(__VA_ARGS__); extern "C" result then_##name(__VA_ARGS__)
// Each side makes a world with objects of its own out of the same random numbers.
SIDE(void, world_begin, unsigned seed, int style);
SIDE(int, world_act, Numbers* out); // does something, writes what has happened and what everything is like now. Returns what it was
SIDE(void, world_over, Numbers* out);

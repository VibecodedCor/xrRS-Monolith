#pragma once
// One line of what the sound engine does to the outside. With -v they are printed, else only a
// checksum of each frame.
void say(const char* format, ...);
void say_bytes(const char* what, const void* data, unsigned size);
void rig_reports();
unsigned hash_bytes(const void* data, unsigned size);
// Random numbers of the stand-ins. Everything asks for them in the same order, or the runs part.
unsigned rnd();
// Which of four devices there are. 32: only the default one opens, 64: no context, 128: no list.
extern unsigned rig_devices;
extern unsigned rig_max_sources; // of OpenAL
[[noreturn]] void rig_fail(const char* what);

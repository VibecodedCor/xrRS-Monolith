#pragma once
// The engine's old reader read on behind the end of a chunk, into what follows in the file. So does Rust. Neither may leave the file.

inline thread_local const char *g_file_begin, *g_file_end; // of the file being read

// left: up to the end of the chunk, which counts for one that was packed and so is not in the file
inline int left_in_file(const void* at, int left)
{
	const char* from = (const char*)at;
	return g_file_begin && from >= g_file_begin && from <= g_file_end ? int(g_file_end - from) : left;
}

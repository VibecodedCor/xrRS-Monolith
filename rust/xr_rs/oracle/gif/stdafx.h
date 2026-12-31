// Stand-in for what GIFResource.cpp includes
#pragma once
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>
typedef uint8_t u8;
typedef uint32_t u32;
#define IC inline
#define ENGINE_API
#define VERIFY(x) do { if (!(x)) throw 1; } while (0)
#define ZeroMemory(p, n) memset(p, 0, n)
#define CopyMemory(p, from, n) memcpy(p, from, n)
#define xr_vector std::vector
namespace xray { struct noncopyable {}; }
inline void Msg(const char*, ...) {}
struct RigMemory { void* mem_alloc(size_t n) { return malloc(n); } void mem_free(void* p) { free(p); } };
extern RigMemory Memory;
class CStreamReader
{
public:
	const std::vector<u8>* file;
	size_t at;
	bool eof() const { return at >= file->size(); }
	u32 tell() const { return u32(at); }
	void r(void* to, u32 n)
	{
		if (n > file->size() - at) n = u32(file->size() - at);
		memcpy(to, file->data() + at, n);
		at += n;
	}
};
struct RigFiles { CStreamReader* rs_open(const char*, const char*); void r_close(CStreamReader*) {} };
extern RigFiles FS;

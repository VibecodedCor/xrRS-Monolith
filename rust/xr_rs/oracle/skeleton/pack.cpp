// Packs and unpacks a chunk as the old engine did.
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <cstdint>
typedef uint8_t u8;
typedef uint8_t BYTE;
typedef uint32_t u32;
#define IC inline
#define VERIFY(x) (void)0
#define R_ASSERT(x) do { if (!(x)) abort(); } while (0)
#define xr_malloc malloc
#define xr_realloc realloc
template <class T> void xr_free(T*& p) { free(p), p = nullptr; }
static int _write(int, const void*, unsigned) { return 0; }
static int _read(int, void*, unsigned) { return 0; }
#include "lzhuf.inc"
void _decompressLZ(u8** dest, unsigned* dest_sz, void* src, unsigned src_sz) { _decompressLZ_cpp(dest, dest_sz, src, src_sz); }

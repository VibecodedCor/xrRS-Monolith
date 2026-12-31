// Stand-in for what tntQAVI.cpp includes: the reading of RIFF files as Microsoft describes it, and a codec that
// writes down what it is asked for.
#pragma once
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <map>
#include <string>
#include <vector>
typedef uint8_t u8, BYTE;
typedef uint16_t WORD;
typedef uint32_t u32, DWORD, FOURCC;
typedef int BOOL, INT, LONG;
typedef float FLOAT;
typedef long long LRESULT;
typedef char* HPSTR;
typedef void* HIC;
#define VOID void
#define TRUE 1
#define FALSE 0
#define ENGINE_API
#define R_ASSERT(x) do { if (!(x)) throw 1; } while (0)
#define ZeroMemory(p, n) memset(p, 0, n)
typedef char string_path[260];
inline void strconcat(int, char* to, const char* a, const char* b) { strcpy(to, (std::string(a) + b).c_str()); }
template <class T> T* xr_new() { return new T(); }
template <class T> void xr_delete(T*& p) { delete p; p = nullptr; }
#define xr_malloc(n) calloc(1, n)
#define xr_free free
#define color_get_R(c) ((c) >> 16 & 0xff)
#define color_get_G(c) ((c) >> 8 & 0xff)
#define color_get_B(c) ((c) & 0xff)
inline u32 subst_alpha(u32 c, u32 a) { return (c & 0xffffff) | a << 24; }
struct RigDevice { u32 dwTimeContinual; };
extern RigDevice RDEVICE;
typedef std::vector<u8> Bytes;
struct RigFiles { std::map<std::string, Bytes> all; bool exist(const char* n) { return all.count(n); } };
extern RigFiles FS;

// ---- mmsystem.h ----
#define mmioFOURCC(a, b, c, d) (u32(u8(a)) | u32(u8(b)) << 8 | u32(u8(c)) << 16 | u32(u8(d)) << 24)
struct RigFile { const Bytes* data; size_t at; };
typedef RigFile* HMMIO;
typedef u32 MMRESULT;
struct MMCKINFO { FOURCC ckid; DWORD cksize; FOURCC fccType; DWORD dwDataOffset, dwFlags; };
#define MMSYSERR_NOERROR 0
#define MMIO_READ 0
#define MMIO_FINDCHUNK 0x10
#define MMIO_FINDRIFF 0x20
#define MMIO_FINDLIST 0x40
HMMIO mmioOpen(char* name, void*, u32);
u32 mmioClose(HMMIO, u32);
MMRESULT mmioDescend(HMMIO, MMCKINFO*, const MMCKINFO* parent, u32 how);
MMRESULT mmioAscend(HMMIO, MMCKINFO*, u32);
LONG mmioRead(HMMIO, HPSTR, LONG);
LONG mmioSeek(HMMIO, LONG, int);

// ---- vfw.h ----
struct BITMAPINFOHEADER { DWORD biSize; LONG biWidth, biHeight; WORD biPlanes, biBitCount; DWORD biCompression, biSizeImage; LONG biXPelsPerMeter, biYPelsPerMeter; DWORD biClrUsed, biClrImportant; };
struct AVIINDEXENTRY { DWORD ckid, dwFlags, dwChunkOffset, dwChunkLength; };
struct AVIFILEINFO { DWORD dwMaxBytesPerSec, dwFlags, dwCaps, dwStreams, dwSuggestedBufferSize, dwWidth, dwHeight, dwScale, dwRate, dwLength, dwEditCount; char szFileType[64]; };
typedef const Bytes* PAVIFILE;
#define AVIERR_OK 0
#define OF_READ 0
#define BI_RGB 0
#define ICTYPE_VIDEO mmioFOURCC('v', 'i', 'd', 'c')
#define ICMODE_FASTDECOMPRESS 3
#define ICERR_OK 0
#define ICERR_DONTDRAW 1
#define AVIIF_KEYFRAME 0x10
#define ICDECOMPRESS_HURRYUP 0x80000000
#define ICDECOMPRESS_PREROLL 0x20000000
#define ICDECOMPRESS_NULLFRAME 0x10000000
#define ICDECOMPRESS_NOTKEYFRAME 0x08000000
extern "C"
{
	void AVIFileInit();
	int AVIFileOpenA(PAVIFILE*, const char*, u32, const void*);
	int AVIFileInfoA(PAVIFILE, AVIFILEINFO*, LONG);
	u32 AVIFileRelease(PAVIFILE);
	HIC ICLocate(DWORD, DWORD, BITMAPINFOHEADER*, BITMAPINFOHEADER*, WORD);
	LRESULT ICSendMessage(HIC, u32, uintptr_t, uintptr_t);
	DWORD ICDecompress(HIC, DWORD, BITMAPINFOHEADER*, void*, BITMAPINFOHEADER*, void*);
	LRESULT ICClose(HIC);
}
#define AVIFileOpen AVIFileOpenA
#define AVIFileInfo AVIFileInfoA
#define ICDecompressBegin(c, a, b) ICSendMessage(c, 0x400c, uintptr_t(a), uintptr_t(b))
#define ICDecompressEnd(c) ICSendMessage(c, 0x400e, 0, 0)

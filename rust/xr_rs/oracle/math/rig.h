// The table of functions, and how they get their input and give their results.
#pragma once
#include "stdafx.h"
#include <vector>

typedef Fvector V;
typedef Fvector2 V2;
typedef Fvector4 V4;
typedef Fmatrix M;
typedef Fmatrix33 M3;
typedef Fquaternion Q;

// The numbers of one case. Reading a value takes the next ones: `V a = in, b = in;`
struct In
{
	const u32* at;
	template <class T> operator T()
	{
		static_assert(sizeof(T) % 4 == 0);
		T t;
		memcpy((void*)&t, at, sizeof(T));
		at += sizeof(T) / 4;
		return t;
	}
};

// Same layout in Rust.
struct Out
{
	enum { SIZE = 512 };
	u32 count;
	u32 word[SIZE];
	u8 is_float[SIZE];

	void put(u32 w, bool f) { if (count < SIZE) { word[count] = w; is_float[count] = f; } count++; }
	void operator()(float x) { u32 w; memcpy(&w, &x, 4); put(w, true); }
	void operator()(int x) { put(u32(x), false); }
	void operator()(u32 x) { put(x, false); }
	void operator()(bool x) { put(x, false); }
	void operator()(double) = delete;
	void operator()(const V& v) { (*this)(v.x); (*this)(v.y); (*this)(v.z); }
	void operator()(const V2& v) { (*this)(v.x); (*this)(v.y); }
	void operator()(const V4& v) { (*this)(v.x); (*this)(v.y); (*this)(v.z); (*this)(v.w); }
	void operator()(const Q& v) { (*this)(v.x); (*this)(v.y); (*this)(v.z); (*this)(v.w); }
	void operator()(const Ivector2& v) { (*this)(v.x); (*this)(v.y); }
	void operator()(const Irect& r) { (*this)(r.x1); (*this)(r.y1); (*this)(r.x2); (*this)(r.y2); }
	template <class T> void floats(const T& t) { const float* f = (const float*)&t; for (u32 i = 0; i < sizeof(T) / 4; i++) (*this)(f[i]); }
	void operator()(const M& m) { floats(m); }
	void operator()(const M3& m) { floats(m); }
	void operator()(const Fbox& b) { floats(b); }
	void operator()(const Fbox2& b) { floats(b); }
	void operator()(const Fplane& b) { floats(b); }
	void operator()(const Fplane2& b) { floats(b); }
	void operator()(const Fsphere& b) { floats(b); }
	void operator()(const Fobb& b) { floats(b); }
	void operator()(const Frect& b) { floats(b); }
	void operator()(const Fcolor& b) { floats(b); }
	template <class T, class U, class... R> void operator()(const T& a, const U& b, const R&... r) { (*this)(a); (*this)(b, r...); }

	// A result that C++ has several functions for. They all have to give the same.
	template <class T, class... R> void all(const T& a, const R&... r)
	{
		(*this)(a);
		(void)std::initializer_list<int>{(alike(a, r), 0)...};
	}
	template <class T> void alike(const T& a, const T& b)
	{
		static Out x, y;
		x.count = y.count = 0;
		x(a);
		y(b);
		if (!x.same(y)) { printf("  DIFFERS: two ways to do \"%s\" in C++\n", name); bad = true; }
	}
	// NaN is compared as "both NaN": its sign and payload are up to the compiler, not to the code.
	// So is, where denormals count as zero, whether copying one leaves it or makes it zero: a
	// minimum can be a jump or a processor instruction, which differ in that.
	bool same(const Out& o) const
	{
		if (count != o.count || count > SIZE) return false;
		for (u32 i = 0; i < count; i++)
		{
			if (is_float[i] != o.is_float[i]) return false;
			if (flush && is_float[i] && !((word[i] | o.word[i]) & 0x7f800000) && !((word[i] ^ o.word[i]) >> 31)) continue;
			if (word[i] != o.word[i] && !(is_float[i] && (word[i] & 0x7fffffff) > 0x7f800000 && (o.word[i] & 0x7fffffff) > 0x7f800000)) return false;
		}
		return true;
	}
	static inline const char* name;
	static inline bool bad;
	static inline bool flush; // denormals count as zero
};

// `args` says what kind of numbers the function gets; see main.cpp.
struct Op { const char* name; const char* args; void (*run)(In&, Out&); };
inline std::vector<Op>& ops() { static std::vector<Op> all; return all; }
struct Reg { Reg(const char* name, const char* args, void (*run)(In&, Out&)) { ops().push_back({name, args, run}); } };
#define JOIN2(a, b) a##b
#define JOIN(a, b) JOIN2(a, b)
#define OP(name, args, ...) static Reg JOIN(reg_, __LINE__)(name, args, [](In& in, Out& out) { __VA_ARGS__; });

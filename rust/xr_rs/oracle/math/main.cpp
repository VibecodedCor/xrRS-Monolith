// Runs every function of the table in C++ and in Rust on the same random input and compares the
// results bit by bit.
//
//     math_rig <cases per function> <seed> [first: stop at the first difference] [only these functions]
#include "rig.h"
#include <xmmintrin.h>

CRandom Random;
DeviceStub Device;

extern "C" {
u32 rig_count();
const char* rig_name(u32 i, u32* length);
void rig_run(u32 i, const u32* in, Out* out);
}

// ---- random input ------------------------------------------------------------------------
static u64 g_state;
static u32 rnd()
{
	g_state += 0x9E3779B97F4A7C15ull;
	u64 z = g_state;
	z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ull;
	z = (z ^ (z >> 27)) * 0x94D049BB133111EBull;
	return u32((z ^ (z >> 31)) >> 32);
}
static u32 below(u32 n) { return rnd() % n; }
static float unit() { return float(rnd() >> 8) / 16777216.f; }
static float span(float a) { return (unit() * 2 - 1) * a; }

enum Style
{
	SMOOTH, // ordinary numbers
	GRID, // multiples of 1/4: exact ties, zeros, things that touch
	NASTY, // zeros of both signs, denormals, infinities, NaN, huge and tiny numbers
	JUNK, // any 32 bits
	STYLES
};
static const char* style_name[] = {"smooth", "grid", "nasty", "junk"};
static Style s;

static float num()
{
	static const float special[] = {0.f, -0.f, 1.f, -1.f, 1e-40f, -1e-40f, 1e-7f, -1e-5f, 1e-4f, 1.1920929e-7f, 1e19f, -1e19f,
		1e-20f, FLT_MAX, -FLT_MAX, INFINITY, -INFINITY, NAN, 0.99999f, 1e-3f, 2147483648.f, 1e9f, -8388609.f};
	switch (s)
	{
	case SMOOTH: return span(below(8) ? 4.f : 200.f);
	case GRID: return float(int(below(17)) - 8) * 0.25f;
	case NASTY: return below(3) ? float(int(below(9)) - 4) * 0.5f : special[below(sizeof(special) / sizeof(*special))];
	default: { u32 bits = rnd(); float f; memcpy(&f, &bits, 4); return f; }
	}
}
static u32 g_in[256], g_at, g_last;
static void put(float f) { memcpy(&g_in[g_at++], &f, 4); }
static void put(const V& v) { put(v.x); put(v.y); put(v.z); }
static float positive() { return below(20) ? fabsf(num()) : num(); }
static V vec() { V v; v.x = num(); v.y = num(); v.z = num(); return v; }
static V direction()
{
	V d = vec();
	if (!below(4)) { d.set(0, 0, 0); d[below(3)] = below(2) ? 1.f : -1.f; if (below(2)) d[below(3)] *= -1; } // along an axis
	else if (s == SMOOTH || below(3)) d.normalize_safe();
	return d;
}
static void rotation(bool wide)
{
	V i, j, k = direction(), up = vec();
	if (!below(4)) { k.set(0, 0, 1); up.set(0, 1, 0); }
	i.crossproduct(up, k);
	if (i.square_magnitude() < 1e-6f) i.set(1, 0, 0); else i.normalize();
	j.crossproduct(k, i);
	if (!below(8)) { V t = i; i = j; j = k; k = t; }
	if (!below(6)) for (V* v : {&i, &j, &k}) if (below(2)) v->mul(-1.f); // half turns: another path in the quaternion
	if (!below(6)) { i = vec(); j = vec(); k = vec(); }
	put(i); if (wide) put(below(6) ? 0.f : num());
	put(j); if (wide) put(below(6) ? 0.f : num());
	put(k); if (wide) put(below(6) ? 0.f : num());
}
static void box(int n)
{
	float a[3], b[3];
	for (int i = 0; i < n; i++) { a[i] = num(); b[i] = num(); if (b[i] < a[i] && below(30)) std::swap(a[i], b[i]); }
	for (int i = 0; i < n; i++) put(a[i]);
	for (int i = 0; i < n; i++) put(b[i]);
}

// One argument. The letters of the table:
static void argument(char kind)
{
	u32 start = g_at;
	switch (kind)
	{
	case 'f': put(num()); break; // any number
	case '+': put(positive()); break; // seldom negative
	case 't': put(below(4) ? unit() : num()); break; // 0..1
	case 'a': put(below(3) ? span(below(3) ? 7.f : 100.f) : float(int(below(17)) - 8) * PI_DIV_4); break; // an angle
	case 'v': put(num()); // three, two, four numbers
	case '2': put(num()); put(num()); break;
	case '4': case 'c': put(num()); put(num()); put(num()); put(num()); break;
	case 'C': for (int i = 0; i < 4; i++) put(below(4) ? unit() : num()); break; // a colour in range
	case 'd': put(direction()); break; // a direction
	case 'n': // almost the same as the one before
		for (u32 n = g_at - g_last, i = 0; i < n; i++)
		{
			static const float step[] = {0.f, 1e-8f, 1e-7f, 9e-6f, 1.1e-5f, 9e-5f, 1.1e-4f, 9e-4f, 1.1e-3f, 0.0625f};
			float f;
			memcpy(&f, &g_in[g_at - n], 4);
			put(below(3) ? f : f + step[below(10)] * (below(2) ? 1.f : -1.f));
		}
		break;
	case '3': rotation(false); break; // 3x3
	case 'm': case 'M': // 4x4: M is mostly a rotation, m can be anything
		if (kind == 'M' || below(2)) { rotation(true); put(vec()); put(below(6) ? 1.f : num()); }
		else for (int i = 0; i < 16; i++) put(num());
		break;
	case 'q': // a quaternion, mostly of length 1
	{
		float q[4] = {num(), num(), num(), num()};
		float l = sqrtf(q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]);
		for (float f : q) put(below(6) && l > 0 ? f / l : f);
		break;
	}
	case 'b': box(3); break;
	case 'B': case 'r': box(2); break; // Fbox2, Frect
	case 'o': rotation(false); put(vec()); for (int i = 0; i < 3; i++) put(positive()); break; // Fobb
	case 'p': put(direction()); put(num()); break; // Fplane
	case 'P': { V d = direction(); put(d.x); put(d.y); put(num()); break; } // Fplane2
	case 's': put(vec()); put(positive()); break; // Fsphere
	case 'y': put(vec()); put(direction()); put(positive()); put(positive()); break; // Fcylinder
	case 'i': g_in[g_at++] = below(3) ? u32(int(below(41)) - 20) : rnd(); break; // whole numbers
	case 'I': for (int i = 0; i < 4; i++) g_in[g_at++] = u32(int(below(17)) - 8); break; // Irect
	case 'u': g_in[g_at++] = below(3) ? rnd() : below(2) ? below(40) : 1u << below(32); break; // bits
	case 'l': // a list of points, some of them twice
	{
		u32 n = below(20) ? 1 + below(12) : below(2) * 40;
		g_in[g_at++] = n;
		for (u32 i = 0; i < n; i++)
			if (i && !below(4)) { memcpy(&g_in[g_at], &g_in[g_at - 3 * (1 + below(i))], 12); g_at += 3; }
			else put(vec());
		break;
	}
	default: fprintf(stderr, "no such kind of argument: %c\n", kind); abort();
	}
	g_last = start;
}

int main(int argc, char** argv)
{
	int count = argc > 1 ? atoi(argv[1]) : 1000;
	u64 seed = argc > 2 ? strtoull(argv[2], nullptr, 10) : 1;
	bool first = argc > 3 && !strcmp(argv[3], "first");
	const char* only = argc > 4 ? argv[4] : "";
	void pvInitializeStatics(); // of the old source
	pvInitializeStatics();
	const unsigned mode[] = {_mm_getcsr(), _mm_getcsr() | 0x8040}; // the second one: as the engine's threads
	bool differ = false;
	u64 runs = 0;

	std::vector<bool> used(rig_count());
	for (u32 n = 0; n < ops().size(); n++)
	{
		const Op& op = ops()[n];
		u32 rust = 0;
		for (; rust < rig_count(); rust++)
		{
			u32 length;
			const char* name = rig_name(rust, &length);
			if (strlen(op.name) == length && !memcmp(name, op.name, length)) break;
		}
		if (rust == rig_count() || used[rust]) { printf("  DIFFERS: \"%s\" is not in Rust or is there twice\n", op.name); differ = true; continue; }
		used[rust] = true;
		if (!strstr(op.name, only)) continue;

		g_state = seed * 1000003 + n * 7919ull;
		u32 bad = 0;
		u64 finite = 0;
		static Out cpp, rs;
		Out::name = op.name;
		Out::bad = false;
		for (int i = 0; i < count && bad < 3 && !Out::bad; i++)
		{
			_mm_setcsr(mode[0]);
			s = Style(i % 16 < 6 ? SMOOTH : i % 16 < 10 ? GRID : i % 16 < 15 ? NASTY : JUNK);
			g_at = g_last = 0;
			for (const char* c = op.args; *c; c++) argument(*c);
			const u32 m = below(2);
			_mm_setcsr(mode[m]);
			Out::flush = m;
			cpp.count = rs.count = 0;
			In in = {g_in};
			op.run(in, cpp);
			if (in.at != g_in + g_at) { printf("  \"%s\" does not read what \"%s\" gives it\n", op.name, op.args); abort(); }
			rig_run(rust, g_in, &rs);
			runs++;
			for (u32 k = 0; k < cpp.count && k < Out::SIZE; k++) if (!cpp.is_float[k] || (cpp.word[k] & 0x7f800000) != 0x7f800000) { finite++; break; }
			if (cpp.same(rs)) continue;
			_mm_setcsr(mode[0]);
			bad++;
			printf("  DIFFERS: %s\n    %s numbers, %s, case %d\n    in:  ", op.name, style_name[s], m ? "denormals are zero" : "default mode", i);
			for (u32 k = 0; k < g_at; k++) { float f; memcpy(&f, &g_in[k], 4); printf(" %.9g", f); }
			for (const Out* o : {&cpp, &rs})
			{
				printf("\n    %s", o == &cpp ? "C++: " : "Rust:");
				for (u32 k = 0; k < o->count && k < 40; k++)
				{
					float f;
					memcpy(&f, &o->word[k], 4);
					if (o->is_float[k]) printf(" %.9g", f); else printf(" %d", int(o->word[k]));
				}
			}
			printf("\n");
		}
		_mm_setcsr(mode[0]);
		if (count >= 1000 && !bad && finite * 4 < u64(count)) { printf("  \"%s\" seldom gives a number (%llu of %d)\n", op.name, (unsigned long long)finite, count); differ = true; }
		differ |= bad || Out::bad;
		if (differ && first) { printf("DIFFERENT\n"); return 1; }
	}
	for (u32 i = 0; i < rig_count(); i++)
		if (!used[i]) { u32 l; const char* n = rig_name(i, &l); printf("  DIFFERS: \"%.*s\" is not in C++\n", int(l), n); differ = true; }
	printf("%s: %zu functions, %llu comparisons\n", differ ? "DIFFERENT" : "identical", ops().size(), (unsigned long long)runs);
	return differ;
}

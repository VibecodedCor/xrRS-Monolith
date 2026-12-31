// Gives random forces to solve for to ODE's own C++ and to what the game has now, and compares:
// ../physics_ode/rig.h
#include "rig.h"
#include <cstdarg>

// Returns 1, or the size of the step that made it give up (0 or less).
extern "C" float xr_rs_ode_solve_lcp(int, Out, Out, Out, Out, int, Out, Out, int*);
void then_dSolveLCP(int, Out, Out, Out, Out, int, Out, Out, int*) asm("then__Z9dSolveLCPiPfS_S_S_iS_S_Pi");

// What ODE prints when it gives up. The game would show it.
static float g_message[2];
extern "C" void dMessage(int, const char*, ...);
void dMessage(int, const char* format, ...)
{
	va_list args;
	va_start(args, format);
	g_message[0] += 1;
	g_message[1] = float(va_arg(args, double));
	va_end(args);
}
static void solve(int n, Out A, Out x, Out b, Out w, int nub, Out lo, Out hi, int* findex)
{
	const float s = xr_rs_ode_solve_lcp(n, A, x, b, w, nub, lo, hi, findex);
	if (s <= 0) dMessage(0, "", s);
}

enum { LIMITED, FRICTION, UNLIMITED, TYPES };
const char* const type_name[TYPES] = {"with limits", "with friction", "without limits"};

typedef std::vector<float> Numbers;
static int pad(int n) { return n > 1 ? (n + 3) & ~3 : n; }

struct Task
{
	int n, free;
	std::vector<int> friction; // empty: none
	Numbers all; // the matrix, x, b, w, lo, hi, friction, message
};

// As the steppers make it: j * j^T and something on the diagonal
static Task task()
{
	Task t;
	const int n = t.n = 1 + (below(4) ? below(9) : below(8) ? below(24) : below(70));
	const int skip = pad(n), size = n * skip;
	t.all.resize(size + 6 * n + 2);
	float* const a = t.all.data();
	for (int i = 0; i < size; ++i) a[i] = num(3); // the upper half, and what lies behind the rows
	const int width = 1 + below(below(2) ? n + 1 : 12); // narrow: many forces share what they push
	Numbers j(n * width);
	for (float& v : j) v = below(3) ? num(1) : 0.f;
	const float loose = g_style == GRID ? 0.125f * below(4) : below(2) ? 1e-4f : unit();
	const bool broken = !below(20);
	for (int i = 0; i < n; ++i)
		for (int k = 0; k <= i; ++k)
		{
			float sum = i == k ? (broken ? -0.1f : loose) : 0.f;
			for (int m = 0; m < width; ++m) sum += j[i * width + m] * j[k * width + m];
			a[i * skip + k] = sum;
			if (i != k && below(2)) a[k * skip + i] = sum;
		}
	float* const x = a + size; float* const b = x + n; float* const w = b + n; float* const lo = w + n; float* const hi = lo + n;
	float* const by = hi + n;
	for (int i = 0; i < n; ++i) x[i] = num(9), w[i] = num(9), b[i] = below(8) ? num(4) : 0.f;

	const int kind = below(4);
	t.free = kind == 0 ? n : below(2) ? 0 : below(n + 1);
	const bool friction = below(2) && t.free < n;
	if (friction) t.friction.assign(n, -1);
	for (int i = 0; i < n; ++i)
	{
		if (friction) by[i] = -1;
		lo[i] = -INFINITY, hi[i] = INFINITY;
		if (i < t.free) continue;
		switch (below(8))
		{
		case 0: break; // no limits, but not at the start
		case 1: lo[i] = 0; break;
		case 2: hi[i] = 0; break;
		case 3: lo[i] = hi[i] = 0; break;
		case 4: lo[i] = -fabsf(num(2)), hi[i] = fabsf(num(2)); break;
		case 5: lo[i] = -0.125f * below(8), hi[i] = 0.125f * below(8); break;
		default:
			lo[i] = below(8) ? 0.f : -1.f;
			// A contact: it presses in one direction, and two more give its friction.
			for (int k = 0; friction && k < 2 && i + 1 < n; ++k)
			{
				const int of = i - k;
				++i;
				by[i] = float(of), t.friction[i] = of;
				hi[i] = below(16) ? fabsf(num(1.5f)) : INFINITY;
				lo[i] = -hi[i];
			}
		}
	}
	return t;
}

template <typename F>
static void run(const Task& t, Out r, F solve)
{
	std::vector<int> friction = t.friction;
	const int n = t.n;
	float* const x = r + n * pad(n);
	g_message[0] = g_message[1] = 0;
	solve(n, r, x, x + n, x + 2 * n, t.free, x + 3 * n, x + 4 * n, friction.empty() ? 0 : friction.data());
	for (size_t i = 0; i < friction.size(); ++i) x[5 * n + i] = float(friction[i]);
	x[6 * n] = g_message[0], x[6 * n + 1] = g_message[1];
}

void one_run()
{
	for (int i = 0; i < 3; ++i)
	{
		const Task t = task();
		compare(t.free >= t.n ? UNLIMITED : t.friction.empty() ? LIMITED : FRICTION, "dSolveLCP", t.all.data(), int(t.all.size()),
		        [&](Out r) { run(t, r, then_dSolveLCP); }, [&](Out r) { run(t, r, solve); });
	}
}
#include "rig_main.h"

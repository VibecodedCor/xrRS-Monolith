// One leg after another, each asked for one place of the foot after another.
#include "game.h"
#ifdef XR_USE_RUST
#include "ikan_today.h"
#else
#include "limb.h"
#include "xr_rs_ikan.h"
#endif
#include "main.h"

extern const float phInfinity = INFINITY;
static const float START[] = {0, 0, 1}, TURNS[] = {1, 0, 0}; // as in IKLimb.cpp

static Limb limb;
static Matrix t, s;
static float least[7], most[7];
static float thigh, shin;
static bool flat; // everything in one plane, along the axes

static Fvector place(float r) { return Fvector().set(real(-r, r), real(-r, r), real(-r, r)); }
static Fmatrix pose()
{
	Fmatrix m;
	m.setHPB(real(-PI, PI), real(-PI, PI), real(-PI, PI));
	if (flat || chance(5)) m.setHPB(pick(4) * PI_DIV_2, pick(4) * PI_DIV_2, pick(4) * PI_DIV_2);
	if (flat && chance(50)) m.identity();
	return m;
}
static void part(Matrix& to, float length)
{
	Fmatrix m = pose();
	if (chance(70)) m.setHPB(real(-.2f, .2f), real(-.2f, .2f), real(-.2f, .2f));
	m.c = place(1);
	if (flat || chance(30)) m.c.set(0, 0, chance(50) ? 1.f : -1.f);
	m.c.mul(length / m.c.magnitude());
	memcpy(to, &m, sizeof(m));
}
static void new_leg()
{
	flat = chance(15);
	thigh = real(.05f, .6f);
	shin = chance(20) ? thigh : real(.05f, .6f);
	part(t, thigh);
	part(s, shin);
	for (int i = 0; i < 7; ++i)
	{
		least[i] = chance(30) ? 0.f : chance(5) ? real(-9, 9) : real(-1, PI);
		most[i] = chance(30) ? PI_MUL_2 : chance(5) ? real(-9, 9) : real(PI, PI_MUL_2 + 1);
		if (chance(6)) most[i] = least[i] + (chance(50) ? 0.f : real(-.02f, .02f));
	}
	if (chance(80)) { least[3] = 0; most[3] = PI_MUL_2; }
	limb.init(t, s, ZXY, ZXY, START, TURNS, least, most);
	note("leg %08x", hx(limb.Length()));
}

void set_up() { memset(&limb, 0, sizeof(limb)); new_leg(); }

void step()
{
	if (chance(5)) new_leg();
	Fmatrix goal = pose();
	goal.c = place(1);
	if (flat && chance(70)) { goal.c.set(0, 0, 0); goal.c[pick(3)] = chance(50) ? 1.f : -1.f; }
	const float far = thigh + shin, near = _max(1e-4f, _abs(thigh - shin));
	goal.c.mul((chance(60) ? real(near, far) : chance(30) ? far * real(.9998f, 1.0001f) : chance(40) ? near * real(.99999f, 1.00001f) : real(0, 2 * far)) / goal.c.magnitude());
	if (chance(1)) goal.c.set(0, 0, 1e-4f); // 0 gives a NaN, whose sign is up to the compiler
	Fvector knee = place(.5f);
	if (chance(10)) knee.set(0, 0, chance(50) ? 0.f : .3f);
	if (chance(5)) knee.mul(goal.c, .4f);
	float x[7] = {};
	bool solved = ik_solve(limb, goal, knee, x);
	if (solved && chance(5))
	{
		// The same once more with a knee that may bend just as far as it did: the ends of the range count
		(chance(50) ? least : most)[3] = x[3] + real(-2e-5f, 2e-5f);
		limb.init(t, s, ZXY, ZXY, START, TURNS, least, most);
		solved = ik_solve(limb, goal, knee, x);
	}
	note("%d: %08x %08x %08x, %08x, %08x %08x %08x", solved, hx(x[0]), hx(x[1]), hx(x[2]), hx(x[3]), hx(x[4]), hx(x[5]), hx(x[6]));
	const auto& s = limb.solver;
	note("circle %08x %08x %08x, %08x %08x %08x, %08x %08x %08x, %08x %08x %08x, %08x", hx(s.c[0]), hx(s.c[1]), hx(s.c[2]), hx(s.u[0]), hx(s.u[1]), hx(s.u[2]),
	     hx(s.v[0]), hx(s.v[1]), hx(s.v[2]), hx(s.n[0]), hx(s.n[1]), hx(s.n[2]), hx(s.radius));
}

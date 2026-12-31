// The leg of `ikan.cpp` when there is only Rust: the names of the C++ that it had, with the question to Rust behind them.
#pragma once
#include "game.h"
typedef float Matrix[4][4];
enum { ZXY };

struct XrRsIkanCircle { float c[3], u[3], v[3], n[3], radius; }; // `Circle` in ikan/swivel.rs
struct XrRsIkanLimb // `Limb` in ikan/mod.rs
{
	Matrix upper, lower;
	float least[7], most[7];
	Fmatrix goal;
	Fvector knee;
	XrRsIkanCircle circle;
	u32 is_solved;
	float angles[7];
};
extern "C" void xr_rs_ikan_limb(XrRsIkanLimb* limb);

struct Limb
{
	Matrix upper, lower;
	float least[7], most[7];
	XrRsIkanCircle solver;

	void init(const Matrix t, const Matrix s, int, int, const float*, const float*, const float* from, const float* to)
	{
		memcpy(upper, t, sizeof(upper));
		memcpy(lower, s, sizeof(lower));
		memcpy(least, from, sizeof(least));
		memcpy(most, to, sizeof(most));
	}
	float Length() const { return ((const Fmatrix*)upper)->c.magnitude() + ((const Fmatrix*)lower)->c.magnitude(); }
};

inline bool ik_solve(Limb& limb, const Fmatrix& goal, const Fvector& knee, float angles[7])
{
	XrRsIkanLimb q = {};
	memcpy(q.upper, limb.upper, sizeof(q.upper));
	memcpy(q.lower, limb.lower, sizeof(q.lower));
	memcpy(q.least, limb.least, sizeof(q.least));
	memcpy(q.most, limb.most, sizeof(q.most));
	q.goal = goal;
	q.knee = knee;
	q.circle = limb.solver;
	xr_rs_ikan_limb(&q);
	limb.solver = q.circle; // a leg that is too short for a circle takes the one before
	if (q.is_solved) memcpy(angles, q.angles, sizeof(q.angles));
	return q.is_solved;
}

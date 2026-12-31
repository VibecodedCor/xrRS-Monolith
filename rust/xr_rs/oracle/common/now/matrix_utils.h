#pragma once
// How far apart two poses are, of rust/xr_rs/src/physics/movement.rs. In the game only Rust asks that, here the rigs do, by the names that
// src/xrPhysics/matrix_utils.h had.

struct XrRsPhSpeed
{
	Fvector linear, angular;
};

// limits: greatest distance and angle, and the distance and angle that need no change
extern "C" bool xr_rs_ph_clamp_change(float* matrix, const Fmatrix* start, const float* limits);
extern "C" void xr_rs_ph_difference(const Fmatrix* m0, const Fmatrix* m1, float* linear, float* angular);
extern "C" void xr_rs_ph_speed_between(const Fmatrix* m0, const Fmatrix* m1, float dt, float* out_speed);

static_assert(sizeof(Fmatrix) == 64 && sizeof(Fquaternion) == 16 && sizeof(XrRsPhSpeed) == 24 && sizeof(bool) == 1, "layouts known to Rust");

IC bool clamp_change(Fmatrix& m, const Fmatrix& start, float ml, float ma, float tl, float ta)
{
	const float limits[4] = {ml, ma, tl, ta};
	return xr_rs_ph_clamp_change(&m._11, &start, limits);
}

IC void get_diff_value(const Fmatrix& m0, const Fmatrix& m1, float& l, float& a)
{
	xr_rs_ph_difference(&m0, &m1, &l, &a);
}

IC void cmp_matrix(bool& eq_linear, bool& eq_angular, const Fmatrix& m0, const Fmatrix& m1, float tl, float ta)
{
	float l, a;
	get_diff_value(m0, m1, l, a);
	eq_linear = l < tl;
	eq_angular = a < ta;
}

IC bool cmp_matrix(const Fmatrix& m0, const Fmatrix& m1, float tl, float ta)
{
	bool l = false, a = false;
	cmp_matrix(l, a, m0, m1, tl, ta);
	return l && a;
}

IC void matrix_diff(Fvector& lv, Fvector& aw, const Fmatrix& m0, const Fmatrix& m1, float dt)
{
	XrRsPhSpeed speed;
	xr_rs_ph_speed_between(&m0, &m1, dt, &speed.linear.x);
	lv = speed.linear;
	aw = speed.angular;
}

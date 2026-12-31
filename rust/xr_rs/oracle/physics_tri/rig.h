#pragma once
struct Side
{
	dxGeom* (*create)();
	int (*collide)(dxGeom* level, dxGeom* geom, int flags, dContactGeom* contact, int skip);
	xr_vector<flags8>& (*marks)(dxGeom* level);
	bool (*box_may_touch)(const Fvector& center, const Fvector& half, const Fvector* corners);
	bool (*box_touches)(const Fvector& center, const Fvector& half, const Fvector* corners);
};
extern const Side side_cpp, side_rust;

#ifndef PHMOVESTORAGE_H
#define PHMOVESTORAGE_H
#include "phgeometryowner.h"

// The shapes of an object whose way in a step is looked at too, for they may be faster than they are big
class CPHMoveStorage
{
	GEOM_STORAGE m_trace_geometries;
public:
	IC u32 count() const { return u32(m_trace_geometries.size()); }
	IC bool empty() const { return m_trace_geometries.empty(); }
	void add(CODEGeom* g) { m_trace_geometries.push_back(g); }
	void clear() { m_trace_geometries.clear(); }
	// Where the shape was and where it is now
	dGeomID way(u32 i, const Fvector** from, const Fvector** to) const
	{
		const CODEGeom* g = m_trace_geometries[i];
		xr_rs_ph_geom_way(&g->m_rust, from, to);
		return g->geometry_transform();
	}
};

#endif

/*************************************************************************
 *                                                                       *
 * Open Dynamics Engine, Copyright (C) 2001-2003 Russell L. Smith.       *
 * All rights reserved.  Email: russ@q12.org   Web: www.q12.org          *
 *                                                                       *
 * This library is free software; you can redistribute it and/or         *
 * modify it under the terms of EITHER:                                  *
 *   (1) The GNU Lesser General Public License as published by the Free  *
 *       Software Foundation; either version 2.1 of the License, or (at  *
 *       your option) any later version. The text of the GNU Lesser      *
 *       General Public License is included with this library in the     *
 *       file LICENSE.TXT.                                               *
 *   (2) The BSD-style license that is included with this library in     *
 *       the file LICENSE-BSD.TXT.                                       *
 *                                                                       *
 * This library is distributed in the hope that it will be useful,       *
 * but WITHOUT ANY WARRANTY; without even the implied warranty of        *
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the files    *
 * LICENSE.TXT and LICENSE-BSD.TXT for more details.                     *
 *                                                                       *
 *************************************************************************/

/*

internal data structures and functions for collision detection.

shapes and spaces as they lie in memory. Rust makes them and works on them:
keep in step with rust/xr_rs/src/physics/ode/{spaces,shapes}.rs.

*/

#ifndef _ODE_COLLISION_KERNEL_H_
#define _ODE_COLLISION_KERNEL_H_

#include "../../include/ode/common.h"
#include "../../include/ode/contact.h"
#include "../../include/ode/collision.h"
#include "objects.h"

//****************************************************************************
// geometry object base class

// geom flags.
//
// GEOM_DIRTY means that the space data structures for this geom are
// potentially not up to date. NOTE THAT all space parents of a dirty geom
// are themselves dirty. this is an invariant that must be enforced.
//
// GEOM_AABB_BAD means that the cached AABB for this geom is not up to date.
// note that GEOM_DIRTY does not imply GEOM_AABB_BAD, as the geom might
// recalculate its own AABB but does not know how to update the space data
// structures for the space it is in. but GEOM_AABB_BAD implies GEOM_DIRTY.
// the valid combinations are: 0, GEOM_DIRTY, GEOM_DIRTY|GEOM_AABB_BAD.

enum {
  GEOM_DIRTY	= 1,	// geom is 'dirty', i.e. position unknown
  GEOM_AABB_BAD	= 2,	// geom's AABB is not valid
  GEOM_PLACEABLE = 4,	// geom is placeable
  GEOM_ENABLED = 8		// geom is enabled
};


// geometry object base class. pos and R will either point to a separately
// allocated buffer (if body is 0) or to the pos and R of the body (if body
// nonzero). a dGeomID is a pointer to this object.

struct dxGeom {
  const void *unused;		// was for the virtual functions
  int type;		// geom type number
  int gflags;		// flags used by geom and space
  void *data;		// user-defined data pointer
  dBodyID body;		// dynamics body associated with this object (if any)
  dxGeom *body_next;	// next geom in body's linked list of associated geoms
  dReal *pos;		// pointer to object's position vector
  dReal *R;		// pointer to object's rotation matrix

  // information used by spaces
  dxGeom *next;		// next geom in linked list of geoms
  dxGeom **tome;	// linked list backpointer
  dxSpace *parent_space;// the space this geom is contained in, 0 if none
  dReal aabb[6];	// cached AABB for this space
  unsigned long category_bits,collide_bits;
};

//****************************************************************************
// the space
//
// the contained geoms are divided into two kinds: clean and dirty.
// the clean geoms have not moved since they were put in the list,
// and their AABBs are valid. the dirty geoms have changed position, and
// their AABBs are may not be valid. the two types are distinguished by the
// GEOM_DIRTY flag. all dirty geoms come *before* all clean geoms in the list.

struct dxSpace : public dxGeom {
  int count;			// number of geoms in this space
  dxGeom *first;		// first geom in list
  int cleanup;			// cleanup mode, 1=destroy geoms on exit
  int current_index;		// not used any more, nor is the next one
  dxGeom *current_geom;

  // locking stuff. the space is locked when it is currently traversing its
  // internal data structures. operations that modify the contents of the
  // space are not permitted when the space is locked.
  int lock_count;
};

//****************************************************************************
// a geom that puts another one at a place of its own

struct dxGeomTransform : public dxGeom {
  dxGeom *obj;		// object that is being transformed
  int cleanup;		// 1 to destroy obj when destroyed
  int infomode;		// 1 to put Tx geom in dContactGeom g1

  // cached final object transform (body tx + relative tx). it is valid while
  // the AABB is valid.
  dVector3 final_pos;
  dMatrix3 final_R;
};

extern "C" {
  void dxComputeAABB (dxGeom *g); // finds g->aabb anew, whatever the flags say
}


// Where Rust looks for things
#define XR_RS_AT(type, field, at) static_assert(offsetof(type, field) == at, "layout known to Rust")
XR_RS_AT(dxGeom, type, 8);
XR_RS_AT(dxGeom, gflags, 12);
XR_RS_AT(dxGeom, data, 16);
XR_RS_AT(dxGeom, body, 24);
XR_RS_AT(dxGeom, body_next, 32);
XR_RS_AT(dxGeom, pos, 40);
XR_RS_AT(dxGeom, R, 48);
XR_RS_AT(dxGeom, next, 56);
XR_RS_AT(dxGeom, tome, 64);
XR_RS_AT(dxGeom, parent_space, 72);
XR_RS_AT(dxGeom, aabb, 80);
XR_RS_AT(dxGeom, category_bits, 104);
XR_RS_AT(dxGeom, collide_bits, 104 + sizeof(long));
XR_RS_AT(dxSpace, count, sizeof(dxGeom));
XR_RS_AT(dxSpace, first, sizeof(dxGeom) + 8);
XR_RS_AT(dxSpace, cleanup, sizeof(dxGeom) + 16);
XR_RS_AT(dxSpace, lock_count, sizeof(dxGeom) + 32);
XR_RS_AT(dxGeomTransform, obj, sizeof(dxGeom));
XR_RS_AT(dxGeomTransform, cleanup, sizeof(dxGeom) + 8);
XR_RS_AT(dxGeomTransform, infomode, sizeof(dxGeom) + 12);
XR_RS_AT(dxGeomTransform, final_pos, sizeof(dxGeom) + 16);
XR_RS_AT(dxGeomTransform, final_R, sizeof(dxGeom) + 32);
#undef XR_RS_AT
static_assert(sizeof(dxGeom) == 104 + 2 * sizeof(long) && sizeof(dContactGeom) == 56, "layouts known to Rust");
static_assert(dCCylinderClass == 2 && dPlaneClass == 4 && dRayClass == 5 && dGeomTransformClass == 6 && dSimpleSpaceClass == 8 &&
              dTriListClass == 11 && dCylinderClassUser == 12, "classes known to Rust");
static_assert(GEOM_DIRTY == 1 && GEOM_AABB_BAD == 2 && GEOM_PLACEABLE == 4 && GEOM_ENABLED == 8, "flags known to Rust");

#endif

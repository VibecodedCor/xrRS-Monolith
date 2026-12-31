/*************************************************************************
 *                                                                       *
 * Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.       *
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

// object, body, and world structs. Rust makes them, except the worlds of the game (CPHIsland), and
// works on them: keep in step with rust/xr_rs/src/physics/ode/objects.rs.


#ifndef _ODE_OBJECT_H_
#define _ODE_OBJECT_H_

#include "../../include/ode/common.h"
#include "../../include/ode/mass.h"
#include <stddef.h>


// some body flags

enum {
  dxBodyFlagFiniteRotation = 1,		// use finite rotations
  dxBodyFlagFiniteRotationAxis = 2,	// use finite rotations only along axis
  dxBodyDisabled = 4,			// body is disabled
  dxBodyNoGravity = 8			// body is not influenced by gravity
};


// base class for bodies and joints

struct dObject {
  dxWorld *world;		// world this object is in
  dObject *next;		// next object of this type in list
  dObject **tome;		// pointer to previous object's next ptr
  void *userdata;		// user settable data
  int tag;			// used by dynamics algorithms
};


struct dxBody : public dObject {
  dxJointNode *firstjoint;	// list of attached joints
  int flags;			// some dxBodyFlagXXX flags
  dGeomID geom;			// first collision geom associated with body
  dMass mass;			// mass parameters about POR
  dMatrix3 invI;		// inverse of mass.I
  dReal invMass;		// 1 / mass.mass
  dVector3 pos;			// position of POR (point of reference)
  dQuaternion q;		// orientation quaternion
  dMatrix3 R;			// rotation matrix, always corresponds to q
  dVector3 lvel,avel;		// linear and angular velocity of POR
  dVector3 facc,tacc;		// force and torque accululators
  dVector3 finite_rot_axis;	// finite rotation axis, unit length or 0=none
};


struct dxWorld {
  dxBody *firstbody;		// body linked list
  dxJoint *firstjoint;		// joint linked list
  int nb,nj;				// number of bodies and joints in lists
  // Gravity, softness and the like are the same for all worlds, and in Rust.
};


// Where Rust looks for things
#define XR_RS_AT(type, field, at) static_assert(offsetof(type, field) == at, "layout known to Rust")
XR_RS_AT(dObject, world, 0);
XR_RS_AT(dObject, next, 8);
XR_RS_AT(dObject, tome, 16);
XR_RS_AT(dObject, userdata, 24);
XR_RS_AT(dxBody, tag, 32);
XR_RS_AT(dxBody, firstjoint, 40);
XR_RS_AT(dxBody, flags, 48);
XR_RS_AT(dxBody, geom, 56);
XR_RS_AT(dxBody, mass, 64);
XR_RS_AT(dxBody, invI, 132);
XR_RS_AT(dxBody, invMass, 180);
XR_RS_AT(dxBody, pos, 184);
XR_RS_AT(dxBody, q, 200);
XR_RS_AT(dxBody, R, 216);
XR_RS_AT(dxBody, lvel, 264);
XR_RS_AT(dxBody, avel, 280);
XR_RS_AT(dxBody, facc, 296);
XR_RS_AT(dxBody, tacc, 312);
XR_RS_AT(dxBody, finite_rot_axis, 328);
XR_RS_AT(dxWorld, firstbody, 0);
XR_RS_AT(dxWorld, firstjoint, 8);
XR_RS_AT(dxWorld, nb, 16);
XR_RS_AT(dxWorld, nj, 20);
#undef XR_RS_AT
static_assert(sizeof(dMass) == 68 && sizeof(dxBody) == 344 && sizeof(dxWorld) == 24, "layouts known to Rust");

#endif

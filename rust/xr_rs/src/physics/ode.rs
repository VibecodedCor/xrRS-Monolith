// Open Dynamics Engine, Copyright (C) 2001,2002 Russell L. Smith.
// All rights reserved.  Email: russ@q12.org   Web: www.q12.org
//
// Translated to Rust from the files named below, with GSC's changes. Used under the BSD-style
// licence of ODE: see THIRD-PARTY/ODE-LICENSE-BSD.txt.

//! ODE, the physics library: a port of `src/3rd party/ode`, piece by piece.
//!
//! * [`bodies`]: poses, masses and forces of bodies, and the lists of bodies and joints (`ode.cpp`)
//! * [`collision`]: contacts between simple shapes (`collision_std.cpp`, `collision_util.cpp`)
//! * [`joints`]: what each kind of joint wants of its bodies (`joint.cpp`)
//! * [`lcp`]: forces of contacts and joints between limits (`lcp.cpp`)
//! * [`making`]: how worlds, bodies, joints and groups of joints come and go, and the numbers of the world (`ode.cpp`,
//!   `obstack.cpp`)
//! * [`mass`]: masses and inertia of shapes and bodies (`mass.cpp`)
//! * [`matrix`]: products of matrices, equations (`matrix.cpp` and the four `fast*.c`)
//! * [`outside`]: messages, and the random order of the quick stepper
//! * [`rotation`]: rotation matrices and quaternions (`rotation.cpp`)
//! * [`objects`]: worlds, bodies and joints as they lie in memory (`objects.h`, `joint.h`)
//! * [`odemath`]: short vectors, and two directions across a third (`odemath.cpp`)
//! * [`shapes`]: how shapes and spaces come and go, and what the game asks of them (the rest of the `collision_*.cpp`)
//! * [`spaces`]: places of shapes, and which is tested against which (`collision_kernel.cpp`, `collision_space.cpp`,
//!   `collision_transform.cpp`)
//! * [`step`]: one step of time with exact forces (`step.cpp`, `dxStepBody` of `util.cpp`)
//! * [`quickstep`]: one with approached forces (`quickstep.cpp`)
//!
//! Every number is single precision (`dReal` is a float here). The results are the same bits as in C++, so keep
//! the order of the operations. These functions have ODE's own names, and `src/3rd party/ode/include/ode/*.h` declares
//! them. No C++ of ODE is left but headers.

// ODE's own names
#![allow(non_snake_case)]

pub mod bodies;
pub mod collision;
pub mod joints;
pub mod lcp;
pub mod making;
pub mod mass;
pub mod matrix;
pub mod objects;
pub mod odemath;
pub mod outside;
pub mod quickstep;
pub mod rotation;
mod scratch;
pub mod shapes;
pub mod spaces;
pub mod step;

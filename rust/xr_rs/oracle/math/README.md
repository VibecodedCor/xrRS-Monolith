# Test rig for the 3D maths

Compares `src/math` with the engine's own headers (`src/xrCore/vector.h` and what it includes),
compiled with g++ and unchanged except for what g++ refuses (see `build.sh`).

    ./run.sh [cases per function] [first seed] [seeds]
    ./mistakes.sh [only the mistakes whose line has this text]

Needs g++ and cargo. `run.sh` fails if one bit differs, `mistakes.sh` if one of the deliberate
mistakes it puts into the Rust code is not noticed.

`ops_*.cpp` and `leaves/src/*.rs` are the two halves of one table: each line runs one function, or a
few that belong together, and writes down the results. `main.cpp` makes the input, runs both halves
on it and compares. A name that is only in one half counts as a difference. Where C++ has several
functions for one thing (`a.add(b)`, `r.add(a, b)`, `a + b`), it also checks that they agree.

* Four kinds of numbers: ordinary ones, multiples of 1/4 (ties, zeros, things that touch), nasty
  ones (NaN, infinity, denormals, both zeros, huge and tiny), and any 32 bits.
* Half of the cases run in the processor's default mode, half in the mode of the engine's threads,
  where denormals count as zero.
* NaN is compared as "both NaN": its sign and payload are up to the compiler. So is, in the second
  mode, whether a denormal that is only copied stays or becomes zero.

## Functions that call the C maths library

These are only as equal as the two libraries are. Here both sides use the one of Linux. In the game
both use Microsoft's (`ucrtbase`): all calls go through `src/math/crt.rs`, to the functions the C++
calls. That Rust and C++ really give the same there has to be checked once on Windows. Everything
else is only addition, multiplication, division, comparison and square root, which IEEE 754 fixes.

| C function | used by |
|---|---|
| `sinf`, `cosf` | `Vec3::from_hp`, `Vec3::rotate_xz`, `Vec3::random_dir`, `Vec3::random_dir_in_cone`, `Vec3::random_point_in_sphere`, `Matrix::rotate_x`, `rotate_y`, `rotate_z`, `from_axis_angle`, `from_hpb`, `from_xyz`, `from_xyzi`, `Quat::from_axis_angle`, `from_yaw_pitch_roll`, `exp` |
| `sinf` | `Quat::slerp` |
| `tanf` | `Matrix::projection`, `Vec3::random_dir_in_cone` |
| `atanf` | `Vec3::h`, `Vec3::p`, `Vec3::hp`, `Vec2::h` |
| `atan2f` | `Vec2::h_x`, `Matrix::hpb`, `xyz`, `xyzi`, `Quat::axis_angle` |
| `acosf` | `Vec3::angle_to` |
| `expf` | `Quat::exp` |
| `powf` | `scalar::pow` |

## Not ported

* What cannot be used in C++ either, because it does not compile: `_quaternion::ln`,
  `_matrix33::transform_dir`, `_fbox2::identity`, `_rect::valide` and `is_empty`, and `_valid` of
  boxes, oriented boxes and rectangles.
* `_vector4::clamp` with one argument, which reads a variable nobody set, and `_fbox2::getpoint`,
  which mixes up the corners. Nothing uses them.
* `hud_to_world` and the like, which belong to the render device.
* The versions with double precision, which nothing uses, and those with whole numbers, which hardly
  anything uses, except for `Ivector2` and `Irect`.

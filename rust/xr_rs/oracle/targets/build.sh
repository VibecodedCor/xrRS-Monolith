#!/bin/sh
# Takes the constructor of CRenderTarget from the engine, as it was and as it is, and builds the rig around both.
#   CXX    compiler (default g++)
#   BASE   git commit to take the original C++ from (default: the one before the Rust came in)
set -e
cd "$(dirname "$0")"
SRC=$(../common/last_layers.sh)/Layers
BASE=${BASE:-ccd15226f}
G=$PWD/gen
rm -rf "$G"
mkdir -p "$G"
then_() { git show "$BASE:src/Layers/$1" | sed 's/\r$//'; }
now() { sed 's/\r$//' "$SRC/$1"; }
LAST=b38c8bff5 # the last one in which C++ asked Rust for them: a table that Rust fills
last() { git show "$LAST:src/Layers/$1" | sed 's/\r$//'; }
code() { sed '/^[[:space:]]*#[[:space:]]*\(include\|pragma\)/d'; }

then_ xrRenderPC_R4/r4_rendertarget.h > "$G/members.txt"
# What it holds, in the same places on both sides
sed 's,//.*,,' "$G/members.txt" | grep -E '^[[:space:]]*(ref_rt|ref_shader|ref_geom|ref_texture|resptr_core<CRT, resptrcode_crt>)[[:space:]]+[a-zA-Z0-9_]+[[:space:]]*(\[[A-Za-z0-9_]+\])?;' |
	sed 's/resptr_core<CRT, resptrcode_crt>/ref_rt/; s/bus_quad.*//' > "$G/members.inc"
names() { sed -nE 's/^[[:space:]]*ref_(rt|shader|geom|texture)[[:space:]]+([a-zA-Z0-9_]+).*/M(\2)/p' "$1"; }
names "$G/members.inc" > "$G/names.inc"
# Now most targets and shaders are in a table of their own.
last xrRenderPC_R4/r4_rendertarget.h | sed 's,//.*,,' | grep -E '^[[:space:]]*(ref_shader|ref_geom|ref_texture)[[:space:]]+[a-zA-Z0-9_]+[[:space:]]*(\[[A-Za-z0-9_]+\])?;' > "$G/new_members.inc"
names "$G/new_members.inc" > "$G/new_names.inc"
now xrRender/xr_rs_target.h | code > "$G/target.h"
now xrRender/SH_RT.h | sed -n '/^struct CRT$/,/^static_assert/p' > "$G/crt.h"
grep -q XrRsTargetHost "$G/target.h"
grep -q pUAView "$G/crt.h"
then_ xrRenderPC_R4/r4_rendertarget.cpp > "$G/plain.txt"
last xrRenderPC_R4/r4_rendertarget.cpp > "$G/engine.txt"
# Up to the pictures that the engine fills itself (rig made_pictures), and from there on
cut() { sed -n "/^$2/,/^	\/\/ Build textures/p" "$G/$1.txt" | sed '$d'; sed -n '/^	\/\/ PP$/,/^}/p' "$G/$1.txt" | grep . || sed -n '/^	dwWidth = Device.dwWidth;/,/^}/p' "$G/$1.txt"; }
cut plain 'CRenderTarget::CRenderTarget()' > "$G/plain.inc"
cut engine 'static Shader\* make_shader' > "$G/engine.inc"
! grep -q xr_rs "$G/plain.inc"
grep -q xr_rs_targets_make "$G/engine.inc"
then_ xrRenderPC_R4/r2_types.h | grep '^#define' > "$G/plain_names.h"
now xrRender/xr_rs_passes.h | awk '/^#define XR_RS_(TARGETS|PASS_SHADERS)/{on=1} on{print} on&&!/\\$/{on=0}' > "$G/passes.h"
last xrRenderPC_R4/xr_rs_targets.h | code > "$G/targets.h"
now xrRender/xr_rs_options.h | sed -n '/^struct XrRsRendererOptions/,/^};/p' > "$G/options.h"
now xrRender/xr_rs_blenders.h | sed -n '/^enum class RenderEffect/,/^};/p' > "$G/effects.h"
${CXX:-g++} -std=c++17 -O1 -g -w -fpermissive -I. -c -o "$G/main.o" main.cpp
[ -n "$NO_LINK" ] || ./link.sh

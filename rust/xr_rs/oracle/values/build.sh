#!/bin/sh
# Builds the test rig from the engine's real source files.
#   CXX    compiler (default g++)
#   BASE   git commit to take the original C++ from (default: the one before the Rust came in)
#   HAVE_SECTOR  if set, the rig for sectors is built already
set -e
cd "$(dirname "$0")"
SRC=$(../common/last_layers.sh)
BASE=${BASE:-05847d4e}
G=$PWD/gen/cpp
rm -rf ./gen
mkdir -p "$G/engine" "$G/plain"
# The maths and the core stub are those of the rig for sectors.
[ -n "$HAVE_SECTOR" ] || (cd ../sector && ./build.sh)
for f in xrCore xrCDB xrEngine Include Layers; do cp -rP "../sector/gen/cpp/$f" "$G/"; done
ln -s xrCore "$G/xrcore"
bare() { sed 's/\r$//; /^[[:space:]]*#[[:space:]]*include/d; /^#pragma \(once\|hdrstop\|warning\)/d'; }
old() { git show "$BASE:src/$1" | bare; }

# What was around it when the state of the graphics card and the settings were still in C++. In the game Rust has them
# itself now (graphics/backend.rs, graphics/values/settings.rs); what is compared is called the same way.
LAST=$(git rev-parse cd2d78333^1)
excerpt() # git commit or nothing, folder
{
	show() { if [ -n "$1" ]; then git show "$1:src/$2"; else git show "$LAST:src/$2"; fi | bare | sed '/fog_box/d'; }
	show "$1" Layers/xrRenderDX10/dx10ConstantBuffer.h > "$2/buffer.h"
	show "$1" Layers/xrRender/r_constants.h | sed -n '/^enum$/,/^typedef resptr_core<R_constant,/p' > "$2/constant.h"
	if [ -n "$1" ]; then
		show "$1" Layers/xrRenderDX10/dx10ConstantBuffer_impl.h > "$2/buffer_impl.h"
		show "$1" Layers/xrRenderDX10/dx10r_constants_cache.h > "$2/cache.h"
		show "$1" Layers/xrRenderDX10/dx10r_constants_cache.cpp | sed '/^void R_constants::flush_cache/,/^}/d; /^\/\*/,/^\*\//d' > "$2/cache.inc"
	else
		show "$1" Layers/xrRenderDX10/dx10R_Backend_Runtime.h | sed -n '/^ICF void CBackend::set_c(/p' > "$2/numbers.inc"
	fi
	for f in xform tree hemi; do show "$1" Layers/xrRender/R_Backend_$f.h; done > "$2/slots.h"
	show "$1" Layers/xrRenderPC_R4/R_Backend_LOD.h >> "$2/slots.h"
	show "$1" Layers/xrRender/R_Backend_xform.cpp > "$2/xform.inc"
	show "$1" Layers/xrRender/Blender_Recorder_StandartBinding.cpp | sed 's/^static class cl_screen_params/class cl_screen_params/; /^extern .*;/d; /^extern /,/;/d' > "$2/values.inc"
	cp side.inc "$2/"
}
# How large the box for fog is, Rust knows itself since then.
show_last() { git show "$LAST:src/Layers/xrRender/$1" | bare | sed '/fog_box/d; s/sizeof(XrRsWorld) == 912/sizeof(XrRsWorld) == 904/'; }
excerpt "" "$G/engine"
excerpt "$BASE" "$G/plain"
cp constants_hook.h "$G/engine/"
{ show_last xr_rs_values.h; echo 'extern "C" const R_constant_setup* xr_rs_values_scale(const R_constant_setup* setup, float by); // called by Rust in the engine'; } > "$G/engine/values_hook.h"
old Layers/xrRender/r_constants.h | sed -n '/^class ECORE_API R_constant_setup$/,/^};/p' > "$G/plain/setup.h"
old Layers/xrRender/R_Backend_Runtime.h | sed -n '/^IC void R_xforms::set_c_w(/,/^IC void CBackend::/p' | sed '$d' > "$G/plain/bind.inc"
old Layers/xrRender/Blender_Recorder_R2.cpp | sed -n '/^void CBlender_Compile::r_Constant/,/^}/p' >> "$G/plain/bind.inc"
old Layers/xrRender/TextureDescrManager.cpp | sed -n '/^class cl_dt_scaler/,/^};/p' > "$G/plain/more.inc"
old Layers/xrRenderPC_R4/r4.cpp | sed -n '/^static class cl_parallax/,/^extern \("C" \)\?ENGINE_API BOOL r2_sun_static/p' | sed '$d' >> "$G/plain/more.inc"
old Layers/xrRenderPC_R4/r4.cpp | grep 'RM->RegisterConstantSetup' > "$G/plain/register.inc"
old Layers/xrRender/blenders/Blender.cpp | sed -n '/^	Fvector3 fog_size/,/^}/p' | sed '$d' >> "$G/plain/more.inc"
old Layers/xrRender/blenders/Blender.cpp | grep 'C.r_Constant(' > "$G/plain/fog.inc"

# The settings: both sides read the same. And all names there are.
{
	old Layers/xrRender/Blender_Recorder_StandartBinding.cpp | sed -n 's/^extern \([A-Za-z0-9]*\) *\([a-z0-9A-Z_]*\);.*/SETTING(\1, \2)/p'
	for v in ps_r2_img_exposure ps_r2_img_gamma ps_r2_img_saturation ps_r2_df_parallax_h r_dtex_range r__dtex_range; do echo "SETTING(float, $v)"; done
	for v in ps_r2_heatvision ps_ssfx_bloom_use_presets ps_ssfx_upscaler; do echo "SETTING(int, $v)"; done
	echo "SETTING(Fvector4, ps_ssfx_taa)"; echo "SETTING(Fvector3, ps_r2_img_cg)"
} | sort -u > "$G/settings.h"
{ old Layers/xrRender/Blender_Recorder_StandartBinding.cpp; cat "$G/plain/register.inc"; } | sed -n 's/^.*\(r_Constant\|RegisterConstantSetup\)("\([A-Za-z0-9_]*\)".*/"\2",/p' > "$G/names.h"
sed -n 's/^.*r_Constant("\([A-Za-z0-9_]*\)".*/"\1",/p' "$G/plain/fog.inc" > "$G/fog_names.h"
[ "$(wc -l < "$G/names.h")" = 149 ] && [ "$(wc -l < "$G/fog_names.h")" = 6 ]
bare < "$SRC/xrEngine/Environment.h" | sed -n '/^	Fvector4 clouds_color\b/,/bloom_sky_intensity\b/{s/ = .*;/;/; p}' > "$G/look.h"
bare < "$SRC/xrEngine/ShadersExternalData.h" > "$G/scripts.h"
git show 12a91c0fe:src/xrEngine/shader_bus.h | bare > "$G/bus.h" # both sides can use its lanes

FLAGS="-std=c++17 -O2 -g -w -fpermissive -fno-operator-names -fno-strict-aliasing -fwrapv -ffp-contract=off -msse2 -mfpmath=sse $EXTRA_FLAGS"
for f in side_plain.cpp side_engine.cpp main.cpp; do echo "$f"; done |
	xargs -P "$(nproc)" -I{} sh -c '${CXX:-g++} '"$FLAGS"' -include scene.h -I. -I"'"$G"'" -I"'"$G"'/xrCore" -I"'"$G"'/xrCDB" -c -o "'"$G"'/$(basename {} .cpp).o" {}' \
	> "$G/log.txt" 2>&1 || { grep -m30 error "$G/log.txt"; exit 1; }
[ -n "$NO_LINK" ] || ./link.sh

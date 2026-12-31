#!/bin/sh
# Builds the test rig from the engine's source files, as they are and as they were.
#   CXX    compiler (default g++)
#   BASE   git commit to take the original C++ from (default: the last one that had it)
set -e
cd "$(dirname "$0")"
SRC=$(../common/last_layers.sh)
BASE=${BASE:-25aef851a78da86132308421592599c70c836613}
rm -rf gen
mkdir -p gen
R=Layers/xrRenderPC_R4
bare() { tr -d '\r'; }
git show "$BASE:src/$R/r4.h" | bare | sed -n '/^	enum$/,/^	};/p; /^	struct _options/,/^	} o;/p' > gen/old_options.inc
git show "$BASE:src/$R/r4.cpp" | bare > gen/old.cpp
sed -n '/^float Halton_Seq/,/^}/p' gen/old.cpp > gen/old_halton.inc
sed -n '/^    o.volsize = 8;/,/^    if (o.ssfx_24 && o.dx10_msaa == 0)/p' gen/old.cpp | sed '$d' > gen/old_create.inc
git show "$BASE:src/$R/r4_rendertarget.cpp" | bare | sed -n '/^bool CRenderTarget::use_minmax_sm_this_frame/,/^}/p' > gen/old_minmax.inc
bare < "$SRC/$R/r4.cpp" | sed -n '/^	xr_rs_renderer_options/,/^	xr_rs_renderer_jitter/p' > gen/new_create.inc
# Only Rust asks this now.
echo 'bool CRenderTarget::use_minmax_sm_this_frame() { return xr_rs_renderer_uses_min_max(RImplementation.o, HW.m_ChainDesc.Width * HW.m_ChainDesc.Height, need_to_render_sunshafts()); }' > gen/new_minmax.inc
sed '/^#include/d; /^#pragma/d' "$SRC/Layers/xrRender/xr_rs_options.h" | bare > gen/rust.inc
bare < "$SRC/Layers/xrRender/xrRender_console.h" | sed -n '/^enum/,/^};/p' > gen/flags.inc
git show 8b49064a:src/xrCore/xrParams.h | sed '/^#pragma/d' | bare > gen/params.inc
for f in gen/*.inc; do [ -s "$f" ] || { echo "nothing in $f"; exit 1; }; done
${CXX:-g++} -std=c++17 -O2 -w -fpermissive -I. -Igen -c -o gen/main.o main.cpp
./link.sh

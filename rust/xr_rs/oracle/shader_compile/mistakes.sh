#!/bin/sh
# Proves the rig notices mistakes, see ../common/mistakes.sh. ./mistakes.sh [numbers of the mistakes to try]
cd "$(dirname "$0")"
MODES=only exec ../common/mistakes.sh . shader_compile_rig "20000 1" "graphics" "$@"

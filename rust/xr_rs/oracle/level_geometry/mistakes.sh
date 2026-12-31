#!/bin/sh
# Proves the rig notices mistakes, see ../common/mistakes.sh. ./mistakes.sh [numbers of the mistakes to try]
cd "$(dirname "$0")"
MODES=only exec ../common/mistakes.sh . level_geometry_rig "3000 1" "graphics file_system" "$@"

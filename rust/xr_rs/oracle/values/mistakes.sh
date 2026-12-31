#!/bin/sh
# Proves the rig notices mistakes, see ../common/mistakes.sh. ./mistakes.sh [numbers of the mistakes to try]
cd "$(dirname "$0")"
MODES=rust exec ../common/mistakes.sh . values_rig "400 1" "graphics" "$@"

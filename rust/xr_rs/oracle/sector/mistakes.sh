#!/bin/sh
# Proves the rig notices mistakes, see ../common/mistakes.sh. ./mistakes.sh [numbers of the mistakes to try]
cd "$(dirname "$0")"
MODES=only exec ../common/mistakes.sh . sector_rig "300 1" "graphics math cdb collector frustum" "$@"

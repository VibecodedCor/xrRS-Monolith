#!/bin/sh
# Proves the rig notices mistakes, see ../common/mistakes.sh. ./mistakes.sh [numbers of the mistakes to try]
cd "$(dirname "$0")"
MODES=only exec ../common/mistakes.sh . skeleton_rig "1500 1" "core_code graphics math cdb collector frustum intersect lzhuf" "$@"

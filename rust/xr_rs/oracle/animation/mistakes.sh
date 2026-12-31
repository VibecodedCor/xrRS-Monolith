#!/bin/sh
# Proves the rig notices mistakes, see ../common/mistakes.sh. ./mistakes.sh [numbers of the mistakes to try]
cd "$(dirname "$0")"
export MODES=only
exec ../common/mistakes.sh . anim_rig "100 1" "cdb collector core_code frustum graphics intersect lzhuf math" "$@"

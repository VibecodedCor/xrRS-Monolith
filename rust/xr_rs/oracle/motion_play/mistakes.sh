#!/bin/sh
# Proves the rig notices mistakes, see ../common/mistakes.sh. ./mistakes.sh [numbers of the mistakes to try]
cd "$(dirname "$0")"
export MODES=only
exec ../common/mistakes.sh . play_rig "400 1" "core_code graphics math cdb collector frustum intersect lzhuf" "$@"

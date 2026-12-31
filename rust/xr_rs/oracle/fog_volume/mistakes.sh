#!/bin/sh
# Proves the rig notices mistakes, see ../common/mistakes.sh. ./mistakes.sh [numbers of the mistakes to try]
cd "$(dirname "$0")"
MODES=only exec ../common/mistakes.sh . fog_volume_rig "60 1" "core_code gpu graphics math mutants" "$@"

#!/bin/sh
# Proves that the rig notices mistakes, see ../common/mistakes.sh. ./mistakes.sh [numbers]
MODES=only exec "$(dirname "$0")/../common/mistakes.sh" "$(dirname "$0")" lzo_rig "1 4000" "lzo1x" "$@"

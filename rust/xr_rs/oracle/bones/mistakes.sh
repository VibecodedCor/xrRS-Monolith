#!/bin/sh
# Proves the rig notices mistakes in the Rust code.
#
#     ./mistakes.sh [numbers of the mistakes to try, default all]
cd "$(dirname "$0")"
export MODES=only
exec ../common/mistakes.sh . bones_rig "300 1" "cdb collector core_code frustum graphics intersect lzhuf math" "$@"

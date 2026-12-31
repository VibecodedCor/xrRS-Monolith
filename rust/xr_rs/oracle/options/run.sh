#!/bin/sh
# ./run.sh [commands] [first seed]: against the original C++.
set -e
cd "$(dirname "$0")"
./build.sh
./options_rig "${2:-1}" "${1:-1000000}"

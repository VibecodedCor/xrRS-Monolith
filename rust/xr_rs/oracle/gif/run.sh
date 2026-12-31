#!/bin/sh
# Builds the rig and compares many files. Fails if any of them differs.
#     ./run.sh [files] [first seed]
set -e
cd "$(dirname "$0")"
./build.sh
./rig "${1:-5000}" "${2:-1}" | tail -20

#!/bin/sh
# ./run.sh [texts] [first seed]
set -e
cd "$(dirname "$0")"
./build.sh
seq "${2:-1}" $((${2:-1} + 3)) | xargs -P 4 -I{} ./lzo_rig {} "${1:-30000}"
./lzo_rig time

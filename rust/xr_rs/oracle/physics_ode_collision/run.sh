#!/bin/sh
# Compares the Rust contacts between simple shapes of ODE with its own C++ on random input.
#
#     ./run.sh [thousands of runs per seed] [first seed] [seeds]
#
# Seeds run side by side, one per CPU core. Fails if anything differs. Needs g++ and cargo.
set -e
cd "$(dirname "$0")"
COUNT=${1:-3000}; SEED=${2:-1}; SEEDS=${3:-4}
./build.sh
mkdir -p gen/out
rm -f gen/out/*
seq "$SEED" $((SEED + SEEDS - 1)) | xargs -P "$(nproc)" -I{} sh -c './ode_collision_rig '"$COUNT"' {} > gen/out/{}.txt; true'
grep -h '^!\|DIFFERS' gen/out/*.txt | head -20 || true
awk '/^type/ {t = substr($0, 6, 22); r = substr($0, 28); split(r, f, " "); if (!(t in n)) o[++k] = t; n[t] += f[1]; for (i = 0; i < 3; i++) a[t, i] += f[3 + i]; all += f[1]}
	END {printf "%-22s%14s   %s\n", "piece", "compared", "how often each answer came"
		for (i = 1; i <= k; i++) printf "%s%14d   %d %d %d\n", o[i], n[o[i]], a[o[i], 0], a[o[i], 1], a[o[i], 2]
		printf "%-22s%14d\n", "total", all}' gen/out/*.txt
same=$(grep -lx identical gen/out/*.txt | wc -l)
echo "$same of $SEEDS runs identical"
[ "$same" -eq "$SEEDS" ]

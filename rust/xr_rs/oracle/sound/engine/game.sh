#!/bin/sh
# One random game, played by the C++ and then by the Rust.
#     ./game.sh <seed> <frames>
# Prints one line. RIG is the program with the Rust, OUT a folder for what the programs print.
seed=$1; frames=$2; d=$OUT/$seed
mkdir -p "$d"
# With PLAIN, what the C++ prints is kept there and used again.
kept=${PLAIN:-$d}/plain.$seed
if [ ! -f "$kept" ]; then
	timeout 60 ./plain "$seed" "$frames" -xr_rs_snd_44100_only > "$d/new" 2> "$d/plain.log"
	cp "$d/plain.log" "$d/new.log"
	mv -f "$d/new.log" "$kept.log"
	mv -f "$d/new" "$kept"
fi
ln -sf "$kept" "$d/plain"
if grep -q 'Segmentation fault\|Floating point exception' "$kept.log" 2> /dev/null || [ -f "$kept.crashed" ]; then
	touch "$kept.crashed"
	echo "skipped $seed: the C++ itself crashed"
	exit
fi
if ! grep -q '^end\|^stopped' "$d/plain"; then echo "BROKEN $seed: the C++ did not finish"; exit; fi
timeout 60 "${RIG:-./rig}" "$seed" "$frames" -xr_rs_snd_44100_only > "$d/rust" 2> "$d/rust.log"
# The C++ stopped the game when a sound was played again while the device changed. Rust goes on, so only what came before counts.
if grep -q '^stopped: rendering' "$kept.log"; then
	grep -v '^stopped' "$d/plain" > "$d/before"
	head -n "$(wc -l < "$d/before")" "$d/rust" > "$d/rust.before"
	if cmp -s "$d/before" "$d/rust.before" && grep -q '^end\|^stopped' "$d/rust"; then echo "same $seed (the C++ ended early, the Rust goes on)"
	else echo "DIFFERENT $seed before the C++ stopped"; fi
	exit
fi
if ! cmp -s "$d/plain" "$d/rust"; then echo "DIFFERENT $seed: $(cmp "$d/plain" "$d/rust" 2>&1 | head -1)"; exit; fi
if grep -q '^stopped' "$d/plain"; then echo "same $seed (ended early by an engine assertion)"; else echo "same $seed"; fi

#!/bin/sh
# Builds and runs every test program of this folder that runs on Linux, several at a time, and prints one line for each.
#     ./run_all.sh [name or part of one]...      such as ./run_all.sh lists rules/ sound
#   SHARE   part of the usual number of cases (default 20: a twentieth, from one seed)
#   JOBS    programs at a time (default: one for each processor)
#   LIMIT   seconds for one program (default 1200)
#   WORK    where they are built (default ../target/rigs). Each job has a copy of the crate there, because the programs
#           build into their own folders and into those of each other. The next run goes on with the same copies.
# The whole output of each is in $WORK/logs. Ends with 1 if one has failed.
cd "$(dirname "$0")" || exit 1
export HERE=$PWD ROOT=$(cd ../../.. && pwd)
export WORK=${WORK:-$ROOT/rust/xr_rs/target/rigs} SHARE=${SHARE:-20} LIMIT=${LIMIT:-1200}
JOBS=${JOBS:-$(nproc)}
rm -rf "$WORK/logs"
mkdir -p "$WORK/logs"

{
	for d in */run.sh; do
		d=${d%/run.sh}
		case $d in
		rules) for p in rules/pieces/*.py; do p=${p##*/}; echo "rules/${p%.py}"; done ;;
		*) echo "$d" ;;
		esac
	done
} > "$WORK/all"
if [ $# -gt 0 ]; then
	for part in "$@"; do grep -F -- "$part" "$WORK/all"; done | sort -u > "$WORK/list"
else
	cp "$WORK/all" "$WORK/list"
fi

# What git knows or would add, as it is now. Files keep their times, so cargo builds only what has changed.
for n in $(seq 0 $((JOBS - 1))); do
	w=$WORK/w$n
	mkdir -p "$w/rust"
	for f in src gamedata; do [ -e "$w/$f" ] || ln -s "$ROOT/$f" "$w/$f"; done
	for f in "$w"/rust/xr_rs/*; do [ "${f##*/}" = target ] || rm -rf "$f"; done
	(cd "$ROOT" && git ls-files -co --exclude-standard rust/xr_rs | while read -r f; do [ ! -e "$f" ] || echo "$f"; done | tar cf - -T -) | tar xf - -C "$w"
done

cat > "$WORK/one.sh" <<'ONE'
name=$1; rig=${name%%/*}; piece=${name#*/}
log=$WORK/logs/$(echo "$name" | tr / -).txt
cd "$WORK/w$SLOT/rust/xr_rs/oracle/$rig" || exit
export WORK=$WORK/own$SLOT # some rigs empty their folder of this name first
usual=$(sed -n 's/^[^#]*\${1:-\([0-9][0-9]*\)}.*/\1/p' run.sh | head -1)
count=$(((${usual:-300} + SHARE - 1) / SHARE))
# Some see everything they have to only after so many.
least=$(sed -n 's/^# At least \([0-9]*\) .*/\1/p' run.sh)
[ "$count" -ge "${least:-0}" ] || count=$least
# What it cannot do without
for tool in $(sed -n 's/^# Needs \(.*\)$/\1/p' run.sh | tr ',' '\n' | sed -n 's/^.*\(mingw-w64\).*$/x86_64-w64-mingw32-g++-posix/p; s/^\(wine\) .*/\1/p'); do
	command -v "$tool" > /dev/null || { echo "skipped $name: $tool is not installed"; exit; }
done
began=$(date +%s)
case $rig in
rules) timeout "$LIMIT" ./run.sh "$piece" $(((300 + SHARE - 1) / SHARE)) > "$log" 2>&1 ;;
*) timeout "$LIMIT" ./run.sh "$count" 1 1 > "$log" 2>&1 ;;
esac
code=$?
time=$(($(date +%s) - began))
# (Files that Rust leaves to the C++ count as different.)
# (and the lines with how many cases there were of each kind have names such as "a failed check")
bad=$(grep -a -v ' \([0-9][0-9]*\) DIFFERENT, \1 loads refused\|^ *[0-9][0-9]*  [a-z]' "$log" | grep -m1 'error:\|error\[\|undefined reference\|FAILED\|DIFFERS\|[1-9][0-9]* DIFFERENT\|[Ff]ailed' | cut -c1-200)
if [ $code -eq 0 ] && [ -z "$bad" ]; then
	echo "ok      $name (${time} s)"
elif [ $code -eq 124 ]; then
	echo "FAILED  $name: not done after $LIMIT s"
else
	echo "FAILED  $name (${time} s): ${bad:-ended with $code: $(tail -1 "$log" | cut -c1-200)}"
fi
ONE
xargs --process-slot-var=SLOT -P "$JOBS" -I{} sh "$WORK/one.sh" {} < "$WORK/list" | tee "$WORK/result"
failed=$(grep -c '^FAILED' "$WORK/result")
echo "$(grep -c '^ok' "$WORK/result") of $(wc -l < "$WORK/list") are fine, $failed failed, $(grep -c '^skipped' "$WORK/result") skipped"
[ "$failed" -eq 0 ] && [ -s "$WORK/list" ]

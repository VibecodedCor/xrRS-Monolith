#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code
# and expects the comparison to fail (or the program to stop or hang). Fails if any mistake gets through.
#
#     ./mistakes.sh [only the mistakes whose line has this text, such as drive:]
set -e
cd "$(dirname "$0")"
export WORK=${WORK:-/tmp/ode-lcp-mistakes}
export CARGO_PROFILE_RELEASE_INCREMENTAL=true CARGO_PROFILE_RELEASE_OPT_LEVEL=1 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=256 CARGO_PROFILE_RELEASE_DEBUG=0
rm -rf "$WORK"
mkdir -p "$WORK"
./build.sh
export MODULES=$(python3 ../modules.py physics) # physics and what it uses

# One mistake: what is changed | sed expression
cat > "$WORK/one.sh" <<'ONE'
line=$(sed -n "$1p" "$WORK/list")
what=${line%%|*}; expr=${line#*|}
crate=$WORK/copy$SLOT
# Each worker keeps its copy and what it has built, and puts back what the last mistake has changed.
if [ -d "$crate" ]; then
	(cd ../../src && find physics -name '*.rs') | while read -r f; do cmp -s "../../src/$f" "$crate/src/$f" || cp "../../src/$f" "$crate/src/$f"; done
else
	mkdir -p "$crate"
	cp -r ../../Cargo.toml ../../Cargo.lock ../../src "$crate/"
	# Only what the rig uses: the rest takes long to build.
	printf 'pub mod %s;\n' $MODULES > "$crate/src/lib.rs"
fi
case $what in dots*) file=matrix;; *) file=lcp;; esac
file=src/physics/ode/$file.rs
sed -i "$expr" "$crate/$file"
if cmp -s "../../$file" "$crate/$file"; then echo "NOT APPLIED  $what"; exit; fi
if ! CRATE=$crate OUT=$crate/rig ./link.sh 2> "$crate/log"; then echo "NOT BUILT    $what"; exit; fi
if timeout 60 "$crate/rig" 1000 1 "" first > "$crate/out" 2>&1; then echo "MISSED       $what"
else echo "caught       $what ($(sed -n 's/^  DIFFERS: //p' "$crate/out" | head -1))"; fi
ONE
cat > "$WORK/list" <<'LIST'
start: friction counts as free|s/if s.e.limited_by.as_ref().is_some_and(|f| f\[k\] >= 0) {\r*$/if false {/
start: only the lower limit|s/if s.e.low\[k\] == f32::NEG_INFINITY \&\& s.e.high\[k\] == f32::INFINITY {/if s.e.low[k] == f32::NEG_INFINITY {/
start: rows swapped by address|s/s.swap(s.free, k, false);/s.swap(s.free, k, true);/
start: w not cleared|s/^            s.e.w\[..free\].fill(0.0);//
start: friction not at the end|s/s.swap(k, n - 1 - at_end, true);//
start: friction rows copied|s/s.swap(k, n - 1 - at_end, true);/s.swap(k, n - 1 - at_end, false);/
start: x left|s/^        s.e.x.fill(0.0);//
swap: upper half|s/a\[row1 + i\] = a\[row + i1\];/a[row1 + i] += 0.0 * a[row + i1];/
swap: column|s/a\[row + i1\] = a\[row2 + i\];//
swap: corner|s/a\[row1 + i2\] = a\[row1 + i1\];//
swap: corner 2|s/a\[row1 + i1\] = a\[row2 + i1\];//
swap: corner 3|s/a\[row2 + i1\] = a\[row2 + i2\];//
swap: rows below|s/for \&row in \&rows\[i2 + 1..\] {/for \&row in \&rows[(i2 + 2).min(n)..] {/
swap: limits|s/self.e.w, self.e.low, self.e.high\]/self.e.w, self.e.low]/
swap: friction|s/limited_by.swap(i1, i2);//
swap: which limit|s/self.side.swap(i1, i2);//
swap: places|s/self.place.swap(i1, i2);//
row: free ones only|s/\*to = row\[c as usize\];/*to = row[free];/
row: not divided|/fn prepare_row/,/^    }/s/\*to = \*from \* d;/*to = *from;/
change: sign|s/change\[c as usize\] = if up { -by } else { by };/change[c as usize] = -by;/
change: order|s/change\[c as usize\] = if up/change[(c as usize + 1) % clamped] = if up/
clamp: divided|s/1.0 \/ (corner - dot(\&self.next\[..clamped\], \&self.next_undivided\[..clamped\]))/-1.0 \/ (dot(\&self.next[..clamped], \&self.next_undivided[..clamped]) - corner + 1e-9)/
clamp: row of l|s/^            self.l\[clamped \* self.skip..\]\[..clamped\].copy_from_slice(\&self.next\[..clamped\]);//
clamp: order|s/self.order\[clamped\] = clamped as i32;//
clamp held: old row|/fn clamp_held/,/^    }/s/self.prepare_row(i);//
hold: row stays|s/^            ldlt_remove(.*$//
hold: order|s/order\[k\] = order\[j\];//
hold: moved up|s/order.copy_within(j + 1.., j);//
hold: place|s/self.swap(i, clamped - 1, true);//
friction: no pressure|s/if pressure == 0.0 {/if false {/
friction: absolute|s/(self.e.high\[k\] \* pressure).abs()/self.e.high[k] * pressure/
friction: lower limit|s/self.e.low\[k\] = -self.e.high\[k\];//
friction: too early|s/x\[place\] = value;/x[place] = value * 1.0000001;/
friction: every time|s/^            friction_known = true;//
step: equal lengths|s/if to < way.0 {/if to <= way.0 {/;s/_mm_cmplt_ps(to, _mm_set1_ps(way.0))/_mm_cmple_ps(to, _mm_set1_ps(way.0))/
step: upper limit|s/shorter(\&mut way, high\[i\] - x\[i\], Stop::High);//
step: lower limit|s/shorter(\&mut way, -(low\[i\] - x\[i\]), Stop::Low);//
step: at high|s/if self.side\[k\].is_sign_negative() { dw\[k\] > 0.0 } else { dw\[k\] < 0.0 }/dw[k] < 0.0/
step: no room|s/if leaves \&\& !(low\[k\] == 0.0 \&\& high\[k\] == 0.0) {/if leaves {/
step: half no room|s/!(low\[k\] == 0.0 \&\& high\[k\] == 0.0)/!(low[k] == 0.0 || high[k] == 0.0)/
step: clamped to low|s/if dx\[k\] < 0.0 \&\& low\[k\] > f32::NEG_INFINITY {/if dx[k] < 0.0 \&\& low[k] > -1.0 {/
step: clamped to high|s/if dx\[k\] > 0.0 \&\& high\[k\] < f32::INFINITY {/if dx[k] > 0.0 \&\& high[k] < 1.0 {/
drive: way|s/\*dw += sign \* by;/*dw += by;/
drive: way of its own|s/dw\[i\] = dot(\&row\[..clamped\], dx) + row\[i\] \* sign;/dw[i] = dot(\&row[..clamped], dx) + row[i];/
drive: own first|s/dw\[i\] = dot(\&row\[..clamped\], dx) + row\[i\] \* sign;/dw[i] = row[..clamped].iter().zip(\&*dx).fold(row[i] * sign, |s, (a, b)| s + a * b);/
drive: size 0|s/if size <= 0.0 {/if size < 0.0 {/
drive: x|s/^            x\[i\] += size \* sign;/            x[i] += size;/
drive: w exact|/Stop::Fits => {/,/}/s/w\[i\] = 0.0;//
drive: x exact at low|s/x\[i\] = low\[i\];//
drive: x exact at high|s/x\[i\] = high\[i\];//
drive: w exact 2|s/^ *w\[k\] = 0.0;//
drive: held low exact|s/x\[k\] = low\[k\];//
drive: held high exact|s/x\[k\] = high\[k\];//
drive: which limit|/Stop::HoldHigh(k) => {/,/}/s/self.side\[k\] = HIGH;/self.side[k] = LOW;/
solve: free, x|s/e.x.copy_from_slice(e.b);//
solve: free, w|s/^        e.w.fill(0.0);//
solve: sums in one|s/let w = dot(\&row\[..s.clamped\], s.e.x) + dot(\&row\[held.clone()\], \&s.e.x\[held\])/let w = dot(\&row[..held.end], s.e.x)/
solve: at low|s/if s.e.low\[i\] == 0.0 \&\& w >= 0.0 {/if s.e.low[i] == 0.0 \&\& w > 0.0 {/
solve: at high|s/s.e.high\[i\] == 0.0 \&\& w <= 0.0 {/s.e.high[i] == 0.0 \&\& w < 0.0 {/
solve: fits already|s/} else if w == 0.0 {/} else if false {/
solve: given up, rest|s/^                    s.e.x\[i..\].fill(0.0);//
solve: given up, w|s/^                    s.e.w\[i..\].fill(0.0);//
solve: given up at the last|s/if i < n - 1 {/if i < n {/
solve: places|s/^            v\[place\] = value;/            v[place] = -(-value) + 0.0;/
solve: places, w|s/for v in \[s.e.x, s.e.w\] {/for v in [s.e.x] {/
interface: gave up|s/solve(equations, free.max(0) as usize).err().unwrap_or(1.0)/{ let _ = solve(equations, free.max(0) as usize); 1.0 }/
step: four at a limit, side|s/_mm_xor_ps(change, at(self.side))/change/
step: four at a limit, way|s/_mm_div_ps(_mm_xor_ps(at(w), _mm_set1_ps(-0.0)), change)/_mm_div_ps(_mm_xor_ps(_mm_add_ps(at(w), at(w)), _mm_set1_ps(-0.0)), change)/
step: four clamped, limit|s/_mm_or_ps(_mm_and_ps(down, at(low)), _mm_andnot_ps(down, at(high)))/at(high)/
step: four clamped, place|s/_mm_div_ps(_mm_sub_ps(limit, at(x)), change)/_mm_div_ps(limit, change)/
dots: rows of the second four|s/&\[quad(i), quad(i + 4)\]/\&[quad(i), quad(i + 3)]/
dots: the last ones|s/\[k\] = dot(from_raw_parts/&/;s/        out\[i\] = dot(from_raw_parts(row(i), n), with);/        out[i] = 0.0;/
dots: length|/^pub unsafe fn dots/,/^}/s/with.as_ptr(), 0, n)/with.as_ptr(), 0, n - 1)/
LIST
grep -F -- "${1:-|}" "$WORK/list" > "$WORK/some" && mv "$WORK/some" "$WORK/list"
total=$(wc -l < "$WORK/list")
seq "$total" | xargs -P "$(nproc)" --process-slot-var=SLOT -n 1 sh "$WORK/one.sh" | tee "$WORK/result"
caught=$(grep -c '^caught' "$WORK/result" || true)
echo "$caught of $total mistakes caught"
[ "$caught" -eq "$total" ]

#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code
# and expects the comparison to fail. Fails if any mistake gets through.
#
#     ./mistakes.sh [only the mistakes whose line has this text, such as plane]
set -e
cd "$(dirname "$0")"
export WORK=${WORK:-/tmp/cylinder-mistakes}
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
	mkdir -p "$crate/oracle/physics_cylinder/leaves"
	cp -r ../../Cargo.toml ../../Cargo.lock ../../src "$crate/"
	cp -r leaves/Cargo.toml leaves/src "$crate/oracle/physics_cylinder/leaves/"
	# Only what the rig uses: the rest takes long to build.
	printf 'pub mod %s;\n' $MODULES > "$crate/src/lib.rs"
fi
sed -i "$expr" "$crate/src/physics/cylinder.rs" "$crate/src/physics/maths.rs"
if cmp -s ../../src/physics/cylinder.rs "$crate/src/physics/cylinder.rs" && cmp -s ../../src/physics/maths.rs "$crate/src/physics/maths.rs"; then echo "NOT APPLIED  $what"; exit; fi
if ! CRATE=$crate OUT=$crate/rig ./link.sh 2> "$crate/log"; then echo "NOT BUILT    $what"; exit; fi
if "$crate/rig" 20 1 first > "$crate/out" 2>&1; then echo "MISSED       $what"
else echo "caught       $what ($(sed -n 's/^  DIFFERS: //p' "$crate/out" | head -1))"; fi
ONE
cat > "$WORK/list" <<'LIST'
normalize: root of the reciprocal|s/1.0 \/ x.sqrt()/(1.0 \/ x).sqrt()/
normalize: NaN counts as short|s/if sqr < SHORT/if !(sqr >= SHORT)/
normalize: limit for short vectors|s/if sqr < SHORT/if sqr < SHORT * 0.01/
bounds: row and column mixed up|s/(row\[0\] \* row\[0\] + row\[2\] \* row\[2\])/(row[0] * row[0] + row[1] * row[1])/
bounds: not halved|s/0.5 \* (row\[1\] \* length)/(row[1] * length)/
from the axis: order of the subtractions|s/q.sub(self.p).sub(self.col\[1\].mul(proj))/q.sub(self.col[1].mul(proj)).sub(self.p)/
box: corner when exactly crosswise|s/if dir.dot(self.col\[i\]) > 0.0/if dir.dot(self.col[i]) >= 0.0/
cylinder: end when exactly crosswise|s/if along > 0.0/if along >= 0.0/
rim: third column before the axis|s/step(at, axis.mul(end \* self.half));/step(at, c.mul(c3 * self.radius));/;s/^        step(at, c.mul(c3 \* self.radius))$/        step(at, axis.mul(end * self.half))/
rim: wrong side|s/if side > 0.0 { at.add(by)/if side < 0.0 { at.add(by)/
rim: a direction along the axis|s/^        if len > 0.0 {$/        if len > 1e-3 {/
reach: length across the axis squared|s/(sin \* self.radius, cos \* self.half)/(sin * sin * self.radius, cos * self.half)/
contacts: depth 0 counts|s/if depth > 0.0 {/if depth >= 0.0 {/
contacts: shapes the wrong way round|s/(c.g1, c.g2) = (self.g1, self.g2)/(c.g1, c.g2) = (self.g2, self.g1)/
apart: just touching|s/if s > 0.0 {/if s >= 0.0 {/
least overlap: ties go to the later one|s/if s > self.s {/if s >= self.s {/
least overlap: centers level|s/flip: between < 0.0/flip: between <= 0.0/
least overlap: not divided by the length|s/let s = s \/ len;/let s = s * 1.0;/
least overlap: normal by the reciprocal|s/normal.div(len)/normal.mul(1.0 \/ len)/
lines: parallel|s/if d <= 0.0 {/if d <= 1e-6 {/
lines: sign of the second|s/let q2 = -ub.dot(p);/let q2 = ub.dot(p);/
lines: divides instead of multiplying|s/((q1 + uaub \* q2) \* d,/((q1 + uaub * q2) \/ (1.0 - uaub * uaub),/
circles: miss the line|s/(-b_a + (-d).sqrt(), -b_a - (-d).sqrt())/(-b_a - (-d).sqrt(), -b_a + (-d).sqrt())/
circles: second radius|s/cuts(cp2, r2)/cuts(cp2, r1)/
circles: which cut on a tie|s/if d3 < d4 {/if d3 <= d4 {/
circles: which end on a tie|s/if d1 < d2 {/if d1 <= d2 {/
flat end: other two points swapped|s/((-c1 \* COS_PI_3 - c3 \* SIN_PI_3) \* radius, (-c3 \* COS_PI_3 + c1/((-c1 * COS_PI_3 + c3 * SIN_PI_3) * radius, (-c3 * COS_PI_3 - c1/
sphere: order of the reach|s/sphere_radius + sin + cos/sphere_radius + cos + sin/
sphere: rim test forgotten|s/^    if !least.overlaps(p.dot(dir), sphere_radius + sin + cos, dir, 0) {/    if false {/
sphere: contact at the center|s/center.sub(normal.mul(sphere_radius))/center/
sphere: normal the wrong way|s/^    out.finish(1, normal.neg())/    out.finish(1, normal)/
box: sine from the wrong two|s/(q2\[2\] \* q2\[2\] + q2\[0\] \* q2\[0\]).sqrt()/(q2[1] * q2[1] + q2[0] * q2[0]).sqrt()/
box: order of the sum for the first edge|s/\[\[1, 0, 2\], /[[1, 2, 0], /
box: order of the sum for the third edge|s/ \[1, 2, 0\]\]/ [0, 1, 2]]/
box: third edge as the C++ meant it|s/if i < 2 {/if i < 3 {/
box: tangent not made one long|s/^        from_edge = ode_normalize(from_edge);$//
box: tangent the wrong way|s/cyl.f.col\[2\].mul(cos).sub(cyl.f.col\[0\].mul(sin))/cyl.f.col[0].mul(sin).sub(cyl.f.col[2].mul(cos))/
box: corner not used for its direction|s/cyl.f.off_axis(corner)/cyl.f.off_axis(other.p)/
box: round side against an edge, sides swapped|s/half.at(a) \* q2\[b\] + half.at(b) \* q2\[a\]/half.at(a) * q2[a] + half.at(b) * q2[b]/
box: normal of an edge not turned|s/if code > 7 { cyl.f.global(least.normal) }/if code > 8 { cyl.f.global(least.normal) }/
box: contact at the wrong edge|s/col\[code as usize - 8\]/col[(code as usize - 7) % 3]/
box: standing up to another angle|s/sin\[code as usize - 1\] < SQRT1_2/sin[code as usize - 1] < 0.7/
box: standing, depth with signs|s/q\[0\]\[i\] \* a1/rel[0][i] * a1/
box: standing, depth of the center|s/depth - radius \* sin\[i\]/depth - radius/
cylinders: the right sine|s/(1.0 - if cos > 1.0 { 1.0 } else { cos }).sqrt()/(1.0 - if cos > 1.0 { 1.0 } else { cos * cos }).sqrt()/
cylinders: cosine over 1|s/if cos > 1.0 { 1.0 } else { cos }/cos/
cylinders: round sides forgotten|s/if !least.overlaps(p.dot(dir), a.radius + b.radius, dir, 6) {/if false {/
cylinders: order of the reach of the second|s/a.radius + cos + sin/a.radius + sin + cos/
cylinders: order of the reach of the first|s/b.radius + cos + sin/b.radius + sin + cos/
cylinders: center in the wrong place of the other|s/rim_at(a, b, pp2, 1.0)/rim_at(a, b, pp1, 1.0)/
cylinders: rims, reach summed in a row|s/(cos1 + sin1) + (cos2 + sin2)/cos1 + sin1 + cos2 + sin2/
cylinders: rims, ends turned away|s/b.f.p.sub(b.axis().mul(up_or_down(pp2.y) \* b.half))/b.f.p.add(b.axis().mul(up_or_down(pp2.y) * b.half))/
cylinders: rims, tangent the wrong way|s/c.f.col\[0\].mul(c3).sub(c.f.col\[2\].mul(c1))/c.f.col[2].mul(c1).sub(c.f.col[0].mul(c3))/
cylinders: lying across, divided without looking|s/let (c1, c3, _) = a.across_or_none(normal);/let (c1, c3, l) = a.across(normal); let (c1, c3) = (c1 \/ l, c3 \/ l + 1e-7);/
cylinders: standing, depth of the center|s/depth - b.radius \* len/depth - b.radius/
cylinders: standing, sign of the depth|s/(-normal.dot(b.f.col\[0\]), -normal/(normal.dot(b.f.col[0]), -normal/
plane: cosine over 1|s/if cos < 1.0 { cos } else { 1.0 }/cos/
plane: just touching|s/if depth < 0.0 {/if depth <= 0.0 {/
plane: end when lying flat|s/if a2 > 0.0 { hlz }/if a2 >= 0.0 { hlz }/
plane: standing up to another angle|s/if q2.abs() > SQRT1_2/if q2.abs() > 0.71/
plane: divides before multiplying|s/let a1 = radius \* q1 \/ len;/let a1 = q1 \/ len * radius;/
plane: depth in another order|s/(q3 \* 2.0 \* a3)/(q3 * a3 * 1.9999999)/
plane: second end not looked at|s/^        out.put_deep(&mut count, pos.add(up.mul(2.0)).*$//
ray: inside at the very end|s/!(k < -half || k > half)/!(k <= -half || k >= half)/
ray: starts between the ends' planes|s/if !inside \&\& c < 0.0 {/if c < 0.0 {/
ray: just misses|s/if root < 0.0 {/if root <= 0.0 {/
ray: nearer hit is behind the start|s/alpha = (-b + root) \* a;/return 0;/
ray: exactly as long|s/if alpha > length {/if alpha >= length {/
ray: hits the rim|s/if k >= -half \&\& k <= half {/if k > -half \&\& k < half {/
ray: normal from the inside|s/let sign = if inside { -1.0 } else { 1.0 };/let sign = 1.0;/
ray: along the end|s/if slope == 0.0 {/if slope.abs() < 1e-3 {/
LIST
grep -F -- "${1:-|}" "$WORK/list" > "$WORK/some" && mv "$WORK/some" "$WORK/list"
total=$(wc -l < "$WORK/list")
seq "$total" | xargs -P "$(nproc)" --process-slot-var=SLOT -n 1 sh "$WORK/one.sh" | tee "$WORK/result"
caught=$(grep -c '^caught' "$WORK/result" || true)
echo "$caught of $total mistakes caught"
[ "$caught" -eq "$total" ]

#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code
# and expects the comparison to fail. Fails if any mistake gets through.
#
#     ./mistakes.sh [only the mistakes whose line has this text, such as cull:]
set -e
cd "$(dirname "$0")"
export WORK=${WORK:-/tmp/ode-collision-mistakes}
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
file=src/physics/ode/collision.rs
sed -i "$expr" "$crate/$file"
if cmp -s "../../$file" "$crate/$file"; then echo "NOT APPLIED  $what"; exit; fi
if ! CRATE=$crate OUT=$crate/rig ./link.sh 2> "$crate/log"; then echo "NOT BUILT    $what"; exit; fi
if "$crate/rig" 1000 1 "" first > "$crate/out" 2>&1; then echo "MISSED       $what"
else echo "caught       $what ($(sed -n 's/^  DIFFERS: //p' "$crate/out" | head -1))"; fi
ONE
cat > "$WORK/list" <<'LIST'
spheres: touching|s/if d > r1 + r2 {/if d >= r1 + r2 {/
spheres: same middle|s/    if d <= 0.0 {\n        return Some/&/;s/normal: Vec3::new(1.0, 0.0, 0.0), depth: r1 + r2/normal: Vec3::new(0.0, 1.0, 0.0), depth: r1 + r2/
spheres: divided|s/let normal = way.mul(1.0 \/ d);/let normal = way.div(d);/
spheres: depth order|s/depth: r1 + r2 - d })/depth: r1 - d + r2 })/
spheres: place|s/let k = 0.5 \* (r2 - r1 - d);/let k = 0.5 * (r2 - d - r1);/
lines: parallel|s/if d <= 0.0001 {/if d <= 0.001 {/
lines: order|s/((q1 + uaub \* q2) \* d, /((q1 + uaub * q2) \/ (1.0 - uaub * uaub), /
segments: ends 1|s/if da1 <= 0.0 \&\& db1 >= 0.0 {/if da1 < 0.0 \&\& db1 >= 0.0 {/
segments: ends 2|s/if da2 <= 0.0 \&\& db2 <= 0.0 {/if da2 <= 0.0 \&\& db2 < -1.0 {/
segments: ends 3|s/if da3 >= 0.0 \&\& db3 >= 0.0 {/if da3 >= 1.0 \&\& db3 >= 0.0 {/
segments: ends 4|s/if da4 >= 0.0 \&\& db4 <= 0.0 {/if da4 >= 1.0 \&\& db4 <= 0.0 {/
segments: middle 1|s/if b1b2.dot(a1b1.sub(along)) >= 0.0 {/if b1b2.dot(a1b1.sub(along)) >= 0.5 {/
segments: middle 2|s/if b1b2.dot(a1b2.sub(along)) <= 0.0 {/if b1b2.dot(a1b2.sub(along)) <= -0.5 {/
segments: middle 3|s/let along = b1b2.mul(-db1 \/ lb);/let along = b1b2.mul(-(db1 * (1.0 \/ lb)));/
segments: middle 4|s/return (a2, b1.add(along));/return (a2, b2.add(along));/
segments: both middles|s/let beta = (k \* da1 - la \* db1) \* det;/let beta = (k * da1 - la * db1) \/ (la * lb - k * k);/
box and line: mirrored|s/^            sign\[i\] = -1.0;/            sign[i] = 1.0;/
box and line: region|s/region\[i\] = (s\[i\] > h\[i\]) as i32;/region[i] = (s[i] >= h[i]) as i32;/
box and line: starts closest|s/    if !(growth >= 0.0) {/    if !(growth > 0.0) {/
box and line: next plane|s/if a > t \&\& a < 1.0 \&\& a < next_t {/if a > t \&\& a < next_t \&\& a < 0.9 {/
box and line: root|s/t -= growth \/ m;/t -= growth * (1.0 \/ m);/
box and line: region up|s/region\[i\] += 1;/region[i] = 1;/
box and line: stops at the end|s/if !(t < 1.0) {/if !(t < 0.8) {/
box and line: clipped|s/        } else if on_box\[i\] > h\[i\] {/        } else if on_box[i] > 1.01 * h[i] {/
rectangle: on the edge|s/let mut inside = sign \* point\[dir\] < end;/let mut inside = sign * point[dir] <= end;/;s/let next_inside = sign \* following\[dir\] < end;/let next_inside = sign * following[dir] <= end;/
rectangle: next on the edge|s/let next_inside = sign \* following\[dir\] < end;/let next_inside = sign * following[dir] <= end;/
rectangle: order|s/\[(0, -1.0f32), (0, 1.0), (1, -1.0), (1, 1.0)\]/[(0, 1.0f32), (0, -1.0), (1, 1.0), (1, -1.0)]/
rectangle: crossing|s/ \/ (following\[dir\] - point\[dir\]) \* (line - point\[dir\]);/ * ((line - point[dir]) \/ (following[dir] - point[dir]));/
cull: middle|s/let a = 1.0 \/ (3.0 \* (a + q));/let a = 1.0 \/ (2.0 * (a + q));/
cull: last corner|s/(a \* (cx + q \* (last\[0\] + p\[0\]\[0\])), /(a * cx, /
cull: angle|s/if wanted > PI {/if wanted > 2.0 * PI {/
cull: around|s/if diff > PI {/if diff > 2.0 * PI {/
cull: tie|s/if diff < closest {/if diff <= closest {/
cull: taken twice|s/free\[chosen\[j\]\] = false;//
boxes: fudge|s/const FUDGE: f32 = 1.05;/const FUDGE: f32 = 1.04;/
boxes: touching side|s/let apart = |s| _mm_movemask_ps(_mm_cmpgt_ps(/let apart = |s| _mm_movemask_ps(_mm_cmpge_ps(/
boxes: tie between sides|s/if s\[i\] > least.overlap {/if s[i] >= least.overlap {/
boxes: turned by zero|s/(s\[i\], first + i, _mm_movemask_ps(_mm_cmplt_ps(/(s[i], first + i, _mm_movemask_ps(_mm_cmple_ps(/
boxes: edges turned|s/7 + 3 \* i + j, _mm_movemask_ps(_mm_cmplt_ps(/7 + 3 * i + j, _mm_movemask_ps(_mm_cmpgt_ps(/
boxes: edge normal|s/least.normal = n.div(n.square_magnitude().sqrt());/least.normal = n.mul(1.0 \/ n.square_magnitude().sqrt());/
boxes: side 6|s/add(add(add(mul(all(a.x), q\[0\]), mul(all(a.y), q\[1\])), mul(all(a.z), q\[2\])), b_all)/add(add(add(mul(all(a.z), q[2]), mul(all(a.y), q[1])), mul(all(a.x), q[0])), b_all)/
boxes: edge 9|s/add(add(mul(all(ai), qi), mul(all(aj), qj)), mul(bx, pick!(own, 2 2 1))),/add(add(mul(all(ai), qi), mul(all(aj), qj)), mul(bz, pick!(own, 1 0 0))),/;s/^                mul(bz, pick!(own, 1 0 0)),/                mul(bx, pick!(own, 2 2 1)),/
boxes: edge 12|s/1 => Vec3::new(r3, 0.0, -r1),/1 => Vec3::new(-r3, 0.0, r1),/
boxes: edge 15|s/(a.x, q\[1\]), (a.y, q\[0\]), q\[2\])/(a.x, q[1]), (a.y, q[1]), q[2])/
boxes: normal out|s/        hit.normal = normal.neg();/        hit.normal = normal;/
crossing: half a side|s/on_plane.dot(f.col\[i\])).abs() > side\[i\] \/ 2.0/on_plane.dot(f.col[i])).abs() > side[i]/
crossing: plane order|s/across.mul(side\[axis\]).div(2.0).mul(sign)/across.mul(side[axis] * sign * 0.5 + 1e-7)/
crossing: more along|s/let (more1, less1) = others(f1, edges\[0\]);/let (less1, more1) = others(f1, edges[0]);/
crossing: tie|s/if normal.dot(f.col\[i\]).abs() > normal.dot(f.col\[j\]).abs()/if normal.dot(f.col[i]).abs() >= normal.dot(f.col[j]).abs()/
crossing: corner|s/let sign = if normal.dot(f2.col\[j\]) > 0.0 { -1.0 } else { 1.0 };/let sign = if normal.dot(f2.col[j]) >= 0.0 { -1.0 } else { 1.0 };/
crossing: depth|s/            if depth > 0.0 {/            if depth > 0.01 {/
crossing: depth order|s/(up.dot(at.sub(from)) \* up.dot(normal)).abs()/up.dot(at.sub(from)).abs() * up.dot(normal)/
crossing: slip repaired|s/leaves(on2, ub, f2.p, f1, side1, edges\[0\], 1.0, more1);/leaves(on2, ub, f1.p, f1, side1, edges[0], 1.0, more1);/
crossing: last one|s/leaves(on2, ub, f2.p, f1, side1, edges\[0\], -1.0, more1);//
crossing: way|s/let sign = if f1.p.sub(on2).dot(f1.col\[less1\]) > 0.0/let sign = if f1.p.sub(on2).dot(f1.col[less1]) < 0.0/
sides: facing tie|s/let facing = if size\[1\] > size\[0\] {/let facing = if size[1] >= size[0] {/
sides: corners|s/\[c1 - k1 + k3, c2 - k2 + k4\]/[c1 + k3 - k1, c2 - k2 + k4]/
sides: back|s/let det = 1.0 \/ (m11 \* m22 - m12 \* m21);/let det = 1.0 \/ (m22 * m11 - m21 * m12 + 1e-7);/
sides: depth 0|s/^        if depth >= 0.0 {\r*$/        if depth > 0.0 {/
sides: corners kept|s/^            corners\[count\] = corner;//
sides: at least one|s/let most = most.min(count).max(1);/let most = most.min(count).max(2);/
sides: deepest tie|s/if points\[i\].1 > points\[deepest\].1 {/if points[i].1 >= points[deepest].1 {/
sphere and box: on the side|s/^        if t\[i\] > l\[i\] {/        if t[i] >= l[i] {/
sphere and box: closest tie|s/^            if d < distance {/            if d <= distance {/
sphere and box: middle|s/out\[closest\] = if t\[closest\] > 0.0/out[closest] = if t[closest] >= 0.0/
sphere and box: depth|/^pub fn sphere_box/,/^}/s/if depth < 0.0 {/if depth <= 0.0 {/
sphere and plane: NaN|s/(depth >= 0.0).then(/(!(depth < 0.0)).then(/
sphere and plane: order|s/let depth = plane.distance - k + radius;/let depth = plane.distance + radius - k;/
box and plane: order|s/0.5 \* (b\[0\] + b\[1\] + b\[2\]) - n.dot(f.p)/0.5 * (b[2] + b[1] + b[0]) - n.dot(f.p)/
box and plane: corner|s/p = if a\[i\] > 0.0 { p.sub(half) }/p = if a[i] >= 0.0 { p.sub(half) }/
box and plane: second|s/if b\[0\] < b\[1\] \&\& !(b\[2\] < b\[0\]) {/if b[0] < b[1] \&\& b[2] > b[0] {/
box and plane: third|s/(1, if b\[0\] < b\[2\] { 0 } else { 2 })/(1, if b[0] <= b[2] { 0 } else { 2 })/
box and plane: count|s/take(most.clamp(1, 3) - 1)/take(most.clamp(2, 3) - 1)/
capsule and sphere: end|s/    if alpha > half {/    if alpha > half * 0.99 {/
capsule and box: ends|s/segment_box_closest(c.f.p.add(half), c.f.p.sub(half), f, side)/segment_box_closest(c.f.p.sub(half), c.f.p.add(half), f, side)/
capsules: parallel|s/if 1.0 - cos \* cos < 1e-5 {/if 1.0 - cos * cos < 2e-6 {/
capsules: turned|s/            axis2 = axis2.neg();//
capsules: overlap|s/    let (high1, high2) = (l1, l2 - k);/    let (high1, high2) = (l1, l2 + k);/;s/        let (high1, high2) = (l1, l2 - k);/        let (high1, high2) = (l1, l2 + k);/
capsules: two asked for|s/if most >= 2 \&\& low < high {/if most >= 1 \&\& low < high {/
capsules: second missing|s/^            return at((low + high) \* 0.5).into();/            return at(low).into();/
capsule and plane: way|s/let sign = if plane.normal.dot(c.axis()) > 0.0 { -1.0 } else { 1.0 };/let sign = if plane.normal.dot(c.axis()) >= 0.0 { -1.0 } else { 1.0 };/
capsule and plane: NaN|s/    if !(d < 0.0) {/    if d >= 0.0 {/
capsule and plane: two asked for|s/if most >= 2 \&\& d >= 0.0 {/if d >= 0.0 {/
ray and sphere: missed|/^fn ray_sphere_side/,/^}/s/if k < 0.0 {/if k <= 0.0 {/
ray and sphere: exit|s/let mut alpha = if out \&\& c >= 0.0 {/let mut alpha = if out {/
ray and sphere: length|/^fn ray_sphere_side/,/^}/s/if alpha > ray.length {/if alpha >= ray.length {/
ray and sphere: normal|s/let sign = if c < 0.0 || out { -1.0 }/let sign = if c <= 0.0 || out { -1.0 }/
ray and box: beside|s/if (s\[i\] < -h\[i\] \&\& v\[i\] <= 0.0) || s\[i\] > h\[i\] {/if (s[i] < -h[i] \&\& v[i] <= 0.0) || s[i] >= h[i] {/
ray and box: tie|s/            if k > low {/            if k >= low {/
ray and box: tie, far|s/            if k < high {/            if k <= high {/
ray and box: starts on it|s/let (alpha, n) = if low >= 0.0 {/let (alpha, n) = if low > 0.0 {/
ray and capsule: inside|s/inside = ray.start.sub(r).square_magnitude() < c.radius \* c.radius;/inside = ray.start.sub(r).square_magnitude() <= 0.99 * c.radius * c.radius;/
ray and capsule: root|s/let k = b \* b - 4.0 \* a \* cc;/let k = b * b - 4.0 * (a * cc) + 0.0 * a; let k = k * (1.0 + 1e-7);/
ray and capsule: normal|s/let sign = if inside { -1.0 } else { 1.0 };/let sign = 1.0;/
ray and capsule: exit|s/c.radius, inside)$/c.radius, false)/
ray and plane: on it|s/let sign = if above > 0.0 { -1.0 }/let sign = if above >= 0.0 { -1.0 }/
ray and plane: along|s/^    if k == 0.0 {/    if k.abs() < 1e-6 {/
ray and plane: length|/^pub fn ray_plane/,/^}/s/alpha > ray.length/alpha >= ray.length/
bounds: sphere|s/around(center, Vec3::new(radius, radius, radius))/around(center, Vec3::new(radius, radius, radius * 1.0001))/
bounds: box order|s/a.y.abs() + b.y.abs() + c.y.abs()/c.y.abs() + b.y.abs() + a.y.abs()/
bounds: capsule|s/v.z.abs() \* 0.5 + c.radius/(v.z.abs() + 2.0 * c.radius) * 0.5/
bounds: ray|s/\[(a \& mask) | (b \& !mask), (b \& mask) | (a \& !mask)\]/[a, b]/
interface: most|s/    let most = most as usize;/    let most = (most as usize).min(4);/
interface: shapes named|s/^        to.g2 = b.geom;/        to.g2 = a.geom;/
interface: skip|s/i as isize \* skip as isize/i as isize * 56/
boxes: tie between edges|s/s\[j\] \* FUDGE > least.overlap {/s[j] * FUDGE >= least.overlap {/;s/_mm_cmpgt_ps(mul(s, all(FUDGE)), all(least.overlap))/_mm_cmpge_ps(mul(s, all(FUDGE)), all(least.overlap))/
boxes: length of an edge|s/let (one, other) = \[(2, 1), (2, 0), (1, 0)\]\[i\];/let (one, other) = [(2, 1), (2, 1), (1, 0)][i];/
LIST
grep -F -- "${1:-|}" "$WORK/list" > "$WORK/some" && mv "$WORK/some" "$WORK/list"
total=$(wc -l < "$WORK/list")
seq "$total" | xargs -P "$(nproc)" --process-slot-var=SLOT -n 1 sh "$WORK/one.sh" | tee "$WORK/result"
caught=$(grep -c '^caught' "$WORK/result" || true)
echo "$caught of $total mistakes caught"
[ "$caught" -eq "$total" ]

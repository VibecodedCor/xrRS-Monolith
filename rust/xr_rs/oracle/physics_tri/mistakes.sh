#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code
# and expects the comparison to fail. Fails if any mistake gets through.
#
#     ./mistakes.sh [only the mistakes whose line has this text, such as cylinder]
set -e
cd "$(dirname "$0")"
export WORK=${WORK:-/tmp/tri-mistakes}
export CARGO_PROFILE_RELEASE_INCREMENTAL=true CARGO_PROFILE_RELEASE_OPT_LEVEL=1 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=256 CARGO_PROFILE_RELEASE_DEBUG=0
rm -rf "$WORK"
mkdir -p "$WORK"
./build.sh
export MODULES=$(python3 ../modules.py physics) # physics and what it uses

# One mistake: file | what is changed | sed expression
cat > "$WORK/one.sh" <<'ONE'
line=$(sed -n "$1p" "$WORK/list")
file=${line%%|*}; line=${line#*|}; what=${line%%|*}; expr=${line#*|}
crate=$WORK/copy$SLOT
# Each worker keeps its copy and what it has built, and puts back what the last mistake has changed.
if [ -d "$crate" ]; then
	(cd ../../src && find physics -name '*.rs') | while read -r f; do cmp -s "../../src/$f" "$crate/src/$f" || cp "../../src/$f" "$crate/src/$f"; done
else
	mkdir -p "$crate/oracle/physics_tri/leaves"
	cp -r ../../Cargo.toml ../../Cargo.lock ../../src "$crate/"
	cp -r leaves/Cargo.toml leaves/src "$crate/oracle/physics_tri/leaves/"
	# Only what the rig uses: the rest takes long to build.
	printf 'pub mod %s;\n' $MODULES > "$crate/src/lib.rs"
fi
sed -i "$expr" "$crate/src/$file"
if cmp -s "../../src/$file" "$crate/src/$file"; then echo "NOT APPLIED  $file: $what"; exit; fi
if ! CRATE=$crate OUT=$crate/rig ./link.sh 2> "$crate/log"; then echo "NOT BUILT    $file: $what"; exit; fi
if "$crate/rig" 100000 1 first > "$crate/out" 2>&1; then echo "MISSED       $file: $what"
else echo "caught       $file: $what ($(sed -n 's/^  DIFFERS: //p' "$crate/out" | head -1))"; fi
ONE
sed 's/^/physics\//' > "$WORK/list" <<'LIST'
maths.rs|normalize: root of the reciprocal|s/1.0 \/ x.sqrt()/(1.0 \/ x).sqrt()/
maths.rs|normalize: limit for short vectors|s/sqr > SHORT/sqr > SHORT * 0.01/
maths.rs|normalize: zero vector|s/Vec3::new(1.0, 0.0, 0.0)/Vec3::new(0.0, 1.0, 0.0)/
maths.rs|normalize: sign of the largest component|s/l.copysign(y)/l/
tri_collider.rs|material: a flag taken for a part of it|s/tri.dummy & 0x3fff/tri.dummy \& 0x7fff/
tri_collider.rs|above a triangle: on the border counts as outside|s/cross.dot(p) < cross.dot(v)$/cross.dot(p) <= cross.dot(v)/
tri_collider.rs|crossing of a plane: other end|s/from.sub(to.sub(from).mul(mul))/to.sub(to.sub(from).mul(mul))/
tri_collider.rs|plane and box: touching counts|s/d > -r \&\& d < r/d >= -r \&\& d <= r/
tri_collider.rs|quick box test: touching counts as apart|s/_mm_cmplt_ps(v\[0\], minus)/_mm_cmple_ps(v[0], minus)/;s/_mm_cmplt_ps(v\[1\], minus)/_mm_cmple_ps(v[1], minus)/;s/_mm_cmplt_ps(v\[2\], minus)/_mm_cmple_ps(v[2], minus)/
tri_collider.rs|quick box test: one corner less|s/, _mm_cmpgt_ps(v\[2\], half));/, _mm_cmpgt_ps(v[1], half));/
tri_collider.rs|quick box test: only two axes|s/_mm_or_ps(below, above)) \& 7/_mm_or_ps(below, above)) \& 3/
tri_collider.rs|quick box test: plane touching counts|s/_mm_comilt_ss(d, sums)/_mm_comile_ss(d, sums)/
tri_collider.rs|quick box test: plane of the other side|s/_mm_comigt_ss(d, .*) != 0 \&\& _mm/_mm/
tri_collider.rs|quick box test: order of a sum|s/_mm_add_ps(_mm_add_ps(xy, _mm_movehl_ps(xy, xy)), z)/_mm_add_ps(_mm_add_ps(xy, z), _mm_movehl_ps(xy, xy))/
tri_collider.rs|box test: third edge from the moved corners|s/let e2 = corners\[0\].sub(corners\[2\]);/let e2 = v[0].sub(v[2]);/
tri_collider.rs|box test: wrong corner for an edge|s/on_z(e1, v\[0\], v\[1\])/on_z(e1, v[1], v[2])/
tri_collider.rs|box test: one axis forgotten|s/ || on_z(e0, v\[1\], v\[2\])//
tri_collider.rs|sphere: center on the edge|s/Vec3::new(0.0, 1.0, 0.0) };/Vec3::new(1.0, 0.0, 0.0) };/
tri_collider.rs|sphere: divides by the length in another way|s/off.div(mag)/off.mul(1.0 \/ mag)/
tri_collider.rs|sphere: end of the edge|s/if t < 0.0 || t > 1.0 {$/if t < 0.0 || t >= 1.0 {/
tri_collider.rs|sphere: just touching a corner|s/    if sqr > radius \* radius {/    if sqr >= radius * radius {/
tri_collider.rs|sphere: marks of edges not looked at|s/if near.marked(EDGE | EDGE << 1 | EDGE << 2)/if false/
tri_collider.rs|sphere: marks of corners not looked at|s/if near.marked(CORNER | CORNER << 1 | CORNER << 2)/if false/
tri_collider.rs|sphere: corners before edges in the marks|s/near.mark_edge(ids\[i\], ids\[j\]);/near.mark_edge(ids[j], ids[i]);/
tri_collider.rs|sphere: material set before the callback|s/^        self.host.contact(tri, out.at(0));$/        out.set_mode(0, material); self.host.contact(tri, out.at(0));/;s/^        out.set_mode(0, material);.*unlike.*$//
tri_collider.rs|sphere: material not remembered|s/^        \*self.memory.tri_material = .*$//
tri_collider.rs|marks: this triangle marked too|s/.skip(self.at + 1)/.skip(self.at)/
tri_collider.rs|marks: third edge|s/(t\[2\] == v1 \&\& t\[0\] == v0)/(t[0] == v1 \&\& t[2] == v0)/
tri_collider.rs|box: line across an edge, order of a formula|s/(ac_line \* along - ac_edge) \/ factor/(ac_edge - ac_line * along) \/ -factor * 1.0000001/
tri_collider.rs|box: line too long|s/if t2 > half || t2 < -half {/if t2 > half {/
tri_collider.rs|box: parallel edges|s/if factor == 0.0 {/if factor.abs() < 1e-3 {/
tri_collider.rs|box: which sides go up the least|s/(2, if b\[0\] < b\[1\] { 0 } else { 1 })$/(2, 1)/
tri_collider.rs|box: number of contacts|s/.take(max as usize - 1)/.take(1)/
tri_collider.rs|box: corner exactly at depth 0|s/^                if depth < 0.0 {$/                if depth <= 0.0 {/
tri_collider.rs|box: side level with the plane|s/pos = if a\[i\] > 0.0 {/pos = if a[i] >= 0.0 {/
tri_collider.rs|box: corner of a triangle inside on earlier axes|s/if inside\[c\] \&\& depth\[c\] < best/if depth[c] < best/
tri_collider.rs|box: which corner on a tie|s/if depth\[0\] > depth\[2\] { 0 } else { 2 }$/if depth[0] >= depth[2] { 0 } else { 2 }/
tri_collider.rs|box: edges not favoured less|s/depth_e \* 1.05 < best/depth_e < best/
tri_collider.rs|box: point on the box edge|s/col\[i1\].mul(half\[i1\]).mul(s1)/col[i1].mul(half[i1]).mul(s2)/
tri_collider.rs|box: short axes|s/if sqr < EPS_S {$/if sqr < 0.001 {/
tri_collider.rs|box: last corner starts from the first|s/add(least, corner, depth);/add(least, pos, depth);/
tri_collider.rs|box: normal into the triangle allowed|s/if norm.dot(t.norm) > 0.0 {/if false {/
tri_collider.rs|box: velocity look-ahead|s/LOOK_AHEAD: f32 = 0.04/LOOK_AHEAD: f32 = 0.041/
tri_collider.rs|box: room around it|s/+ 10.0 \* EPS_L/+ 0.01001/
tri_collider.rs|cylinder: reach with a cosine over 1|s/let cos = if cos < 1.0 { cos } else { 1.0 };//
tri_collider.rs|cylinder: third corner gives its own place|s/(2, 1) .. the wrong corner, as in the C++/(2, 2)/
tri_collider.rs|cylinder: axis taken from the right direction|s/let cn = Vec3::new(self.r\[1\], self.r\[2\], self.r\[3\]);/let cn = axis;/
tri_collider.rs|cylinder: which end of the line on a tie|s/if dist1 < dist2 { first } else { second }/if dist1 <= dist2 { first } else { second }/
tri_collider.rs|cylinder: line that misses the sphere|s/p.sub(dir.mul(b)))/p.sub(dir.mul(b_a)))/
tri_collider.rs|cylinder: rim measured from the edge's own corner|s/p.sub(v\[0\]).sub(side.mul(along))/p.sub(v[e]).sub(side.mul(along))/
tri_collider.rs|cylinder: found edge tried again with the rim|s/if crossed == e {/if false {/
tri_collider.rs|cylinder: edge as deep as the best so far|s/depth_e <= best \&\& depth_e >= depth_o/depth_e < best \&\& depth_e >= depth_o/
tri_collider.rs|cylinder: edge past the ends of the side|s/if t \* t > edge.dot(edge) {/if t > 0.0 \&\& t * t > edge.dot(edge) {/
tri_collider.rs|cylinder: edge outside the flat ends|s/if q.abs() > half {/if q > half {/
tri_collider.rs|cylinder: depth of a corner replaces only a smaller one|s/^            best = corner_depth;$/            best = best.min(corner_depth * 0.999);/
tri_collider.rs|cylinder: edge normalized in the plane contacts too|s/let cross = t.norm.cross(sides\[e\]);/let cross = t.norm.cross([t.side0, t.side1, v[0].sub(v[2])][e]);/
tri_collider.rs|cylinder: flat or on the side|s/if q2.abs() > SQRT1_2 {/if q2.abs() > 0.7 {/
tri_collider.rs|cylinder: order of the two rim points|s/for s in \[1.0, -1.0\]/for s in [-1.0, 1.0]/
tri_collider.rs|cylinder: depth at the center|s/if factor > 0.0 { depth - a1 \* q1 - a3 \* q3 }/if factor > 0.0 { depth - (a1 * q1 + a3 * q3) }/
tri_collider.rs|cylinder: mark of an edge not looked at|s/if near.marked(EDGE << e) {/if false {/
tri_collider.rs|cylinder: at most three contacts|s/self.cylinder(v, t, near, out, 3)/self.cylinder(v, t, near, out, 2)/
tri_collider.rs|cylinder: half box|s/0.5 \* (r\[i + 1\] \* size\[1\]).abs()/(0.5 * r[i + 1]).abs() * size[1] * 1.0000001/
tri_collider.rs|hidden: shared corners|s/!common\[i\] \&\& !(neg/!(neg/
tri_collider.rs|push back: too short|s/if sqr < EPS_S {$/if sqr < 0.01 {/
tri_collider.rs|push back: normal by division|s/back.mul(1.0 \/ depth)/back.div(depth)/
tri_collider.rs|look-up: always|s/let look_up = no_last_pos || .*;/let look_up = true;/
tri_collider.rs|look-up: not when the last position is forgotten|s/let look_up = no_last_pos || /let look_up = /
tri_collider.rs|look-up: size kept without the scale|s/last_aabb_size = wide/last_aabb_size = half/
tri_collider.rs|main: pushing goes on only behind the triangle|s/if neg.dist < 0.0 || (!neg_contains_center \&\& !no_last_pos) {/if neg.dist < 0.0 {/
tri_collider.rs|main: center in the plane|s/if !(t.dist < 0.0) {/if t.dist > 0.0 {/
tri_collider.rs|main: contacts left over|s/if ret > flags.wrapping_sub(10) {/if ret >= flags.wrapping_sub(10) {/
tri_collider.rs|main: front triangles count while it passes one|s/if !pushing \&\& (!intersect || no_last_pos) {/if !pushing {/
tri_collider.rs|main: was in front before|s/if (last_dist < 0.0 \&\& !pushing)/if (last_dist <= 0.0 \&\& !pushing)/
tri_collider.rs|main: passable triangles stop it too|s/if !no_last_pos \&\& !passable {/if !no_last_pos {/
tri_collider.rs|main: passes every triangle|s/passed = intersect \&\& !was;/passed = intersect;/
tri_collider.rs|main: may turn to the other side|s/let faces = .*;/let faces = |_other: \&Triangle| true;/
tri_collider.rs|main: ties for the least deep|s/if neg_depth > t.depth/if neg_depth >= t.depth/
tri_collider.rs|main: passable one, ties|s/if b_neg_depth > t.depth/if b_neg_depth >= t.depth/
tri_collider.rs|main: passable one, still pushing|s/(!pushing || !was_pushing || faces(&neg))/(!was_pushing || faces(\&neg))/
tri_collider.rs|main: hidden by any triangle in front|s/t.contains(&corners(t.tri), p) \&\& ignored(&neg/ignored(\&neg/
tri_collider.rs|main: passable contacts go first|s/if pushing { out.from(ret) } else { out }/out/
tri_collider.rs|main: last position kept while pushing|s/if !\*memory.pushing_neg {/if true {/
tri_collider.rs|main: position forgotten in triangles in front|s/^            if no_last_pos {$/            if false {/
LIST
grep -F -- "${1:-|}" "$WORK/list" > "$WORK/some" && mv "$WORK/some" "$WORK/list"
total=$(wc -l < "$WORK/list")
seq "$total" | xargs -P "$(nproc)" --process-slot-var=SLOT -n 1 sh "$WORK/one.sh" | tee "$WORK/result"
caught=$(grep -c '^caught' "$WORK/result" || true)
echo "$caught of $total mistakes caught"
[ "$caught" -eq "$total" ]

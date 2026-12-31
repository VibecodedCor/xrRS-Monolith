#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code
# and expects the comparison to fail. Fails if any mistake gets through.
#
#     ./mistakes.sh [only the mistakes whose line has this text, such as matrix.rs]
set -e
cd "$(dirname "$0")"
export WORK=${WORK:-/tmp/math-mistakes}
rm -rf "$WORK"
mkdir -p "$WORK"
./build.sh

# One mistake: number | file | what is changed | sed expression
cat > "$WORK/one.sh" <<'ONE'
line=$(sed -n "$1p" "$WORK/list")
file=${line%%|*}; line=${line#*|}; what=${line%%|*}; expr=${line#*|}
crate=$WORK/$1
mkdir -p "$crate/oracle/math/leaves"
cp -r ../../Cargo.toml ../../Cargo.lock ../../src "$crate/"
echo "pub mod math;" > "$crate/src/lib.rs" # the rest takes long to build
cp -r leaves/Cargo.toml leaves/src "$crate/oracle/math/leaves/"
sed -i "$expr" "$crate/src/math/$file"
if cmp -s "../../src/math/$file" "$crate/src/math/$file"; then echo "NOT APPLIED  $file: $what"; exit; fi
if ! CRATE=$crate OUT=$crate/rig ./link.sh 2> "$crate/log"; then echo "NOT BUILT    $file: $what"; exit; fi
if "$crate/rig" 100000 1 first > "$crate/out"; then echo "MISSED       $file: $what"
else echo "caught       $file: $what (first by: $(sed -n 's/^  DIFFERS: //p' "$crate/out" | head -1))"; fi
ONE
cat > "$WORK/list" <<'LIST'
scalar.rs|min: operands swapped (only NaN and zeros show it)|s/^    if b < a {/    if !(a < b) {/
scalar.rs|clamp: high tried first|s/^    if val < low {/    if val > high { high } else if val < low {/
scalar.rs|lerp: all in single precision|s/((a as f64 \* (1.0 - factor as f64)) + (b \* factor) as f64) as f32/a * (1.0 - factor) + b * factor/
scalar.rs|lerp: all in double precision|s/(b \* factor) as f64/b as f64 * factor as f64/
scalar.rs|degrees: one factor|s/val \* PI \/ 180.0/val * (PI \/ 180.0)/
scalar.rs|pow: exact powers only|s/similar(y, 2.0, EPS)/y == 2.0/
scalar.rs|pow: the power 0.5 without a square root|s/similar(y, 0.5, EPS)/false/
scalar.rs|trunc: Rust's rounding for numbers that do not fit|s/^        i32::MIN$/        x as i32/
scalar.rs|floor: true floor|s/(r.wrapping_sub(exact \& sign)) \& exponent_mask(a) ^ sign/x.floor() as i32/
scalar.rs|ceil: whole numbers|s/let sign = !(a.wrapping_sub(1) >> 31);/let sign = !(a >> 31);/
scalar.rs|gremlin: edge of the range|s/as u8) > 0xc0/as u8) >= 0xc0/
scalar.rs|inverse root: true one|s/y \* (1.47 - 0.47 \* n \* y \* y)/{ let _ = y; 1.0 \/ n.sqrt() }/
angle.rs|normalize: 2 PI becomes 0|s/a <= PI_MUL_2 {/a < PI_MUL_2 {/
angle.rs|normalize: always floor|s/if div > 0.0 { i_floor(div) } else { i_ceil(div) }/i_floor(div)/
angle.rs|turn: no way round through zero|s/let diff = short_way(target - before);/let diff = target - before;/
angle.rs|turn: result not brought back|s/if !is_between(c, before, target)/if false/
angle.rs|turn: past the target|s/if step > diff_a {/if false {/
angle.rs|inertion: limit in one direction|s/clamp(away, -limit, limit)/clamp(away, 0.0, limit)/
angle.rs|euler inertion: each angle on its own|s/if length > max_move/if diff.x.abs() > max_move/
random.rs|maximum included|s/self.rand_i() % max/self.rand_i() % max.wrapping_add(1).max(1)/
random.rs|a number drawn for nothing|s/^            return 0;/            self.rand_i(); return 0;/
random.rs|divided by 32768|s/const MAX_F: f32 = 32767.0/const MAX_F: f32 = 32768.0/
vec3.rs|operator \/ divides|s/Vec3::mul(self, 1.0 \/ s)/Vec3::div(self, s)/
vec3.rs|dot: other order of the sum|s/self.x \* v.x + self.y \* v.y + self.z \* v.z/self.x * v.x + (self.y * v.y + self.z * v.z)/
vec3.rs|cross: sign of one component|s/self.z \* v.x - self.x \* v.z,/self.x * v.z - self.z * v.x,/
vec3.rs|normalize: length first|s/self.mul((1.0 \/ self.square_magnitude()).sqrt())/self.mul(1.0 \/ self.magnitude())/
vec3.rs|normalize_magn: like normalize|s/(self.mul(1.0 \/ len), len)/(self.normalize(), len)/
vec3.rs|normalize_safe: zero only|s/self.square_magnitude() > f32::MIN_POSITIVE/self.square_magnitude() > 0.0/
vec3.rs|exact_normalize: in single precision|s/1.0 \/ v.sqrt()/(1.0 \/ (v as f32).sqrt()) as f64/
vec3.rs|exact_normalize: vector along z counts as zero|s/aa1 > aa0 || aa2 > aa0/aa1 > aa0/
vec3.rs|fused multiply-add|s/a + b \* m)/b.mul_add(m, a))/
vec3.rs|heading: other half|s/} else if self.z < 0.0 {/} else if self.z > 0.0 {/
vec3.rs|pitch: straight up|s/let straight = if self.y > 0.0/let straight = if self.y < 0.0/
vec3.rs|align: tie between x and z|s/self.z.abs() >= self.x.abs()/self.z.abs() > self.x.abs()/
vec3.rs|random direction: numbers in the other order|s/let z = crt::cosf(r.rand_f_max(PI));/let early = r.rand_f_max(PI_MUL_2); let z = crt::cosf(r.rand_f_max(PI));/;s/let a = r.rand_f_max(PI_MUL_2);/let a = early;/
vec3.rs|orthonormal: other branch on a tie|s/dir.x.abs() >= dir.y.abs()/dir.x.abs() > dir.y.abs()/
vec3.rs|orthonormal near y: coarser|s/(dir.y - 1.0).abs() < EPS/(dir.y - 1.0).abs() < EPS * 100.0/
vec3.rs|ema: number of steps|s/steps.wrapping_add(1) as f32/steps as f32/
vec3.rs|angle between: shorter vectors count|s/mag1 < 1e-6/mag1 < 1e-7/
vec2.rs|normalize: multiplied by the inverse|s/self.div(self.magnitude())/self.mul(1.0 \/ self.magnitude())/
vec2.rs|cross product: usual sign|s/self.y \* v.x - self.x \* v.y/self.x * v.y - self.y * v.x/
vec2.rs|heading from the X axis: sign|s/atan2f(-self.y, self.x)/atan2f(self.y, self.x)/
vec4.rs|plane: w in the length|s/self.mul(1.0 \/ (self.x \* self.x + self.y \* self.y + self.z \* self.z).sqrt())/self.normalize()/
matrix.rs|product the other way round|s/let (a, b) = (self.rows(), b.rows());$/let (b, a) = (self.rows(), b.rows());/
matrix.rs|product: other order of the sum|s/a\[0\]\[c\] \* b\[0\] + a\[1\]\[c\] \* b\[1\] + a\[2\]\[c\] \* b\[2\]/a[0][c] * b[0] + (a[1][c] * b[1] + a[2][c] * b[2])/
matrix.rs|transform: divided by w|s/self.transform_tiny(v).mul(1.0 \/ self.w_of(v))/self.transform_tiny(v).div(self.w_of(v))/
matrix.rs|transform to four: multiplied by 1 \/ w|s/self.transform_tiny(v).div(w)/self.transform_tiny(v).mul(1.0 \/ w)/
matrix.rs|invert: limit|s/det.abs() <= f32::MIN_POSITIVE/det == 0.0/
matrix.rs|invert: where the sign is taken|s/^            -f \* (a.y \* c.z - a.z \* c.y),/            f * (a.z * c.y - a.y * c.z) + 0.0,/
matrix.rs|turn about an axis: sign|s/x \* y \* (1.0 - cos) + z \* sin/x * y * (1.0 - cos) - z * sin/
matrix.rs|projection: q|s/let q = far \/ (far - near);/let q = 1.0 \/ (1.0 - near \/ far);/
matrix.rs|camera: up not normalized|s/.add(world_up).normalize()/.add(world_up)/
matrix.rs|angles of a matrix: straight up|s/if cy > 16.0 \* f32::EPSILON/if cy > 0.0/
matrix.rs|angles of a matrix: sine with other rounding|s/let p = -crt::atan2f(-k.y, cy);/let p = (k.y as f64).atan2(cy as f64) as f32;/
matrix33.rs|quasi inverse: transposed|s/m\[j1\]\[i1\] \* m\[j2\]\[i2\] - m\[j1\]\[i2\] \* m\[j2\]\[i1\]/m[i1][j1] * m[i2][j2] - m[i2][j1] * m[i1][j2]/
matrix33.rs|eigen: rounds with a threshold|s/if round < 3 {/if round < 4 {/
matrix33.rs|eigen: small numbers thrown away earlier|s/if round > 3 \&\& /if round > 2 \&\& /
matrix33.rs|eigen: values not summed apart|s/^            d = b;/            b = d;/
matrix33.rs|rapid: sign of the last number|s/Vec3::new(-a.k.x, -a.k.y, a.k.z)/Vec3::new(-a.k.x, -a.k.y, -a.k.z)/
quat.rs|from matrix: trace of zero|s/if trace > 0.0 {/if trace >= 0.0 {/
quat.rs|from matrix: last resort left out|s/about_z().or_else(about_x).or_else(about_y)/about_z().or_else(about_x)/
quat.rs|from matrix: equal numbers on the diagonal|s/} else if i.x > j.y {/} else if i.x >= j.y {/
quat.rs|slerp: true arc cosine|s/let omega = apx_acos(cosom);/let omega = crt::acosf(cosom);/
quat.rs|slerp: long way|s/if cosom < 0.0 {/if false {/
quat.rs|slerp: straight on later|s/(1.0 - cosom) > EPS/(1.0 - cosom) > EPS_S/
quat.rs|normalize: limit|s/^        if m < QZERO_TOLERANCE/        if m <= 0.0/
quat.rs|unit: in single precision|s/m < 1.0 + UNIT_TOLERANCE as f64/m < (1.0 + UNIT_TOLERANCE * 0.9) as f64/
quat.rs|similar: opposite signs differ|s/small(self.add(q)) || //
quat.rs|exp: limit|s/if r >= EPS_S {/if r >= EPS {/
boxes.rs|transform: negative zero|s/if by < 0.0 {/if by.is_sign_negative() {/
boxes.rs|centre with half the size|0,/let c = self.center();/s//let c = self.center_half_size().0;/
boxes.rs|merge of two: starts with the first|s/Box3::EMPTY.merge(b1).merge(b2)/b1.merge(b2)/
boxes.rs|touching boxes|s/|| self.min.z > b.max.z/|| self.min.z >= b.max.z/
boxes.rs|pick: only the near side|s/\[lo, hi\].into_iter().any(|side| {/[lo].into_iter().any(|side| {/
boxes.rs|pick2: negative zero is no direction|s/if dir\[i\].to_bits() != 0 {/if dir[i] != 0.0 {/
boxes.rs|pick2: ties go to the later side|s/if t\[i\] > t\[plane\] {/if t[i] >= t[plane] {/
boxes.rs|pick2: distance of zero|s/if t\[plane\].is_sign_negative()/if t[plane] <= 0.0/
boxes.rs|corners: two swapped|s/Vec3::new(a.x, a.y, b.z),/Vec3::new(b.x, a.y, a.z),/
boxes.rs|exact pick: no tolerance|s/self.crossed(start, dir, EPS,/self.crossed(start, dir, 0.0,/
plane.rs|normal the other way|s/v1.sub(v2).cross(v1.sub(v3)).normalize()/v1.sub(v3).cross(v1.sub(v2)).normalize()/
plane.rs|precise is not precise|s/.exact_normalize().0/.normalize()/
plane.rs|ray: zero counts as behind|s/(dist > 0.0 || is_zero(dist, EPS_S))/(dist > 0.0)/
plane.rs|segment: no tolerance at its end|s/dist > 1.0 + EPS/dist > 1.0/
plane.rs|segment 2: the way its name says|s/dist1 \* dist2 < 0.0/dist1 * dist2 >= 0.0/
plane.rs|transform: old normal|s/self.d - m.c.dot(n)/self.d - m.c.dot(self.n)/
sphere.rs|ray: starts on the surface|s/if at\[0\] >= 0.0 {/if at[0] > 0.0 {/
sphere.rs|ray: only touching counts as a miss|s/let at = range \* (-b \/ a);/let at = -1.0;/
sphere.rs|ray full: says nothing if the hit is too far|s/^        hits.result$/        if hits.at[0] <= *dist { hits.result } else { Pick::None }/
sphere.rs|line: square of the root left out|s/let c = q.magnitude();/let c = q.square_magnitude();/;s/(c \* c - v \* v)/(c - v * v)/
sphere.rs|point: no tolerance|s/self.r \* self.r + EPS_S/self.r * self.r/
sphere.rs|touching spheres|s/self.p.distance_to_sqr(s.p) < sum \* sum/self.p.distance_to_sqr(s.p) <= sum * sum/
sphere.rs|volume: other order|s/(PI_MUL_4 \/ 3.0) \* (self.r \* self.r \* self.r)/PI_MUL_4 * self.r * self.r * self.r \/ 3.0/
sphere.rs|around: points not moved to the front|s/^                self.to_front(j);//
sphere.rs|around: first point left out|s/let mut t = self.next\[self.begin()\];/let mut t = self.begin();/
sphere.rs|around: points too close to the others|s/if z < 1e-16 \* self.sqr_r/if z < 1e-3 * self.sqr_r/
sphere.rs|around: support ends elsewhere|s/if self.support_end == j {/if false {/
obb.rs|ray: starts on the surface|s/numer <= 0.0/numer < 0.0/
obb.rs|ray: only where it leaves|s/let enters = t\[0\] > 0.0/let enters = false \&\& t[0] > 0.0/
obb.rs|box: absolute values left out|s/let abs = r.map(Vec3::abs);/let abs = r;/
obb.rs|triangle: a forgotten tolerance|s/max_tri < proj - half - TINY/max_tri < proj - half/
obb.rs|clamp: corner for zero|s/if p\[i\] > 0.0 { h\[i\] }/if p[i] >= 0.0 { h[i] }/
obb.rs|clamp: tie between sides|s/if dist < closest {/if dist <= closest {/
obb.rs|contacts: tolerance|s/if da >= -EPS \&\& n < MAX/if da >= 0.0 \&\& n < MAX/
obb.rs|contacts: sides in another order|s/Plane::new(Vec3::new(-1.0, 0.0, 0.0), h.x)/Plane::new(Vec3::new(1.0, 0.0, 0.0), h.x)/;s/^            Plane::new(Vec3::new(1.0, 0.0, 0.0), h.x),$/            Plane::new(Vec3::new(-1.0, 0.0, 0.0), h.x),/
obb.rs|two boxes: no early way out|s/if between.square_magnitude() > reach \* reach/if false/
obb.rs|two boxes: no margin|s/x.abs() + EPS_S/x.abs()/
obb.rs|two boxes: axes across edges left out|s/for (i, i0, i1) in \[(0, 1, 2), (1, 0, 2), (2, 0, 1)\]/for (i, i0, i1) in [(0, 1, 2), (1, 0, 2)]/
cylinder.rs|along the axis: tolerance|s/d.z.abs() >= 1.0 - EPSILON/d.z.abs() > 1.0 - EPSILON/
cylinder.rs|found cap kept|s/^            return CylinderHits::NONE;/            return hits;/
cylinder.rs|across the axis: root divided|s/-b \* inv_length \/ a/-b \/ a * inv_length/
cylinder.rs|on the rim|s/if x \* x + y \* y <= radius_sqr/if x * x + y * y < radius_sqr/
cylinder.rs|caps the other way round|s/if t0 <= t1 { t0 <= t \&\& t <= t1 } else { t1 <= t \&\& t <= t0 }/t1 <= t \&\& t <= t0/
cylinder.rs|hit at distance 0|s/if at < 0.0 {/if at <= 0.0 {/
rect.rs|touching rectangles|s/!(self.x1 > b.x2/!(self.x1 >= b.x2/
rect.rs|size taken from the centre|s/self.rb().add(self.lt()).div(2)$/self.lt().add(self.size().div(2))/
color.rs|not clamped|s/clamp_i(i_floor(x \* 255.0), 0, 255) as u32/i_floor(x * 255.0) as u32/
color.rs|rounded|s/clamp_i(i_floor(x \* 255.0), 0, 255)/clamp_i(i_floor(x * 255.0 + 0.5), 0, 255)/
color.rs|Windows order: red and blue|s/argb(byte(self.a), byte(self.b), byte(self.g), byte(self.r))/argb(byte(self.a), byte(self.r), byte(self.g), byte(self.b))/
color.rs|parts divided by 255|s/let f = |x: u32| F \* x as f32;/let f = |x: u32| x as f32 \/ 255.0; let _ = F;/
color.rs|alpha changed too|s/Color::new(f(self.r), f(self.g), f(self.b), self.a)/Color::new(f(self.r), f(self.g), f(self.b), f(self.a))/
color.rs|middle of three|s/if t > 0.5 {/if t >= 0.5 {/
pack.rs|16 bits: cut off|s/65535.0 + 0.5/65535.0/
pack.rs|8 bits: 255 gives the maximum|s/255.0001/255.0/
pack.rs|direction: edge of the fold|s/if xbits >= 64 {/if xbits > 64 {/
pack.rs|direction: sign of zero|s/if bits \& bit != 0 { -(scale \* a).abs() }/if bits \& bit != 0 \&\& a != 0.0 { -(scale * a).abs() }/
pack.rs|vector: short ones|s/if length > EPS_S {/if length > 0.0 {/
LIST
grep -F -- "${1:-|}" "$WORK/list" > "$WORK/some" && mv "$WORK/some" "$WORK/list"
total=$(wc -l < "$WORK/list")
seq "$total" | xargs -P "$(nproc)" -n 1 sh "$WORK/one.sh" | tee "$WORK/result"
caught=$(grep -c '^caught' "$WORK/result" || true)
echo "$caught of $total mistakes caught"
[ "$caught" -eq "$total" ]

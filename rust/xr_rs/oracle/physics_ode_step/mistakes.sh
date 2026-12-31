#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code
# and expects the comparison to fail (or the program to stop or hang). Fails if any mistake gets through.
#
#     ./mistakes.sh [only the mistakes whose line has this text, such as exact:]
set -e
cd "$(dirname "$0")"
export WORK=${WORK:-/tmp/ode-step-mistakes}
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
case $what in quick*) file=quickstep;; body*|prepare*|rows*|exact*) file=step;; *) file=joints;; esac
file=src/physics/ode/$file.rs
sed -i "$expr" "$crate/$file"
if cmp -s "../../$file" "$crate/$file"; then echo "NOT APPLIED  $what"; exit; fi
if ! CRATE=$crate OUT=$crate/rig ./link.sh 2> "$crate/log"; then echo "NOT BUILT    $what"; exit; fi
if timeout 60 "$crate/rig" 100 1 "" first > "$crate/out" 2>&1; then echo "MISSED       $what"
else echo "caught       $what ($(sed -n 's/^  DIFFERS: //p' "$crate/out" | head -1))"; fi
ONE
cat > "$WORK/list" <<'LIST'
body: sinc close to 0|s/if (x.abs() as f64) < 1.0e-4 { /if (x.abs() as f64) < 1.0e-2 { /
body: place|s/add_scaled(\&mut b.pos, \&speed, h);/add_scaled(\&mut b.pos, \&speed, h * 1.0000002);/
body: axis ignored|s/if b.flags \& FINITE_ROTATION_AXIS != 0 {/if false {/
body: rest around the axis|s/added = Some(turn.sub(around));/added = Some(turn);/
body: angle|s/(turn, turn.square_magnitude().sqrt())/(turn, turn.dot(turn).sqrt() * 1.0000002)/
body: whole time for the rest|s/b.q\[i\] += h \* dq\[i\];/b.q[i] += (if b.flags \& FINITE_ROTATION != 0 { 2.0 * h } else { h }) * dq[i];/
body: order of turning|s/b.q = multiply0(\&\[crt::cosf(theta), around.x \* s, around.y \* s, around.z \* s\], \&b.q);/b.q = multiply0(\&b.q.clone(), \&[crt::cosf(theta), around.x * s, around.y * s, around.z * s]);/
body: not normalised|s/b.q = normalize4(b.q);//
body: matrix|s/b.r\[i \* 4..i \* 4 + 3\].copy_from_slice(row);/if i < 2 { b.r[i * 4..i * 4 + 3].copy_from_slice(row); }/
prepare: number|s/b.object.tag = i as i32;/b.object.tag = i as i32; if i == 3 { b.object.tag = 0; }/
prepare: inverse inertia|s/inverse.push(to_world(\&b.inverse_inertia, \&b.r));/inverse.push(b.inverse_inertia);/
prepare: torque of turning|s/let torque = turn.cross(transform(\&own, turn));/let torque = transform(\&own, turn).cross(turn);/
prepare: weightless|s/if b.flags \& NO_GRAVITY == 0 {/if true {/
prepare: weight|s/add_scaled(\&mut b.force, \&world.gravity, mass);/add_scaled(\&mut b.force, \&world.gravity.map(|g| g * mass), 1.0 + 1e-7);/
rows: cfm|s/filled_with_spare(rows, SPARE_ROW, cfm)/filled_with_spare(rows, SPARE_ROW, 0.0)/
rows: erp|s/erp: world.erp,/erp: 0.2,/
rows: friction number|s/self.limited_by\[i\] += first as i32;//
rows: free speed|s/b.force\[i\] \* b.inverse_mass + b.speed\[i\] \* steps_per_second/b.speed[i] * steps_per_second + b.force[i] * (b.inverse_mass * 1.0000001)/
rows: free turning|s/torque\[i\] + b.turn\[i\] \* steps_per_second/torque[i] + b.turn[i]/
exact: tag of joints without rows|s/(\*joint).object.tag = -1;//
exact: order of the kinds|s/0 => a.free == a.rows,/0 => false,/
exact: row product order|s/^        sum$/        _mm_add_ps(product(0, 0), _mm_sub_ps(sum, product(0, 0)))/
exact: second body's rows|s/if second { self.rows } else { 0 }/0/
exact: inverse mass|s/_mm_set1_ps(inverse_mass)),/_mm_set1_ps(1.0)),/
exact: inverse transposed|s/let \[r0, r1, r2\] = \(.*\);$/let mut m = [\1[0], \1[1], \1[2], _mm_setzero_ps()]; let [a, b, c, d] = \&mut m; _MM_TRANSPOSE4_PS(a, b, c, d); let [r0, r1, r2, _] = m;/
exact: shared bodies|s/while !n2.is_null() {/while false {/
exact: lower half|s/if j1.first < j2.first { (j2, j1) }/if j1.first > j2.first { (j2, j1) }/
exact: which body is shared|s/add_block(j1, is_second(j1), j2, is_second(j2), false);/add_block(j1, is_second(j1), j2, is_second(j1), false);/
exact: diagonal, second body|s/add_block(j1, true, j1, true, false);//
exact: diagonal cfm|s/limits.cfm\[i\] \* steps_per_second;$/limits.cfm[i];/
exact: right side|s/\*b = c \* steps_per_second - \*b;/*b = c - *b;/
exact: right side, second body|s/put(to, four_dots(speed, rows), nth == 0);/put(to, four_dots(speed, rows), true);/
exact: gave up|s/say(Message::GaveUp, size);/let _ = size;/
exact: feedback, second body|s/(\&mut feedback.force2, \&mut feedback.torque2)/(\&mut feedback.force2, \&mut feedback.torque1)/
exact: feedback torque|s/torque\[..3\].copy_from_slice(\&one\[4..7\]);/torque[..3].copy_from_slice(\&one[3..6]);/
exact: forces of the caller|s/^            force\[4 + i\] += b.torque\[i\];//
exact: invalid forces|s/if !f.is_finite() {/if f.is_nan() {/
exact: speed|s/^        add_scaled(\&mut b.speed, force, inverse_mass);/        add_scaled(\&mut b.speed, force, inverse_mass * 1.0000001);/
exact: shapes not told|s/^        body_moved(b);//
exact: force stays|s/(\*b).force = \[0.0; 4\];//
exact: fourth of the torque|s/(\*b).torque = \[0.0; 4\];/(\&mut (*b).torque)[..3].fill(0.0);/
quick: sum begins with 0|s/half_dot(0.0, \&j\[i\]\[..6\], \&speeds\[body1\])/half_dot_0(\&j[i][..6], \&speeds[body1]) + 1e-9/
quick: one after the other|s/sum = half_dot(sum, \&j\[i\]\[6..\], \&speeds\[body2\]);/sum += half_dot(0.0, \&j[i][6..], \&speeds[body2]);/
quick: delta order|s/with\[0\] \* row\[0\] + with\[1\] \* row\[1\] + with\[2\] \* row\[2\] + with\[3\] \* row\[3\]/with[0] * row[0] + with[1] * row[1] + (with[2] * row[2] + with[3] * row[3])/
quick: inverse mass|s/to\[i\] = k \* from\[i\];/to[i] = from[i];/
quick: second body|s/half(\&mut to\[6..\], \&from\[6..\], body2);/half(\&mut to[6..], \&from[6..], body1);/
quick: warm start|s/\*l \*= 0.9;/*l *= 0.90001;/
quick: warm start, second body|s/half_add(\&mut acceleration\[body2\], \&row\[6..\], lambda);//
quick: columns|s/if pairs\[i\].1.is_some() { ROW } else { ROW \/ 2 }/ROW \/ 2/
quick: over-relaxation|s/world.over_relaxation \/ (sum + limits.cfm\[i\])/1.3 \/ (sum + limits.cfm[i])/
quick: b not scaled|s/^        b\[i\] \*= scale;//
quick: cfm|s/scaled_cfm\[i\] = scale \* limits.cfm\[i\];/scaled_cfm[i] = limits.cfm[i];/
quick: friction first|s/limits.limited_by\[i as usize\] < 0));/limits.limited_by[i as usize] >= 0));/;s/limits.limited_by\[i as usize\] >= 0));$/limits.limited_by[i as usize] < 0));/
quick: rounds|s/for round in 0..world.iterations {/for round in 0..world.iterations.min(19) {/
quick: new order|s/if round \& 3 == 0 {/if round \& 7 == 0 {/
quick: friction from the last limit|s/limits.high\[i\] = (high\[i\] \* lambda/limits.high[i] = (limits.high[i] * lambda/
quick: friction lower|s/limits.low\[i\] = -limits.high\[i\];//
quick: at the limit|s/if new < limits.low\[i\] {/if new <= limits.low[i] - 1e-6 {/
quick: delta at the limit|s/^                delta = limits.high\[i\] - lambda\[i\];//
quick: rows|s/if rows > 0 {/if rows > 1 {/
quick: cfm per step|s/limits.cfm\[i\] \*= steps_per_second;//
quick: forces of the last step|s/^            lambda\[first..first + rows\].copy_from_slice.*$//
quick: forces saved|s/^            (\&mut (\*joint).lambda)\[..rows\].copy_from_slice.*$//
quick: invalid|s/if !a.is_finite() {/if a.is_nan() {/
quick: invalid, forces forgotten|s/(\*joint).lambda = \[0.0; 6\];//
quick: feedback mass|s/\*a \*= (\*b).mass.mass;//
quick: feedback torque|s/a\[3..\].copy_from_slice(\&torque);//
quick: feedback, second body|s/feedback.force2\[..3\].copy_from_slice(\&acceleration\[body2\]\[..3\]);//
quick: speed order|s/h \* b.inverse_mass \* b.force\[i\]/h * (b.inverse_mass * b.force[i])/
quick: torque|s/b.torque\[i\] \*= h;//
quick: shapes not told|s/^        body_moved(b);//
body: shapes not told|s/^    body_moved(b);//
quick: torque stays|s/(\&mut (\*b).torque)\[..3\].fill(0.0);//
quick: fourth of the force|s/(\&mut (\*b).force)\[..3\].fill(0.0);/(*b).force = [0.0; 4];/
joint: rows of a cross product|s/to.cross(to.angular1, -a1);/to.cross(to.angular1, a1);/
joint: rows of a cross product, one number|s/self.write_one(to, 1, 2, -a.x);/self.write_one(to, 1, 2, a.x);/
joint: zeros written over a row too many|s/^        self.write_one(to, 0, 1, -a.z);/        self.write_one(to, 0, 0, 0.0);\n&/
joint: ball, order of the error|s/let error = error - a1 - place(e.one);/let error = error - (a1 + place(e.one));/
joint: ball, second body's place|s/error = a2 + place(two);/error = a2;/
joint: wheel, spring erp for one row|s/zip(\[along, k, k\])/zip([along, along, k])/
joint: wheel, spring erp|s/let along = to.steps_per_second \* erp;/let along = k_of(to);/;s/^const REVERSE: i32 = 2;/const REVERSE: i32 = 2;\nfn k_of(to: \&Rows) -> f32 { to.correction() }/
joint: wheel, error in one product|s/k \* (axis.dot(a2) - axis.dot(a1))/k * axis.dot(a2 - a1)/
joint: wheel, second lever|s/to.angular2(row, -a2.cross(axis));$/to.angular2(row, a2.cross(axis));/
joint: turn the long way|s/if w < 0.0 { \[-x, -y, -z, 0.0\] }/if w < -2.0 { [-x, -y, -z, 0.0] }/
joint: turn, order of the products|s/2.0 \* k \* error/2.0 * (k * error) * 1.0000001/
joint: turn, second body|s/to.axes(to.angular2, first, -1.0);/to.axes(to.angular2, 0, -1.0);/
joint: turn since the start|s/None => multiply3(\&q1, at_start),/None => multiply2(\&q1, at_start),/
joint: turn between|s/None => \[q1\[0\], -q1\[1\], -q1\[2\], -q1\[3\]\],/None => q1,/
joint: reversed bodies|s/if j.joint.flags \& REVERSE != 0 { -angle }/if false { -angle }/
motor: lower limit above the upper one|s/0 if value <= self.high =>/0 =>/
motor: upper limit below the lower one|s/1 if value >= self.low =>/1 =>/
motor: fudge factor above 1|s/4 if (0.0..=1.0).contains(\&value) =>/4 =>/
motor: bounce and cfm|s/5 => self.bounce = value,/5 => self.cfm = value,/
motor: exactly at a limit|s/if at <= self.low {/if at < self.low {/
motor: past the upper limit|s/self.beyond = at - self.high;/self.beyond = at - self.low;/
motor: beyond kept|s/            self.at = 0;$/            self.at = 0;\n            self.beyond = 0.0;/
motor: limits of an angle|s/(self.low >= -PI || self.high <= PI) \&\&/self.low >= -PI \&\&/
motor: no row at a limit|s/if !powered \&\& self.at == 0 {/if !powered {/
motor: second body|s/^                to.angular2(row, -axis);//
motor: lever|s/((place(two) - place(e.one)) \* 0.5).cross(axis)/((place(two) - place(e.one)) * 0.4999999).cross(axis)/
motor: lever for the second body|s/to.angular2(row, lever);/to.angular2(row, -lever);/
motor: locked but powered|s/if self.at != 0 \&\& locked {/if false {/
motor: softness|s/^            to.soften(row, self.cfm);//
motor: speed|s/to.aim(row, self.speed);/to.aim(row, -self.speed);/
motor: against the speed|s/if self.speed > 0.0 {$/if self.speed >= 0.0 {/
motor: leaving the lower limit|s/(self.at == AT_LOW \&\& self.speed > 0.0) ||/(self.at == AT_LOW \&\& self.speed < 0.0) ||/
motor: leaving the upper limit|s/|| (self.at == AT_HIGH \&\& self.speed < 0.0)//
motor: push or twist|s/if rotational { twist } else { push }/twist/
motor: second body pushed|s/^                    act(two, axis \* force);//
motor: lever of the force|s/twist(two, lever \* -force);/twist(two, lever * force);/
motor: stop erp|s/to.steps_per_second \* self.stop_erp/to.correction()/
motor: stop cfm|s/^            to.soften(row, self.stop_cfm);//
motor: locked limits|s/if locked {$/if false {/
motor: limit forces|s/to.limits(row, 0.0, INFINITY);$/to.limits(row, -INFINITY, INFINITY);/
motor: bounce speed of the second body|s/speed -= speed_of(two);/speed += speed_of(two);/
motor: bounce, linear or angular|s/if rotational { vector(\&(\*b).turn) } else { vector(\&(\*b).speed) }/vector(\&(*b).turn)/
motor: bounce smaller than the limit's aim|s/(low \&\& speed < 0.0 \&\& back > aim)/(low \&\& speed < 0.0)/
motor: bounce at the upper limit|s/ || (!low \&\& speed > 0.0 \&\& back < aim)//
contact: negative friction|s/if s.friction2 < 0.0 {/if s.friction2 < -2.0 {/
contact: two frictions|s/for friction in \[s.friction, s.friction2\]/for friction in [s.friction, s.friction]/
contact: reversed normal|s/normal = -normal;//
contact: second lever|s/to.angular2(row, -c2.cross(axis));$/to.angular2(row, -c1.cross(axis));/
contact: soft erp|s/if s.mode \& SOFT_ERP != 0 { s.soft_erp } else { to.erp }/to.erp/
contact: surface layer|s/self.depth - world.contact_depth/self.depth/
contact: no negative depth|s/if depth < 0.0 {/if depth < -1.0 {/
contact: greatest speed|s/if k \* depth > world.contact_speed { world.contact_speed } else { k \* depth }/k * depth/
contact: soft cfm|s/^            to.soften(0, s.soft_cfm);//
contact: bounce, second body|s/^                outgoing += leaving.*$//
contact: bounce, sum order|s/outgoing += leaving(two, -normal, -c2.cross(normal));/outgoing = outgoing + (-normal).dot(vector(\&(*two).speed)) + (-c2.cross(normal)).dot(vector(\&(*two).turn));/
contact: slow bounce|s/-outgoing > s.bounce_speed/-outgoing > 0.0/
contact: weak bounce|s/if back > aim {/if true {/
contact: normal force|s/to.limits(0, 0.0, INFINITY);/to.limits(0, -1.0, INFINITY);/
contact: own direction|s/if s.mode \& DIRECTION != 0 {/if false {/
contact: second direction|s/\[first, normal.cross(first)\]/[first, first.cross(normal)]/
contact: second friction|s/if s.mode \& FRICTION2 != 0 { s.friction2 } else { s.friction }\]/s.friction]/
contact: motion|s/if s.mode \& MOTION\[i\] != 0 {/if s.mode \& MOTION[0] != 0 {/
contact: one flag for motions|s/MOTION: \[i32; 2\] = \[0x20, 0x40\]/MOTION: [i32; 2] = [0x20, 0x80]/
contact: limited by force|s/\*to.limited_by.add(row) = 0;//
contact: slip|s/to.soften(row, s.slip\[i\]);/to.soften(row, s.slip[0]);/
contact: special force|s/SPECIAL_CONTACT_FORCE: f32 = 1.0e5/SPECIAL_CONTACT_FORCE: f32 = 1.0e1/
hinge: angle along the axis|s/if v.dot(vector(axis)) >= 0.0 {/if true {/
hinge: angle beyond half a turn|s/angle -= 2.0 \* PI;//
hinge: sign of the angle|s/^    -angle$/    angle/
hinge: rows with a motor|s/let mut rows = if self.motor.force > 0.0 { 6 } else { 5 };/let mut rows = 5;/
hinge: across|s/\[(3, p), (4, q)\]/[(3, q), (4, p)]/
hinge: error|s/axis.cross(e.outward_of_two(\&self.axis2))/e.outward_of_two(\&self.axis2).cross(axis)/
hinge: reversed angle|s/if j.joint.flags \& REVERSE != 0 { -angle } else { angle }/angle/
hinge: reversed speed|s/if j.joint.flags \& REVERSE != 0 { -rate } else { rate }/rate/
hinge: axis in the world|s/j.axis2 = with_zero(e.two.map_or(axis,/j.axis2 = with_zero(e.two.map_or(short,/
hinge: turn at the new axis|s/^    j.turn = e.turn_between();$//
slider: position|s/at - place(two)))$/at + place(two)))/
slider: old limit|s/self.motor.at = 0;$//
slider: lever|s/c.cross(across) \* 0.5/c.cross(across)/
slider: offset|s/|c| c + offset/|c| c - offset/
slider: error in the world|s/offset - place(e.one), |c|/offset, |c|/
slider: offset in the second body|s/inward(two, place(e.one) - place(two))));/inward(e.one, place(e.one) - place(two))));/
slider: speed of the second body|s/rate - axis.dot(vector(\&(\*two).speed))/rate/
wheel: steering angle|s/-crt::atan2f(y, x)$/-crt::atan2f(x, y)/
wheel: spring softness|s/^        to.soften(0, self.spring_cfm);//
wheel: angle between the axes|s/self.cos \* sin - self.sin \* cos/self.cos * cos - self.sin * sin/
wheel: rows of the motors|s/if added { 5 } else { 4 }/5/
wheel: second motor|s/rows += i32::from(self.motor2.force > 0.0);//
wheel: short axis|s/let across = ode_normalize(across);/let across = across * (1.0 \/ sin);/
wheel: same axes|s/ || axis1 == axis2 {/ || true {/
wheel: across the first axis|s/ode_normalize(axis2 - axis1 \* k)/ode_normalize(axis2)/
wheel: measured again|s/^        self.measure_from_here();$//
fixed: offset|s/place(two) - place(e.one) + offset/offset + (place(two) - place(e.one)) * 1.0000001/
fixed: offset of which body|s/put(\&mut j.offset, inward(e.one, place(e.one) - place(two))),/put(\&mut j.offset, inward(two, place(e.one) - place(two))),/
fixed: pose for two bodies|s/if let Some(Ends { two: None, .. }) = attached/if let Some(Ends { .. }) = attached/
fixed: given turn|s/j.turn = \[q\[0\], -q\[1\], -q\[2\], -q\[3\]\];/j.turn = q;/
amotor: axes of the first body|s/if let (2, Some(two)) = (self.relative\[i\], e.two) {/if self.relative[i] == 1 { axes[i] = outward(e.one, \&self.axis[i]); }\n            if let (2, Some(two)) = (self.relative[i], e.two) {/
amotor: middle axis|s/\[first, ode_normalize(last.cross(first)), last\]/[first, last.cross(first), last]/
amotor: first angle|s/c.dot(a.cross(reference1)), c.dot(reference1)/c.dot(reference1), c.dot(a.cross(reference1))/
amotor: second angle|s/-crt::atan2f(c.dot(a), c.dot(a.cross(b)))/-crt::atan2f(c.dot(a), c.dot(b.cross(a)))/
amotor: third angle|s/reference2.dot(b.cross(c))/reference2.dot(c.cross(b))/
amotor: what an angle holds|s/axes = \[b.cross(c), b, a.cross(b)\];//
amotor: references|s/put(\&mut self.reference2, inward(two, outward(one, \&self.axis\[0\])));/put(\&mut self.reference2, outward(one, \&self.axis[0]));/
amotor: references to the world|s/put(\&mut self.reference2, outward(one, \&self.axis\[0\]));/put(\&mut self.reference2, inward(one, vector(\&self.axis[0])));/
amotor: no second body|s/if two.is_none() \&\& relative == 2 {/if false {/
amotor: row after row|s/row += usize::from(self.motor\[i\].add(e, to, row, axes\[i\], true));/self.motor[i].add(e, to, row, axes[i], true); row += 1;/
amotor: Euler mode has three|s/^        j.count = 3;//
exact: four rows, order|s/for (i, k) in \[(1, 1), (2, 2), (4, 3), (5, 4), (6, 5)\]/for (i, k) in [(1, 1), (4, 3), (2, 2), (5, 4), (6, 5)]/
exact: four rows, fifth and sixth|s/if rows.len() > 4 \* ROW { quad(4) } else { first }/first/
exact: four rows, which body|s/as usize + second2 as usize\]/as usize]/
exact: one row, sum forgotten|s/1 => _mm_store_ss(at, with(_mm_load_ss(at))),/1 => _mm_store_ss(at, sum),/
exact: two rows, sum forgotten|s/2 => _mm_storel_epi64(at.cast(), .*$/2 => _mm_storel_epi64(at.cast(), _mm_castps_si128(sum)),/
exact: three rows, the third|s/_mm_store_ss(at.add(2), _mm_movehl_ps(new, new));/_mm_store_ss(at.add(2), new);/
exact: turned rows, order|s/_mm_add_ps(_mm_add_ps(turn(r0, 0), turn(r1, 1)), turn(r2, 2)),/_mm_add_ps(turn(r0, 0), _mm_add_ps(turn(r1, 1), turn(r2, 2))),/
measure: anchor in reverse|s/if (\*joint).flags \& REVERSE != 0 {/if false {/
measure: second axis of a wheel|s/array(outward(two, \&j.axis2))/array(outward(two, \&j.axis1))/
measure: motor against its second body|s/(_, Some(e)) => \*out = array(e.outward_of_two(axis)),/(_, Some(e)) => *out = array(outward(e.one, axis)),/
measure: angle of a motor|s/(\*joint).angle\[which.clamp(0, 2) as usize\]/(*joint).angle[which.clamp(0, 1) as usize]/
new: limits|s/^            high: INFINITY,/            high: 1e9,/
new: leaving a limit|s/^            leaving: 1.0,/            leaving: 0.9,/
new: softness at a limit|s/^            stop_cfm: cfm,/            stop_cfm: 0.0,/
new: strength at a limit|s/^            stop_erp: erp,/            stop_erp: 0.2,/
new: springs of a wheel|s/= (erp, cfm);/= (0.2, cfm);/
new: axis of a hinge|s/^    j.axis2 = X;/    j.axis2 = Y;/
new: kind of contact|s/create_contact(world, group, \&SPECIAL_CONTACT, touch)/create_contact(world, group, \&CONTACT, touch)/
LIST
grep -E -- "${1:-[|]}" "$WORK/list" > "$WORK/some" && mv "$WORK/some" "$WORK/list"
total=$(wc -l < "$WORK/list")
seq "$total" | xargs -P "$(nproc)" --process-slot-var=SLOT -n 1 sh "$WORK/one.sh" | tee "$WORK/result"
caught=$(grep -c '^caught' "$WORK/result" || true)
echo "$caught of $total mistakes caught"
[ "$caught" -eq "$total" ]

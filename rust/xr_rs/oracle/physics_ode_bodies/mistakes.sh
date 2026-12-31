#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code
# and expects the comparison to fail (or the program to stop or hang). Fails if any mistake gets through.
#
#     ./mistakes.sh [only the mistakes whose line has this text, such as lists:]
set -e
cd "$(dirname "$0")"
export WORK=${WORK:-/tmp/ode-bodies-mistakes}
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
case $what in making*) file=src/physics/ode/making.rs;; *) file=src/physics/ode/bodies.rs;; esac
sed -i "$expr" "$crate/$file"
if cmp -s "../../$file" "$crate/$file"; then echo "NOT APPLIED  $what"; exit; fi
if ! CRATE=$crate OUT=$crate/rig ./link.sh 2> "$crate/log"; then echo "NOT BUILT    $what"; exit; fi
if timeout 60 "$crate/rig" 10 1 "" first > "$crate/out" 2>&1; then echo "MISSED       $what"
else echo "caught       $what ($(sed -n 's/^  DIFFERS: //p' "$crate/out" | head -1))"; fi
ONE
cat > "$WORK/list" <<'LIST'
pose: quaternion not normalised|s/self.q = normalize4(q);/self.q = q;/
pose: matrix|s/enumerate() {$/enumerate().skip(1) {/
pose: shape order|s/quaternion_from_matrix(\&\*r)/normalize4(quaternion_from_matrix(\&*r))/
pose: finite rotation stays on|s/self.flags \&= !(FINITE_ROTATION | FINITE_ROTATION_AXIS);//
pose: finite rotation without its axis|s/if self.finite_rotation_axis\[..3\].iter().any(|\&v| v != 0.0) {/if false {/
pose: axis, one number|s/array(axis).iter().any/array(axis)[..2].iter().any/
pose: axis not normalised|s/if some { ode_normalize(axis) } else { axis }/axis/
pose: axis flag|s/self.flags \&= !FINITE_ROTATION_AXIS;//
mass: impossible inertia|s/if !ok {/if false {/
mass: center|s/self.mass = \*mass;/self.mass.mass = mass.mass; self.mass.inertia = mass.inertia;/
mass: inverse|s/1.0 \/ self.mass.mass;/(1.0f64 \/ self.mass.mass as f64) as f32 * 1.0000001;/
force: lever|s/lever.cross(force)/force.cross(lever)/
force: no lever|s/add(\&mut self.torque, torque);/add(\&mut self.force, torque);/
force: own direction|s/let force = if own { self.outward(force) } else { force };/let _ = own;/
force: own direction of a torque|s/let torque = if own { self.outward(torque) } else { torque };/let _ = own;/
force: point in the world|s/Some(point - vector(\&self.pos))/Some(point)/
force: point of the body|s/Some(self.outward(point))/Some(self.inward(point))/
point: speed|s/vector(\&self.speed) + vector(\&self.turn).cross(lever)/vector(\&self.speed) - lever.cross(vector(\&self.turn)) * 1.0000001/
point: place|s/array(b.outward(p) + vector(\&b.pos))/array(b.outward(p + vector(\&b.pos)))/
point: speed of its own point|s/array(b.speed_at(b.outward(p)))/array(b.speed_at(p))/
point: speed in the world|s/array(b.speed_at(p - vector(\&b.pos)))/array(b.speed_at(p))/
point: into the body|s/array(b.inward(p - vector(\&b.pos)))/array(b.outward(p - vector(\&b.pos)))/
point: direction outward|s/array(b.outward(p));/array(b.inward(p));/
point: direction inward|s/array(b.inward(p));/array(b.outward(p));/
lists: next of a new one|s/(\*object).next = \*first;/(*object).next = null_mut();/
lists: tome of a new one|s/(\*object).tome = first;//
lists: tome of the next|s/(\*\*first).tome = addr_of_mut!((\*object).next);//
lists: tome after taking out|s/(\*next).tome = tome;//
lists: taken out, next|s/^    (\*object).next = null_mut();//
lists: taken out, tome|s/^    (\*object).tome = null_mut();//
lists: count of joints|s/(\*world).joint_count -= 1;/(*world).joint_count += 1;/
lists: count of bodies|s/(\*world).body_count += 1;//
lists: world stays|s/(\*object).world = null_mut();//
lists: detach from the first only|s/for i in 0..2 {\(.*\)$/for i in 0..1 {\1/
lists: detach keeps bodies|s/(\*joint).node\[i\].body = null_mut();//
lists: detach keeps next|s/(\*joint).node\[i\].next = null_mut();//
lists: attach without detaching|s/^        detach(joint);$//
lists: attached the other way round|s/(\*joint).flags |= REVERSE;//
lists: flag stays|s/(\*joint).flags \&= !REVERSE;//
lists: node of which body|s/\[(body1, 0, 1), (body2, 1, 0)\]/[(body1, 0, 0), (body2, 1, 1)]/
lists: order of the bodies|s/(body1, body2) = (body2, null_mut());/(body1, body2) = (body2, body2);/
lists: at the end of the list|s/(\*node).next = (\*body).first_joint;/(*node).next = null_mut();/
destroying: which end|s/usize::from(node == addr_of_mut!((\*joint).node\[0\]))/usize::from(node != addr_of_mut!((*joint).node[0]))/
destroying: only one joint|s/^        node = next;/        node = null_mut(); let _ = next;/
step: disabled bodies|s/(\*body).flags \&= !DISABLED;//
step: order of the joints|s/let joints = list/let joints = backwards/;s/^\/\/\/ One of ODE's lists as/fn backwards<T>(first: *mut T, next: impl Fn(*mut T) -> *mut T) -> Scratch<*mut T> { let mut l = list(first, next); l.reverse(); l }\n&/
step: world without bodies|s/if (\*world).body_count <= 0 {/if (*world).body_count <= 1 {/
point: number of joints|s/nodes(b).count() as i32/nodes(b).count().min(1) as i32/
point: which joint|s/nodes(b).nth(index)/nodes(b).nth(index + 1)/
point: awake|s/i32::from((\*b).flags \& DISABLED == 0)/i32::from((*b).flags \& DISABLED != 0)/
pose: shapes not told|s/^    body_moved(b);//
pose: weight|s/^        (\*b).flags \&= !NO_GRAVITY;//
making: mass of a new body|s/Mass { mass: 1.0,/Mass { mass: 1.5,/
making: turn of a new body|s/body.q = \[1.0, 0.0, 0.0, 0.0\];/body.q = [0.0, 1.0, 0.0, 0.0];/
making: body not in its world|s/world_add(world, body.cast(), false);//
making: shapes keep the body|s/^    let_go(body);//
making: joints keep the body|s/^    detach_all(body);//
making: joint in no group|s/if group.is_null() { 0 } else { IN_GROUP }/0/
making: joint keeps its bodies|s/^    detach(joint);//
making: joint stays in the world|s/^        world_remove(world, joint.cast(), true);//
making: group keeps its bodies|s/if !(\*joint).object.world.is_null() {/if false {/
making: numbers of a new world|s/w.erp = 0.2;//
making: gravity of a new world|s/w.gravity = \[0.0; 3\];//
LIST
grep -E -- "${1:-[|]}" "$WORK/list" > "$WORK/some" && mv "$WORK/some" "$WORK/list"
total=$(wc -l < "$WORK/list")
seq "$total" | xargs -P "$(nproc)" --process-slot-var=SLOT -n 1 sh "$WORK/one.sh" | tee "$WORK/result"
caught=$(grep -c '^caught' "$WORK/result" || true)
echo "$caught of $total mistakes caught"
[ "$caught" -eq "$total" ]

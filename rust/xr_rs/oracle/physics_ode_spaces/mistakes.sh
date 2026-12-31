#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code
# and expects the comparison to fail (or the program to stop or hang). Fails if any mistake gets through.
#
#     ./mistakes.sh [only the mistakes whose line has this text, such as contacts:]
set -e
cd "$(dirname "$0")"
export WORK=${WORK:-/tmp/ode-spaces-mistakes}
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
case $what in shapes*) file=src/physics/ode/shapes.rs;; cylinder*) file=src/physics/shapes.rs;; *) file=src/physics/ode/spaces.rs;; esac
sed -i "$expr" "$crate/$file"
if cmp -s "../../$file" "$crate/$file"; then echo "NOT APPLIED  $what"; exit; fi
if ! CRATE=$crate OUT=$crate/rig ./link.sh 2> "$crate/log"; then echo "NOT BUILT    $what"; exit; fi
if timeout 60 "$crate/rig" 10 1 "" first > "$crate/out" 2>&1; then echo "MISSED       $what"
else echo "caught       $what ($(sed -n 's/^  DIFFERS: //p' "$crate/out" | head -1))"; fi
ONE
cat > "$WORK/list" <<'LIST'
places: list, tome of the next|s/(\*\*first).tome = addr_of_mut!((\*geom).next);//
places: list, tome after taking out|s/(\*next).tome = tome;//
places: moved, not to the front|s/^        link(geom, addr_of_mut!((\*space).first));$/        link(geom, tome_of(geom));/;s/^\/\/\/ `spaceRemove`/unsafe fn tome_of(g: *mut Geom) -> *mut *mut Geom { (*g).tome }\n&/
places: moved, spaces above|s/geom = (\*geom).space.cast();/geom = null_mut();/
places: moved, first loop marks|s/^        (\*geom).flags |= DIRTY | OLD_BOUNDS;$/        (*geom).flags |= DIRTY;/
places: moved, dirty ones too|s/ \&\& (\*geom).flags \& DIRTY == 0 {/ {/
lists: count of a space|s/(\*space).count += 1;//
lists: count after taking out|s/(\*space).count -= 1;//
lists: added is dirty|s/^    (\*geom).flags |= DIRTY | OLD_BOUNDS;$//
lists: space has moved|s/^    moved(space.cast());$//
lists: taken out, next|s/^    (\*geom).next = null_mut();//
lists: taken out, tome|s/^    (\*geom).tome = null_mut();//
lists: taken out, space|s/^    (\*geom).space = null_mut();//
body: leaving, list|s/^            \*at = (\*geom).body_next;//
body: leaving, body|s/^    (\*geom).body = null_mut();//
body: leaving, next|s/^    (\*geom).body_next = null_mut();//
body: same body again|s/if (\*geom).body != body {/if true {/
body: another body|s/^            leave_body(geom);//
body: moved|s/^        moved(geom);//
body: list|s/(\*geom).body_next = (\*body).geom.cast();//
body: own place|s/pos: (\*old).pos, r/pos: [0.0; 4], r/
body: own turn|s/r: (\*old).r }/r: [0.0; 12] }/
body: own place not used|s/^        ((\*geom).pos, (\*geom).r) = .*$//
shapes: place without moving|/fn dGeomSetPosition/,/^}/s/^    moved(geom);//
bounds: old ones|s/if (\*geom).flags \& OLD_BOUNDS != 0 {$/if true {/
bounds: flag stays|s/(\*geom).flags \&= !OLD_BOUNDS;//
bounds: empty space|s/(\*space).geom.bounds = \[0.0; 6\];//
bounds: low and high|s/if i % 2 == 0 { one < \*all }/if i % 2 == 1 { one < *all }/
bounds: nothing in the transform|s/(\*owner).geom.bounds = \[0.0; 6\];//
bounds: of the shape in it|s/(\*owner).geom.bounds = (\*object).bounds;//
bounds: place put back|s/^    (\*object).pos = pos;//
bounds: turn put back|s/^    (\*object).r = r;//
bounds: final place|s/transform(r, vector(own_pos)) + vector(pos)/transform(own_r, vector(own_pos)) + vector(pos)/
bounds: final turn|s/_mm_add_ps(_mm_add_ps(part(0), part(1)), part(2))/_mm_add_ps(_mm_add_ps(part(0), part(1)), part(1))/
bounds: final turn, order|s/_mm_add_ps(_mm_add_ps(part(0), part(1)), part(2))/_mm_add_ps(part(0), _mm_add_ps(part(1), part(2)))/
bounds: cleaning, only the dirty|s/while !geom.is_null() \&\& (\*geom).flags \& DIRTY != 0 {/while !geom.is_null() \&\& (*geom).flags \& OLD_BOUNDS != 0 {/
bounds: cleaning, spaces in it|s/^            clean(geom.cast());//
bounds: cleaning, flags|s/(\*geom).flags \&= !(DIRTY | OLD_BOUNDS);/(*geom).flags \&= !OLD_BOUNDS;/
bounds: cleaning, locks|s/(\*space).locks -= 1;//
contacts: same body|s/if o1 == o2 || ((\*o1).body == (\*o2).body \&\& !(\*o1).body.is_null()) {/if o1 == o2 {/
contacts: no body|s/ || ((\*o1).body == (\*o2).body \&\& !(\*o1).body.is_null()) {/ || (*o1).body == (*o2).body {/
contacts: same shape|s/if o1 == o2 || /if /
contacts: other way round|s/if reverse { (o2, o1) } else { (o1, o2) }/(o1, o2)/
contacts: normal|s/\*n = -\*n;//
contacts: only the first turned|s/^        for i in 0..count {$/        for i in 0..count.min(1) {/
contacts: names not swapped|s/std::mem::swap(\&mut c.g1, \&mut c.g2);//
contacts: larger space first|s/if (\*space).count < (\*other).count {/if (*space).count > (*other).count {/
contacts: equal spaces|s/if (\*space).count < (\*other).count {/if (*space).count <= (*other).count {/
contacts: how many|s/(flags \& ROOM) - (found.flags \& ROOM)/flags - (found.flags \& ROOM)/
contacts: not cleaned|s/^    clean(space);//
contacts: bounds of the other|s/^    refresh(other);//
contacts: switched off|s/(\*geom).flags \& ENABLED != 0 \&\& //
contacts: no room|s/ \&\& found.flags \& ROOM != 0 {/ {/
contacts: all in one place|s/^            found.contact = .*$//
contacts: room not used up|s/^            found.flags = .*$//
contacts: too many|s/found.flags = found.flags.wrapping_sub(n);/found.flags = (found.flags - n).max(0);/
contacts: order of the two|s/collide(geom, other, found.flags/collide(other, geom, found.flags/
contacts: near, categories|s/if (\*g1).category \& (\*g2).collides_with == 0 || /if /
contacts: near, categories the other way|s/ || (\*g2).category \& (\*g1).collides_with == 0 {/ {/
contacts: near, just touching|s/a\[i\] > b\[i + 1\] ||/a[i] >= b[i + 1] ||/
contacts: near, just touching below|s/|| a\[i + 1\] < b\[i\] {/|| a[i + 1] <= b[i] {/
contacts: near, one direction|s/for i in \[0, 2, 4\] {/for i in [0, 4] {/
contacts: old final place|s/if (\*owner).geom.flags \& OLD_BOUNDS != 0 {/if false {/
contacts: final place always|s/if (\*owner).geom.flags \& OLD_BOUNDS != 0 {/if true {/
contacts: body of the transform|s/(\*object).body = (\*owner).geom.body;//
contacts: body put back|s/^    (\*object).body = body;//
contacts: names itself|s/if (\*owner).names_itself != 0 {/if false {/
contacts: names itself always|s/if (\*owner).names_itself != 0 {/if true {/
contacts: own shapes, room|s/\&solid(b), flags \& ROOM, contact, skip)/\&solid(b), 1, contact, skip)/
moved: only the first shape of a body|/unsafe fn body_moved/,/^}/s/geom = (\*geom).body_next;/geom = std::ptr::null_mut();/
shapes: flags of a new one|s/flags: DIRTY | OLD_BOUNDS | ENABLED/flags: OLD_BOUNDS | ENABLED/
shapes: a plane has a place|s/head(kind as i32, kind != collision::PLANE)/head(kind as i32, true)/
shapes: plane, length of the normal|s/let scale = 1.0 \/ length.sqrt();/let scale = 1.0;/
shapes: plane, distance|s/c \* scale, d \* scale\]/c * scale, d]/
shapes: not put into the space|/^unsafe fn make</,/^}/s/^        add(space, geom);//
shapes: a space goes, its shapes stay|s/if (\*space).cleanup != 0 {/if false {/
shapes: a space goes, its shapes always too|s/if (\*space).cleanup != 0 {/if true {/
shapes: a transform goes, its shape stays|s/if !(\*owner).object.is_null() \&\& (\*owner).cleanup != 0 {/if false {/
shapes: still in its space|/^unsafe fn destroy/,/^}/s/^        remove((\*geom).space, geom);//
shapes: still on its body|s/^    leave_body(geom);//
shapes: turn without moving|/fn dGeomSetRotation/,/^}/s/^    moved(geom);//
shapes: place of the body|/fn dGeomSetPosition/,/^}/s/if !(\*geom).body.is_null() {/if false {/
shapes: turn of the body|/fn dGeomSetRotation/,/^}/s/if !(\*geom).body.is_null() {/if false {/
shapes: bounds are not refreshed|s/^    refresh(geom);//
shapes: bounds only if old|s/^    find_bounds(geom);/    refresh(geom);/
shapes: radius without moving|/fn dGeomSphereSetRadius/,/^}/s/^    moved(.*//
shapes: sides without moving|/fn dGeomBoxSetLengths/,/^}/s/^    moved(.*//
shapes: length of a ray without moving|/fn dGeomRaySetLength/,/^}/s/^    moved(.*//
shapes: direction of a ray|s/\*dir = \[r\[2\], r\[6\], r\[10\]\];/*dir = [r[8], r[9], r[10]];/
shapes: ray set, place|/fn dGeomRaySet(/,/^}/s/^    dGeomSetPosition(.*//
shapes: transform, the old shape stays|/fn dGeomTransformSetGeom/,/^}/s/^        destroy(.*//
shapes: any mode of a space|s/(mode != 0) as i32/0/
contacts: who is first, simple shapes|s/^    rank(kind1) < rank(kind2)$/    rank(kind1) <= rank(kind2)/
contacts: who is first, a space in a transform|s/for first in \[SPACE, TRANSFORM, /for first in [TRANSFORM, SPACE, /
contacts: who is first, a cylinder|s/, LEVEL, WAY, CYLINDER\]/, LEVEL, WAY]/
contacts: who is first, two cylinders|s/if (kind1, kind2) == (CYLINDER, CYLINDER) {/if false {/
contacts: turned round, normal|s/^            \*n = -\*n;//
contacts: turned round, shapes|s/^        std::mem::swap(&mut c.g1, &mut c.g2);//
bounds: of a cylinder|s/^        _ => (\*geom).bounds = shapes::bounds(geom),/        _ => {}/
cylinder: its size sets it moving|/fn dGeomCylinderSetParams/,/^}/s/^    (\*cylinder).size\[1\] = length;/    (*cylinder).size[1] = length; super::ode::shapes::dGeomMoved(cylinder.cast());/
cylinder: length not set|/fn dGeomCylinderSetParams/,/^}/s/^    (\*cylinder).size\[1\] = length;//
cylinder: asked for its size|/fn dGeomCylinderGetParams/,/^}/s/\[\*radius, \*length, ..\]/[*length, *radius, ..]/
cylinder: with a plane|s/collision::PLANE as i32 => Some(cylinder::PLANE)/collision::PLANE as i32 => None/
cylinder: with a ray|s/^        _ => None,$/        kind if kind == collision::RAY as i32 => Some(cylinder::RAY),\n        _ => None,/
LIST
grep -E -- "${1:-[|]}" "$WORK/list" > "$WORK/some" && mv "$WORK/some" "$WORK/list"
total=$(wc -l < "$WORK/list")
seq "$total" | xargs -P "$(nproc)" --process-slot-var=SLOT -n 1 sh "$WORK/one.sh" | tee "$WORK/result"
caught=$(grep -c '^caught' "$WORK/result" || true)
echo "$caught of $total mistakes caught"
[ "$caught" -eq "$total" ]

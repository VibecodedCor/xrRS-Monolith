#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code
# and expects the comparison to fail (or the program to stop or hang). Fails if any mistake gets through.
#
#     ./mistakes.sh [only the mistakes whose line has this text, such as merge:]
set -e
cd "$(dirname "$0")"
export WORK=${WORK:-/tmp/islands-mistakes}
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
file=src/physics/islands.rs
sed -i "$expr" "$crate/$file"
if cmp -s "../../$file" "$crate/$file"; then echo "NOT APPLIED  $what"; exit; fi
if ! CRATE=$crate OUT=$crate/rig ./link.sh 2> "$crate/log"; then echo "NOT BUILT    $what"; exit; fi
if timeout 60 "$crate/rig" 10 1 "" first > "$crate/out" 2>&1; then echo "MISSED       $what"
else echo "caught       $what ($(sed -n 's/^  DIFFERS: //p' "$crate/out" | head -1))"; fi
ONE
cat > "$WORK/list" <<'LIST'
flags: low half only|s/(self.flags \& STAYS) << HOLDS_NOW | self.flags \& STAYS/self.flags \& STAYS/
active: one step only|s/while !(\*(\*island).merged_into).now(ACTIVE) {/if !(*(*island).merged_into).now(ACTIVE) {/
merge: same island|s/if first == second {/if island == other {/
merge: joints not joined|s/^    \*(\*second).joints_tail = (\*first).lists.first_joint;//
merge: bodies not joined|s/^    \*(\*second).bodies_tail = (\*first).lists.first_body;//
merge: first joint|s/^    (\*first).lists.first_joint = (\*second).lists.first_joint;//
merge: first body|s/^    (\*first).lists.first_body = (\*second).lists.first_body;//
merge: tail of the joints|s/^        (\*first).joints_tail = (\*second).joints_tail;//
merge: tail of the joints always|s/if (\*first).lists.joint_count == 0 \&\& (\*second)/if (*second)/
merge: number of joints|s/^    (\*first).lists.joint_count += .*$//
merge: number of bodies|s/^    (\*first).lists.body_count += .*$//
merge: into which|s/(\*second).merged_into = first;//
merge: flags to the active one|s/(\*island).flags |= (\*second).flags \& STAYS;/(*first).flags |= (*second).flags \& STAYS;/
merge: all flags|s/(\*island).flags |= (\*second).flags \& STAYS;/(*island).flags |= (*second).flags;/
merge: still active|s/(\*second).flags \&= !(ACTIVE << HOLDS_NOW);//
unmerge: first joint|s/(\*island).lists.first_joint = (\*island).first_joint;//
unmerge: first body|s/(\*island).lists.first_body = (\*island).first_body;//
unmerge: tail without joints|s/^        (\*island).joints_tail = first;//
unmerge: start of the joints|s/(\*(\*first).cast::<Object>()).tome = first.cast();//
unmerge: end of the joints|s/^    \*(\*island).joints_tail = null_mut();//
unmerge: end of the bodies|s/^    \*(\*island).bodies_tail = null_mut();//
unmerge: flags|/^pub(super) unsafe fn unmerge/,/^}/s/(\*island).reset_flags();//
unmerge: into itself|/^pub(super) unsafe fn unmerge/,/^}/s/(\*island).merged_into = island;//
unmerge: number of joints|s/(\*island).lists.joint_count = (\*island).own_joints;//
unmerge: number of bodies|s/(\*island).lists.body_count = (\*island).own_bodies;//
members: first body|s/^    (\*island).first_body = body;//
members: tail of the bodies|s/if (\*island).own_bodies == 0 {/if false {/
members: count of bodies|s/(\*island).own_bodies += 1;//
members: first body goes|s/(\*island).first_body = \*after(body);//
members: last body goes|s/(\*island).bodies_tail = (\*body).object.tome.cast();//
members: count of bodies after|s/(\*island).own_bodies -= 1;//
members: first joint|s/^    (\*island).first_joint = joint;//
members: tail of the joints|s/if (\*island).own_joints == 0 {$/if (*island).own_joints == 1 {/
members: first joint goes|s/(\*island).first_joint = \*after(joint);//
members: last joint goes|s/(\*island).joints_tail = (\*joint).object.tome.cast();//
members: count of joints after|s/(\*island).own_joints -= 1;//
members: tail of the contacts|s/if (\*island).lists.joint_count == 0 {/if false {/
members: contact is its own|/^pub(super) unsafe fn connect_joint/,/^}/s/^}/(*island).own_joints += 1;\n}/
step: merged ones too|s/if !self.now(ACTIVE) {/if false {/
step: forced|s/self.now(FORCE_EXACT) \&\& joints < FORCED_EXACT_JOINTS/false/
step: preferred|s/self.now(PREFER_EXACT) \&\& joints < EXACT_JOINTS/false/
step: exact and quick|s/Stepper::Exact => dWorldStep/Stepper::Exact => dWorldQuickStep/
repair: merged ones|/fn xr_rs_ph_island_repair/,/^}/s/if (\*island).now(ACTIVE) {/if true {/
repair: speeds|s/\[\&mut b.turn, \&mut b.speed\]/[\&mut b.turn]/
repair: turning|s/\[\&mut b.turn, \&mut b.speed\]/[\&mut b.speed]/
repair: fourth number|s/if bad(\&v\[..3\]) {/if bad(\&v[..]) {/
repair: place|s/^            b.pos\[..3\].fill(0.0);//
repair: turn|s/b.set_turn(\[1.0, 0.0, 0.0, 0.0\]);//
repair: shapes not told|s/^            body_moved(body);//
repair: only the first body|s/(!next.is_null()).then_some(next)/None/
LIST
grep -E -- "${1:-[|]}" "$WORK/list" > "$WORK/some" && mv "$WORK/some" "$WORK/list"
total=$(wc -l < "$WORK/list")
seq "$total" | xargs -P "$(nproc)" --process-slot-var=SLOT -n 1 sh "$WORK/one.sh" | tee "$WORK/result"
caught=$(grep -c '^caught' "$WORK/result" || true)
echo "$caught of $total mistakes caught"
[ "$caught" -eq "$total" ]

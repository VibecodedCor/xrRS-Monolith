#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code
# and expects the comparison to fail (or the program to stop or hang). Fails if any mistake gets through.
#
#     ./mistakes.sh [only the mistakes whose line has this text, such as step:]
set -e
cd "$(dirname "$0")"
export WORK=${WORK:-/tmp/world-mistakes}
export CARGO_PROFILE_RELEASE_INCREMENTAL=true CARGO_PROFILE_RELEASE_OPT_LEVEL=1 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=256 CARGO_PROFILE_RELEASE_DEBUG=0
rm -rf "$WORK"
mkdir -p "$WORK"
./build.sh
export MODULES=$(python3 ../modules.py physics) # physics and what it uses

# One mistake: what is changed | file | sed expression
cat > "$WORK/one.sh" <<'ONE'
line=$(sed -n "$1p" "$WORK/list")
what=${line%%|*}; rest=${line#*|}; file=src/physics/${rest%%|*}.rs; expr=${rest#*|}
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
sed -i "$expr" "$crate/$file"
if cmp -s "../../$file" "$crate/$file"; then echo "NOT APPLIED  $what"; exit; fi
if ! CRATE=$crate OUT=$crate/rig ./link.sh 2> "$crate/log"; then echo "NOT BUILT    $what"; exit; fi
if timeout 60 "$crate/rig" 10 1 "" first > "$crate/out" 2>&1; then echo "MISSED       $what"
else echo "caught       $what ($(sed -n 's/^  DIFFERS: //p' "$crate/out" | head -1))"; fi
ONE
cat > "$WORK/list" <<'LIST'
list: added at the end|objects|s/\*(\*list).last = item;/(*list).first = item;/
list: taken out, the way back|objects|s/(\*next.cast::<Link<T>>()).tome = (\*link).tome;//
list: the last one goes|objects|s/^            (\*list).last = (\*link).tome;//
list: all to another one|objects|s/^        \*(\*list).last = first;/        (*list).first = first;/
list: next before or after|objects|s/item = if leaves_early { next }/item = if false { next }/
list: next, the other way|objects|s/item = if leaves_early { next }/item = if true { next }/
awake: twice|objects|/unsafe fn wake/,/^}/s/if (\*o).is(flag::ACTIVE) {/if false {/
awake: frozen stays|objects|s/        return thaw(o);/        return;/
awake: still recent|objects|/unsafe fn wake/,/^}/s/^        no_longer_recent(o);//
awake: shown before the flag|objects|/unsafe fn wake/,/^}/s/^    moves(o, true);//
asleep: hidden|objects|/unsafe fn sleep/,/^}/s/^        moves(o, false);//
recent: how many checks|objects|s/recent_checks as u8;/recent_checks as u8 + 1;/
recent: count to zero|objects|s/if (\*o).checks == 0 {/if (*o).checks <= 1 {/
recent: tries|objects|s/^        forget_near(o);//
recent: checks go|objects|/unsafe fn no_longer_recent/,/^}/s/^        (\*o).set(flag::RECENT, false);//
frozen: order of thawing|objects|/unsafe fn thaw/,/^}/s/List::push(addr_of_mut!((\*w).objects), o);/{ List::push(addr_of_mut!((*w).objects), o); (*o).set(flag::DIRTY, true); }/
frozen: content is hidden|kinds|/unsafe fn freeze/,/^}/s/moves(o, !is);/moves(o, is);/
frozen: awake again|kinds|s/(\*o).set(flag::ACTIVE, !is);/(*o).set(flag::ACTIVE, false);/
pair: switched off|objects|s/((\*a).flags | (\*b).flags) \& flag::COLLIDES_NOT/(*a).flags \& flag::COLLIDES_NOT/
pair: the dead and the player|objects|s/1 => is_player(a)/1 => true/
pair: the dead and everybody|objects|s/who => who == 2/who => who == 0/
pair: whose class changes|objects|s/(\*b).class |= class::NOT_CHARACTER;/(*a).class |= class::NOT_CHARACTER;/
pair: same group|objects|s/\&\& (\*a).group == (\*b).group/\&\& (*a).group != (*b).group/
pair: group without the flag|objects|s/class_a \& class_b \& class::NOT_IN_GROUP != 0/true/
pair: avoids, both ways|objects|s/ \&\& !avoids(class_b, class_a)//
pair: kinds, frozen|objects|s/ | 1 << 10 | 1 << 12;/ | 1 << 10;/
pair: kinds, dynamic|objects|s/KINDS: u32 = DYNAMIC | 1 << 4/KINDS: u32 = 1 << 4/
found: itself|objects|s/ \&\& other != o \&\&/ \&\&/
found: has not moved|objects|s/ \&\& (\*other).is(flag::DIRTY)//
collide: remains dirty|objects|s/^    (\*o).set(flag::DIRTY, false);//
collide: not with the level|objects|s/(\*o).class \& class::NOT_LEVEL == 0/true/
collide: switched off, level|objects|s/ \&\& !(\*o).is(flag::COLLIDES_NOT) {/ {/
way: from nowhere|objects|s/if from.x == f32::NEG_INFINITY {/if false {/
way: only if fast|objects|/unsafe fn collide(/,/^}/s/if (\*o).is(flag::FAST) {/if false {/
way: goes on after one that did not move|objects|s/else { continue };/else { break };/
way: level instead of the shape|objects|s/near(o, other, ray, /near(o, other, shape(o), /
alone: forgets the others|objects|s/^        islands::unmerge(addr_of_mut!((\*other).island));//
alone: forgets the contacts|objects|/^unsafe fn reinit/,/^}/s/^    (\*w).forget_contacts();//
alone: moves|objects|s/((\*(\*world()).game).shift)((\*o).game);//
updated: twice|objects|s/if (\*o).is_active == is_active {/if false {/
groups: count from|objects|s/GROUPS.store(0/GROUPS.store(1/
island: joints of the other one first|islands|s/\*(\*second).joints_tail = (\*first).lists.first_joint;/*(*first).joints_tail = (*second).lists.first_joint;/
island: tail of the joints|islands|s/^        (\*first).joints_tail = (\*second).joints_tail;//
island: number of joints|islands|s/(\*first).lists.joint_count += (\*second).lists.joint_count;/(*first).lists.joint_count += 1;/
island: number of bodies|islands|s/(\*first).lists.body_count += (\*second).lists.body_count;/(*first).lists.body_count += 1;/
island: flags that go along|islands|s/(\*island).flags |= (\*second).flags \& STAYS;//
island: unmerged, joints|islands|s/(\*island).lists.joint_count = (\*island).own_joints;//
island: unmerged, last body|islands|/fn unmerge/,/^}/s/\*(\*island).bodies_tail = null_mut();//
island: exact stepper|islands|s/^const EXACT_JOINTS: i32 = 30;/const EXACT_JOINTS: i32 = 10;/
island: forced exact stepper|islands|s/^const FORCED_EXACT_JOINTS: i32 = 96;/const FORCED_EXACT_JOINTS: i32 = 30;/
island: crowded|islands|s/self.lists.body_count > self.own_bodies/self.lists.body_count >= self.own_bodies/
island: which one is preferred|islands|s/if must { FORCE_EXACT } else { PREFER_EXACT }/PREFER_EXACT/
island: room for joints|islands|s/MOST: i32 = 1500/MOST: i32 = 60/
island: bodies awake|islands|s/|body| (\*body).flags \&= !DISABLED/|body| (*body).flags |= DISABLED/
step: checks at the wrong time|world|s/if (\*w).rest_count == 0 {/if (*w).rest_count <= 1 {/
step: counts down while frozen|world|/^unsafe fn step/,/^}/s/if !(\*w).is_frozen {/if true {/
step: count anew|world|s/(\*w).rest_count = \*(\*(\*w).settings).rest_count;/(*w).rest_count = 3;/
step: tuning, next one|world|s/List::each(objects, true, .o. tune(o))/List::each(objects, false, |o| tune(o))/
step: order of tuning|world|/^unsafe fn step/,/^}/{/(game.tune_updated)/d;s/^    (game.timer)(true, true);/    List::each(updated, true, |o| (game.tune_updated)((*o).game, step)); (game.timer)(true, true);/;s/List::each(objects, true, .o. (game.tune)((\*o).game, step));/{ List::each(updated, true, |o| (game.tune_updated)((*o).game, step)); List::each(objects, true, |o| (game.tune)((*o).game, step)); }/}
step: contacts stay|world|/^unsafe fn step/,/^}/s/^    (\*w).forget_contacts();.*//
step: short count|world|s/(\*w).steps_short = (\*w).steps_short.wrapping_add(1);//
step: moved before it is unmerged|world|/^unsafe fn step/,/^}/{s/^        islands::unmerge.*//;s/^        (game.shift)((\*o).game);/        (game.shift)((*o).game); islands::unmerge(addr_of_mut!((*o).island));/}
step: update, those told|world|/^unsafe fn step/,/^}/{/^        (game.shift)/,$s/List::each(updated, true,/List::each(updated, false,/}
touch: bodies wake up|world|/^unsafe fn touch/,/^}/s/^    List::each(objects, true, .o. islands::wake_bodies.*//
touch: shifted|world|/^unsafe fn touch/,/^}/s/^        (game.shift)((\*o).game);//
frame: time that is left|world|s/let all = self.left + time \* factor;/let all = time * factor;/
frame: exactly one step|world|s/if all < step {/if all <= step + 0.001 {/
frame: last time|world|s/self.last_left = self.left;//
frame: mark|world|s/self.mark = !self.mark;//
frame: frozen|world|/fn xr_rs_ph_world_frame/,/^}/s/if (\*w).is_frozen {/if false {/
frame: processing|world|s/(\*w).is_processing |= steps != 0;/(*w).is_processing = true;/
world: spring|world|s/\[cfm, erp, erp \/ cfm \/ step,/[cfm, erp, erp \/ cfm,/
world: base|world|s/BASE_STEP: f32 = 0.02/BASE_STEP: f32 = 0.01/
world: time of the last frame|world|s/^        (\*w).last_left = left;//
world: gravity|world|s/dWorldSetGravity(null_mut(), 0.0, -gravity, 0.0);/dWorldSetGravity(null_mut(), 0.0, gravity, 0.0);/
world: gravity at the start|world|s/dWorldSetGravity(null_mut(), 0.0, -(\*w).gravity, 0.0);//
world: softness of its joints|world|s/^    dWorldSetERP(.*/    dWorldSetERP(null_mut(), 0.2);/
world: softness, cfm|world|s/^    dWorldSetCFM(.*/    dWorldSetCFM(null_mut(), 1e-3);/
world: frozen, those told|world|s/^        List::take_all(frozen_updated, updated);//
world: not frozen, order|world|s/^        List::take_all(objects, frozen);/        while !(*frozen).first.is_null() { let o = (*frozen).first; List::erase(frozen, o); if (*objects).first.is_null() { List::push(objects, o) } else { let first = (*objects).first; List::erase(objects, first); List::push(objects, o); List::push(objects, first); } }/
world: a shell goes, next one|world|/fn xr_rs_ph_world_forget_shell/,/^}/s/true, .o. match/false, |o| match/
contact: material of the level|contacts|s/_ if are_level\[i\] => (\*c).mode as u16/_ if are_level[i] => 0/
contact: of which shape|contacts|s/let shapes = (\*c).geom.shapes;/let shapes = [(*c).geom.shapes[1], (*c).geom.shapes[0]];/
contact: approximation|contacts|s/SOFT: i32 = 0x3018/SOFT: i32 = 0x3008/
contact: bounce without bouncing|contacts|s/^        (\*c).bounce_speed = 1.5;/        (*c).bounce_speed = 1.0;/
contact: bounces|contacts|s/(\*c).mode |= BOUNCES;//
contact: friction|contacts|s/(\*c).friction = surface.mu;/(*c).friction = 1.0;/
contact: softness|contacts|s/(\*c).soft_cfm = surface.cfm;/(*c).soft_cfm = surface.erp;/
contact: goes through|contacts|s/^    (\*ground).is(material::PASSABLE)$/    false/
contact: whose callbacks first|contacts|s/for i in \[1, 0\]/for i in [0, 1]/
contact: which shape a callback hears|contacts|s/callback(\&mut collides, i == 0,/callback(\&mut collides, i == 1,/
contact: only one callback|shapes|s/^            i += 1;/            break;/
contact: whom it asks first|contacts|s/for data in \[data\[1\], data\[0\]\]/for data in [data[0], data[1]]/
contact: pushed out of what|contacts|s/(\*data).is_pushed \&\& is_wall((\*data).triangle)/(*data).is_pushed \&\& is_wall((*data).bounds_triangle)/
contact: pushed, bounds|contacts|s/(\*data).are_bounds_pushed \&\& is_wall((\*data).bounds_triangle)/(*data).are_bounds_pushed/
contact: pushed, either|contacts|s/is_pushed = ask_object(/is_pushed |= ask_object(/
contact: friction while pushed|contacts|s/(\*c).friction = f32::MAX;//
contact: material of a triangle|contacts|s/dummy \& 0x3fff/dummy \& 0x3/
contact: near, whom it tells|contacts|s/is_near(b, a);/is_near(a, b);/
contact: near, no island of both|contacts|s/^        islands::merge(.*//
contact: near, wakes nobody|contacts|s/if !(\*b).is(flag::ACTIVE) {/if false {/
contact: room|contacts|s/made < most/made < most - 1400/
slow: while pushed|contacts|s/ \&\& !(\*data).is_pushed \&\& / \&\& /
slow: fast in liquid|contacts|s/(\*ground).is(material::LIQUID) || !is_fast()/!is_fast()/
slow: fast in bushes|contacts|s/(\*ground).is(material::LIQUID) || !is_fast()/true/
slow: without data|contacts|s/(\*ground).is(material::SLOWS) \&\& !data.is_null()/!data.is_null()/
slow: the thickest|contacts|s/scalar::max(thickness, (\*effector).thickness)/thickness/
slow: how thick|contacts|s/let thickness = 1.0 - (\*material).flotation;/let thickness = (*material).flotation;/
slow: along the ground|contacts|s/(!(\*e.material).is(material::PASSABLE)).then/((*e.material).is(material::PASSABLE)).then/
slow: only once|contacts|/fn xr_rs_ph_slow_down/,/^}/s/(\*e.body).object.userdata = null_mut();//
surface: spring|bodies|s/m2.spring \* m1.spring \* spring/m1.spring * spring/
surface: damping|bodies|s/m2.damping \* m1.damping \* damping/m2.damping * damping/
surface: bounce|bodies|/fn contact_surface/,/^}/s/m1.bounceable != 0 \&\& m2.bounceable != 0/m1.bounceable != 0/
surface: how much it bounces|bodies|/fn contact_surface/,/^}/s/scalar::min/scalar::max/
drag: force|bodies|s/10000.0 \* thickness \* thickness/10000.0 * thickness/
drag: no more than stops it|bodies|/^pub fn drag/,/^}/s/if air > mass \/ step {/if false {/
memory: kept|contacts|s/^        self.used = 0;/        self.used = 0; self.blocks.clear();/
shape: one after a callback that is gone|shapes|s/^        if (\&(\*data).callbacks).get(i).is_some_and.*/        {/
shape: callback in front|shapes|s/own_data(shape).callbacks.extend(callback);/own_data(shape).callbacks.splice(0..0, callback);/
shape: takes the wrong callback|shapes|s/^        callbacks.remove(at);/        callbacks.remove(at \/ 2);/
shape: added to all callbacks|shapes|s/callbacks = callback.into_iter().collect();/callbacks.extend(callback);/
shape: jumped, still pushed|shapes|/fn dGeomUserDataResetLastPos/,/^}/s/^    data.is_pushed = false;//
shape: jumped, not from nowhere|shapes|/fn dGeomUserDataResetLastPos/,/^}/s/fill(NOWHERE)/fill(0.0)/
shape: jumped, the level is there again|shapes|s/^    data.collides_with_level = true;//
shape: does not touch the level|shapes|s/if !(\*data).collides_with_level {/if false {/
level: how far it looks|shapes|s/\*(\*(\*w).settings).look_up_scale/1.0/
level: triangles near by, all|shapes|s/^            near.clear();//
level: tells of its contacts|shapes|s/^            callback(tri, contact);//
level: goes through|shapes|s/^        is_passable(material as u16)/        false/
level: velocity|shapes|s/velocity: if body.is_null()/velocity: if true/
level: bits|shapes|s/^    dGeomSetCategoryBits(level, STATIC);//
level: size of a box|shapes|s/size: \[size\[0\], size\[1\], size\[2\]\]/size: [size[0], size[2], size[1]]/
level: pushed, bounds|shapes|s/pushing_b_neg: addr_of_mut!((\*data).are_bounds_pushed)/pushing_b_neg: addr_of_mut!((*data).is_pushed)/
level: marks|shapes|s/marks.resize(near.len(), 0);/marks.clear(); marks.resize(near.len(), 0);/
way: whose|shapes|s/.g1 = (\*way).owner.cast();/.g1 = way.cast();/
way: how long|shapes|s/^    dGeomRaySetLength(way.cast(), length);//
way: cylinder, turned|shapes|s/^            reverse(count, contact, skip);//
way: cylinder, direction|shapes|s/let dir = \[r\[2\], r\[6\], r\[10\]\];/let dir = [r[0], r[4], r[8]];/
axes: cylinder|geometry|s/ode_matrix(i, c.direction, k)/ode_matrix(k, c.direction, i)/
volume: box|geometry|s/b.halfsize.z \* 8.0/b.halfsize.z * 4.0/
volume: sphere|geometry|s/4.0 \* PI \* s.r \* s.r \* s.r \/ 3.0/4.0 \/ 3.0 * PI * s.r * s.r * s.r/
volume: cylinder|geometry|s/PI \* c.radius \* c.radius \* c.height/PI * c.radius * c.height * c.height/
mass: half a box|geometry|s/b.halfsize.mul(2.0)/b.halfsize/
mass: sphere|geometry|s/mass::sphere(1.0, s.r)/mass::sphere(1.0, 1.0)/
mass: axis of a cylinder|geometry|s/mass::cylinder(1.0, 1,/mass::cylinder(1.0, 0,/
mass: not turned|geometry|s/mass::rotate(&mut m, &axes);//
mass: density|geometry|s/density \* self.volume()/density/
mass: place|geometry|s/self.center().sub(center)/center.sub(*self.center())/
moved: box, order|geometry|s/way.mul_43(&Matrix::from_axes(b.rotate.i, b.rotate.j, b.rotate.k, b.translate))/Matrix::from_axes(b.rotate.i, b.rotate.j, b.rotate.k, b.translate).mul_43(way)/
moved: box, axes|geometry|s/b.rotate = Matrix33 { i: m.i, j: m.j, k: m.k };//
moved: box, place|geometry|s/b.translate = m.c;//
moved: sphere|geometry|s/s.p = way.transform_tiny(s.p)/s.p = way.transform_dir(s.p)/
moved: cylinder, place|geometry|s/c.center = way.transform_tiny(c.center);//
moved: cylinder, direction|geometry|s/way.transform_dir(c.direction)/way.transform_tiny(c.direction)/
thin box: least|geometry|s/\*side < 0.005 {/*side < 0.004 {/
thin box: made|geometry|s/\*side = 0.005;/*side = 0.0051;/
volume: sum|geometry|s/volume += shape.form().volume()/volume = shape.form().volume()/
volume: with the center|geometry|s/^        volume += own;/        volume = own;/
center: box|geometry|s/Form::Cuboid(b) => &mut b.translate/Form::Cuboid(b) => \&mut b.halfsize/
center: sphere|geometry|s/Form::Sphere(s) => &mut s.p,/Form::Sphere(s) => unsafe { \&mut *(\&mut s.r as *mut f32).cast() },/
center: cylinder|geometry|s/Form::Cylinder(c) => &mut c.center,/Form::Cylinder(c) => \&mut c.direction,/
center: weights|geometry|s/form.center().mul(own)/*form.center()/
center: rounding|geometry|s/center.mul(1.0 \/ volume)/Vec3::new(center.x \/ volume, center.y \/ volume, center.z \/ volume)/
mass: only the last|geometry|/fn xr_rs_ph_geoms_mass/,/^}/s/mass::add(sum, \(.*\)));/*sum = shape.form().mass(*center, density));/
place: center|geometry|s/form.center().sub(mass_center)/*form.center()/
place: axes|geometry|s/^            dGeomSetRotation(shape, &axes);//
place: way before|geometry|/unsafe fn put(/,/^    }/s/^        dGeomUserDataResetLastPos(shape);//
place: only if it has moved|geometry|s/^    dGeomGetAABB(shape.holder.cast(), .*/    super::ode::spaces::final_place(shape.holder);/
place: never anew|geometry|s/^    dGeomGetAABB(shape.holder.cast(), .*//
thin box: two sides|geometry|s/\[&mut b.halfsize.x, &mut b.halfsize.y, &mut b.halfsize.z\]/[\&mut b.halfsize.x, \&mut b.halfsize.y]/
thin box: moved ones only|geometry|s/^    if let Form::Cuboid(b) = (\*shape).form() {/    if let (Form::Cuboid(b), false) = ((*shape).form(), way.is_null()) {/
box around: turned|geometry|s/let axes = \[m.i, m.j, m.k\];/let axes = [m.i, m.k, m.j];/
reach: kinds|geometry|s/kind::SPHERE => Kind::Sphere/kind::SPHERE => Kind::Cylinder/
reach: least|geometry|s/if \*low > from {/if *low < from {/
reach: most|geometry|s/if \*high < to {/if *high > to {/
size: of a built box|geometry|s/Vec3::new(size\[0\], size\[1\], size\[2\]).mul(0.5)/Vec3::new(size[0], size[1], size[2])/
size: set, box|geometry|s/^            b.halfsize = \*size;//
size: set, box of ODE|geometry|s/size.y \* 2.0, size.z \* 2.0);/size.y * 2.0, size.z);/
size: set, sphere|geometry|s/^            s.r = size.x;//
size: set, sphere of ODE|geometry|s/^            dGeomSphereSetRadius(inner, size.x);//
size: set, cylinder|geometry|s/^            (c.radius, c.height) = .*//
size: set, cylinder of ODE|geometry|s/^            dGeomCylinderSetParams(.*//
built: bone|geometry|s/^        own_data(shape).bone = self.bone;//
built: material|geometry|s/^        data.material = self.material;//
built: level callback|geometry|s/^        data.callback = self.level_contact;//
built: callback|geometry|s/if self.contact.is_some() {/if false {/
built: whose|geometry|s/^        data.others\[0\] = self.holder;//
built: position|geometry|s/^        data.element = position;//
built: twice|geometry|/fn xr_rs_ph_geoms_build/,/^}/s/if part.is_built {/if false {/
built: names itself|geometry|s/dGeomTransformSetInfo(self.holder, 1)/dGeomTransformSetInfo(self.holder, 0)/
space: goes when it is empty|geometry|s/if dSpaceGetNumGeoms(self.space) == 0 {/if false {/
taken: into the space|geometry|/fn xr_rs_ph_geoms_take/,/^}/s/^    part.enter(shape);//
passed: whose|geometry|/fn xr_rs_ph_geoms_pass/,/^}/s/^            (\*shape).set_body(null_mut());//
passed: which|geometry|s/if i < to as usize {/if i <= to as usize {/
passed: position|geometry|s/data.element.wrapping_sub(shift)/data.element.wrapping_sub(from)/
passed: built|geometry|s/^    other.is_built = true;//
entered: place|geometry|/fn xr_rs_ph_geoms_enter/,/^}/s/^        (\*shape).put(part.mass_center);//
static: place|geometry|s/(part.mass_center_at(pose), ode_matrix/(pose.c, ode_matrix/
static: not built|geometry|/fn xr_rs_ph_geoms_put_static/,/^}/s/dGeomSetRotation(shape.holder.cast(), &r);//
radius: of the last|geometry|s/part.all.last().map_or(0.0/part.all.first().map_or(0.0/
forgotten: where it was|geometry|s/if !was_nowhere {/if was_nowhere {/
told: material|geometry|s/^    part.material = material;//
told: material of the built|geometry|s/own_data(shape).material = material)/())/
told: object|geometry|s/own_data(shape).object = object)/())/
told: whose|geometry|s/^    part.holder = holder;//
told: whose, of the built|geometry|s/own_data(shape).others\[0\] = holder)/())/
told: data|geometry|s/own_data(shape).callback_data = data)/())/
told: level callback|geometry|s/^    part.level_contact = callback;//
told: level callback of the built|geometry|s/own_data(shape).callback = callback)/())/
told: callback|geometry|/fn xr_rs_ph_geoms_set_object_contact/,/^}/s/^    part.contact = callback;//
told: callback, added|geometry|s/if part.contact.is_none() {/if true {/
told: callback, taken away|geometry|s/^        part.contact = None;//
told: callback of the built|geometry|s/dGeomUserDataRemoveObjectContactCallback(shape, callback))/())/
of a bone: which|geometry|s/part.all.iter().find(/part.all.iter().rev().find(/
reach: box half|bodies|s/along(1).abs() \* size\[1\] + along(2)/along(1) * size[1] + along(2)/
reach: cylinder length|bodies|s/(size\[1\] \/ 2.0)/size[1]/
reach: cylinder radius|bodies|s/(x \* x + z \* z).sqrt()/(x * x + z * z)/
reach: extent center|bodies|s/pos.dot(axis) - center/pos.dot(axis) + center/
reach: column of ODE|bodies|s/Vec3::new(m\[i\], m\[4 + i\], m\[8 + i\])/Vec3::new(m[i * 4], m[1 + i * 4], m[2 + i * 4])/
reach: largest side|bodies|s/if xz > yz { 1 } else { 0 }/if xz > yz { 0 } else { 1 }/
reach: largest side equal|bodies|s/if xy > xz {/if xy >= xz {/
reach: largest side turned back|bodies|s/dir.dot(row(outer, 1))/dir.dot(column(outer, 1))/
reach: pose rotation back|bodies|s/row(outer, i).dot(column(r, j))/row(outer, i).dot(row(r, j))/
reach: pose position|bodies|s/transform(outer, pos).add(outer_pos)/pos.add(outer_pos)/
LIST
grep -E -- "${1:-[|]}" "$WORK/list" > "$WORK/some" && mv "$WORK/some" "$WORK/list"
total=$(wc -l < "$WORK/list")
seq "$total" | xargs -P "$(nproc)" --process-slot-var=SLOT -n 1 sh "$WORK/one.sh" | tee "$WORK/result"
caught=$(grep -c '^caught' "$WORK/result" || true)
echo "$caught of $total mistakes caught"
[ "$caught" -eq "$total" ]

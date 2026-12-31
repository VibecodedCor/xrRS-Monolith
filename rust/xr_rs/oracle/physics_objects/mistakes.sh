#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code
# and expects the comparison to fail. Fails if any mistake gets through.
#
#     ./mistakes.sh [only the mistakes whose line has this text, such as rest or splitting|]
#
# Each of as many copies as there are CPU cores builds only what a mistake changes. RUNS: thousands of runs for each mistake.
set -e
cd "$(dirname "$0")"
export WORK=${WORK:-/tmp/objects-mistakes} RUNS=${RUNS:-20}
export CARGO_PROFILE_RELEASE_INCREMENTAL=true CARGO_PROFILE_RELEASE_OPT_LEVEL=1 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=256 CARGO_PROFILE_RELEASE_DEBUG=0
rm -rf "${WORK:?}"
mkdir -p "$WORK"
./build.sh
export MODULES=$(python3 ../modules.py physics) # physics and what it uses

# One mistake: file | what is changed | sed expression
cat > "$WORK/one.sh" <<'ONE'
line=$(sed -n "$1p" "$WORK/list")
file=${line%%|*}; line=${line#*|}; what="$file, ${line%%|*}"; expr=${line#*|}
crate=$WORK/copy$SLOT
if [ ! -d "$crate" ]; then
	mkdir -p "$crate"
	cp -r ../../Cargo.toml ../../Cargo.lock ../../src "$crate/"
	# Only what the rig uses: the rest takes long to build.
	printf 'pub mod %s;\n' $MODULES > "$crate/src/lib.rs"
fi
right=../../src/physics/$file.rs; wrong=$crate/src/physics/$file.rs
sed "$expr" "$right" > "$wrong"
if cmp -s "$right" "$wrong"; then echo "NOT APPLIED  $what"
elif ! CRATE=$crate OUT=$crate/rig ./link.sh 2> "$WORK/log$1"; then echo "NOT BUILT    $what"
else
	how=0; timeout 600 "$crate/rig" "$RUNS" 1 "" first > "$WORK/out$1" 2>&1 || how=$?
	case $how in
	0) echo "MISSED       $what" ;;
	124) echo "TOO SLOW     $what" ;;
	*) echo "caught       $what ($(sed -n 's/^  DIFFERS: //p' "$WORK/out$1" | head -1))" ;;
	esac
fi
cp "$right" "$wrong"
ONE
cat > "$WORK/list" <<'LIST'
parts|wake: what is fixed too|/fn wake\b/,/^    }$/s@|| self.is(flag::FIXED)@@
parts|wake: does not wake|/fn wake\b/,/^    }$/s@dBodyEnable(self.body);@@
parts|limit of a push: speed for turn|/fn cut_force\b/,/^    }$/s@self.max_speed, self.max_turn@self.max_turn, self.max_speed@
parts|limit of a push: no torque|/fn cut_force\b/,/^    }$/s@set(&mut b.torque, torque)@let _ = torque@
parts|pose of a body: shapes stay|/fn set_body_pose\b/,/^    }$/s@body_moved(b);@@
parts|cut speed: no way back|/fn cut_speed\b/,/^    }$/s@step_body(b, World::step_time());@@
parts|cut speed: only both|/fn cut_speed\b/,/^    }$/s@is_none() \&\& new_turn@is_none() || new_turn@
parts|cut speed: keeps the rest|/fn cut_speed\b/,/^    }$/s@set(&mut b.turn, new_turn);@@
parts|damping: only the speed|/fn slow_down\b/,/^    }$/s@self.turn_scale@1.0@
parts|limit in a step: not of the turn|/fn slow_down\b/,/^    }$/s@if turn > self.max_turn@if false@
parts|limit in a step: old turn after the cut|/fn slow_down\b/,/^    }$/s@turn = vector(&b.turn).magnitude();@@
parts|air: factor of the turn|/fn resist\b/,/^    }$/s@angular_factor: self.air_turn@angular_factor: self.air_speed@
parts|air: no force|/fn resist\b/,/^    }$/s@b.add_force(false, force, At::Center)@let _ = force@
parts|jump: not the turn|/fn jump\b/,/^    }$/s@self.between.reset_turn();@@
parts|jump: is not drawn anew|/fn jump\b/,/^    }$/s@self.flags |= flag::UPDATE;@@
parts|sleep: no jump|/fn sleep\b/,/^    }$/s@self.jump();@@
parts|add mass: not turned|/fn add_mass\b/,/^    }$/s@mass::rotate(&mut m, .*;$@@
parts|add mass: center not moved|/fn add_mass\b/,/^    }$/s@\*own_center = both;@@
parts|add mass: own mass stays|/fn add_mass\b/,/^    }$/s@mass::translate(own, own_center.sub(both));@@
parts|mass of a shape: box half as big|/fn shape_mass\b/,/^}/s@b.halfsize.mul(2.0)@b.halfsize@
parts|mass of a shape: cylinder of another length|/fn shape_mass\b/,/^}/s@c.radius, c.height@c.radius, c.radius@
parts|mass of a shape: from its middle|/fn shape_mass\b/,/^}/s@place.sub(center)@place@
parts|new part: limits swapped|/fn xr_rs_ph_part_init\b/,/^}/s@\[max_speed, max_turn,@[max_turn, max_speed,@
parts|enter: asleep|/fn xr_rs_ph_part_enter\b/,/^}/s@dBodyEnable(p.body);@@
parts|put: rest of the place not started|/fn xr_rs_ph_part_put\b/,/^}/s@p.rest.start_place(p.body);@@
parts|put: rest of the turn not started|/fn xr_rs_ph_part_put\b/,/^}/s@p.rest.start_turn(p.body);@@
parts|put: turn|/fn xr_rs_ph_part_put\b/,/^}/s@-q.w@q.w@
parts|shown: stays new|/fn xr_rs_ph_part_shown\b/,/^}/s@p.flags &= !flag::UPDATE;@@
parts|shown: center|/fn xr_rs_ph_part_shown\b/,/^}/s@pose.c = from_mass_center(&pose, p.center());@@
parts|frame: stays activating|/fn xr_rs_ph_part_frame\b/,/^}/s@p.flags &= !flag::ACTIVATING;@@
parts|state: place before is the newer one|/fn xr_rs_ph_part_state\b/,/^}/s@get(0)@get(1)@
parts|state: turn|/fn xr_rs_ph_part_state\b/,/^}/s@-b.q\[0\]@b.q[0]@
parts|state: force and torque|/fn xr_rs_ph_part_state\b/,/^}/s@(out.force, out.torque)@(out.torque, out.force)@
parts|state: is awake if it sleeps|/fn xr_rs_ph_part_state\b/,/^}/s@ \&\& p.is_awake()@@
parts|set state: places swapped|/fn xr_rs_ph_part_set_state\b/,/^}/s@set(0, Some(state.previous_position)@set(0, Some(state.position)@
parts|set state: turn before|/fn xr_rs_ph_part_set_state\b/,/^}/s@Some(turn_before)@Some(turn)@
parts|set state: rest not started|/fn xr_rs_ph_part_set_state\b/,/^}/s@p.rest.start_all(p.body);@@
parts|set state: sleeps still|/fn xr_rs_ph_part_set_state\b/,/^}/s@dBodyEnable(p.body);@@
parts|set state: awake still|/fn xr_rs_ph_part_set_state\b/,/^}/s@p.sleep();@@
parts|set state: force|/fn xr_rs_ph_part_set_state\b/,/^}/s@push::SET_FORCE, state.force@push::SET_FORCE, state.torque@
parts|step: place not remembered|/fn xr_rs_ph_part_step\b/,/^}/s@p.between.step_place();@@
parts|step: turn not remembered|/fn xr_rs_ph_part_step\b/,/^}/s@p.between.step_turn();@@
parts|step: air for what sleeps|/fn xr_rs_ph_part_step\b/,/^}/s@if p.is_awake() {@if true {@
parts|step: never rests|/fn xr_rs_ph_part_step\b/,/^}/s@p.sleep();@@
parts|freeze: all are awake after it|/fn xr_rs_ph_part_freeze\b/,/^}/s@else if p.is(flag::WAS_ENABLED)@else if true@
parts|freeze: goes on|/fn xr_rs_ph_part_freeze\b/,/^}/s@dBodyDisable(p.body);@@
parts|set speed: what is fixed too|/fn xr_rs_ph_part_set_speed\b/,/^}/s@|| p.is(flag::FIXED)@@
parts|set speed: limit of the turn|/fn xr_rs_ph_part_set_speed\b/,/^}/s@p.max_turn@p.max_speed@
parts|speed: of what sleeps|/fn xr_rs_ph_part_speed\b/,/^}/s@|| !p.is(flag::ANIMATED) && !p.is_awake()@@
parts|speed: of what is animated|/fn xr_rs_ph_part_speed\b/,/^}/s@!p.is(flag::ANIMATED) && @@
parts|follow: goal without the center|/unsafe fn follow(/,/^    }$/s@goal.transform_tiny(self.center())@goal.c@
parts|follow: order of the poses|/unsafe fn follow(/,/^    }$/s@object.mul_43(bone)@bone.mul_43(object)@
parts|weigh: density|/fn xr_rs_ph_part_weigh\b/,/^}/s@if is_density@if !is_density@
parts|weigh: volume of the last time|/fn xr_rs_ph_part_weigh\b/,/^}/s@xr_rs_ph_geoms_find_volume(shapes);@@
parts|set mass: also if fixed|/fn xr_rs_ph_part_set_mass\b/,/^}/s@if p.is(flag::FIXED)@if false@
parts|add mass: replaces|/fn xr_rs_ph_part_set_mass\b/,/^}/s@mass::add(&mut p.mass, m);@p.mass = *m;@
parts|set mass: body keeps its own|/fn xr_rs_ph_part_set_mass\b/,/^}/s@p.body().set_mass(&p.mass);@@
parts|scale: center stays|/fn xr_rs_ph_part_scale\b/,/^}/s@xr_rs_ph_part_set_center(p, .*;$@@
parts|scale: shapes from now|/fn xr_rs_ph_part_scale\b/,/^}/s@scale(\*before, \*now)@scale(*now, *now)@
parts|unfix: no gravity|/fn xr_rs_ph_part_unfix\b/,/^}/s@p.body().flags &= !NO_GRAVITY;@@
parts|unfix: heavy still|/fn xr_rs_ph_part_unfix\b/,/^}/s@p.body().set_mass(&p.mass);@@
parts|fix: goes on moving|/fn fix_body\b/,/^}/s@set(v, Vec3::ZERO);@let _ = v;@
parts|fix: falls|/fn fix_body\b/,/^}/s@b.flags |= NO_GRAVITY;@@
parts|pose: at the mass center|/fn pose_now\b/,/^    }$/s@pose.c = from_mass_center(&pose, self.center());@@
parts|place: center not turned|/fn xr_rs_ph_part_set_pose\b/,/^}/s@pose.transform_tiny(p.center())@pose.c.add(p.center())@
parts|place: rest not started|/fn xr_rs_ph_part_set_pose\b/,/^}/s@p.rest.start_all(p.body);@@
parts|place: is not drawn anew|/fn xr_rs_ph_part_set_pose\b/,/^}/s@p.flags |= flag::UPDATE;@@
parts|place: object stays|/fn xr_rs_ph_part_set_pose\b/,/^}/s@(\*p.shell).moved();@@
parts|move: the other way round|/fn xr_rs_ph_part_shift\b/,/^}/s@way.mul(&body_pose(p.body()))@body_pose(p.body()).mul(way)@
parts|move: no jump|/fn xr_rs_ph_part_shift\b/,/^}/s@p.jump();@@
parts|move: rest not started|/fn xr_rs_ph_part_shift\b/,/^}/s@p.rest.start_all(p.body);@@
parts|move: before it is active|/fn xr_rs_ph_part_shift\b/,/^}/s@if !p.is_active()@if false@
parts|move: way of the shapes|/fn came_from\b/,/^    }$/s@history == history::NOWHERE@history != history::NOWHERE@
parts|push: impulse without the step|/fn give\b/,/^    }$/s@v.mul(size / step)@v.mul(size)@
parts|push: hit at a point of the body|/fn give\b/,/^    }$/s@At::Point(\*point)@At::Own(*point)@
parts|push: hit at a point of the world|/fn give\b/,/^    }$/s@At::Own(\*point)@At::Point(*point)@
parts|push: own torque in the world|/fn give\b/,/^    }$/s@what == push::OWN_TORQUE, v@false, v@
parts|push: own force in the world|/fn give\b/,/^    }$/s@what == push::OWN_FORCE, v@false, v@
parts|push: set force adds|/fn give\b/,/^    }$/s@push::SET_FORCE => set(&mut b.force, v)@push::SET_FORCE => b.add_force(false, v, At::Center)@
parts|push: no limit|/fn give\b/,/^    }$/s@self.cut_force(step);@@
parts|push: object sleeps on|/pub(super) unsafe fn push\b/,/^    }$/s@(\*self.shell).wake();@@
parts|pull: without its mass|/fn xr_rs_ph_part_pull\b/,/^}/s@accel.mul(p.mass.mass)@*accel@
parts|enable: object sleeps on|/fn xr_rs_ph_part_enable\b/,/^}/s@(\*p.shell).wake();@@
parts|hit: of the other bone|/fn xr_rs_ph_part_trace\b/,/^}/s@own.invert().mul_43(&other)@own.mul_43(\&other)@
parts|hit: from the origin|/fn xr_rs_ph_part_trace\b/,/^}/s@point.sub(p.center())@point@
parts|hit: does not strain|/fn xr_rs_ph_part_trace\b/,/^}/s@fractures.hit(.*;$@let _ = (force, fractures);@
parts|hit: strains without the step|/fn xr_rs_ph_part_trace\b/,/^}/s@dir.mul(size / World::step_time())@dir.mul(size)@
parts|hit again: of any shape|/fn hit_again\b/,/^    }$/s@ || xr_rs_ph_geoms_of_bone(&\*self.shapes, geom).is_null()@@
parts|hit again: place|/fn hit_again\b/,/^    }$/s@&point.add(self.center())@\&{ point }@
parts|take over: shapes not moved|/fn take_over\b/,/^    }$/s@xr_rs_ph_geoms_shift(.*;$@let _ = way;@
parts|take over: density for mass|/fn take_over\b/,/^    }$/s@self, mass, false@self, mass, true@
parts|take over: center of the bones|/fn take_over\b/,/^    }$/s@mass, false, &center@mass, false, { let _ = center; null() }@
parts|other object: body stays|/fn belong_to\b/,/^    }$/s@remove_body((\*self.shell).island(), self.body);@@;/fn belong_to\b/,/^    }$/s@add_body((\*shell).island(), self.body);@@
rest|rest: factor to move again|s@WAKE_FACTOR: f32 = 1.5@WAKE_FACTOR: f32 = 1.4@
rest|rest: steps before the long test count|/fn update\b/,/^    }$/s@if counted@if true@
rest|rest: previous place|/fn update\b/,/^    }$/s@self.previous = new;@@
rest|rest: sum stays|/fn take\b/,/^    }$/s@core::mem::replace(&mut self.sum, Vec3::ZERO).magnitude()@self.sum.magnitude()@
rest|rest: start forgets the speed|/fn start\b/,/^    }$/s@previous: speed@previous: place@
rest|rest: limits of the place alone|/fn verdict\b/,/^    }$/s@ && speed < self.limits.speed@@
rest|rest: moves only by its place|/fn verdict\b/,/^    }$/s@ || speed > self.limits.speed \* WAKE_FACTOR@@
rest|rest: another vector for the turn|/fn turn_of\b/,/^}/s@r\[4\]@r[8]@
rest|rest: one at rest is enough|/fn both\b/,/^}/s@b.rests && a.rests@b.rests || a.rests@
rest|rest: both have to move|/fn both\b/,/^}/s@b.moves || a.moves@b.moves \&\& a.moves@
rest|rest: limits of the turn|/fn limit\b/,/^    }$/s@self.turn.limits = limits.turn;@@
rest|rest: steps between tests|/fn limit\b/,/^    }$/s@self.frames = limits.frames;@@
rest|rest: turn not started|/fn start_all\b/,/^    }$/s@self.turn.start(turn_of(body));@@
rest|rest: stays at rest|/fn follow\b/,/^    }$/s@!v.moves@true@
rest|rest: a step twice|/fn step\b/,/^    }$/s@|| self.last_step == world.steps_short@@
rest|rest: sum of too few|/fn step\b/,/^    }$/s@self.count < self.frames@self.count + 1 < self.frames@
rest|rest: without the number of steps|/fn step\b/,/^    }$/s@place \* frames, speed \* frames@place, speed@
rest|rest: sum for the mean|/fn step\b/,/^    }$/s@f.place.take() / frames@f.place.take()@
rest|rest: long test does not count|/fn step\b/,/^    }$/s@self.follow(self.long);@@
rest|rest: with a force|/fn step\b/,/^    }$/s@self.disabled = false;@@
rest|rest: with a torque|/fn step\b/,/^    }$/s@ || torque.dot(torque) > 0.0@@
rest|rest: not in step with the others|/fn step\b/,/^    }$/s@self.count = self.frames.wrapping_add(world.rest_count);@@
rest|between: older for newer|/fn push\b/,/^    }$/s@self.first ^= 1;@@
rest|between: which is older|/fn at\b/,/^    }$/s@self.first as usize + i@self.first as usize + 1 - i@
rest|between: turn|/fn quat_of\b/,/^}/s@w: -q\[0\]@w: q[0]@
rest|between: place now|/unsafe fn place(&mut self)/,/^    }$/s@World::share_of_step()@1.0@
rest|between: turn now|/unsafe fn turn(&mut self)/,/^    }$/s@World::share_of_step()@1.0@
rest|between: reset keeps one turn|/fn reset_turn\b/,/^    }$/s@\[quat_of(self.body); 2\]@[quat_of(self.body), self.turns.all[1]]@
joints|number: below all|s/if axis < -1 {/if axis < -2 {/
joints|number: hinge|s/^        HINGE => 0,/        HINGE => axis,/
joints|number: two axes|s/SLIDER | WHEEL => axis.min(1)/SLIDER | WHEEL => axis.min(0)/
joints|number: three axes|s/CONTROL => axis.min(2)/CONTROL => axis.min(1)/
joints|springs: erp|s/((s \* spring) + damping), 1.0/(s * spring + damping + 1.0), 1.0/
joints|springs: cfm|s/1.0 \/ ((s \* spring) + damping))/1.0 \/ (spring + damping))/
joints|springs: back to a spring|s/(erp \/ cfm \/ self.step,/(erp \/ cfm * self.step,/
joints|springs: back to damping|s/(1.0 - erp) \/ cfm)/(1.0 + erp) \/ cfm)/
joints|springs: soft wheel|s/{ (1.0, 0.0) } else/{ (0.0, 1.0) } else/
joints|springs: limits of a wheel|s/let (erp, cfm) = if j.kind == WHEEL/let (erp, cfm) = if j.kind == HINGE/
joints|springs: suspension|s/if j.kind == WHEEL { (WHEEL_SPRING, WHEEL_DAMPING) }/if false { (WHEEL_SPRING, WHEEL_DAMPING) }/
joints|springs: number of a wheel|s/WHEEL_SPRING: f32 = 20000.0/WHEEL_SPRING: f32 = 20001.0/
joints|springs: wheel's factors|s/if of_joint \&\& j.kind == WHEEL {/if j.kind == WHEEL {/
joints|springs: both numbers|s/self.set(axis, STOP_CFM, cfm);/self.set(axis, STOP_CFM, erp);/
joints|springs: joint of a slider|s/^            _ => self.set(0, CFM, self.cfm),/            _ => (0..2).for_each(|i| self.set(i, CFM, self.cfm)),/
joints|springs: joint of a motor|s/CONTROL => (0..3).for_each(.i. self.set(i, CFM/CONTROL => (0..2).for_each(|i| self.set(i, CFM/
joints|springs: not there yet|/fn xr_rs_ph_joint_springs/,/^}/s/if j.is_active() {/if !j.is_active() {/
joints|motor: which joint of a slider|s/SLIDER if axis == 0 => /SLIDER if axis == 1 => /
joints|motor: second axis of a wheel|s/(\*own.cast::<Wheel>()).set_parameter(parameter + axis as i32 \* NEXT/(*own.cast::<Wheel>()).set_parameter(parameter/
joints|motor: speed is force|s/j.each(axis, .a. a.speed = value);/j.each(axis, |a| a.force = value);/
joints|motor: only the first of all|s/(0..count(self.kind)).for_each(.i. self.set(i, parameter/(0..1).for_each(|i| self.set(i, parameter/
joints|motor: leaving, how much|s/self.set(i, LEAVING, value)/self.set(i, LEAVING, value * 0.5)/
joints|limits: low before high|/unsafe fn hand_on_limits_of/,/^    }/{s/self.set(axis, LOW, low);/self.set(axis, HIGH, high);/;t;s/self.set(axis, HIGH, high);/self.set(axis, LOW, low);/}
joints|limits: second axis of a wheel|s/(WHEEL, 0..=1)/(WHEEL, 0..=0)/
joints|limits: number within its bounds|s/j.hand_on_limits(axis);/j.hand_on_limits(number);/
joints|limits: all axes of a slider|s/(SLIDER, 0..=1) | (CONTROL/(SLIDER, 0..=0) | (CONTROL/
joints|limits: now, wheel|s/if j.kind == HINGE || j.kind == WHEEL { 0 }/if j.kind == HINGE { 0 }/
joints|limits: now, high and low|s/if is_high { HIGH } else { LOW }/if is_high { LOW } else { HIGH }/
joints|set up: not attached|s/^        attach(self.joint, one, two);//
joints|set up: motor not attached|s/^                attach(self.motor, one, two);//
joints|set up: forward|s/if one.is_null() { -axis } else { axis }/if one.is_null() { axis } else { -axis }/
joints|set up: hinge in the right frame|s/\[first.invert(), second, all\]/[first, second, all]/
joints|set up: hinge, NaN|s/if !(self.axes\[axis\].force < 0.0) {/if self.axes[axis].force >= 0.0 {/
joints|set up: which axis of a wheel|s/let set_axis = if i == 0/let set_axis = if i == 1/
joints|set up: anchor's frame|s/place.frames\[self.anchor_frame as usize\]/place.frames[0]/
joints|set up: axis' frame|s/frames\[a.frame as usize\]/frames[0]/
joints|set up: Euler|s/^const EULER: i32 = 1;/const EULER: i32 = 0;/
joints|set up: second axis of three|s/^                    if i != 1 {/                    if true {/
joints|set up: third axis on the first part|s/i as i32, if i == 0 { 1 } else { 2 }/i as i32, 1/
joints|set up: slider's way|s/self.joint.cast(), -x, -y, -z)/self.joint.cast(), x, y, z)/
joints|set up: slider's range is no angle|s/^                self.hand_on_limits_of(0);$/                { let to = self.aim(0, \&place.frames); self.set_range(0, to.low, to.high); }/
joints|set up: slider's motor softness|s/^                self.set(1, CFM, self.cfm);//
joints|set up: range low|/^fn joint_limits/,/^}/s/high -= low + PI;/high -= low - PI;/
joints|set up: range above 0|/^fn joint_limits/,/^}/s/        high -= low;//
joints|set up: range high|/^fn joint_limits/,/^}/s/low -= high - PI;/low -= high;/
joints|set up: range below 0|/^fn joint_limits/,/^}/s/        low -= high;$//
joints|new: axes of a controlled one|s/axes\[1\] = along(1.0, 0.0, 0.0);/axes[1] = along(0.0, 1.0, 0.0);/
joints|new: how many axes|s/if kind == CONTROL { 5 }/if kind == CONTROL { 3 }/
joints|new: limits|s/high: f32::INFINITY,/high: 0.0,/
joints|hold: frame|s/(j.anchor_frame, j.anchor) = (frame,/(_, j.anchor) = (frame,/
joints|aim: frame|s/^    (a.frame, a.direction) = (frame,/    (_, a.direction) = (frame,/
joints|aim: only in the world|s/if frame != WHOLE || /if /
joints|aim: hinge|s/^        (HINGE, _) => dJointSetHingeAxis(.*//
joints|aim: first axis of a wheel|s/(WHEEL, 0) => dJointSetHinge2Axis1(/(WHEEL, 0) => dJointSetHinge2Axis2(/
joints|aim: second axis of a wheel|s/(WHEEL, 1) => dJointSetHinge2Axis2(/(WHEEL, 1) => dJointSetHinge2Axis1(/
joints|aim: controlled|s/axis, 1, x, y, z)/axis, 2, x, y, z)/
joints|ask: limits turned round|s/(-a.high, -a.low)/(-a.low, -a.high)/
joints|ask: motor|s/(\*force, \*speed) = (a.force, a.speed)/(*force, *speed) = (a.speed, a.force)/
joints|ask: axes of a wheel|/fn xr_rs_ph_joint_axis_now/,/^}/s/(WHEEL, 0)/(WHEEL, 1)/
joints|ask: axis of a slider|/fn xr_rs_ph_joint_axis_now/,/^}/s/^        (SLIDER, _) => .*//
joints|ask: angle of a slider|/fn xr_rs_ph_joint_angle(/,/^}/s/(SLIDER, 1) => .*//
joints|ask: angle of a ball|/fn xr_rs_ph_joint_angle(/,/^}/s/^        _ => f32::INFINITY,/        _ => 0.0,/
joints|ask: rate of a wheel|/fn xr_rs_ph_joint_angle_rate/,/^}/s/(WHEEL, 0)/(WHEEL, 1)/
joints|ask: rate of a slider|/fn xr_rs_ph_joint_angle_rate/,/^}/s/^        (SLIDER, 0) => .*//
joints|made: feedback|/unsafe fn make\b/,/^    }$/s/dJointSetFeedback(.*;$/let _ = strength;/
joints|made: feedback of the first|/unsafe fn make\b/,/^    }$/s/if let Some(strength) = &mut (\*own).strength {/if let (Some(strength), true) = (\&mut (*own).strength, joint == self.joint) {/
joints|made: data|/unsafe fn make\b/,/^    }$/s/^            dJointSetData(joint, own.cast());//
joints|made: motor of a slider|s/if self.kind == CONTROL || self.kind == SLIDER {/if self.kind == CONTROL {/
joints|made: pose of the object|/unsafe fn make\b/,/^    }$/s/|shell| \*shell.pose)/|_| Matrix::IDENTITY)/
joints|made: parts as drawn|/unsafe fn make\b/,/^    }$/s/(\*one).pose_now()/*(*one).pose/
joints|made: fixed part|/^unsafe fn body_of/,/^}/s/if (\*part).is(flag::FIXED) {/if false {/
joints|run: motor|/unsafe fn run\b/,/^    }$/s/self.own_joints()/self.own_joints().take(1)/
joints|run: motor of another object|/unsafe fn belong_to\b/,/^    }$/s/self.own_joints()/self.own_joints().take(1)/
joints|run: not told the object|/unsafe fn belong_to\b/,/^    }$/s/^        self.shell = shell;/        if self.shell.is_null() { self.shell = shell; }/
joints|hang on: not run|/unsafe fn hang_on\b/,/^    }$/s/self.run();//
joints|hang on: same part|/unsafe fn hang_on\b/,/^    }$/s/self.parts\[0\] = first;/let _ = first;/
joints|strength: the last one|s/j.strength.get_or_insert_with(|| Box::new(JointStrength::new(force)));/j.strength = Some(Box::new(JointStrength::new(force)));/
fractures|part: the used one leaves too|s/drain(from..to).skip(1)/drain(from..to)/
fractures|lose: from the wrong side|s/SecondFromFirst => mass::sub(&mut f.first, &broken.second)/SecondFromFirst => mass::sub(\&mut f.second, \&broken.second)/
fractures|lose: what stayed|s/FirstFromFirst => mass::sub(&mut f.first, &broken.first)/FirstFromFirst => mass::sub(\&mut f.first, \&broken.second)/
fractures|add: to the other side|s/== NONE { &mut f.second } else { &mut f.first }/== NONE { \&mut f.first } else { \&mut f.second }/
fractures|add: always behind|s/if f.split.end_geom == NONE { &mut f.second } else { &mut f.first }/\&mut f.second/
fractures|loads: any part's shape|s/ && (\*self.shapes).shape(at) == Some(shape)//
fractures|loads: one shape of a contact|s/self.comes_off(split, shapes\[0\]) || //
fractures|loads: the other shape of a contact|s/ || self.comes_off(split, shapes\[1\])//
fractures|loads: place of a contact forgotten|s/at = place;//
fractures|loads: joints of nobody count|s/continue; \/\/ not one of an object/loads.push(Load { force: Vec3::X, at, on_second: 0 });\n                    continue;/; s/Vec3::X/Vec3::new(1.0, 0.0, 0.0)/
fractures|loads: shape after the last|s/(split.start_geom..split.end_geom).contains(&shape)/(split.start_geom..=split.end_geom).contains(\&shape)/
fractures|loads: shape of a joint forgotten|s/on_second: on_second.into()/on_second: (on_second \&\& is_contact(joint)).into()/
fractures|loads: force on the other|s/feedback.force2 } else { feedback.force1/feedback.force1 } else { feedback.force2/
fractures|step: broken stays whole|s/f.is_broken = true;//
fractures|step: strength stays|s/f.strength = broken;//
fractures|step: only the last one counts|s/\*has_breaks |= f.is_broken/*has_breaks = f.is_broken/
fractures|step: hits stay|s/impacts.clear();//
fractures|step: hits always go|s/if !\*has_breaks {/if true {/
fractures|step: broken before|s/s.broken |= breaks;/s.broken = breaks;/
fractures|step: sleeping part breaks|s/if dBodyIsEnabled((\*part).body) == 0 {/if false {/
fractures|step: sleeping part is passed over|/if dBodyIsEnabled((\*part).body) == 0 {/{n;s/break/continue/}
fractures|step: only the last place counts|s/self.has_breaks |= s.broken;/self.has_breaks = s.broken;/
fractures|step: also if blocked|/unsafe fn wake\b/,/^    }$/s/if self.is_blocked {/if false {/
fractures|step: not told in time|/unsafe fn wake\b/,/^    }$/s/self.tune();//
fractures|tune: joints with strength|s/ || (\*own).strength.is_none()/ || true/
fractures|tune: contacts forgotten|s/if is_contact(joint) || own.is_null() || /if !own.is_null() \&\& /
fractures|tune: parts of joints|s/self.list.iter().filter(|s| s.kind == INSIDE)/self.list.iter()/
fractures|pass: joints keep their ends|s/cut.joint(i as u32, .*;$/let _ = (i, strength);/
fractures|pass: new part|s/^        all(&new.parts, true);$//
fractures|pass: number of a joint|s/cut.joint(i as u32,/cut.joint(i as u32 + 1,/
breaking|crack: torque factor|s/TORQUE_FACTOR: f32 = 10_000_000.0/TORQUE_FACTOR: f32 = 9_900_000.0/
breaking|crack: parts swapped for joints|s/let (center, force, torque) = if load.on_second != 0 {/let (center, force, torque) = if load.on_second == 0 {/
breaking|crack: arm from the body, not the part|s/torque.add(to_joint.sub(center).cross(load.force))/torque.add(to_joint.cross(load.force))/
breaking|crack: arm in another order|s/let to_joint = load.at.sub(s.position);/let to_joint = load.at;/; s/to_joint.sub(center)/to_joint.sub(center.add(s.position))/
breaking|crack: twist the other way|s/to_joint.sub(center).cross(load.force)/load.force.cross(to_joint.sub(center))/
breaking|crack: first shape does not count|s/if geom >= s.geoms\[0\]/if geom > s.geoms[0]/
breaking|crack: shape after the last counts|s/geom < s.geoms\[1\]/geom <= s.geoms[1]/
breaking|crack: weapon factor forgotten|s/let force = force.mul(s.weapon_factor);/let force = force;/
breaking|crack: weapon factor for both parts|s/first_force = first_force.add(force);/first_force = first_force.add(force.mul(s.weapon_factor));/
breaking|crack: twist of a hit goes to its part|s/second_torque = second_torque.add(to_first/first_torque = first_torque.add(to_first/
breaking|crack: arm of a hit the other way|s/to_second.sub(point)/point.sub(to_second)/
breaking|crack: arm of a hit on the first part|s/to_first.sub(point)/to_second.sub(point)/
breaking|crack: weight upwards|s/-s.gravity \* s.first.mass/s.gravity * s.first.mass/
breaking|crack: weight of the second part|s/second_force = second_force.add(weight);/second_force = second_force.add(Vec3::new(0.0, -s.gravity * s.second.mass, 0.0));/
breaking|crack: inertia applied correctly|s/        .sub(transform_in_place(&first_inertia/        .sub(transform(\&first_inertia/
breaking|crack: inertia of the second applied correctly|s/transform_in_place(&second_inertia/transform(\&second_inertia/
breaking|crack: inertia of the parts swapped|s/to_world(&s.first.inertia/to_world(\&s.second.inertia/
breaking|crack: inertia not turned|s/let inverse = to_world(s.inverse_inertia, s.rotation);/let inverse = *s.inverse_inertia;/
breaking|crack: turned the other way|s/\[r\[column \* 4\], r\[column \* 4 + 1\], r\[column \* 4 + 2\]\]/[r[column], r[column + 4], r[column + 8]]/
breaking|crack: sum in another order|s/    a\[0\] \* b\[0\] + a\[1\] \* b\[1\] + a\[2\] \* b\[2\]/    a[0] * b[0] + (a[1] * b[1] + a[2] * b[2])/
breaking|crack: twist at the limit|s/if twist.magnitude() \* s.common_factor > old.torque/if twist.magnitude() * s.common_factor >= old.torque/
breaking|crack: twist held against force|s/> old.torque \* TORQUE_FACTOR/> old.force * TORQUE_FACTOR/
breaking|crack: torque not stored|s/torque: second_torque.y/torque: old.torque/
breaking|crack: torque z of the first part|s/torque_z: second_torque.z/torque_z: first_torque.z/
breaking|crack: masses swapped|s/first_force.mul(s.second.mass).sub(second_force.mul(s.first.mass))/first_force.mul(s.first.mass).sub(second_force.mul(s.second.mass))/
breaking|crack: divides by the mass|s/.mul(1.0 \/ s.mass);/.div(s.mass);/
breaking|crack: pull without the factor|s/let pull = pull.magnitude() \* s.common_factor;/let pull = pull.magnitude();/
breaking|crack: pull at the limit|s/if old.force < pull {/if old.force <= pull {/
breaking|crack: NaN breaks|s/if old.force < pull {/if !(old.force >= pull) {/
breaking|crack: force not scaled|s/return broken(second_force.mul(pull \/ old.force));/return broken(second_force);/
breaking|crack: force scaled in another order|s/second_force.mul(pull \/ old.force)/second_force.mul(pull).div(old.force)/
breaking|joint: multiplies|s/sqr_strength \/ common_factor/sqr_strength * common_factor/
breaking|joint: at the limit|s/v\[2\]\]) > limit/v[2]]) >= limit/
breaking|joint: fourth number counts|s/dot(v, \[v\[0\], v\[1\], v\[2\]\])/dot(v, [v[0], v[1], v[3]])/
breaking|joint: torques forgotten|s/.into_iter().any(|v| dot/.into_iter().step_by(2).any(|v| dot/
breaking|part: first shape counts|s/if split.end_geom > begin {/if split.end_geom >= begin {/
breaking|part: gone from the start|s/let gone = end.wrapping_sub(begin);/let gone = end;/
breaking|part: next part goes along|s/f.split.start_geom < end)/f.split.start_geom <= end)/
breaking|part: end not moved|s/        down(\&mut split.end_geom, by);//
breaking|part: moves by what is gone|s/if i < to { begin } else { gone }/gone/
breaking|part: the rest not moved|s/if i < to { begin } else { gone }/if i < to { begin } else { 0 }/
breaking|mass: same end|s/if broken.end_geom <= other.end_geom {/if broken.end_geom < other.end_geom {/
breaking|mass: right behind|s/} else if broken.start_geom >= other.end_geom {/} else if broken.start_geom > other.end_geom {/
breaking|mass: around with the same end|s/} else if broken.end_geom >= other.end_geom {/} else if broken.end_geom > other.end_geom {/
breaking|mass: right before|s/} else if broken.end_geom <= other.start_geom {/} else if broken.end_geom < other.start_geom {/
breaking|cut: moved by all bodies|s/self.start_element.wrapping_sub(self.new_elements)/self.start_element/
breaking|cut: broken joint forgotten|s/self.start_joint.wrapping_add(self.lost_joints)/self.start_joint/
breaking|cut: first body stays|s/if i < self.start_element as u32 => Place::Before/if i <= self.start_element as u32 => Place::Before/
breaking|cut: body after the last leaves|s/if i >= self.end_element as u32 => Place::After/if i > self.end_element as u32 => Place::After/
breaking|cut: new bodies as after|s/            _ => Place::Leaves,/            None => Place::After, _ => Place::Leaves,/
breaking|cut: end of bodies at the cut|s/if place != Place::Before || \*n >= self.end_element {/if place != Place::Before || *n > self.end_element {/
breaking|cut: end of joints at the cut|s/if place != Place::Before || \*n >= self.end_joint {/if place != Place::Before || *n > self.end_joint {/
breaking|cut: all before moved|s/if place != Place::Before || \*n >= self.end_joint {/if true {/
breaking|cut: joint before, body at the cut|s/            if \*end_element >= self.end_element {/            if *end_element > self.end_element {/
breaking|cut: joint before, joint at the cut|s/            if \*end_joint >= self.end_joint {/            if *end_joint > self.end_joint {/
breaking|cut: joint after, body at the cut|s/            if \*end_element > self.end_element {/            if *end_element >= self.end_element {/
breaking|cut: joint after, joint at the cut|s/            if \*end_joint > self.end_joint {/            if *end_joint >= self.end_joint {/
breaking|cut: no joints before|s/if self.start_joint != NONE \&\& joint < self.start_joint as u32 {/if joint < self.start_joint as u32 {/
breaking|cut: no joints leave|s/else if self.end_joint != NONE \&\& joint < self.end_joint as u32 {/else if joint < self.end_joint as u32 {/
breaking|places: kinds swapped|s/            if s.kind == INSIDE {/            if s.kind != INSIDE {/
breaking|places: no body reaches|s/s.element != NONE \&\& s.element >= element/s.element >= element/
breaking|places: no joint reaches|s/s.joint != NONE \&\& s.joint >= joint/s.joint >= joint/
breaking|places: right behind|s/s.joint >= joint$/s.joint > joint/
breaking|places: no body moved|s/            if s.element != NONE {/            if true {/
breaking|places: no joint moved|s/            if s.joint != NONE {/            if true {/
breaking|places: before, body at the cut|s/s.element > self.end_element {/s.element >= self.end_element {/
breaking|places: before, joint at the cut|s/s.joint > self.end_joint {/s.joint >= self.end_joint {/
breaking|places: before, no joint|s/if s.joint != NONE \&\& s.joint > self.end_joint/if s.joint > self.end_joint/
breaking|places: leaving by what is gone|s/both_down(\&mut list\[i\], self.passed_elements(), self.passed_joints());/both_down(\&mut list[i], self.gone_elements(), self.passed_joints());/
breaking|places: rest by what is passed|s/both_down(s, self.gone_elements(), self.gone_joints());/both_down(s, self.gone_elements(), self.passed_joints());/
breaking|parts: empty run|s/if gone\[0\] == gone\[1\] || from == \*to/if from == *to/
breaking|parts: nothing left|s/|| from == \*to ||/||/
breaking|parts: right behind|s/\*to <= gone\[0\]/*to < gone[0]/
breaking|parts: open end|s/ || \*to == NONE {/ {/
breaking|parts: overlap before|s/if gone\[0\] < from || /if /
breaking|parts: overlap behind|s/ || gone\[1\] > \*to {/ {/
breaking|parts: only the next one|s/in \&mut parts\[i + 1..\] {/in parts[i + 1..].iter_mut().take(1) {/
breaking|parts: joints forgotten|s/leave_run(split.start_joint, \&mut split.end_joint, \[gone.start_joint, gone.end_joint\])/true/
breaking|parts: as it was before|s/let gone = parts\[i\].split;/let gone = originals[i];/; s/^    for i in 0..parts.len() {/    let originals: Vec<Split> = parts.iter().map(|p| p.split).collect();\n&/
shells|shares: which first|s/if divide_first {/if !divide_first {/
shells|shares: sum|/^fn share/,/^}/s/fold(0.0, .sum, part. sum + part)/fold(1.0, |sum, part| sum + part)/
shells|shares: whole|s/\*part \/ sum \* whole/*part \/ sum/
shells|place: not of the root|/fn follow_root\b/,/^    }$/s/self.parts\[0\]/self.parts[self.parts.len() - 1]/
shells|place: order|/fn follow_root\b/,/^    }$/s/(\*(\*self.parts\[0\]).pose).mul_43(&self.object_in_root)/self.object_in_root.mul_43(\&*(*self.parts[0]).pose)/
shells|place: not kept|/fn follow_root\b/,/^    }$/s/^        \*self.pose = pose;//
shells|place: parts as drawn|/unsafe fn now\b/,/^    }$/s/\*part.pose = part.pose_now()/()/
shells|place: pose of the object|/fn xr_rs_ph_shell_place\b/,/^}/s/^    \*s.pose = \*pose;//
shells|place: object stays|/fn xr_rs_ph_shell_place\b/,/^}/s/^    s.moved();//
shells|move to: order|/fn xr_rs_ph_shell_move_to\b/,/^}/s/pose.mul(&s.now().invert())/s.now().invert().mul(pose)/
shells|move to: history|/fn xr_rs_ph_shell_move_to\b/,/^}/s/WHERE_IT_IS/NOWHERE/
shells|volume: of the last time|/unsafe fn volume\b/,/^    }$/s/xr_rs_ph_geoms_find_volume(.*;$//
shells|set mass: volume of the last time|/fn xr_rs_ph_shell_set_mass\b/,/^}/s/if !evenly {/if false {/
shells|set mass: evenly|/fn xr_rs_ph_shell_set_mass\b/,/^}/s/mass \/ s.parts.len() as f32/mass/
shells|smooth: number of parts|/fn xr_rs_ph_shell_smooth_masses\b/,/^}/s/k \/ s.parts.len() as f32/k/
shells|push: object that is not there|/fn xr_rs_ph_shell_push\b/,/^}/s/if !s.is(flag::ACTIVE) {/if false {/
shells|pull: number of parts|/fn xr_rs_ph_shell_pull\b/,/^}/s/accel.mul(s.parts.len() as f32)/*accel/
shells|hit: the last part|/fn xr_rs_ph_shell_hit\b/,/^}/s/&\*s.parts\[0\]/\&*s.parts[s.parts.len() - 1]/
shells|disable: shapes keep what is near|/unsafe fn lie_down\b/,/^    }$/s/self.forget_near();//
shells|disable: parts stay awake|/unsafe fn lie_down\b/,/^    }$/s/self.each(|part| xr_rs_ph_part_sleep(part));//
shells|tune: nothing slows down|/unsafe fn tune\b/,/^    }$/s/xr_rs_ph_slow_down(part.body);//
shells|step: sleeps with one part|/unsafe fn after_step\b/,/^    }$/{s/let mut sleeps = true;/let mut sleeps = false;/;s/!part.body.is_null() \&\& dBodyIsEnabled(part.body) != 0/dBodyIsEnabled(part.body) == 0/;s/sleeps = false;$/sleeps = true;/}
shells|step: not lately asleep|/unsafe fn after_step\b/,/^    }$/s/become_recent(self.object);//
shells|step: falls on|/unsafe fn after_step\b/,/^    }$/s/if (\*root).pos\[1\] < .*{/if false {/
shells|frame: stays activating|/fn xr_rs_ph_shell_frame\b/,/^}/s/s.flags &= !flag::ACTIVATING;//
shells|frame: pose of the object|/fn xr_rs_ph_shell_frame\b/,/^}/s/^        \*s.pose = .*;$//
shells|scale: again|/fn xr_rs_ph_shell_scale\b/,/^}/s/^    s.scale = \*scale;//
shells|scale: always|/fn xr_rs_ph_shell_scale\b/,/^}/s/before.x == scale.x \&\& //
shells|reach: only the last part|/fn xr_rs_ph_shell_reach\b/,/^}/s/if \*high < h {/if true {/
shells|nearest: last of equals|s/if distance < least {/if distance <= least {/
shells|nearest: least|s/(nearest, least) = (part.face, distance)/nearest = part.face/
shells|nearest: from|s/place.sub(\*point).magnitude()/place.magnitude()/
shells|nearest: any|s/if may.is_some_and(.*{/if false {/
shells|block: goes on|/fn xr_rs_ph_shell_block_breaking\b/,/^}/s/places.sleep();//
shells|block: stays|/fn xr_rs_ph_shell_block_breaking\b/,/^}/s/places.wake();//
shells|block: wakes what sleeps|/fn xr_rs_ph_shell_block_breaking\b/,/^}/s/else if (\*s.object).is_awake() {/else {/
bones|moved: always as if it had just begun|/fn xr_rs_ph_bone_moved\b/,/^}/s/if part.is(part_flag::ACTIVATING) {/if true {/
bones|moved: stays new|/fn xr_rs_ph_bone_moved\b/,/^}/s/part.set_flag(part_flag::ACTIVATING, false);//
bones|moved: any part is the root|/fn xr_rs_ph_bone_moved\b/,/^}/s/if !part.is(part_flag::HAS_PARENT) {/if true {/
bones|moved: animation goes on|/fn xr_rs_ph_bone_moved\b/,/^}/s/Instance::set_overwrite(bone, true);//
bones|moved: no size|/fn xr_rs_ph_bone_moved\b/,/^}/s/pose = pose.mul_43(&Matrix::scale(scale));//
bones|moved: size first|/fn xr_rs_ph_bone_moved\b/,/^}/s/pose.mul_43(&Matrix::scale(scale))/Matrix::scale(scale).mul_43(\&pose)/
bones|to bone: at the bone|/unsafe fn to_bone\b/,/^    }$/s/(\*(\*self.shell).pose).mul_43(bone)/*bone/
bones|to bone: does not jump|/unsafe fn to_bone\b/,/^    }$/s/self.jump();//
bones|animation: from the bone alone|/unsafe fn follow_animation\b/,/^    }$/s/if Instance::calls(bone).is_some() {/if false {/
bones|animation: always asked|/unsafe fn follow_animation\b/,/^    }$/s/if Instance::calls(bone).is_some() {/if true {/
bones|animation: place of the shell|/unsafe fn follow_animation\b/,/^    }$/s/(holders().pose)((\*self.shapes).holder.cast())/shell.pose/
bones|bone: hidden as it is|/unsafe fn bone(&self, id: u16, which: Pose) -> Option<Matrix> {/,/^    }$/s/Pose::Known if !bones.is_seen(id) => .*$//
bones|bone: bind of the others first|/unsafe fn bone(&self, id: u16, which: Pose) -> Option<Matrix> {/,/^    }$/s/way.iter().rev()/way.iter()/
bones|root: way back|/unsafe fn root_is_at\b/,/^    }$/s/bone.invert()/*bone/
bones|root: stays activating|/unsafe fn root_is_at\b/,/^    }$/s/self.flags &= !flag::ACTIVATING;//
bones|tell: others are not told|/unsafe fn tell_bones\b/,/^    }$/s/for id in 0..bones.count()/for id in 0..0/
bones|tell: also what is hidden|/unsafe fn tell_bones\b/,/^    }$/s/above.filter(|_| bones.is_seen(id))/above/
bones|tell: parts are told again|/unsafe fn tell_bones\b/,/^    }$/s/if Instance::calls(bone).is_some() .*{/if false {/
bones|leave: only the root|/unsafe fn leave_bones\b/,/^    }$/s/left.extend(bones.below(id));//
bones|leave: what is not ours|/unsafe fn leave_bones\b/,/^    }$/s/if (\*bone).callback_type() == PHYSICS {/if true {/
bones|branch: all bones|/unsafe fn tell_branch\b/,/^    }$/s/if mask >> (id \& 63) \& 1 != 0 {/if true {/
bones|branch: each bone has a part|/unsafe fn tell_branch\b/,/^    }$/s/if above != NONE \&\& .*{/if false {/
bones|branch: animation goes on|/unsafe fn tell_branch\b/,/^    }$/s/(\*part).face, true)/(*part).face, false)/
bones|element: that of the bones never|/unsafe fn element(/,/^    }$/s/if self.is(flag::ACTIVE) {/if false {/
bones|element: of a bone that has none|/unsafe fn element(/,/^    }$/s/if follows_part(bone) {/if true {/
bones|element above: only its own|/fn xr_rs_ph_shell_element_above\b/,/^}/s/bones.up(id)/bones.up(id).take(1)/
bones|built: hidden too|/fn xr_rs_ph_shell_built\b/,/^}/s/ || !bones.is_seen(id)//
bones|built: only its own|/fn xr_rs_ph_shell_built\b/,/^}/s/bones.up(id)/bones.up(id).take(1)/
bones|hold: animation goes on|/fn xr_rs_ph_shell_hold_bones\b/,/^}/s/s.each(.*;$//
bones|hold: not told|/fn xr_rs_ph_shell_hold_bones\b/,/^}/s/s.tell_bones();//
bones|hold: they are left|/fn xr_rs_ph_shell_hold_bones\b/,/^}/s/s.leave_bones();//
bones|forget: what is not ours|/fn xr_rs_ph_part_forget_bone\b/,/^}/s/if (\*bone).callback_type() == PHYSICS {/if true {/
bones|to bones: history|/fn xr_rs_ph_shell_to_bones\b/,/^}/s/part.to_bone(&bone, history)/part.to_bone(\&bone, 0)/
bones|follow: in time if one is|/fn xr_rs_ph_shell_follow\b/,/^}/s/in_time \&= part/in_time = part/
bones|trace: what does not run|/fn xr_rs_ph_shell_trace\b/,/^}/s/if !s.is(flag::ACTIVE) {/if false {/
bones|trace: sleeps on|/fn xr_rs_ph_shell_trace\b/,/^}/s/s.wake();//
bones|trace: always the root|/fn xr_rs_ph_shell_trace\b/,/^}/s/(part_of(element), id)/(s.parts[0], id)/
bones|hit: never explodes|/fn xr_rs_ph_shell_get_hit\b/,/^}/s/} else if explodes {/} else if false {/
splitting|bones: only the first|/fn mass_of_bones\b/,/^    }$/s/0..(\*self.shapes).count()/0..1/
splitting|bones: center|/fn mass_of_bones\b/,/^    }$/s/bone.center.mul(bone.mass)/bone.center/
splitting|split part: masses stay|/fn split_at\b/,/^    }$/s/^        fractures.lose_mass(at);//
splitting|split part: way|/fn split_at\b/,/^    }$/s/bone(split.bone).invert().mul_43(&bone(self.bone_id()))/bone(self.bone_id()).invert().mul_43(\&bone(split.bone))/
splitting|split part: density of what is left|/fn split_at\b/,/^    }$/s/self.mass.mass \/ (\*self.shapes).volume/1000.0/
splitting|split part: pose|/fn split_at\b/,/^    }$/s/xr_rs_ph_part_set_pose(new, &pose,/xr_rs_ph_part_set_pose(new, \&{ let _ = pose; own },/
splitting|split part: no hits|/fn split_at\b/,/^    }$/s/^            new.hit_again(hit);/            let _ = hit;/
splitting|split part: fractures stay|/^    unsafe fn split(&mut self)/,/^    }$/s/if (\*self.fractures).list.is_empty() {/if false {/
splitting|new: collides with the old|/unsafe fn found\b/,/^    }$/s/(\*new.object).join_group_of(&\*self.object);//
splitting|new: leads to the old|/unsafe fn activate(&mut self)/,/^    }$/s/for &part in &self.parts {/for \&part in \&self.parts[1..] {/
splitting|new: asleep|/unsafe fn activate(&mut self)/,/^    }$/s/^        self.wake();//
splitting|new: place in the root|/unsafe fn activate(&mut self)/,/^    }$/s/self.object_in_root = Matrix::IDENTITY;//
splitting|new: known to the game|/unsafe fn activate(&mut self)/,/^    }$/s/self.enter();//
splitting|pass: root of the new|/unsafe fn pass_parts\b/,/^    }$/s/if i == 0 {/if false {/
splitting|pass: space|/unsafe fn pass_parts\b/,/^    }$/{s/dSpaceRemove(.*;$//;s/dSpaceAdd(.*;$//}
splitting|callbacks: go on|/unsafe fn forget_callbacks\b/,/^    }$/s/xr_rs_ph_geoms_set_object_contact(.*;$/let _ = part;/
splitting|callbacks: object of the game|/unsafe fn belong_to_nobody\b/,/^    }$/s/xr_rs_ph_geoms_set_ref_object(.*;$/let _ = part;/
splitting|joint: goes along|/unsafe fn split_joint\b/,/^    }$/s/self.pass_joints(start_joint + 1, end_joint, new);/self.pass_joints(start_joint + 1, end_joint.max(start_joint + 2) - 1, new);/
splitting|joint: bone|/unsafe fn split_joint\b/,/^    }$/s/(joint.bone,/(joint.bone + 1,/
splitting|part: joints of others|/unsafe fn split_part\b/,/^    }$/s/if joint.parts\[0\] != source {/if false {/
splitting|part: joints as they are|/unsafe fn split_part\b/,/^    }$/s/xr_rs_ph_part_set_pose(second, .*;$//
splitting|part: stays in the model|/unsafe fn split_part\b/,/^    }$/s/dBodySetPosition(body, x, y, z);/let _ = (x, y, z);/
splitting|part: stays turned|/unsafe fn split_part\b/,/^    }$/s/dBodySetQuaternion(body, &turn);/let _ = turn;/
splitting|part: breaks no more|/unsafe fn split_part\b/,/^    }$/s/if !part.fractures.is_null() {/if false {/
splitting|part: poses of the model|/unsafe fn activate_new\b/,/^    }$/s/if !part.is_active() {/if false {/
splitting|process: from the front|/fn xr_rs_ph_shell_split\b/,/^}/s/while let Some(at) = last_broken(&(\*s.places).list, before, |place| place.broken) {/while let Some(at) = { let _ = before; (*s.places).list.iter().position(|place| place.broken) } {/
splitting|process: what comes off next|/fn xr_rs_ph_shell_split\b/,/^}/s/&off\[i + 1..\]/\&off[off.len().max(i)..]/
splitting|process: place stays|/fn xr_rs_ph_shell_split\b/,/^}/s/^            places.list.remove(at);/            places.list[at].broken = false;/
splitting|process: broken again|/fn xr_rs_ph_shell_split\b/,/^}/s/places.list\[at\].broken = false;//
splitting|process: stays broken|/fn xr_rs_ph_shell_split\b/,/^}/s/(\*s.places).has_breaks = false;//
splitting|process: can break for ever|/fn xr_rs_ph_shell_split\b/,/^}/s/if (\*s.places).list.is_empty() {/if false {/
parts|build: one without shapes is not fixed|/unsafe fn build\b/,/^    }$/s@xr_rs_ph_part_fix(self);@@
parts|activate: asleep is ignored|/unsafe fn activate\b/,/^    }$/s@if sleeps@if false@
parts|activate: is not activating|/unsafe fn activate\b/,/^    }$/s@ | flag::ACTIVATING@@
parts|start: speed forgotten|/unsafe fn start\b/,/^    }$/s@set(&mut self.body().speed, speed);@@
parts|start: turn forgotten|/unsafe fn start\b/,/^    }$/s@set(&mut self.body().turn, turn);@@
parts|start: not in the world|/unsafe fn start\b/,/^    }$/s@xr_rs_ph_part_enter(self);@@
parts|prepare: twice|/unsafe fn prepare\b/,/^    }$/s@if self.is_active()@if false@
parts|prepare: asleep is ignored|/unsafe fn prepare\b/,/^    }$/s@self.activate(sleeps)@self.activate(false)@
parts|end: still active|/fn xr_rs_ph_part_destroy/,/^}/s@p.flags &= .*;@@
parts|fix: size|/fn fix_body/,/^}/s@mass::sphere(1.0, 10_000.0)@mass::sphere(1.0, 20_000.0)@
parts|add mass: break points not told|/fn add_bone_mass/,/^    }$/s@fractures.add_mass(&more);@let _ = fractures;@
shells|push: 0 pushes too|/fn xr_rs_ph_shell_push_by/,/^}/s/if let Some(push) = Push::of(Vec3::new(x, y, z))/let v = Vec3::new(x, y, z); let push = Push { dir: v.mul(1.0 \/ v.magnitude()), size: v.magnitude() };/
shells|start: is not shown|/unsafe fn start_showing/,/^    }$/s/if !(\*self.object).is_awake()/if false/
shells|start: always shown|/unsafe fn start_showing/,/^    }$/s/if !(\*self.object).is_awake()/if true/
shells|start: always awake|/unsafe fn begin/,/^    }$/s/if !sleeps/if true/
shells|start: joints do not run|/unsafe fn start_joints/,/^    }$/s/(\*joint).run();//
shells|start: parts at its own place|/unsafe fn start_parts/,/^    }$/s/&(\*self.pose).mul_43(&\*part.pose)/\&*self.pose/
shells|start: parts never sleep|/unsafe fn start_parts/,/^    }$/s/Vec3::ZERO, sleeps)/Vec3::ZERO, false)/
shells|start: one with speeds sleeps|/fn xr_rs_ph_shell_start(/,/^}/s/\*speed, \*turn, false/*speed, *turn, sleeps/
shells|start: twice|/fn xr_rs_ph_shell_start(/,/^}/s/if s.is(flag::ACTIVE)/if false/
shells|start: bones not told|/fn xr_rs_ph_shell_start(/,/^}/s/s.tell_bones();//
shells|start: not in the space|/fn xr_rs_ph_shell_start(/,/^}/s/s.enter();//
shells|start: is not activating|/fn xr_rs_ph_shell_start(/,/^}/s/ | flag::ACTIVATING//
shells|start: place kept|/fn xr_rs_ph_shell_start(/,/^}/s/\*s.pose = \*pose;//
shells|start moving: place of now stays|/fn xr_rs_ph_shell_start_moving/,/^}/s/^    \*s.pose = \*from;$/X&/;s/^X.*$//
shells|start moving: not moved|/fn xr_rs_ph_shell_start_moving/,/^}/s/xr_rs_ph_shell_move(s, .*;//
shells|start moving: moved the other way|/fn xr_rs_ph_shell_start_moving/,/^}/s/from.mul_43(&now.invert())/now.mul_43(\&from.invert())/
shells|start moving: no speed|/fn xr_rs_ph_shell_start_moving/,/^}/s/xr_rs_ph_shell_set_speed(s.*;//
shells|start moving: speed back|/fn xr_rs_ph_shell_start_moving/,/^}/s/to.c.sub(from.c)/from.c.sub(to.c)/
shells|start moving: bones not told|/fn xr_rs_ph_shell_start_moving/,/^}/s/s.tell_bones();//
shells|start here: bones not told|/fn xr_rs_ph_shell_start_here/,/^}/s/if tells_bones/if false/
shells|start here: bones told|/fn xr_rs_ph_shell_start_here/,/^}/s/if tells_bones/if true/
shells|start here: asleep is ignored|/fn xr_rs_ph_shell_start_here/,/^}/s/s.begin(sleeps)/s.begin(false)/
shells|prepare: parts do not sleep|/fn xr_rs_ph_shell_prepare/,/^}/s/part.prepare(sleeps)/part.prepare(false)/
shells|prepare: is not activating|/fn xr_rs_ph_shell_prepare/,/^}/s/ | flag::ACTIVATING//
shells|run: is not shown|/fn xr_rs_ph_shell_run/,/^}/s/s.start_showing();//
shells|run: does not wake|/fn xr_rs_ph_shell_run/,/^}/s/s.wake();//
shells|run: places forgotten|/fn xr_rs_ph_shell_run/,/^}/s/&(\*s.pose).mul(&\*part.pose)/\&*part.pose/
shells|run: joints do not run|/fn xr_rs_ph_shell_run/,/^}/s/s.joints.iter().*;//
shells|leave: joints stay|/fn xr_rs_ph_shell_leave/,/^}/s/s.joints.iter().*;//
shells|leave: still active|/fn xr_rs_ph_shell_leave/,/^}/s/s.flags &= .*;//
shells|explosion: does not wake|/fn xr_rs_ph_shell_explode/,/^}/s/s.wake();//
shells|explosion: on many parts|/fn xr_rs_ph_shell_explode/,/^}/s/\.sqrt()\.sqrt()/.sqrt()/
shells|explosion: on many shapes|/fn xr_rs_ph_shell_explode/,/^}/s@ / count as f32@@
shells|explosion: once for each part|/fn xr_rs_ph_shell_explode/,/^}/s/for i in 0\.\.count/for i in 0..count.min(1)/
shells|explosion: bone of the first shape|/fn xr_rs_ph_shell_explode/,/^}/s/\.bone(i)/.bone(0)/
rules|explosion: numbers for a way|s/let z = random\.rand_f_max(PI);/let z = random.rand_f_max(PI_MUL_2);/
rules|explosion: far away|s/way\.mul(0\.5)\.add(self\.dir)/way.add(self.dir)/
rules|explosion: right there|s/!is_zero(self\.at\.magnitude(), EPS_L)/false/
rules|explosion: place|s/(place, way.normalize_safe())/(place.mul(0.5), way.normalize_safe())/
rules|push: direction|s/dir: v\.mul(1\.0 \/ size)/dir: v/
joints|made: does not say so|/unsafe fn make\b/,/^    }$/s/\*self.shows_active = true;//
building|bone: without a shape is a part|s/(true, false, _) => Becomes::Nothing/(true, false, _) => Becomes::NewPart/
building|bone: fixed one is a part|s/(true, true, true) => Becomes::ShapeOfRoot/(true, true, true) => Becomes::NewPart/
building|bone: one without a shape breaks|s/ && (has_shape || !is_rigid);/;/
building|bone: none breaks|s/let breaks = .*;/let breaks = false;/
building|bone: shapes without physics|s/ && !shape.is_no_physics()//
building|bone: pose the other way|s/let pose = parent.mul_43(&bone.bind);/let pose = bone.bind.mul_43(parent);/
building|unseen: its children too|/if !bones.is_seen(id) {/,/^        }$/s/bones.below(id)/bones.below(id).take(0)/
building|unseen: place forgotten|/if !bones.is_seen(id) {/,/^        }$/s/child, &pose, number/child, parent, number/
building|shape: place in the world|s/let offset = (\*root.pose).invert().mul_43(&pose);/let offset = pose;/
building|break point: first part|s/start_element: self.part_count(),/start_element: self.part_count() - 1,/
building|break point: first joint|s/start_joint: self.joint_count(),/start_joint: 0,/
building|break point: first shape|s/start_geom: (\*root.shapes).count(),/start_geom: 0,/
building|break point: whose bone|s/bone: id,$/bone: 0,/
building|break point: mass of all|s/first: root.mass,/first: NO_MASS,/
building|break point: place|s/position: offset.c,/position: pose.c,/
building|break point: force|s/force: data.break_force,/force: data.break_torque,/
building|break point: torque|s/torque: data.break_torque,/torque: data.break_force,/
building|break point: mass that leaves|s/super::ode::mass::add(&mut new.second, &more);/let _ = more;/
building|break point: ends|s/= (end_geom, parts, joints);/= (end_geom, parts - 1, joints);/
building|break point: last shape|s/= (end_geom, parts, joints);/= (end_geom - 1, parts, joints);/
building|break point: last joint|s/= (end_geom, parts, joints);/= (end_geom, parts, 0);/
building|break point: joint of its part|s/joint: number.wrapping_sub(1) };/joint: number };/
building|break point: part|s/kind: INSIDE, element: number,/kind: INSIDE, element: number + 1,/
building|break point: behind|s/self.places().list.insert(place, at);/{ let _ = place; self.places().list.push(at); }/
building|part: material|s/xr_rs_ph_geoms_set_material(&mut \*new.shapes, bone.material);//
building|part: is the first|s/new.set_flag(part_flag::HAS_PARENT, .*;/new.set_flag(part_flag::HAS_PARENT, false);/
building|part: mass|s/xr_rs_ph_part_weigh(new, bone.mass, false,/xr_rs_ph_part_weigh(new, bone.mass, true,/
building|part: place|s/\*new.pose = pose;/*new.pose = bone.bind;/
building|joint: whose bone|s/j.bone = id;/j.bone = id + 1;/
building|joint: at which shape|s/^                    j.find_shape();//
building|joint: which shape|s/fractures.list.last()/fractures.list.first()/
building|joint: breaks at another|s/joint: self.joint_count() - 1 };/joint: self.joint_count() };/
building|joint: strength|s/set_breakable(j, data.break_force)/set_breakable(j, data.break_torque)/
building|joint: ends|s/(strength.end_element, strength.end_joint) = (parts, joints);/(strength.end_element, strength.end_joint) = (parts, joints + 1);/
building|joint: last part|s/(strength.end_element, strength.end_joint) = (parts, joints);/(strength.end_element, strength.end_joint) = (parts - 1, joints);/
building|joint: springs|s/xr_rs_ph_joint_springs(j, self.data.spring,/xr_rs_ph_joint_springs(j, 1.0,/
building|joint: anchor|s/xr_rs_ph_joint_hold(j, SECOND,/xr_rs_ph_joint_hold(j, 0,/
building|joint: limits|s/self.bone.low\[which\], self.bone.high\[which\]/self.data.limits[which].low, self.data.limits[which].high/
building|joint: springs of an axis|s/xr_rs_ph_joint_axis_springs(j, limit.spring, limit.damping, axis/xr_rs_ph_joint_axis_springs(j, limit.damping, limit.spring, axis/
building|joint: stuck|s/similar(limit.low, limit.high, EPS)/limit.low == limit.high/
building|joint: turns around x|s/\[false, true, true\] => 0,/[false, true, true] => 1,/
building|joint: turns around y|s/\[true, false, true\] => 1,/[true, false, true] => 2,/
building|joint: turns around z|s/\[true, true, _\] => 2,/[true, true, _] => 0,/
building|joint: y stuck|s/\[false, true, _\] => \[2, 1, 0\]/[false, true, _] => [2, 0, 1]/
building|joint: z stuck|s/\[false, false, true\] => \[0, 2, 1\]/[false, false, true] => [2, 0, 1]/
building|joint: free|s/_ => \[2, 0, 1\]/_ => [2, 1, 0]/
building|joint: second axis given|s/self.aim(j, AXES\[limits\[2\]\], 2);/self.aim(j, AXES[limits[1]], 1); self.aim(j, AXES[limits[2]], 2);/
building|joint: axis of a hinge|s/self.aim(j, AXES\[around\], 0);//
building|joint: axle of a wheel|s/self.aim(j, AXES\[2\], 1);//
building|joint: wheel's limit|s/^                self.limit(j, 0, 0);//
building|joint: slider's range|s/xr_rs_ph_joint_limits(j, slides.low, slides.high, 0);//
building|joint: slider's springs|s/xr_rs_ph_joint_axis_springs(j, slides.spring.*;//
building|joint: slider's turn|s/^                self.limit(j, 1, 1);//
building|joint: friction|s/xr_rs_ph_joint_motor(j, false, self.data.friction, -1);//
building|shape: whose bone|s/(\*last).belong_to_bone(id, &shape);//
building|shape: every bone|s/^            if has_shape {$/            if true {/
building|shape: the last one of a bone|s/self.places().shapes.entry(id).or_insert(last);/self.places().shapes.insert(id, last);/
building|children: at the root|s/self.add_bone(bones, part, child/self.add_bone(bones, root, child/
building|made: keeps strengths|s/^            (\*joint).strength = None;/            let _ = joint;/
building|made: always can break|s/if s.places().list.is_empty()/if false/
animating|hold: not to its body|s/dJointAttach(joint.cast(), (\*part).body, null_mut());/let _ = (*part).body;/
animating|hold: not where it is|s/^    dJointSetFixed(joint);//
animating|hold: not in the island|s/^    add_joint(.*;//
animating|free: every joint|s/^        i += 1;//
animating|free: none|s/while i < shell.joints.len()/while i < 0/
animating|move: from the middle of the world|s/a.start.mul_43((\*bone).transform())/*(*bone).transform()/
animating|move: turn forgotten|s/let turn = .*;/let turn = [1.0, 0.0, 0.0, 0.0];/
animating|move: mass center forgotten|s/mass_center_at(&pose)/mass_center_at(\&Matrix::IDENTITY)/
animating|end: joint stays|s/^        remove_joint(.*;//
shells|told: always|/unsafe fn moves\b/,/^    }$/s/ \&\& (\*s).news > 0//
shells|told: twice|/unsafe fn moves\b/,/^    }$/s/(\*s).news = 0;//
shells|told: rest forgotten|/unsafe fn moves\b/,/^    }$/s/(\*s).news.wrapping_sub(1)/(*s).news/
shells|told: rest again and again|/fn xr_rs_ph_shell_shown\b/,/^}/s/(\*s).news = 0;//
shells|asleep: holder not told|/unsafe fn sleep\b/,/^    }$/s/(holders().falls_asleep)(holder);//
shells|asleep: places awake|/unsafe fn sleep\b/,/^    }$/s/xr_rs_ph_shell_places_wake(self, false);//
shells|asleep: only the level, all the same|/unsafe fn sleep\b/,/^    }$/s/if (\*self.object).only_level {/if false {/
shells|awake: places asleep|/unsafe fn wake\b/,/^    }$/s/xr_rs_ph_shell_places_wake(self, true);//
shells|leaves: what lies on it sleeps on|/fn xr_rs_ph_shell_leave\b/,/^}/s/xr_rs_ph_world_touch(w);//
shells|leaves: not told that it moved|/fn xr_rs_ph_shell_leave\b/,/^}/s/^    moves(object, true);//
shells|leaves: in the grid|/fn xr_rs_ph_shell_leave\b/,/^}/s/((\*(\*w).game).enter)((\*object).game, false);//
shells|leaves: fast for ever|/fn xr_rs_ph_shell_leave\b/,/^}/s/(\*object).set(object_flag::FAST, false);//
shells|fast: not marked|/fn xr_rs_ph_shell_trace_shapes\b/,/^}/s/(\*s.object).set(object_flag::FAST, true);//
shells|fast: only the first shape|/fn xr_rs_ph_shell_trace_shapes\b/,/^}/s/0\.\.shapes.count()/0..1/
splitting|fast: none stays|s/traced.retain(.*$/traced.clear();/
kinds|frozen: shell not told|/unsafe fn freeze/,/^}/s/(\*s).freeze(is)/()/
kinds|forget near: nothing|/unsafe fn forget_near/,/^}/s/(\*s).forget_near()/()/
kinds|cut speed: not of a shell|/unsafe fn cut_speed/,/^}/s/(\*s).cut_speed(speed, turn)/()/
kinds|only the level: others too|s/_ if (\*o).only_level =>/_ if false =>/
LIST
grep -F -- "${1:-|}" "$WORK/list" > "$WORK/some" && mv "$WORK/some" "$WORK/list"
total=$(wc -l < "$WORK/list")
seq "$total" | xargs -P "$(nproc)" --process-slot-var=SLOT -n 1 sh "$WORK/one.sh" | tee "$WORK/result"
caught=$(grep -c '^caught' "$WORK/result" || true)
echo "$caught of $total mistakes caught"
[ "$caught" -eq "$total" ]

#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code
# and expects the games to differ. Fails if any mistake gets through. One copy stays undamaged, to
# see that the rig does not find fault with everything.
#
#     ./mistakes.sh [only the mistakes whose line has this text, such as cache.rs]
set -e
cd "$(dirname "$0")"
export WORK=${WORK:-/tmp/sound-mistakes} GAMES=${GAMES:-200}
export PLAIN=$WORK/plain
rm -rf "$WORK"
mkdir -p "$WORK/plain"
[ -n "$BUILT" ] || ./build.sh

# One mistake: file | what is changed | sed expression
cat > "$WORK/one.sh" <<'ONE'
line=$(sed -n "$1p" "$WORK/list")
file=${line%%|*}; line=${line#*|}; what=${line%%|*}; expr=${line#*|}
# Each worker keeps its copy, so that only what changed is built again.
crate=$WORK/worker$SLOT
if [ ! -d "$crate" ]; then
	mkdir -p "$crate/games"
	cp -r ../../../Cargo.toml ../../../Cargo.lock ../../../src "$crate/"
	# Only what the sound code needs, to build faster.
	printf 'pub mod cdb;\npub mod collector;\npub mod frustum;\npub mod lzhuf;\npub mod math;\npub mod net_packet;\npub mod num;\npub mod sound;\npub mod core_code { pub mod stream; }\n' > "$crate/src/lib.rs"
	sed -n '/^pub const .*ABI/p; /^#\[no_mangle\]/{N; /xr_rs_abi_version/{:more; N; /\n}/!b more; p}}' "$crate/src/ffi.rs" >> "$crate/src/lib.rs"
fi
rm -f "$crate/rig"
sed "$expr" "../../../src/$file" > "$crate/src/$file"
trap 'cp "../../../src/$file" "$crate/src/$file"' EXIT
if [ -n "$expr" ] && cmp -s "../../../src/$file" "$crate/src/$file"; then echo "NOT APPLIED  $file: $what"; exit; fi
if ! CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_PROFILE_RELEASE_OPT_LEVEL=1 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=256 \
	CARGO_PROFILE_RELEASE_INCREMENTAL=true CRATE=$crate RIG=$crate/rig ./link.sh 2> "$crate/log"; then echo "NOT BUILT    $file: $what"; exit; fi
seed=0; found=
while [ $seed -lt "$GAMES" ] && [ -z "$found" ]; do
	seed=$((seed + 1))
	found=$(OUT=$crate/games RIG=$crate/rig sh game.sh $seed 200)
	case $found in
	same* | skipped*) found= ;;
	DIFFERENT*) ;;
	*) echo "BAD RIG      $file: $what: $found"; exit ;;
	esac
	rm -rf "$crate/games/$seed"
done
if [ -z "$expr" ]; then
	if [ -z "$found" ]; then echo "caught       nothing in an undamaged copy, as it should be"; else echo "BAD RIG      $what: $found"; fi
elif [ -n "$found" ]; then echo "caught       $file: $what (game $seed)"
else echo "MISSED       $file: $what"; fi
ONE
cat > "$WORK/list" <<'LIST'
sound/source.rs|undamaged copy|
sound/source.rs|comment: version 1 has a volume|s/(Some(1.0), word(3))/(float(3), word(3))/
sound/source.rs|comment: version 2 has its own AI distance|s/if version == 3 { float(5) }/if version >= 2 { float(count) }/
sound/source.rs|cache line: stereo forgotten|s/ \/ channels as u32;/;/
sound/source.rs|length of a buffer|s/BLOCK_MS: u32 = 400/BLOCK_MS: u32 = 401/
sound/engine/files.rs|name: capital letters kept|s/    name\[..end\].to_ascii_lowercase()/    name[..end].to_vec()/
sound/engine/files.rs|name: cut at the first dot|s/rposition(|&c| c == b'.')/position(|\&c| c == b'.')/
sound/engine/files.rs|sounds in the level folder are found, as they should be|s/if !self.host.exists(Some(c"$level$"), &path) {/if self.host.exists(Some(c"$level$"), \&path) { path = self.host.path_in(c"$level$", \&path); } else {/
sound/engine/files.rs|level folder not looked at|s/if !self.host.exists(Some(c"$level$"), &path) {/{/
sound/engine/files.rs|missing file not reported|s/self.host.log(&\[b"! Can't find sound '", name, b"'"\]);//
sound/engine/files.rs|other rates are played|s/if info.rate != RATE {/if info.rate < 1000 {/
sound/engine/files.rs|loading in advance stops at an empty file|s/self.host.open(path) else { return refuse(c"Can't open/self.host.open(path) else { self.host.stop(c"", path); return refuse(c"Can't open/
sound/engine/files.rs|file that is no sound is skipped|s/Err(Fault::Bad) => return refuse(.*/Err(Fault::Bad) => return None,/
sound/engine/files.rs|missing comment not reported|s/self.host.debug_log(&\[b"! Missing.*/()/
sound/engine/files.rs|unknown comment not reported|s/self.host.debug_log(&\[b"! Invalid ogg-comment.*/()/
sound/engine/files.rs|distance: only one of the two is tested|s/params.max_ai_distance >= 0.1 \&\& params.max_distance >= 0.1/params.max_ai_distance >= 0.1/
sound/engine/files.rs|decoding: never seeks|s/        decoder.seek(first_sample as i64);//
sound/engine/files.rs|decoding: stops after one piece|s/got if got > 0 => done += got as usize,/got if got > 0 \&\& done == 0 => done += got as usize,/
sound/engine/files.rs|cache: forgets nothing when it is made anew|s/unsafe { old.cache.purge() };//
sound/engine/files.rs|cache: hits of old ones not counted|s/self.hits.fetch_add(.*//
sound/engine/files.rs|loading in advance: bad files are kept|s/if let (source, true) = self.load(&id, false)/if let (source, _) = self.load(\&id, false)/
sound/engine/files.rs|the sound of the line before|s/let line = &mut data\[line as usize \* LINE_BYTES as usize..\]/let line = \&mut data[(line as usize).saturating_sub(1) * LINE_BYTES as usize..]/
sound/engine/host.rs|file not closed|s/unsafe { (self.host.close)(self.file) }//
sound/engine/output.rs|devices: old ones stay|s/        self.devices.clear();/ /
sound/engine/output.rs|devices: name with the maker of the driver|s/map_or(0, |at| at + 4)/map_or(0, |_| 0)/
sound/engine/output.rs|devices: names not turned into those of the game|s/plain_name(&host.ansi(&id))/plain_name(id.to_bytes())/
sound/engine/output.rs|devices: small and capital letters differ|s/d.name.to_bytes().eq_ignore_ascii_case(name.to_bytes())/d.name.to_bytes() == name.to_bytes()/
sound/engine/output.rs|devices: one that does not open is listed|s/if line.is_null() {\n                        continue/if false {/; s/                    if line.is_null() {/                    if false {/
sound/engine/output.rs|devices: the game cannot choose any|/host.set_devices(&self.devices/d
sound/engine/output.rs|devices: no fallback when the saved one is gone|s/            host.set_device(c"");/ /
sound/engine/output.rs|devices: stays without a device when it is unplugged|s/        if count == 0 .. find.*/        if true {/
sound/engine/output.rs|devices: always follows the default one|s/let follows = .*/let follows = true;/
sound/engine/output.rs|devices: new name not kept|s/        host.set_device(&name);/ /
sound/engine/output.rs|devices: old context stays|s/        (al.destroy_context)(old.context);/ /
sound/engine/output.rs|devices: voices not made again|s/            voice.create(al, host);/ /
sound/engine/output.rs|devices: context that fails keeps its device|s/            (al.close_device)(line);/ /
sound/engine/output.rs|reverb: wanted or not|s/if !wanted {/if false {/
sound/engine/output.rs|reverb: directions left out|s/if what == reverb::REFLECTIONS_DELAY || what == reverb::LATE_REVERB_DELAY {/if what == reverb::REFLECTIONS_DELAY {/
sound/engine/output.rs|reverb: the numbers of the console count less|s/Some(values) => reverb.set_by_hand(&self.al, values),/Some(_) => reverb.set(\&self.al, environment),/
sound/engine/output.rs|reverb: not committed|s/        reverb.commit(&self.al);/ /
sound/engine/output.rs|voices: one too few|s/for n in 0..count {/for n in 1..count {/
sound/engine/output.rs|voices: setting not changed|s/                self.host.set_voices(n);/ /
sound/engine/output.rs|voices: mono and stereo mixed up|s/feed.channels() != 1/feed.channels() == 1/
sound/engine/output.rs|voices: size of the buffers by its own sound|s/^        self.block.size = size;/        self.block.size = self.block.size.max(size);/
sound/engine/output.rs|voices: one buffer at a time|s/for _ in 0..played {/for _ in 0..played.min(1) {/
sound/engine/output.rs|voices: never started again|s/== al::STOPPED {/== al::PLAYING {/
sound/engine/output.rs|voices: started again too often|s/!= al::PLAYING {/!= al::STOPPED {/
sound/engine/output.rs|voices: plays with reverb what should have none|s/self.reverb.on \&\& !dry/self.reverb.on/
sound/engine/output.rs|voices: left and right|s/let (p, v) = (place.position, place.velocity);/let (p, v) = (Vec3::new(-place.position.x, place.position.y, place.position.z), place.velocity);/
sound/engine/output.rs|voices: velocity not mirrored|s/al::VELOCITY, v.x, v.y, -v.z/al::VELOCITY, v.x, v.y, v.z/
sound/engine/output.rs|voices: gain and pitch mixed up|s/(al.source_f)(source, al::PITCH, self.sent.pitch);/(al.source_f)(source, al::GAIN, self.sent.pitch);/
sound/engine/output.rs|voices: buffers not taken back when it stops|s/            (al.source_i)(voice.source, al::BUFFER, 0);/ /
sound/engine/output.rs|voices: rewinding does not play|s/^        (al.source_stop)(voice.source);/ /
sound/engine/output.rs|listener: not mirrored|s/(al.listener_3f)(al::POSITION, p.x, p.y, -p.z)/(al.listener_3f)(al::POSITION, p.x, p.y, p.z)/
sound/engine/output.rs|listener: volume of the device left alone|s/(self.al.listener_f)(al::GAIN, volume)/(self.al.listener_f)(al::GAIN, 1.0)/
sound/engine/output.rs|loudness: a failure is not told|s/== 1).then_some(values)/>= 0).then_some(values)/
sound/engine/output.rs|end: device stays open|s/            (al.close_device)(line.device);/ /
sound/cache.rs|a line that is used stays where it is|s/            self.move_to_top(line);//
sound/cache.rs|the sound that loses its line is not told|s/            old.0.write(FREE);//
sound/cache.rs|one block too many in a table|s/bytes \/ line_bytes + (bytes % line_bytes != 0) as u32/bytes \/ line_bytes + 1/
sound/cache.rs|last line not updated when it moves|s/            self.last = prev;/            self.last = if prev == 3 { at } else { prev };/
sound/emitter.rs|distance delay starts too late|s/if distance <= ramp_start {/if distance <= ramp_start + 5.0 {/
sound/emitter.rs|distance delay: order of a multiplication|s/let smooth = t \* t \* t \* (t \* (t \* 6.0 - 15.0) + 10.0);/let smooth = t * t * (t * (t * (t * 6.0 - 15.0) + 10.0));/
sound/emitter.rs|occlusion fades in without a last short step|s/    if step > size {/    if step > size * 2.0 {/
sound/emitter.rs|smoothing power not cut to a whole number|s/let p = to_int(power) as f32;/let p = power;/
sound/emitter.rs|time is not moved back to the start|s/        \*time = e.time_started;//
sound/emitter.rs|a loop that ends about now|s/while \*time - e.time_started > e.length_sec/while *time - e.time_started > e.length_sec * 1.01/
sound/emitter.rs|looped position does not change the time for the AI|s/        \*time -= e.length_sec;/        e.time_started += e.length_sec;/
sound/emitter.rs|stop time ignores the speed of sound|s/w.time + (e.length_sec \/ w.speed_of_sound)/w.time + e.length_sec/
sound/emitter.rs|a paused looped sound moves its end|s/    if !looped {\r*$/    if true {/
sound/emitter.rs|rewind without a voice|s/        e.rewind = 0;$/        if e.voice.is_some() { e.rewind = 0; }/
sound/emitter.rs|first wait goes below zero|s/if e.starting_delay <= 0.0 {/if e.starting_delay < -0.004 {/
sound/emitter.rs|a sound ends one moment late|s/} else if !looped \&\& time >= e.time_to_stop {/} else if !looped \&\& time > e.time_to_stop + 0.02 {/
sound/emitter.rs|speed of a sound that did not move|s/} else if e.moved != 0 {/} else {/
sound/emitter.rs|delay for stereo sounds too|s/ || e.channels != 1 {/ {/
sound/emitter.rs|delay: the AI hears it when it arrives|s/^            e.time_to_propagate = w.time;$//
sound/emitter.rs|quiet sounds do not fade out|s/e.stopping != 0 || quiet {/e.stopping != 0 {/
sound/emitter.rs|walls muffle ambient sounds|s/if e.game_type == WORLD_AMBIENT/if false/
sound/emitter.rs|sound exactly at the limit is not heard|s/if e.smooth_volume < w.cull {/if e.smooth_volume <= w.cull * 1.05 {/
sound/emitter.rs|volume: order of the multiplications|s/e.base_volume \* attenuated \* w.volume_setting(e) \* e.occluder_volume \* e.fade_volume/e.base_volume * (attenuated * w.volume_setting(e)) * e.occluder_volume * e.fade_volume/
sound/emitter.rs|priority of a sound without position|/^pub fn priority/,/^}/s/if e.is_2d != 0 {/if false {/
sound/emitter.rs|long sounds change pitch too|s/if e.length_sec < 10.0 {/if e.length_sec < 1000.0 {/
sound/emitter.rs|limits from scripts|s/distance = std_max(distance, min);/distance = std_min(distance, min);/
sound/emitter.rs|start: distance setting ignored|s/ \* w.max_distance_multiplier;/;/
sound/emitter.rs|start: a very short wait counts|s/if delay.abs() < EPS_L {/if delay == 0.0 {/
sound/emitter.rs|rewind keeps the stop time|s/^    e.time_to_stop += passed;$//
sound/emitter.rs|play time also while waiting|s/(state::PLAYING..=state::SIMULATING_LOOPED)/(state::STARTING..=state::SIMULATING_LOOPED)/
sound/emitter.rs|AI hears very quiet sounds|s/if range < 0.1 {/if range < 0.0 {/
sound/emitter.rs|streaming: a file that fits exactly|s/<= file_end {/< file_end {/
sound/emitter.rs|streaming: silence in the wrong place|s/Step::Zero { at: at + data, size: silence }/Step::Zero { at, size: silence }/
sound/emitter.rs|streaming: loop starts over with every buffer|s/host.step(e, Step::SetCursor(e.cursor % total));/host.step(e, Step::SetCursor(0));/
sound/emitter.rs|streaming: file without sound not skipped|s/            advance(e, 0, host);/            return Ok(());/
sound/emitter.rs|a sound without length is looped|s/let looped = looped .*;$/let looped = looped;/
sound/emitter.rs|copying: second line starts inside|s/^        from = 0;$/        from = from.min(1);/
sound/engine/sounds.rs|frame: changed devices are not looked at|s/is_some_and(|o| o.refresh_devices())/is_some_and(|o| { o.refresh_devices(); false })/
sound/engine/sounds.rs|frame: a new default device is not followed|s/if self.engine.default_device_changed.swap(false, Relaxed)/if false/
sound/engine/sounds.rs|frame: the listener moves before the reverb|s/^        self.update_reverb(position);/        self.move_listener(position, dir, up);\n&/
sound/engine/sounds.rs|frame: the reverb always follows|s/if core::mem::take(&mut self.s.listener_moved)/if true/
sound/engine/sounds.rs|frame: the reverb does not follow|s/if core::mem::take(&mut self.s.listener_moved)/if false/
sound/engine/sounds.rs|frame: the reverb does not blend|s/^        self.s.reverb.lerp(&from.*/        self.s.reverb = self.s.reverb_there;/
sound/engine/sounds.rs|frame: new sounds do not begin|s/^        for n in pending {/        for n in pending.into_iter().skip(1) {/
sound/engine/sounds.rs|frame: starting over does not look for reverb|s/self.with(|w| w.s.listener_moved = true);//
sound/engine/sounds.rs|sounds: an empty voice stays important|s/if sound.is_null() { -1.0 }/if sound.is_null() { 1.0 }/
sound/engine/sounds.rs|sounds: a voice keeps its priority|s/^                output.voices\[n\].priority = priority;/                let _ = (output, priority);/
sound/engine/sounds.rs|sounds: the last voice is left out|s/^        for n in 0..self.voice_count() {/        for n in 0..self.voice_count().saturating_sub(1) {/
sound/engine/sounds.rs|sounds: updated twice|s/if (\*sound).frame != self.s.frame {/if true {/
sound/engine/sounds.rs|sounds: without a voice not updated|s/if (\*sound).frame != self.s.frame {/if false {/
sound/engine/sounds.rs|sounds: the one after an ended one is left out|s/^                self.s.sounds.remove(i);/&\n                i += 1;/
sound/engine/sounds.rs|voices: not filled|s/^                output.refill(n.*/                let _ = output;/
sound/engine/sounds.rs|voices: filled before they are placed|s/^            self.place_voice(n, &mut \*sound);/            self.s.output.as_mut().unwrap().refill(n, \&mut self.engine.playing(\&mut *sound));\n&/
sound/engine/sounds.rs|voices: new sounds without gain and pitch|s/^            self.place_voice(n, &mut \*self.voice_sound(n));//
sound/engine/sounds.rs|voices: they end when they would have without change of pitch|s/^            e.time_to_stop = Level.*//
sound/engine/sounds.rs|events: not told|s/^        if !handler.is_null() {/        if false {/;s/^            if !handler.is_null() {/            if false {/
sound/engine/sounds.rs|events: not counted|s/^        self.s.events_told = .*//
sound/engine/sounds.rs|events: those of an owner who is gone stay|s/^        self.forget_events(e.owner);//
sound/engine/sounds.rs|events: all go with one owner|s/^            o != owner$/            false/
sound/engine/sounds.rs|events: an owner is held for ever|s/w.s.gone.extend(events.into_iter().map(|(owner, _)| owner));/drop(events);/
sound/engine/sounds.rs|files: place not set|s/^        self.cursor = place;//
sound/engine/sounds.rs|files: next one never played|s/if next.is_null() || place/if true || place/
sound/engine/sounds.rs|files: next one one moment late|s/place < self.file_cursor.wrapping_add/place <= self.file_cursor.wrapping_add/
sound/engine/sounds.rs|files: all begin at the start|s/place < self.file_cursor.wrapping_add(/place < 0u32.wrapping_add(/
sound/engine/sounds.rs|files: place of the next one not kept|s/^        self.file_cursor = place;//
sound/engine/sounds.rs|files: the second one is played for ever|s/(next, \[last, core::ptr::null()\])/(next, [next, last])/
sound/engine/sounds.rs|start: the other keeps on|s/if !other.is_null() \&\& other != &raw mut \*e {/if false {/
sound/engine/sounds.rs|start: as important as before|s/^            output.voices\[n\].priority = priority;//
sound/engine/sounds.rs|start: far away with a voice|s/self.s.listener.position.distance_to(e.position) > e.max_distance/false/
sound/engine/sounds.rs|start: far away also without a place|s/ > e.max_distance \&\& e.is_2d == 0/ > e.max_distance/
sound/engine/sounds.rs|start: voices end sounds that are near|s/distance_to(e.position) > e.max_distance/distance_to(e.position) * 1.1 > e.max_distance/
sound/engine/sounds.rs|start: one draw too many|s/let variation = 0.02/(*settings.random).rand_fs(1.0);\n        let variation = 0.02/
sound/engine/sounds.rs|start: limits from scripts by the wrong type|s/ai_ranges.get(&e.game_type)/ai_ranges.get(\&e.sound_type)/
sound/engine/sounds.rs|the AI: hears it all the time|s/^        e.time_to_propagate += low + /        let _ = low + /
sound/engine/sounds.rs|the AI: hears sounds of no kind|s/owner.game_type == 0 || //
sound/engine/sounds.rs|the AI: hears sounds of nobody|s/ || owner.object.is_null() || / || /
sound/engine/sounds.rs|pause: the last one counts|s/if (\*sound).paused == from {/if (*sound).paused == from || pause {/
sound/engine/sounds.rs|pause: anybody lets it go on|s/if (\*sound).paused == from {/if (*sound).paused == from || !pause {/
sound/engine/sounds.rs|pause: for ever|s/{ (s.pauses, 0) }/{ (s.pauses, s.pauses) }/
sound/engine/sounds.rs|cancel: loops are over|s/state::PLAYING_LOOPED => state::SIMULATING_LOOPED/state::PLAYING_LOOPED => state::SIMULATING/
sound/engine/sounds.rs|stop: keeps its voice|/^    unsafe fn stop(/,/^    }/s/^        self.leave_voice(e);//
sound/engine/sounds.rs|stop: its owner does not know|s/^            (\*e.owner).feedback = null_mut();//
sound/engine/sounds.rs|stop: it goes on|/^    unsafe fn stop(/,/^    }/s/^        e.state = state::STOPPED;//
sound/engine/sounds.rs|changes: a volume that is no number|s/if v.is_finite() { v } else { 0.0 }/v/
sound/engine/sounds.rs|changes: 2D is not more important|s/(e.is_2d, e.priority_scale) = (1, 100.0)/e.is_2d = 1/
sound/engine/sounds.rs|tails: their length does not count|s/^                (\*sound).time_to_stop += format.seconds;//
sound/engine/sounds.rs|tails: the second one takes the place of the first|s/owner.tails.iter_mut().find(|t| t.is_null())/owner.tails.iter_mut().next()/
sound/engine/sounds.rs|objects: not forgotten|s/^                    owner.object = null_mut();//
sound/engine/sounds.rs|limits for the AI: not taken back|s/self.with(|w| w.s.ai_ranges.clear());//
sound/engine/sounds.rs|limits for the AI: one of the two is enough to remove them|s/if min <= 0.0 \&\& max <= 0.0 {/if min <= 0.0 || max <= 0.0 {/
sound/engine/sounds.rs|walls: ears of the AI hear through them|s/^        lock(&self.walls).clone_from(&walls);//
sound/engine/sounds.rs|walls: the player hears through them|s/self.with(|w| w.s.walls = walls);/drop(walls);/
sound/engine/sounds.rs|walls: one that is there twice counts twice|s/OPT_CULL, \&mut |hit| self.hits.push(\*hit)/OPT_CULL, \&mut |hit| { self.hits.push(*hit); self.hits.push(*hit) }/
sound/engine/sounds.rs|zones: looked for above|s/Vec3::new(0.0, -1.0, 0.0), 1000.0/Vec3::new(0.0, 1.0, 0.0), 1000.0/
sound/engine/sounds.rs|devices: sounds do not go on on the new one|s/if (\*sound).voice.is_some() {/if false {/
sound/engine/sounds.rs|loading in advance is not said|s/if let Some(threads) = prefetch {/if let (Some(threads), false) = (prefetch, true) {/
sound/emitter.rs|speed: taken from the first position on|s/^        if e.placed != 0 {/        if true {/
sound/emitter.rs|position: a sound in stereo has one|/^pub fn set_position/,/^}/s/if e.channels == 1 {/if true {/
sound/manager.rs|the last of several equal voices|s/        if p < lowest {/        if p <= lowest {/
sound/manager.rs|a voice for an equal sound|s/priorities.any(|p| p < priority)/priorities.any(|p| p <= priority)/
sound/manager.rs|volume: smallest change to send|s/< 0.01);/< 0.011);/
sound/manager.rs|pitch: limit|s/clamp(freq, EPS_L, 2.0)/clamp(freq, EPS_L, 2.1)/
sound/manager.rs|time to stop: divided too early|s/((length_sec - (now - started)) \/ self.pitch)/(length_sec \/ self.pitch - (now - started) \/ self.pitch)/
sound/manager.rs|walls behind the sound count|s/hit.range > 0.0 \&\& hit.range < range/hit.range > 0.0/
sound/manager.rs|the wall in the way is not remembered|s/            \*cached = tri;//
sound/manager.rs|walls stop everything|s/volume = scale;/volume = scale * 0.999;/
sound/manager.rs|direction multiplied by the inverse|s/Vec3::new(way.x \/ range, way.y \/ range, way.z \/ range)/way.mul(1.0 \/ range)/
sound/manager.rs|reverb: logarithm one bit off|s/0xc03f_ba13/0xc03f_ba14/
sound/manager.rs|level reverb: the other side|s/.dot(normal) < 0.0/.dot(normal) > 0.0/
sound/manager.rs|level reverb: the two sides swapped in the file|s/t.dummy = back << 16 | front;/t.dummy = front << 16 | back;/
sound/manager.rs|sound walls: all have one side|s/two_sided: int(9) != 0/two_sided: int(9) > 1/
sound/manager.rs|listener: up points the other way|s/Vec3::new(up.x, up.y, -up.z)/Vec3::new(up.x, up.y, up.z)/
sound/manager.rs|listener always moves|s/let moved = .*/let moved = true;/
LIST
grep -F -- "${1:-|}" "$WORK/list" > "$WORK/some" && mv "$WORK/some" "$WORK/list"
total=$(wc -l < "$WORK/list")
seq "$total" | xargs --process-slot-var=SLOT -P "$(nproc)" -n 1 sh "$WORK/one.sh" | tee "$WORK/result"
caught=$(grep -c '^caught' "$WORK/result" || true)
echo "$caught of $total copies answered as they should (one of them undamaged)"
[ "$caught" -eq "$total" ]

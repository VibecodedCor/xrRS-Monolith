#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code and
# expects a difference. Fails if any gets through. One copy stays undamaged, to see that the rig does
# not find fault with everything.
#     ./mistakes.sh [only the mistakes whose line has this text, such as file.rs]
# Three things have no mistake here, because thousands of files did not show one; they were checked by reading the C:
# how near a search for a page comes before it goes on page by page, where the file stands after a failed search
# (none has failed so far), and that a code cut off by the end of a packet uses up what is left of it.
#     FILES  how many files to try (default 600)
set -e
cd "$(dirname "$0")"
export WORK=${WORK:-/tmp/vorbis-mistakes} FILES=${FILES:-600}
rm -rf "$WORK"
mkdir -p "$WORK"
[ -n "$BUILT" ] || ./build.sh

cat > "$WORK/one.sh" <<'ONE'
line=$(sed -n "$1p" "$WORK/list")
file=${line%%|*}; line=${line#*|}; what=${line%%|*}; expr=${line#*|}
crate=$WORK/worker$SLOT
mkdir -p "$crate/src/sound"
cp ../../Cargo.toml ../../Cargo.lock "$crate/"
rm -rf "$crate/src/sound/vorbis"
cp -r ../../src/sound/vorbis ../../src/sound/vorbis.rs "$crate/src/sound/"
sed "$expr" "../../src/sound/vorbis/$file" > "$crate/src/sound/vorbis/$file"
if [ -n "$expr" ] && cmp -s "../../src/sound/vorbis/$file" "$crate/src/sound/vorbis/$file"; then echo "NOT APPLIED  $file: $what"; exit; fi
if ! CRATE=$crate TARGET=$crate/build RIG=$crate/rig ONLY_RUST=1 ./build.sh 2> "$crate/log"; then echo "NOT BUILT    $file: $what"; exit; fi
first=1; found=
while [ $first -le "$FILES" ] && [ -z "$found" ]; do
	found=$("$crate/rig" scenes 25 $first 2>/dev/null | grep -m1 'DIFFERENT: ' | cut -c1-90 || true)
	first=$((first + 25))
done
if [ -z "$expr" ]; then
	if [ -z "$found" ]; then echo "caught       nothing in an undamaged copy, as it should be"; else echo "BAD RIG      $what: $found"; fi
elif [ -n "$found" ]; then echo "caught       $file: $what ($found)"
else echo "MISSED       $file: $what"; fi
ONE
cat > "$WORK/list" <<'LIST'
bits.rs|undamaged copy|
bits.rs|a read may go one bit past the end|s/(self.bit + bits) as usize > self.data.len() \* 8/(self.bit + bits) as usize > self.data.len() * 8 + 1/
ogg.rs|checksum not looked at|s/if header\[22..26\] != sum.to_le_bytes() {/if false \&\& sum == 0 {/
ogg.rs|file read ahead in other pieces|s/CHUNK: i64 = 65536/CHUNK: i64 = 5000/
ogg.rs|a lost page is not noticed|s/if number != self.page {/if false {/
ogg.rs|no hole after a lost page|s/if self.page != -1 {/if false {/
ogg.rs|rest of a packet without its beginning is used|s/if page.continued() \&\& self.pieces/if false \&\& self.pieces/
ogg.rs|a look at a hole leaves it there|s/^            self.used += 1;$/            self.used += advance as usize;/
ogg.rs|packets not numbered over a hole|0,/            self.packet += 1;/s///
ogg.rs|end of the stream not marked|s/if page.ends() {/if false {/
ogg.rs|granule on every packet of a page|s/if begins { BEGINS } else { 0 }, -1)/if begins { BEGINS } else { 0 }, page.granule())/
book.rs|a book need not be complete|s/(complete || used == 1)/(complete || used >= 1)/
book.rs|numbers of a vector do not add up|s/if values.running {/if false {/
book.rs|vectors rounded in 32 bits|s/(raw as f32).abs() as f64 \* values.delta as f64 + values.min as f64 + last as f64) as f32/(raw as f32).abs() * values.delta + values.min + last)/
book.rs|long codes cut at the end of a packet|s/while word < 0 \&\& read > 1 {/while false {/
book.rs|hints for the search too narrow|s/(n - hi).min(0x7fff)/(n - hi + 1).min(0x7fff)/
floor.rs|third step of the heights|s/\[256, 128, 86, 64\]/[256, 128, 85, 64]/
floor.rs|unused points are drawn|s/if fit\[i\] \& 0x7fff == fit\[i\] {/if true {/
floor.rs|used neighbors stay unused|s/^            fit\[low\] \&= 0x7fff;$//
floor.rs|room for a height|s/if value >= room {/if value > room {/
floor.rs|slope rounded down|s/let step = base + if dy < 0 { -1 } else { 1 };/let step = base + 1;/
floor.rs|nothing after the last point|s/^            rest.iter_mut().for_each.*$/            let _ = rest;/
residue.rs|silent channels are read too|s/list.iter().filter(|c| c.1))/list.iter())/
residue.rs|end of the detail|s/self.end.min(most)/most/
residue.rs|channels stored together ignore a silent partner|s/^        if used == 0 {/        if used < list.len() {/
residue.rs|spread vectors written before the packet ends|s/let step = out.len() \/ book.dim;/let step = (out.len() \/ book.dim).max(1);/
residue.rs|guide for an entry without meaning|s/if entry \* self.guided >= self.guides.len() {/if entry * self.guided >= self.guides.len() \&\& false {/
mdct.rs|angles in 64 bits|s/let angle = (whole \* (4 \* i) as f32) as f64;/let angle = whole as f64 * (4 * i) as f64;/
mdct.rs|reordering: one sum in another order|s/store(w0, add(straight, turned));/store(w0, add(add(mul(sum, splat(0.0)), straight), mul(turned, splat(1.0000001))));/
mdct.rs|reordering: the halves mixed up|s/let mixed = shuffle!(sum, difference, 1, 3, 0, 2);/let mixed = shuffle!(difference, sum, 1, 3, 0, 2);/
mdct.rs|sign of the turn|s/store(l, add(a, flip(b, \[false, true, false, true\])));/store(l, add(a, flip(b, [true, false, true, false])));/
mdct.rs|four parts at once: put back in another order|s/for (part, v) in turn_around(all.map(|v| v.0)).into_iter().enumerate()/for (part, v) in turn_around(all.map(|v| v.0)).into_iter().rev().enumerate()/
mdct.rs|short blocks: the last parts forgotten|s/for part in rest.as_chunks_mut::<32>().0 {/for part in rest.as_chunks_mut::<32>().0.iter_mut().skip(1) {/
mdct.rs|sum and difference at the end|s/let v = sub(mul(a, s), mul(b, c));/let v = add(mul(a, s), mul(b, c));/
synth.rs|eight at once: left and right|s/let (l, r) = (round_8(l), round_8(r));/let (r, l) = (round_8(l), round_8(r));/
synth.rs|eight at once: too loud|s/_mm_set1_ps(32768.0)/_mm_set1_ps(32767.0)/
synth.rs|eight at once: cut instead of rounded|s/_mm_cvtps_epi32/_mm_cvttps_epi32/
setup.rs|groups of channels|s/if count > 1 {/if false {/
synth.rs|coupling: a whole that is zero|s/if (mag > 0.0) ==/if (mag >= 0.0) ==/
synth.rs|coupling in the order of the file|s/mapping.pairs.iter().rev()/mapping.pairs.iter()/
synth.rs|a silent half of a pair|s/heard\[angle\] = either;//
synth.rs|short block after a long one|s/overlap(\&mut last\[edge..\], block, window(2 \* n0))/overlap(last, block, window(2 * n0))/
synth.rs|samples past the end are kept|s/self.to = self.to.wrapping_sub(extra);//
synth.rs|last packet not cut|s/if self.granule > packet.granule \&\& packet.ends {/if false {/
synth.rs|cut at the start forgotten|s/self.from = self.from.wrapping_add(extra).min(self.to);//
synth.rs|a block is added though samples wait|s/if self.to > self.from \&\& self.from != -1 {/if false {/
synth.rs|a missing packet is not noticed|s/|| self.sequence + 1 != packet.number/|| false/
synth.rs|samples cut instead of rounded|s/_mm_cvtss_si32(_mm_set_ss(v \* 32768.0))/(v * 32768.0) as i32/
synth.rs|too loud goes to the largest number|s/let v = unsafe { _mm_cvtss_si32(_mm_set_ss(v \* 32768.0)) };/let v = (v * 32768.0).round_ties_even() as i32;/
file.rs|first sample ignored|s/count = page.granule() - count;/count = 0;/
file.rs|other packets count as nothing|s/unwrap_or(-135)/unwrap_or(0)/
file.rs|two sounds in one file are opened|s/if !headers.serials.contains(\&last) {/if false {/
file.rs|position after a packet counts the first sample|s/let first = if self.follows { self.first } else { 0 };/let first = self.first;/
file.rs|a hole is skipped|s/Next::Hole => return Err(HOLE),/Next::Hole => continue,/
file.rs|a page exactly at the sample|s/if time < target {/if time <= target {/
file.rs|seek leaves out one packet too many|s/>> 2) as i64 >= to {/>> 2) as i64 > to {/
file.rs|seek does not decode the packets before|s/self.setup, \&packet, self.stream.data(\&packet), true)/self.setup, \&packet, self.stream.data(\&packet), false)/
file.rs|last packet of a sound counts after a seek|s/if size.is_none() || (at_last \&\& !at_first) {/if size.is_none() {/
file.rs|no room for a sample|s/if samples == 0 {/if false {/
chain.rs|the second sound is not found|s/sound.others.push((from, file));//
chain.rs|a seek to the start of a sound goes to the end of the one before|s/\*from <= to/*from < to/
chain.rs|the next sound begins again at its own zero|s/file.rewind(position - from)/file.rewind(0)/
chain.rs|the position counts from the last sound|s/=> from + file.position()/=> file.position()/
chain.rs|the last sound is not played on from the one before|s/self.now >= self.others.len()/self.now + 1 >= self.others.len()/
file.rs|the first sample of a sound that follows is not taken off|s/if self.follows { self.first } else { 0 }/0/
file.rs|the next sound is played from behind its headers|s/self.pages.seek(0);/self.pages.seek(self.start);/
LIST
grep "${1:-}" "$WORK/list" > "$WORK/some" || true
mv "$WORK/some" "$WORK/list"
seq "$(wc -l < "$WORK/list")" | xargs -P "$(nproc)" --process-slot-var=SLOT -I{} sh "$WORK/one.sh" {} | tee "$WORK/result"
! grep -q '^MISSED\|^NOT\|^BAD' "$WORK/result"

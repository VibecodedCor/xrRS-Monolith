#!/bin/sh
# Proves the rig notices mistakes: puts one small mistake at a time into a copy of the Rust code
# and expects the comparison to fail. Fails if any mistake gets through.
#
#     ./mistakes.sh [only the mistakes whose line has this text, such as LDLT:]
set -e
cd "$(dirname "$0")"
export WORK=${WORK:-/tmp/ode-matrix-mistakes}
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
file=src/physics/ode/matrix.rs
sed -i "$expr" "$crate/$file"
if cmp -s "../../$file" "$crate/$file"; then echo "NOT APPLIED  $what"; exit; fi
if ! CRATE=$crate OUT=$crate/rig ./link.sh 2> "$crate/log"; then echo "NOT BUILT    $what"; exit; fi
if "$crate/rig" 5 1 "" first > "$crate/out" 2>&1; then echo "MISSED       $what"
else echo "caught       $what ($(sed -n 's/^  DIFFERS: //p' "$crate/out" | head -1))"; fi
ONE
cat > "$WORK/list" <<'LIST'
setting: zero|/fn dSetZero/,/^}/s/n, 0.0/n, 1.0/
setting: one less|s/n as usize).fill/n as usize - 1).fill/
product: of nothing|/fn dDot/,/^}/s/return 0.0/return 1.0/
product: sizes of 1|/fn dMultiply1/,/^}/s/q, p, pad(p)/q, p, pad(q)/
product: 0, one column|s/\*a = dot(&b\[i \* qskip..\]\[..q\], c);/*a = dot(\&b[i * qskip..][..q - 1], c);/
product: 0, order|s/for (k, &b) in b\[i \* qskip..\]\[..q\].iter().enumerate()/for (k, \&b) in b[i * qskip..][..q].iter().enumerate().rev()/
product: 1, one column|s/for (k, &c) in c.iter().enumerate()/for (k, \&c) in c.iter().enumerate().rev()/
product: 1, not transposed|s/b\[i + k \* pskip\]/b[(i * pskip + k) % b.len()]/
product: 2|s/a\[i \* rskip + j\] = dot(b, /a[i * rskip + j] = 0.0 - dot(b, /
product: padding|s/if n > 1 { (n + 3) & !3 } else { n }/(n + 3) \& !3/
Cholesky: reciprocal|s/row\[j\] = sum \* recip\[j\]/row[j] = sum \/ (1.0 \/ recip[j])/
Cholesky: divided|s/recip\[i\] = 1.0 \/ row\[i\];/recip[i] = (1.0 \/ sum).sqrt();/
Cholesky: zero|s/if sum <= 0.0 {/if sum < 0.0 {/
Cholesky: not definite|s/if sum <= 0.0 {/if false {/
Cholesky: solve order|/^pub fn solve_cholesky/,/^}/s/for k in i + 1..n/for k in (i + 1..n).rev()/
Cholesky: solve by reciprocal|s/(y\[i\] - sum) \/ l\[i \* skip + i\]/(y[i] - sum) * (1.0 \/ l[i * skip + i])/
Cholesky: solve, first half|s/y\[i\] = (b\[i\] - dot(&row\[..i\], y)) \/ row\[i\]/y[i] = b[i] \/ row[i] - dot(\&row[..i], y) \/ row[i]/
inverse: transposed|s/inverse\[j \* skip + i\] = x/inverse[i * skip + j] = x/
inverse: padding|s/        inverse.fill(0.0);//
definite: always|s/        factor_cholesky(copy, n)$/        factor_cholesky(copy, n) | true/
solve L: groups of 2|s/solve_groups::<4>/solve_groups::<2>/
solve L: no groups|s/i = solve_groups::<4>(l, b, i, n, skip);//
solve L: order in the group|/^fn solve_groups/,/^}/s/for before in 0..k/for before in (0..k).rev()/
solve L: added first|s/let mut x = group\[k\] - sums\[k\];/let mut x = group[k] - sums[k] + 0.0 * group[0];/
solve L: rest|s/b\[i\] -= dot(&l/b[i] += dot(\&l/
solve LT: groups|s/while left >= 4/while left >= 5/
solve LT: from above|s/for row in (left..n).rev()/for row in left..n/
solve LT: in the group|s/for below in (k + 1..4).rev()/for below in k + 1..4/
solve LT: rest from above|s/for row in (i + 1..n).rev()/for row in i + 1..n/
LDLT: pairs|s/z\[1\] += p1 \* q2/z[1] += p2 * q2/
LDLT: second row|s/b1\[i + 1\] - z\[2\] - lower\[i\] \* b1\[i\]/b1[i + 1] - (z[2] + lower[i] * b1[i])/
LDLT: second row, second side|s/b2\[i + 1\] - z\[3\] - lower\[i\] \* b2\[i\]/b2[i + 1] - lower[i] * b2[i] - z[3]/
LDLT: outer product|s/z\[1\] += \*p2 \* q1/z[1] += q2 * *p1/
LDLT: diagonal|s/z\[2\] += \*p2 \* q2/z[2] += q2 * q2/
LDLT: minus zero|s/(z22 - (0.0 + z21 \* q2))/(z22 - z21 * q2)/
LDLT: not the reciprocal|s/        d\[i\] = 1.0 \/ z11;/        d[i] = z11;/
LDLT: corner|s/row2\[i\] = q2;/row2[i] = z21;/
LDLT: last row in groups of 4|s/solve_groups::<2>(l, row, 0, i, skip);/solve_l1(l, row, i, skip);/
LDLT: last row|s/d\[i\] = 1.0 \/ (row\[i\] - sum);/d[i] = 1.0 \/ row[i];/
all: scale|s/\*a \*= d;/*a = *a * d + 0.0;/
all: solved without d|/^pub fn solve_ldlt/,/^}/s/    scale(b, d);//
added: half root|s/w1\[j\] = a\[j\] \* HALF_ROOT/w1[j] = (a[j] as f64 * std::f64::consts::FRAC_1_SQRT_2) as f32/
added: half root's last bit|s/= 0.707_106_77;/= 0.707_106_7;/
added: first|s/let w11 = (0.5 \* a\[0\] + 1.0) \* HALF_ROOT/let w11 = 0.5 * a[0] * HALF_ROOT + HALF_ROOT/
added: k2|s/w21 \* gamma1 \* w11 - w21/w21 * (gamma1 * w11 - 1.0)/
added: squares|s/alpha1 + (k1 \* k1) \* dee/alpha1 + k1 * (k1 * dee)/
added: second square|s/alpha2 - (k2 \* k2) \* dee/alpha2 - k2 * (k2 * dee)/
added: alpha 1|s/dee \*= alpha1;/dee *= new1;/
added: alpha 2|s/            dee \*= alpha2;//
added: old ell|s/w2\[p\] -= k2 \* \*ell/w2[p] -= k2 * (*ell - gamma1 * w1[p])/
added: writes d 0|s/        for j in 1..n {$/        d[0] = 1.0;\n&/
removed: upper half|s/if i > j { at(i as usize, j as usize) }/if i < j { at(i as usize, j as usize) }/
removed: first row|s/\*a = -get(i, p\[0\])/*a = -get(i, 0)/
removed: by t|s/l\[r \* skip + i\] \/ d\[i\]/l[r * skip + i] * (1.0 \/ d[i])/
removed: one|s/        a\[0\] += 1.0;//
removed: d stays|s/    d.copy_within(r + 1..n, r);//
moved: rows above|/^pub fn remove_row_and_column/,/^}/s/for i in 0..r {/for i in 1..r {/
moved: rows below|s/a.copy_within(next..next + r, i \* skip);//
moved: corner|s/a.copy_within(next + r + 1..next + n, i \* skip + r);/a.copy_within(next + r..next + n - 1, i * skip + r);/
8 rows: order of a sum|/^unsafe fn add_products/,/^}/s/for k in 0..4 {/for k in [1, 0, 2, 3] {/
8 rows: second group|s/add_products(&mut second, &\[rows\[1\]\], b, i, i + 4);//
8 rows: order in the group|/^unsafe fn finish_four/,/^}/s/for before in 0..k {/for before in (0..k).rev() {/
8 rows: the last few|s/sums\[k\] += l\[(i + k) \* skip + i + before\] \* rest\[before\];//
8 columns: second group|s/if q == 1 {/if q == 9 {/
8 columns: in the group|s/for below in (k + 1..4).rev() {$/for below in k + 1..4 {/
8 columns: from above|s/for row in (column..left).rev()/for row in column..left/
8 columns: the last few|s/for row in (i + 1..left).rev()/for row in i + 1..left/
four: second row in one|s/_mm_sub_ps(_mm_sub_ps(b\[1\], sums\[1\]), _mm_mul_ps(l(1, 0), x0))/_mm_sub_ps(b[1], add_product(sums[1], l(1, 0), x0))/
four: fourth row in one|s/_mm_sub_ps(_mm_sub_ps(b\[3\], sums\[3\]), _mm_mul_ps(l(3, 2), x2))/_mm_sub_ps(b[3], add_product(sums[3], l(3, 2), x2))/
four: order of the first group|s/add_product(add_product(sums\[k\], l(k, 0), x0), l(k, 1), x1)/add_product(add_product(sums[k], l(k, 1), x1), l(k, 0), x0)/
four: lower in one|s/ - z\[1\]\[2 + k\] - lower \* p\[0\];/ - (z[1][2 + k] + lower * p[0]);/
four: corner|s/        z\[2\]\[3\] += p2 \* q1;//
four: minus zero|/^unsafe fn factor_four/,/^}/s/(0.0 + z21 \* q2)/(z21 * q2)/
LIST
grep -F -- "${1:-|}" "$WORK/list" > "$WORK/some" && mv "$WORK/some" "$WORK/list"
total=$(wc -l < "$WORK/list")
seq "$total" | xargs -P "$(nproc)" --process-slot-var=SLOT -n 1 sh "$WORK/one.sh" | tee "$WORK/result"
caught=$(grep -c '^caught' "$WORK/result" || true)
echo "$caught of $total mistakes caught"
[ "$caught" -eq "$total" ]

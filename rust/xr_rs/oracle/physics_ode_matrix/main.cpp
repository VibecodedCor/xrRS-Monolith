// Gives random input to ODE's own C++ and to what the game has now, and compares: ../physics_ode/rig.h
#include "rig.h"

BOTH(void, dSetZero, Out, int);
BOTH(void, dSetValue, Out, int, float);
BOTH(float, dDot, In, In, int);
BOTH(void, dMultiply0, Out, In, In, int, int, int);
BOTH(void, dMultiply1, Out, In, In, int, int, int);
BOTH(void, dMultiply2, Out, In, In, int, int, int);
BOTH(int, dFactorCholesky, Out, int);
BOTH(void, dSolveCholesky, In, Out, int);
BOTH(int, dInvertPDMatrix, In, Out, int);
BOTH(int, dIsPositiveDefinite, In, int);
BOTH(void, dFactorLDLT, Out, Out, int, int);
BOTH(void, dSolveL1, In, Out, int, int);
BOTH(void, dSolveL1T, In, Out, int, int);
BOTH(void, dVectorScale, Out, In, int);
BOTH(void, dSolveLDLT, In, In, Out, int, int);
BOTH(void, dLDLTAddTL, Out, Out, In, int, int);
BOTH(void, dLDLTRemove, Out*, const int*, Out, Out, int, int, int, int);
BOTH(void, dRemoveRowCol, Out, int, int, int);

enum { MULTIPLY, CHOLESKY, INVERSE, FACTOR, SOLVE_L, SOLVE_LT, SOLVE_LDLT, ADD, REMOVE, MOVE, TYPES };
const char* const type_name[TYPES] = {
	"product", "Cholesky", "inverse", "LDLT", "solve L", "solve L transposed", "solve LDLT", "LDLT, row added", "LDLT, row removed", "scaled, moved up"
};

// The answers of these are numbers to compare too.
#define ANSWERS(prefix) \
	static void prefix##factor(Out a, int n, Out ok) { *ok = float(prefix##dFactorCholesky(a, n)); } \
	static void prefix##definite(In a, int n, Out ok) { *ok = float(prefix##dIsPositiveDefinite(a, n)); } \
	static void prefix##invert(In a, Out to, int n, Out ok) { *ok = float(prefix##dInvertPDMatrix(a, to, n)); }
ANSWERS()
ANSWERS(then_)

typedef std::vector<float> Numbers;
static int pad(int n) { return n > 1 ? (n + 3) & ~3 : n; }
static Numbers some(int count, float size)
{
	Numbers r(count);
	for (float& a : r) a = num(size);
	return r;
}
static Numbers joined(const Numbers& a, const Numbers& b)
{
	Numbers r = a;
	r.insert(r.end(), b.begin(), b.end());
	return r;
}
static int sizes() { return 1 + (below(4) ? below(8) : below(16) ? below(30) : below(90)); }

// A symmetric matrix that the solvers take: g * g^T, and something on the diagonal. Its upper half and what
// lies behind the rows are other numbers, which nobody should look at.
static Numbers symmetric(int n, int skip)
{
	Numbers a = some(n * skip, 9), g = some(n * n, 1);
	const bool broken = !below(12); // not positive definite
	for (int i = 0; i < n; ++i)
		for (int j = 0; j <= i; ++j)
		{
			float sum = i == j ? (broken ? -0.2f : g_style == GRID ? 1.f : 0.05f + unit()) : 0.f;
			for (int k = 0; k < n; ++k) sum += g[i * n + k] * g[j * n + k];
			a[i * skip + j] = sum;
		}
	// A row of zeros below a negative number: its place on the diagonal is -0, and so is what comes off it.
	if (n > 1 && !below(16))
	{
		const int i = 1 + below(n - 1);
		a[0] = -1 - unit();
		for (int j = 0; j < i; ++j) a[i * skip + j] = 0.f;
		a[i * skip + i] = -0.f;
	}
	return a;
}

static void products()
{
	const int p = sizes(), q = sizes(), s = below(3) ? 1 + below(12) : 1;
	// One row and some numbers more than it needs: what is written there would show.
	const Numbers a = some(p * pad(s) + 4, 5), b = some(std::max(p * pad(q), q * pad(p)), 2), c = some(std::max(q * pad(s), s * pad(q)), 2);
	COMPARE(MULTIPLY, a.data(), int(a.size()), dMultiply0, r, b.data(), c.data(), p, q, s);
	COMPARE(MULTIPLY, a.data(), int(a.size()), dMultiply1, r, b.data(), c.data(), p, q, s);
	COMPARE(MULTIPLY, a.data(), int(a.size()), dMultiply2, r, b.data(), c.data(), p, q, s);
}

static void cholesky()
{
	const int n = below(2) ? 3 : sizes(), skip = pad(n), all = n * skip;
	const Numbers a = symmetric(n, skip);
	const Numbers a_ok = joined(a, {7}), i_ok = joined(some(all, 5), {7});
	COMPARE(CHOLESKY, a_ok.data(), all + 1, factor, r, n, &r[all]);
	const float nothing = 7;
	COMPARE(CHOLESKY, &nothing, 1, definite, a.data(), n, r);
	COMPARE(INVERSE, i_ok.data(), all + 1, invert, a.data(), r, n, &r[all]);
	Numbers l = a;
	then_dFactorCholesky(l.data(), n);
	const Numbers b = some(n + 2, 5);
	COMPARE(CHOLESKY, b.data(), n + 2, dSolveCholesky, l.data(), r, n);
}

static void ldlt()
{
	const int n = sizes(), skip = pad(n) + (below(4) ? 0 : 4 * below(5)), all = n * skip;
	const Numbers a = symmetric(n, skip);
	const Numbers a_d = joined(a, some(n + 1, 5));
	COMPARE(FACTOR, a_d.data(), all + n + 1, dFactorLDLT, r, r + all, n, skip);
	Numbers l = a, d = some(n + 1, 5);
	then_dFactorLDLT(l.data(), d.data(), n, skip);
	if (!below(4)) l = some(all, 0.7f);
	const Numbers b = some(n + 2, 5);
	COMPARE(SOLVE_L, b.data(), n + 2, dSolveL1, l.data(), r, n, skip);
	COMPARE(SOLVE_LT, b.data(), n + 2, dSolveL1T, l.data(), r, n, skip);
	COMPARE(SOLVE_LDLT, b.data(), n + 2, dSolveLDLT, l.data(), d.data(), r, n, skip);
	const int some_of = below(n + 2) - 1; // none, or fewer than none
	const float value = num(5);
	COMPARE(MOVE, b.data(), n + 2, dSetZero, r, std::max(some_of, 0));
	COMPARE(MOVE, b.data(), n + 2, dSetValue, r, std::max(some_of, 0), value);
	const float nothing = 7;
	compare(MULTIPLY, "dDot", &nothing, 1, [&](Out r) { *r = then_dDot(b.data(), d.data(), some_of); }, [&](Out r) { *r = dDot(b.data(), d.data(), some_of); });
	COMPARE(MOVE, b.data(), n + 2, dVectorScale, r, d.data(), n);
	const Numbers both = joined(l, d);
	const Numbers first = some(n, g_style == NASTY ? 2.f : 0.4f);
	COMPARE(ADD, both.data(), all + n + 1, dLDLTAddTL, r, r + all, first.data(), n, skip);
	const int row = below(n);
	COMPARE(MOVE, a.data(), all, dRemoveRowCol, r, n, skip, row);

	// A factorised part of a, with its rows in another order. The solver keeps the rows of a by address.
	std::vector<int> order(n);
	for (int i = 0; i < n; ++i) order[i] = i;
	for (int i = n - 1; i > 0; --i) std::swap(order[i], order[below(i + 1)]);
	const int part = 1 + below(n), taken = below(part);
	Numbers source = a, small = some(all, 5), ds = some(n + 1, 5);
	std::vector<float*> rows(n);
	for (int i = 0; i < n; ++i) rows[i] = &source[i * skip];
	for (int i = 0; i < part; ++i)
		for (int j = 0; j <= i; ++j) small[i * skip + j] = rows[std::max(order[i], order[j])][std::min(order[i], order[j])];
	then_dFactorLDLT(small.data(), ds.data(), part, skip);
	const Numbers small_d = joined(small, ds);
	COMPARE(REMOVE, small_d.data(), all + n + 1, dLDLTRemove, rows.data(), order.data(), r, r + all, n, part, taken, skip);
}

void one_run()
{
	products();
	cholesky();
	ldlt();
}
#include "rig_main.h"

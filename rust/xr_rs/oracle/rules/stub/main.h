// What the main program of every piece starts with
#pragma once
#ifndef Device // or the piece has one with more in it
RigDevice Device;
#endif
RigCore Core;
CRandom Random;
static RigConfig config;
RigConfig* pSettings = &config;
static CRandom dice;
u32 pick(u32 n) { return ((u32(dice.randI()) << 15) | u32(dice.randI())) % n; }
float real(float from, float to) { return from + (to - from) * float(pick(1 << 20)) / float(1 << 20); }
static bool rig_survives; // set by games that go on after a failed assertion
struct RigFailure {};
[[noreturn]] void rig_fail(const char* what) { if (rig_survives) throw RigFailure(); fflush(stdout); fprintf(stderr, "failed: %s\n", what); _Exit(3); }
void Msg(LPCSTR f, ...) { va_list a; va_start(a, f); vfprintf(stderr, f, a); fputc('\n', stderr); va_end(a); }
void note(LPCSTR f, ...) { va_list a; va_start(a, f); vprintf(f, a); putchar('\n'); va_end(a); }
static std::vector<void (*)()> reports;
void xr_rs_add_exit_report(void (*f)()) { reports.push_back(f); }

void set_up();
void step();

int main(int count, char** args)
{
	if (count < 3)
		return 2;
	dice.seed(atoi(args[1]) * 7919 + 13);
	Random.seed(atoi(args[1]));
	Core.Params = count > 3 ? args[3] : "";
	set_up();
	for (int i = 0, n = atoi(args[2]); i < n; ++i)
	{
		note("step %d", i);
		step();
	}
	note("random %d %d", dice.randI(), Random.randI());
	fflush(stdout);
	for (auto report : reports)
		report();
	return 0;
}

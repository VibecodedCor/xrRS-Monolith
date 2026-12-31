// The second half of rig.h: needs TYPES, type_name and one_run().
#pragma once
int main(int argc, char** argv)
{
	const u64 runs = u64((argc > 1 ? atof(argv[1]) : 10) * 1000), seed = argc > 2 ? strtoull(argv[2], 0, 10) : 1;
	Core.Params = argc > 3 ? argv[3] : "";
	g_first = argc > 4;
	const u32 mxcsr = _mm_getcsr();
	for (g_run = 0; g_run < runs; ++g_run)
	{
		g_state = seed * 1000003 + g_run * 7919;
		g_style = Style(g_run % 5 < 3 ? SMOOTH : g_run % 5 == 3 ? GRID : NASTY);
		// The engine's own threads flush denormals to zero, others do not.
		_mm_setcsr(g_run & 1 ? mxcsr | 0x8040 : mxcsr);
		one_run();
	}
	_mm_setcsr(mxcsr);

	for (int t = 0; t < TYPES; ++t)
		printf("type %-22s%12llu   answers %llu %llu %llu\n", type_name[t], (unsigned long long)g_count[t], (unsigned long long)g_answers[t][0],
		       (unsigned long long)g_answers[t][1], (unsigned long long)g_answers[t][2]);
	int complaint = 0;
	for (const std::string& m : g_messages) if (m[0] == '!' && complaint++ < 12) puts(m.c_str());
	g_messages.clear();
	for (size_t i = 0; i < g_reports.size(); ++i) g_reports[i](); // a report can add another
	for (const std::string& m : g_messages) puts(m.c_str());
	puts(g_differ || complaint ? "DIFFERENT" : "identical");
	return g_differ || complaint;
}

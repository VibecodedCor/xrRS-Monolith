// Plays a random game on the sound engine and writes down everything that comes out of it: every
// OpenAL call with the sound it gets, what the AI hears, and what the game can ask.
//
//     plain|rig <seed> <frames> <command line of the game> [-v]
//
// The same seed gives the same game in every version of the engine.
#include "stdafx.h"
#ifdef XR_USE_RUST
#include "xr_rs_sound_engine.h"
#else
#include "SoundRender_CoreA.h"
#include "SoundRender_Emitter.h"
#include "SoundRender_Source.h"
#include "SoundRender_TargetA.h"
#endif
#include "../xrEngine/xrLevel.h"
#include "rig.h"
#include <filesystem>
#include <stdarg.h>
#include <thread>
#include <unistd.h>

extern float psSoundCull;

// ---- what the rig looks at inside the engine ----
#ifdef XR_USE_RUST
// The first fields of Emitter in src/sound/emitter.rs, under the names of the C++
struct CSoundRender_Emitter
{
	enum { stStopped };
	u32 m_current_state, m_stream_cursor, m_cur_handle_cursor;
	int iPaused;
	BOOL bMoved, b2D, bStopping, bRewind, need_preplay_update;
	float starting_delay, priority_scale, smooth_volume, occluder_volume, fade_volume, fTimeStarted, fTimeToStop, fTimeToPropagade;
	CSound_params p_source;
	Fvector occluder[3];
	bool isPlaying() const { return m_current_state != stStopped; }
};
static std::vector<CSoundRender_Emitter*> playing()
{
	std::vector<CSoundRender_Emitter*> all;
	xr_rs_snd_list(xr_rs_snd::engine, [](void* ctx, const XrRsSndItem* item)
	{
		CSoundRender_Emitter* e = (CSoundRender_Emitter*)item->sound;
		if (&e->p_source != item->params) rig_fail("the fields of a sound are somewhere else");
		((std::vector<CSoundRender_Emitter*>*)ctx)->push_back(e);
	}, &all);
	return all;
}
static bool has_tail(ref_sound& S, int i) { return S._p->tails[i]; }
static void device_news(bool default_changed) { xr_rs_snd_device_news(xr_rs_snd::engine, default_changed); }
#else
static auto& playing() { return SoundRenderA->s_emitters; }
static bool has_tail(ref_sound& S, int i) { return S._p->fn_attached[i].size(); }
static void device_news(bool default_changed) { (default_changed ? SoundRenderA->bPendingDefaultDeviceSwitch : SoundRenderA->bPendingDeviceListRefresh) = TRUE; }
#endif

// ---- output ----
static bool verbose;
static u64 frame_hash = 14695981039346656037ull;
static u32 lines;

static void add_hash(const char* s)
{
	for (; *s; ++s) frame_hash = (frame_hash ^ u8(*s)) * 1099511628211ull;
	frame_hash = (frame_hash ^ 10) * 1099511628211ull;
}
void say(const char* format, ...)
{
	char text[2048];
	va_list args;
	va_start(args, format);
	vsnprintf(text, sizeof(text), format, args);
	va_end(args);
	add_hash(text);
	++lines;
	if (verbose) puts(text);
}
u32 hash_bytes(const void* data, u32 size)
{
	u32 h = 2166136261u;
	for (u32 i = 0; i + 4 <= size; i += 4) h = (h ^ *(const u32*)((const u8*)data + i)) * 16777619u;
	return h ^ size;
}
void rig_fail(const char* what)
{
	fprintf(stderr, "stopped: %s\n", what);
	printf("stopped: %016llx\n", frame_hash);
	rig_reports();
	fflush(stdout);
	_exit(0);
}

// ---- random game ----
static u64 dice, answers;
static u32 next(u64& s) { s ^= s << 13; s ^= s >> 7; s ^= s << 17; return u32(s >> 16); }
u32 rnd() { return next(answers); }
static u32 below(u32 n) { return next(dice) % n; }
static bool chance(u32 n) { return below(n) == 0; }
static float unit() { return float(next(dice) & 0xffffff) / 16777216.f; }
static float between(float a, float b) { return a + (b - a) * unit(); }
static bool nasty_game;
static bool has_level; // a ray from an impossible place hits a triangle that is not there, so those games have no walls

static float nasty()
{
	static const u32 bits[] = {0, 0x80000000, 0x7f800000, 0xff800000, 0x7fc00000, 0x7f7fffff, 0xff7fffff, 1, 0x80000001, 0x00800000,
		0x3f800000, 0xbf800000, 0x3dcccccd, 0x33d6bf95, 0x3a83126f, 0x40600000, 0x41200000, 0x42700000, 0x4f000000};
	float f;
	memcpy(&f, &bits[below(sizeof(bits) / 4)], 4);
	return f;
}
static float maybe(float usual) { return nasty_game && chance(40) ? nasty() : usual; }
static Fvector place()
{
	const auto maybe = [](float usual) { return has_level ? usual : ::maybe(usual); };
	Fvector p;
	const float r = chance(3) ? 10.f : 120.f;
	p.set(maybe(between(-r, r)), maybe(between(-5, 5)), maybe(between(-r, r)));
	if (chance(30)) p.set(0, 0, 0);
	return p;
}

static std::vector<std::string> sounds;
static std::vector<ref_sound*> slots;
static CObject* object(u32 i) { return (CObject*)(size_t)(i * 64); }
static const int types[] = {0, 0x08000080, int(0x80200000), 0x20008000, sg_SourceType};

static std::vector<u8> read_file(const std::string& path)
{
	std::vector<u8> f;
	FILE* file = fopen(path.c_str(), "rb");
	if (!file) exit(fprintf(stderr, "no file %s\n", path.c_str()));
	fseek(file, 0, SEEK_END);
	f.resize(size_t(ftell(file)));
	rewind(file);
	if (fread(f.data(), 1, f.size(), file) != f.size()) exit(3);
	fclose(file);
	return f;
}

// Picks from the files that sounds.cpp made. Their names begin with what is special about them.
static void make_sounds()
{
	std::vector<std::string> pool, good;
	for (auto& entry : std::filesystem::directory_iterator("pool")) pool.push_back(entry.path().filename().string());
	std::sort(pool.begin(), pool.end());
	for (auto& name : pool) if (name[0] == 'g') good.push_back(name);
	const bool all_rates = !strstr(Core.Params, "-xr_rs_snd_44100_only"); // the C++ does not play them
	std::vector<std::string> other_rates;
	for (auto& name : pool) if (name[0] == 'r') other_rates.push_back(name);
	const u32 count = 12 + below(30);
	const bool fatal_files = chance(6); // some end the game when they are first used
	for (u32 i = 0; i < count; ++i)
	{
		std::string from = good[below(u32(good.size()))];
		if (i && chance(8)) from = pool[below(u32(pool.size()))];
		if (all_rates && chance(3)) from = other_rates[below(u32(other_rates.size()))];
		if ((from[0] == 'n' && !fatal_files) || !i) from = good[below(u32(good.size()))];
		std::vector<u8> f = read_file("pool/" + from);

		char name[64];
		snprintf(name, sizeof(name), i && chance(15) ? "sound.v2\\number_%u" : "sound\\number_%u", i);
		const std::string file = std::string(name) + ".ogg";
		if (i && fatal_files && chance(30)) f.clear();
		if (i && chance(15)) FS.files["$level$/" + file] = f; // the engine finds it but opens another
		if (i && chance(30)) FS.files[file] = f;
		if (i == 0 || !chance(25)) FS.files["$game_sounds$/" + file] = f;
		sounds.push_back(name);
	}
	FS.files["$game_sounds$/$no_sound.ogg"] = FS.files["$game_sounds$/" + sounds[0] + ".ogg"];
}

static void make_reverbs()
{
	IWriter F;
	for (u32 i = 0; i < 6; ++i)
	{
		F.open_chunk(i);
		const u32 version = i < 3 ? 4 : i < 5 ? 5 : below(8);
		F.w_u32(version);
		char name[16];
		snprintf(name, sizeof(name), "Reverb%u", i);
		F.w_stringZ(name);
		for (int k = 0; k < 12; ++k)
		{
			const bool millibels = version <= 4 && (k < 2 || k == 7 || k == 11);
			F.w_float(maybe(millibels ? between(-3000, 500) : between(0, 1.5f)));
		}
		F.w_u32(below(26));
		if (version == 5)
		{
			for (int k = 0; k < 3; ++k) F.w_float(unit());
			F.w_u32(below(2));
			for (int k = 0; k < 9; ++k) F.w_float(maybe(k == 6 ? 5000 * unit() : unit()));
		}
		F.close_chunk();
	}
	FS.files["$game_data$/" SNDENV_FILENAME] = F.d;
}

static void triangle(Fvector* v)
{
	v[0] = place();
	for (int i = 1; i < 3; ++i) v[i].set(v[0].x + between(-40, 40), v[0].y + between(-40, 40), v[0].z + between(-40, 40));
}

static void load_level(CDB::MODEL*& walls)
{
	const u32 count = 20 + below(200);
	std::vector<Fvector> verts(count * 3);
	std::vector<CDB::TRI> tris(count);
	for (u32 i = 0; i < count; ++i)
	{
		const bool was = nasty_game;
		nasty_game = false;
		triangle(&verts[i * 3]);
		nasty_game = was;
		for (u32 k = 0; k < 3; ++k) tris[i].verts[k] = i * 3 + k;
		tris[i].dummy = below(6) | below(6) << 16;
	}
	xr_delete(walls);
	if (!chance(4))
	{
		walls = xr_new<CDB::MODEL>();
		walls->build(verts.data(), int(verts.size()), tris.data(), int(count));
	}
	Sound->set_geometry_occ(walls);

	if (!chance(4))
	{
		IWriter F;
		F.open_chunk(0);
		F.w_u32(0);
		F.close_chunk();
		F.open_chunk(1);
		for (u32 i = 0; i < count; ++i)
		{
			F.w(&verts[i * 3], 36);
			F.w_u32(below(3));
			F.w_float(chance(6) ? 0.f : unit());
			if (chance(3)) F.w(&F.d[F.d.size() - 44], 44); // the same wall again
		}
		F.close_chunk();
		IReader I(F.d.data(), int(F.d.size()));
		Sound->set_geometry_som(&I);
	}
	else Sound->set_geometry_som(nullptr);

	if (!chance(4))
	{
		IWriter F;
		F.open_chunk(0);
		for (u32 i = 0; i < 6; ++i)
		{
			char name[16];
			snprintf(name, sizeof(name), "rEVERB%u", (i * 5 + 1) % 6);
			F.w_stringZ(name);
		}
		F.close_chunk();
		F.open_chunk(1);
		hdrCFORM H;
		memset(&H, 0, sizeof(H));
		H.vertcount = count * 3;
		H.facecount = count;
		F.w(&H, sizeof(H));
		F.w(verts.data(), count * 36);
		F.w(tris.data(), count * 16);
		F.close_chunk();
		IReader I(F.d.data(), int(F.d.size()));
		Sound->set_geometry_env(&I);
	}
	else Sound->set_geometry_env(nullptr);
}

static void __stdcall heard(ref_sound_data_ptr S, float range)
{
	say("heard %x %a", S->g_type, range == range ? range : NAN);
	// Whoever hears something can end sounds that others are still to be told of.
	if (chance(4)) slots[below(u32(slots.size()))]->stop();
}

static void number(const char* what, float f) { say("%s %a", what, f == f ? f : NAN); }
static void look(CSoundRender_Emitter& e)
{
	say("emitter %d %u %u %d %d %d %d %d", e.m_current_state, e.m_stream_cursor, e.m_cur_handle_cursor, e.iPaused, e.bMoved, e.bStopping,
	    e.bRewind, e.need_preplay_update);
	const float f[] = {e.starting_delay, e.smooth_volume, e.occluder_volume, e.fade_volume, e.fTimeStarted, e.fTimeToStop, e.fTimeToPropagade,
		e.p_source.velocity.x, e.p_source.velocity.y, e.p_source.velocity.z, e.p_source.freq, e.p_source.max_distance, e.p_source.max_ai_distance};
	for (float x : f) number(" ", x);
	for (int i = 0; i < 3; ++i) number(" occluder", e.occluder[i].x);
}

// Puts numbers into a sound that no ordinary game would
static void scramble(CSoundRender_Emitter& e)
{
	CSound_params& p = e.p_source;
	float* const f[] = {&e.starting_delay, &e.priority_scale, &e.smooth_volume, &e.occluder_volume, &e.fade_volume, &e.fTimeToStop,
		&e.fTimeToPropagade, &p.curVelocity.x, &p.accVelocity.y, &p.base_volume, &p.volume, &p.freq, &p.min_distance, &p.max_distance,
		&p.max_ai_distance, &p.pitch_variation, &p.position.x};
	for (u32 i = 1 + below(3); i; --i) *f[below(has_level ? 16 : 17)] = nasty();
	if (chance(3)) e.fTimeStarted = chance(6) ? NAN : e.fTimeStarted + between(chance(2) ? -60 : -2, 4);
	if (chance(6)) p.position = place();
	if (chance(4)) e.need_preplay_update = !e.need_preplay_update;
}

// The same name as scripts and configs may write it
static std::string spelled(std::string name)
{
	if (chance(3)) for (char& c : name) if (chance(3)) c = char(toupper(c));
	if (chance(5)) name += chance(2) ? ".ogg" : ".WAV";
	return name;
}

static void play(ref_sound& S)
{
	// A looped sound with a tail stops at an assertion of the C++ when it starts over. Loops of a few
	// samples are slow to play, so they are rare.
	const float length = S.get_length_sec();
	const bool can_loop = (length <= 0.f || length > (chance(20) ? 0.f : 0.02f)) && !has_tail(S, 0);
	const u32 flags = (chance(3) && can_loop ? sm_Looped : 0) | (chance(6) ? sm_2D : 0) | (chance(20) ? sm_Intro : 0);
	const float delay = chance(4) ? maybe(between(0, 1.5f)) : chance(10) ? 0.0005f : 0.f;
	CObject* O = object(below(5));
	const Fvector pos = place();
	switch (below(3))
	{
	case 0: S.play(O, flags, delay);
		if (chance(2)) S.set_position(pos);
		break;
	case 1: S.play_at_pos(O, pos, flags, delay);
		break;
	default:
		{
			Fvector at = pos;
			float vol = maybe(unit()), freq = maybe(between(0.5f, 1.5f));
			Fvector2 range;
			range.set(between(0.1f, 5), between(5, 200));
			S.play_no_feedback(O, flags, delay, chance(8) ? nullptr : &at, chance(2) ? &vol : nullptr, chance(2) ? &freq : nullptr, chance(2) ? &range : nullptr);
		}
	}
	// Stereo sounds have no position in the game. Give some one, for the tests that ask.
	if (CSoundRender_Emitter* E = (CSoundRender_Emitter*)S._feedback())
		if (nasty_game && chance(3)) E->p_source.position = place();
}

// Plugs in, unplugs, chooses another one in the options, and asks how loud it is
static void devices()
{
	static const char* const names[] = {"Default Device", "Speakers (one)", "headphones on usb", "Generic Hardware", "not there"};
	float a = 0, b = 0, c = 0;
	switch (below(5))
	{
	case 0: rig_devices = chance(12) ? 0 : 1 + below(15);
		if (chance(8)) rig_devices |= 32 << below(3);
		break;
	case 1: if (chance(3)) Sound->switch_device(names[below(5)]);
		break;
	case 2: say("loudness %d", Sound->get_output_loudness(a, b, c));
		say("%a %a %a", a, b, c);
		break;
	case 3: Sound->set_master_volume(maybe(unit()));
		break;
	default:
		reverb_overwrite = chance(3);
		float* const f[] = {&psReverbDensity, &psReverbDiffusion, &psReverbGain, &psReverbGainHF, &psReverbGainLF, &psReverbDecayTime,
			&psReverbDecayHFRatio, &psReverbDecayLFRatio, &psReverbReflectionsGain, &psReverbReflectionsDelay, &psReverbLateReverbGain,
			&psReverbLateReverbDelay, &psReverbEchoTime, &psReverbEchoDepth, &psReverbModulationTime, &psReverbModulationDepth,
			&psReverbAirAbsorptionGainHF, &psReverbHFReference, &psReverbLFReference, &psReverbRoomRolloffFactor};
		for (float* x : f) *x = unit();
		psReverbDecayHFLimit = below(2);
	}
}

// What the console offers
static void look_at_devices()
{
	say("device %s", snd_device_name.c_str());
	for (xr_token* t = snd_devices_token; t && t->name; ++t) say("  %d %s", t->id, t->name);
}

static int pauses = 1;
static void act(Fvector& ear, CDB::MODEL*& walls)
{
	ref_sound& S = *slots[below(u32(slots.size()))];
	CSoundRender_Emitter* E = (CSoundRender_Emitter*)S._feedback();
	switch (below(41))
	{
	case 0: case 1: case 2: case 3: case 4: case 5: case 6: case 7:
		if (!S._handle())
		{
			S.create(spelled(sounds[below(u32(sounds.size()))]).c_str(), chance(5) ? st_Music : st_Effect, types[below(5)]);
#ifdef XR_USE_RUST
			const CSound_source& F = *S._handle();
			const u32 rate = F.rate(), bytes_per_second = F.bytes_per_second();
			const float numbers[] = {F.base_volume(), F.min_distance(), F.max_distance(), F.max_ai_distance()};
#else
			const CSoundRender_Source& F = *(CSoundRender_Source*)S._handle();
			const u32 rate = F.m_wformat.nSamplesPerSec, bytes_per_second = F.m_wformat.nAvgBytesPerSec;
			const float numbers[] = {F.m_fBaseVolume, F.m_fMinDist, F.m_fMaxDist, F.m_fMaxAIDist};
#endif
			say("source %s: %u %u %u, %u bytes, %a s, %a %a %a %a %x", F.file_name(), F.channels_num(), rate, bytes_per_second,
				F.bytes_total(), F.length_sec(), numbers[0], numbers[1], numbers[2], numbers[3], F.game_type());
		}
		play(S);
		break;
	case 8: S.stop();
		break;
	case 9: S.stop_deffered();
		break;
	case 10: case 11: case 12: case 13: S.set_position(place());
		break;
	case 14: case 15: if (E) S.set_position(Fvector().set(E->p_source.position.x + unit(), E->p_source.position.y, E->p_source.position.z - unit()));
		break;
	case 16: S.set_frequency(maybe(between(0.3f, 2.5f)));
		break;
	case 17: S.set_volume(maybe(unit() * 1.5f));
		break;
	case 18: S.set_range(maybe(between(0, 10)), maybe(between(10, 150)));
		break;
	case 19: S.set_priority(maybe(between(0, 3)));
		break;
	case 20: if (!E) S.destroy();
		break;
	case 21:
		if (S._handle() && !has_tail(S, 1) && chance(3)
			&& !(E && E->m_current_state != CSoundRender_Emitter::stStopped && E->fTimeToStop > 1e9f))
			for (u32 i = 1 + below(2); i && !has_tail(S, 1); --i)
				S.attach_tail(spelled(sounds[below(u32(sounds.size()))]).c_str());
		break;
	case 22:
		{
			const bool on = pauses > 1 && chance(2);
			if (chance(8) || on) say("pauses %d", pauses = Sound->pause_emitters(!on));
		}
		break;
	case 23: Sound->object_relcase(object(below(5)));
		break;
	case 24: Sound->set_ai_range(types[below(4)], maybe(between(-5, 30)), maybe(between(-10, 90)));
		break;
	case 25: if (chance(5)) Sound->clear_ai_ranges();
		break;
	case 26: ear = place();
		break;
	case 27: psSoundVEffects = unit(); psSoundVMusic = unit(); psSoundVFactor = chance(3) ? unit() : 1.f;
		break;
	case 28: psSoundCull = chance(3) ? 0.1f : 0.01f; psSoundRolloff = chance(4) ? 0.f : unit(); psSoundOcclusionScale = unit();
		break;
	case 29: psSpeedOfSound = chance(2) ? 1.f : between(0.2f, 2.f);
		break;
	case 30:
		soundSmoothingParams::pitchVariationPower = chance(2) ? 0.f : 2.f * unit();
		soundSmoothingParams::distanceBasedDelayPower = maybe(chance(2) ? 1.f : 2.f * unit());
		soundSmoothingParams::distanceBasedDelayMinDistance = maybe(between(0, 80));
		soundSmoothingParams::power = maybe(between(0, 5));
		soundSmoothingParams::alpha = unit();
		break;
	case 31: psSoundMaxDistanceMultiplier = between(0.3f, 2.f); psSoundMaxAIDistanceMultiplier = between(0.3f, 2.f);
		break;
	case 32: snd_efx_environment_change_time = maybe(between(0.01f, 4.f));
		break;
	case 33: number("to the AI", Sound->get_occlusion_to(place(), place(), maybe(unit())));
		break;
	case 34: if (chance(60) && has_level) load_level(walls);
		break;
	case 35: if (chance(60)) Sound->_restart();
		break;
	case 36: if (chance(300)) Sound->stop_emitters();
		break;
	case 37: if (S._feedback()) say("time %u %d %a", S._feedback()->play_time(), S._feedback()->is_2D(), S.get_params()->position.x);
		break;
	case 38: if (E && chance(8)) S._feedback()->switch_to_3D();
		break;
	case 39: devices();
		break;
	default: if (nasty_game && E && E->isPlaying()) scramble(*E);
	}
}

#ifdef XR_USE_RUST
// With -threads: what the game's other threads do during a frame. Nothing of it can be compared, but nothing may break.
static void meanwhile(u32 number, const std::atomic<bool>& stop)
{
	u64 own = number + 77;
	std::vector<ref_sound> mine(6);
	while (!stop)
	{
		ref_sound& S = mine[next(own) % mine.size()];
		usleep(50);
		const float x = float(next(own) % 200) - 100.f;
		const Fvector at = Fvector().set(x, 0, -x);
		switch (next(own) % 12)
		{
		case 0: S.create(sounds[next(own) % sounds.size()].c_str(), st_Effect, 0x08000080);
			break;
		case 1: S.destroy();
			break;
		case 2: case 3: if (S._handle()) S.play_at_pos(object(number), at, next(own) % 3 ? 0 : sm_Looped);
			break;
		case 4: if (S._handle()) S.play_no_feedback(object(number), 0, 0, (Fvector*)&at);
			break;
		case 5: if (S._feedback()) S.set_position(at);
			break;
		case 6: if (S._feedback()) S.stop();
			break;
		case 7: Sound->get_occlusion_to(at, Sound->listener_position());
			break;
		case 8:
			{
				CSound_stats s;
				CSound_stats_ext all;
				Sound->statistic(&s, &all);
			}
			break;
		case 9: Sound->object_relcase(object(number));
			break;
		case 10: if (S._handle() && !has_tail(S, 1) && !S._feedback()) S.attach_tail(sounds[0].c_str());
			break;
		default: Random.randF();
		}
	}
}
#endif

#include "../../common/game_files.h"

int main(int argc, char** argv)
{
	if (argc < 4) return 2;
	const u32 frames = u32(atoi(argv[2]));
	dice = strtoull(argv[1], 0, 10) * 0x9E3779B97F4A7C15ull + 1;
	answers = dice ^ 0x5555555555ull;
	snprintf(Core.Params, sizeof(Core.Params), "%s", argv[3]);
	verbose = argc > 4;
	nasty_game = chance(2);
	has_level = !nasty_game || !chance(3);
	Random.seed(int(next(dice)));

	make_sounds();
	make_reverbs();
	Core.ParamsData.prefetch = chance(3);
	psSoundTargets = chance(8) ? 1 : 2 + below(24);
	psSoundCacheSizeMB = 1;
	rig_max_sources = chance(4) ? 1 + below(12) : 1000;
	rig_devices = 1 + below(15);
	if (chance(100)) rig_devices = 128;
	if (chance(12)) psSoundFlags.set(ss_EFX, FALSE);
	if (chance(3)) snd_device_name = chance(2) ? "generic hardware" : "of old";
	rig_clock = 1000;
#ifdef XR_USE_RUST
	give_rust_files<FS_FileSet>(FS);
#endif
	CSound_manager_interface::_create(0);
	CSound_manager_interface::_create(1);
	Sound->set_handler(heard);
	for (u32 i = 0; i < 48; ++i) slots.push_back(new ref_sound);
	CDB::MODEL* walls = nullptr;
	if (has_level) load_level(walls);

#ifdef XR_USE_RUST
	static std::atomic<bool> others_stop{false};
	std::vector<std::thread> others;
	if (strstr(Core.Params, "-threads"))
		for (u32 i = 0; i < 3; ++i) others.emplace_back([i] { meanwhile(i, others_stop); });
#endif

	Fvector ear = place(), dir, up;
	u64 total_lines = 0;
	for (u32 f = 0; f < frames; ++f)
	{
		for (u32 n = below(8); n; --n) act(ear, walls);
		rig_clock += chance(200) ? 5.0 : chance(50) ? 0.0 : 0.002 + 0.05 * unit();
		if (!chance(3)) ear.add(Fvector().set(unit() - .5f, 0, unit() - .5f));
		if (!_valid(ear) && chance(5)) ear = place();
		dir.random_dir();
		up.random_dir();
		if (chance(40)) device_news(false);
		if (chance(40)) device_news(true);
		Sound->update(ear, dir, up);
		if (Sound->i_locked()) say("still busy");
		for (CSoundRender_Emitter* e : playing()) look(*e);
		const Fvector at = Sound->listener_position();
		if (_valid(at)) say("listener %a %a %a", at.x, at.y, at.z);
		if (chance(20))
		{
			CSound_stats s;
			Sound->statistic(&s, nullptr);
			look_at_devices();
			say("stats %u %u %u %u %u", s._rendered, s._simulated, s._cache_hits, s._cache_misses, s._events);
		}
		if (f % 50 == 49 || verbose) printf("frame %u: %016llx, %u sounds, %u lines\n", f, frame_hash, u32(playing().size()), lines);
		total_lines += lines;
		lines = 0;
	}
#ifdef XR_USE_RUST
	others_stop = true;
	for (std::thread& t : others) t.join();
	std::vector<ref_sound_data_ptr> data;
	for (ref_sound* s : slots) if (s->_p) data.push_back(s->_p);
	for (ref_sound* s : slots) s->destroy();
	Sound->stop_emitters(); // the C++ stops only some of the others, without need
	CSound_manager_interface::_destroy();
	// The C++ forgets those of the voices that still play.
	if (FS.opened) rig_fail("files are still open");
	for (ref_sound_data_ptr& d : data) if (d->dwReference != 1 || d->feedback) rig_fail("a sound is held for ever, or let go too often");
#else
	for (ref_sound* s : slots) s->destroy();
	Sound->stop_emitters();
	Sound->_clear();
#endif
	printf("end: %016llx, %llu lines\n", frame_hash, total_lines);
	rig_reports();
	fflush(stdout);
	_exit(0);
}

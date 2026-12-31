// OpenAL that plays nothing and writes down every call. What it answers is random, but depends
// only on the calls before.
#include "stdafx.h"
#include <AL/al.h>
#include <AL/alc.h>
#include <AL/efx.h>
#include "../rig.h"

static ALuint names = 1;
static std::map<ALuint, int> queued;
static std::map<ALuint, ALsizei> rates, source_rates;

// OpenAL refuses buffers for a source that already has some with another rate. 0: a file without sound
static void same_rate(ALuint source, ALuint buffer)
{
	if (!rates[buffer]) return;
	ALsizei& known = source_rates[source];
	if (known && known != rates[buffer]) rig_fail("a voice gets different sample rates");
	known = rates[buffer];
}

extern "C"
{
	static void set_f(const char* f, ALuint o, ALenum p, ALfloat v) { say("%s %u %x %a", f, o, p, v == v ? v : NAN); }
	static void gen(const char* f, ALsizei n, ALuint* out) { for (int i = 0; i < n; ++i) out[i] = names++; say("%s %d", f, n); }

	void alGenBuffers(ALsizei n, ALuint* b) { gen("GenBuffers", n, b); }
	void alDeleteBuffers(ALsizei n, const ALuint* b) { say("DeleteBuffers %u", b[0]); }
	void alBufferData(ALuint b, ALenum format, const ALvoid* data, ALsizei size, ALsizei freq)
	{
		say("BufferData %u %x %d %d %08x", b, format, size, freq, hash_bytes(data, size));
		if (size % (format == AL_FORMAT_STEREO16 ? 4 : 2)) rig_fail("a buffer ends inside a sample");
		rates[b] = freq;
	}
	static u32 sources;
	static ALenum error = AL_NO_ERROR;
	void alGenSources(ALsizei n, ALuint* s)
	{
		if (sources >= rig_max_sources) { error = AL_OUT_OF_MEMORY; *s = 0; return say("no more sources"); }
		++sources;
		gen("GenSources", n, s);
	}
	void alDeleteSources(ALsizei n, const ALuint* s) { --sources; say("DeleteSources %u", s[0]); }
	ALboolean alIsSource(ALuint s) { return s ? AL_TRUE : AL_FALSE; }
	void alSourcei(ALuint s, ALenum p, ALint v) { say("Sourcei %u %x %d", s, p, v); if (p == AL_BUFFER) queued[s] = 0, source_rates.erase(s); }
	void alSource3i(ALuint s, ALenum p, ALint a, ALint b, ALint c) { say("Source3i %u %x %d %d %d", s, p, a, b, c); }
	void alSourcef(ALuint s, ALenum p, ALfloat v) { set_f("Sourcef", s, p, v); }
	void alSource3f(ALuint s, ALenum p, ALfloat a, ALfloat b, ALfloat c) { set_f("Source3f", s, p, a); set_f(" y", s, p, b); set_f(" z", s, p, c); }
	void alSourcePlay(ALuint s) { say("Play %u", s); }
	void alSourceStop(ALuint s) { say("Stop %u", s); }
	void alSourceQueueBuffers(ALuint s, ALsizei n, const ALuint* b) { say("Queue %u %d %u", s, n, b[0]); queued[s] += n; same_rate(s, b[0]); }
	void alSourceUnqueueBuffers(ALuint s, ALsizei n, ALuint* b) { *b = 1000000 + s; queued[s] -= n; say("Unqueue %u", s); }
	void alGetSourcei(ALuint s, ALenum p, ALint* v)
	{
		if (p == AL_BUFFERS_PROCESSED) *v = rnd() % 3 ? 0 : int(rnd() % (queued[s] + 1));
		else *v = rnd() % 8 ? AL_PLAYING : AL_STOPPED;
	}
	void alListenerf(ALenum p, ALfloat v) { set_f("Listenerf", 0, p, v); }
	void alListener3f(ALenum p, ALfloat a, ALfloat b, ALfloat c) { set_f("Listener3f", 0, p, a); set_f(" y", 0, p, b); set_f(" z", 0, p, c); }
	void alListenerfv(ALenum p, const ALfloat* v) { for (int i = 0; i < 6; ++i) set_f("Listenerfv", i, p, v[i]); }
	ALenum alGetError() { const ALenum e = error; error = AL_NO_ERROR; return e; }
	const ALchar* alGetString(ALenum) { return "text"; }

	static void effect_i(ALuint e, ALenum p, ALint v) { say("effect %u %x %d", e, p, v); }
	static void effect_f(ALuint e, ALenum p, ALfloat v) { set_f("effect", e, p, v); }
	static void effect_fv(ALuint e, ALenum p, const ALfloat* v) { for (int i = 0; i < 3; ++i) set_f("effect", e, p, v[i]); }
	static void gen_effects(ALsizei n, ALuint* e) { gen("GenEffects", n, e); }
	static void delete_effects(ALsizei n, const ALuint* e) { say("DeleteEffects %u", e[0]); }
	static ALboolean is_effect(ALuint) { return AL_TRUE; }
	static void unused() { rig_fail("an OpenAL function the rig does not have"); }
	void* alGetProcAddress(const ALchar* name)
	{
		const std::string n = name;
		if (n == "alGenEffects" || n == "alGenAuxiliaryEffectSlots") return (void*)gen_effects;
		if (n == "alDeleteEffects" || n == "alDeleteAuxiliaryEffectSlots") return (void*)delete_effects;
		if (n == "alIsEffect" || n == "alIsAuxiliaryEffectSlot") return (void*)is_effect;
		if (n == "alEffecti" || n == "alAuxiliaryEffectSloti") return (void*)effect_i;
		if (n == "alEffectf" || n == "alAuxiliaryEffectSlotf") return (void*)effect_f;
		if (n == "alEffectfv") return (void*)effect_fv;
		return (void*)unused;
	}

	// ---- devices ----
	static const char* const device_names[] = {"OpenAL Soft on Speakers (one)", "OpenAL Soft on Headphones on USB", "Generic Hardware",
		"OpenAL Soft on \xd0\x9a\xd0\xbe\xd0\xbb\xd0\xbe\xd0\xbd\xd0\xba\xd0\xb8"};
	static size_t handles = 16;

	ALCdevice* alcOpenDevice(const ALCchar* name)
	{
		say("OpenDevice %s", name);
		for (u32 i = 0; i < 4; ++i)
			if (!strcmp(name, device_names[i]) && !(rig_devices & 1 << i)) return nullptr;
		if (rig_devices & 32 && strcmp(name, "default")) return nullptr;
		return (ALCdevice*)++handles;
	}
	ALCboolean alcCloseDevice(ALCdevice* d) { say("CloseDevice %u", u32(size_t(d))); return ALC_TRUE; }
	ALCcontext* alcCreateContext(ALCdevice* d, const ALCint*)
	{
		say("CreateContext %u", u32(size_t(d)));
		return rig_devices & 64 ? nullptr : (ALCcontext*)++handles;
	}
	void alcDestroyContext(ALCcontext* c) { say("DestroyContext %u", u32(size_t(c))); }
	ALCboolean alcMakeContextCurrent(ALCcontext* c) { say("MakeContextCurrent %u", u32(size_t(c))); return ALC_TRUE; }
	const ALCchar* alcGetString(ALCdevice* d, ALCenum what)
	{
		if (d || what == ALC_DEFAULT_DEVICE_SPECIFIER) return "default";
		static char list[256];
		char* at = list;
		for (u32 i = 0; i < 4; ++i)
			if (rig_devices & 1 << i) at = strcpy(at, device_names[i]) + strlen(device_names[i]) + 1;
		*at = 0;
		return list;
	}
	void alcGetIntegerv(ALCdevice*, ALCenum what, ALCsizei, ALCint* v) { *v = what & 15; }
	ALCboolean alcIsExtensionPresent(ALCdevice*, const ALCchar*) { return rig_devices & 128 ? ALC_FALSE : ALC_TRUE; }
	ALCenum alcGetError(ALCdevice*) { return 0; }
	static ALCboolean loudness(ALCdevice* d, ALCfloat* v)
	{
		say("loudness of %u", u32(size_t(d)));
		for (int i = 0; i < 3; ++i) v[i] = float(rnd() % 100);
		return rnd() % 3 ? ALC_TRUE : ALC_FALSE;
	}
	void* alcGetProcAddress(ALCdevice*, const ALCchar* name)
	{
		if (!strcmp(name, "alcGetOutputLoudnessDMN")) return (void*)loudness;
		static const std::map<std::string, void*> all = {
#define F(f) {#f, (void*)f}
			F(alcOpenDevice), F(alcCloseDevice), F(alcCreateContext), F(alcDestroyContext), F(alcMakeContextCurrent), F(alcGetError),
			F(alcGetString), F(alcGetIntegerv), F(alcIsExtensionPresent), F(alGetError), F(alGetString), F(alListenerf), F(alListener3f),
			F(alListenerfv), F(alGenBuffers), F(alDeleteBuffers), F(alBufferData), F(alGenSources), F(alDeleteSources), F(alIsSource),
			F(alSourcei), F(alSource3i), F(alSourcef), F(alSource3f), F(alGetSourcei), F(alSourcePlay), F(alSourceStop),
			F(alSourceQueueBuffers), F(alSourceUnqueueBuffers)
#undef F
		};
		const auto f = all.find(name);
		return f == all.end() ? alGetProcAddress(name) : f->second;
	}
}

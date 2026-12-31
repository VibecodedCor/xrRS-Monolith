// Somebody plays animations with steps in them, again and again or once, faster and slower, near and far
// from the camera, on grounds with different sounds. Everything is made up from the seed.
#include "game.h"
#include "animation_utils.h"
#include "step_manager.h"
#include "main.h"
#include "noise.h"
#include "skeleton_main.h"

extern float psHUDStepSoundVolume, g_step_sound_distance, g_step_particle_distance;
float psHUDStepSoundVolume = .5f;
RigGrounds GMLib;
static SGameMtl grounds[4] = {{"grass"}, {"stone"}, {"mud"}, {"tin"}};
SGameMtl* RigGrounds::GetMaterialByID(int i) { return i < 4 ? grounds + i : nullptr; }
static RigEngine engine;
RigEngine& ai() { return engine; }
bool script_says(LPCSTR ground, float power, bool hud)
{
	const bool yes = chance(80);
	note("script about %s %08x %d says %d", ground, hx(power), hud, yes);
	return yes;
}
static IGame_Persistent persistent;
IGame_Persistent& GamePersistent() { return persistent; }

class CWalker : public CEntityAlive, public CStepManager
{
public:
	bool stands = true;
	DLL_Pure* _construct() override { return CStepManager::_construct(); }
	void event_on_step() override { note("shake"); }
	bool is_on_ground() override { return stands; }
};
static CWalker* walker;
static IKinematicsAnimated* model;
static SGameMtlPair pairs[5];
static CBlend blend;
static RigLegs legs;
static const char* const animations[] = {"walk", "run", "jump", "idle", "crawl", "limp"};

static void next_walker()
{
	model = new IKinematicsAnimated;
	grow(*model, 4 + pick(40));
	u16 number = 0;
	MotionID last;
	for (auto name : animations)
		if (chance(85)) model->motions[name] = last = number && chance(15) ? last : MotionID(u16(pick(3)), number++); // sometimes one for two
	walker = new CWalker;
	walker->id = u16(pick(3));
	walker->visual = model;
	walker->xform = frame(30);
	if (chance(70)) walker->legs = &legs;
	walker->_construct();

	const u32 count = 1 + pick(4);
	config.set("LegsCount", int(count));
	config.lines["step_params"] = "steps";
	config.steps.clear();
	for (auto name : animations)
	{
		if (chance(10)) continue;
		std::string line = std::to_string(1 + pick(chance(80) ? 3 : 200));
		char leg[64];
		for (u32 i = 0; i < count; ++i)
		{
			snprintf(leg, sizeof(leg), ", %.4g, %.4g", real(0, 1), real(0, 1.5f));
			line += leg;
		}
		config.steps.push_back({name, line});
	}
	config.sections = {"steps"};
	model->user_data = new CInifile;
	auto& feet = model->user_data->all["foot_bones"].Data;
	static const char* const names[] = {"front_left", "front_right", "back_right", "back_left"};
	for (u32 i = 0; i < count; ++i) feet.push_back({names[i], ("bone" + std::to_string(i)).c_str()});
	walker->reload("walker");
}

void set_up()
{
	int number = 0;
	for (int i = 0; i < 5; ++i)
	{
		pairs[i].ground = i;
		for (u32 n = i ? 1 + pick(6) : pick(2); n; --n) pairs[i].StepSounds.push_back({number++});
		for (u32 n = pick(3); n; --n) pairs[i].CollideParticles.push_back(chance(50) ? "dust" : "drops");
	}
	Device.dwTimeGlobal = pick(100000);
	Device.vCameraPosition = place(30);
	next_walker();
}

void step()
{
	Device.dwTimeDelta = chance(5) ? pick(3000) : 1 + pick(60);
	Device.dwTimeGlobal += Device.dwTimeDelta;
	if (chance(3)) { g_step_sound_distance = real(10, 60); g_step_particle_distance = real(10, 60); }
	if (chance(1)) { note("somebody else"); next_walker(); }
	if (chance(10)) walker->xform = frame(30);
	if (chance(30)) walker->under.pair = chance(95) ? pairs + pick(5) : nullptr;
	walker->stands = chance(90);
	engine.there = chance(95);
	move_bones(*model);
	if (chance(8))
	{
		const auto name = animations[pick(6)];
		blend = {real(.1f, 3), real(.3f, 2), chance(30)};
		note("%s for %08x at %08x once %d", name, hx(blend.timeTotal), hx(blend.speed), blend.stop_at_end);
		walker->on_animation_start(model->ID_Cycle_Safe(name), chance(95) ? &blend : nullptr);
	}
	if (chance(5)) blend.speed = real(.3f, 2);
	walker->update(chance(40));
}

// Another thread that draws from ::Random all the time, like the threads of the engine do, if RIG_NOISE is set. What
// happens then differs from run to run, so only the check mode is of use (noise.sh).
#pragma once
#include <atomic>
#include <cstdlib>
#include <thread>
static struct RigNoise
{
	std::atomic<bool> ends{false};
	std::thread thread;
	RigNoise()
	{
		if (getenv("RIG_NOISE"))
			thread = std::thread([this] { while (!ends) ::Random.randI(); });
	}
	~RigNoise()
	{
		ends = true;
		if (thread.joinable())
			thread.join();
	}
} rig_noise;

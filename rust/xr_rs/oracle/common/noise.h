// While `f` runs, a second thread draws random numbers from ::Random all the time, as the renderer's
// do in the game. What the two sides of a rig do cannot be compared then, but check mode must still
// find no difference between C++ and Rust.
#pragma once
#include <atomic>
#include <thread>

template <class F>
void with_noise(const F& f)
{
	std::atomic<bool> playing{true};
	std::thread noise([&] { while (playing) ::Random.randI(); });
	f();
	playing = false;
	noise.join();
}

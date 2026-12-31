// Creatures turn. Everything is made up from the seed.
#include "game.h"
#include "main.h"

static LeftoverLevel level;
LeftoverLevel& Level() { return level; }
static LeftoverAi mind;
LeftoverAi& ai() { return mind; }

static u32 hx(float f) { u32 u; memcpy(&u, &f, 4); return u; }


void set_up()
{
	Device.dwTimeGlobal = chance(5) ? 0xffffe000 : pick(100000);
}

static void turn()
{
	static CCustomMonster who;
	SBoneRotation& body = who.moves.m_body;
	if (chance(20)) body.target.yaw = real(-10, 10);
	if (chance(20)) body.target.pitch = real(-2, 2);
	if (chance(5)) body.current.yaw = real(-10, 10);
	if (chance(10)) body.speed = real(0, 6);
	who.Exec_Look(chance(90) ? real(0, .1f) : real(0, 2));
	note("body %08x %08x to %08x %08x", hx(body.current.yaw), hx(body.current.pitch), hx(body.target.yaw), hx(body.target.pitch));
}

void step()
{
	const u32 passed = chance(10) ? pick(2000) : pick(100);
	Device.dwTimeGlobal += passed;
	Device.fTimeGlobal += passed / 1000.f;
	turn();
}

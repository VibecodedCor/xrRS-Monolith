// Test-rig stand-in: what tells the player from others
#pragma once
#include "PHObject.h"
class CPHActorCharacter;
class CPHCharacter : public CPHObject
{
public:
#ifdef THEN
	virtual CPHActorCharacter* CastActorCharacter() = 0;
#endif
};

// A zone of scripts stands and moves about, and people and things go through it. Everything is made up from the seed.
#include "game.h"
#include "script_zone.h"
#include "main.h"

static RigAi engine;
RigAi& ai() { return engine; }

CScriptZone::CScriptZone() {}
CScriptZone::~CScriptZone() {}
#ifndef XR_USE_RUST
void CScriptZone::reinit() {}
void CScriptZone::net_Destroy() {}
#endif
BOOL CScriptZone::net_Spawn(CSE_Abstract*) { return TRUE; }
void CGameObject::OnEvent(NET_Packet&, u16) {}
void CGameObject::u_EventSend(NET_Packet&) {}

static Fvector place(float r) { Fvector v; v.x = real(-r, r); v.y = real(-r, r); v.z = real(-r, r); return v; }
static std::vector<CGameObject*> things;
static CScriptZone* zone;

BOOL CCF_Shape::Contact(CObject* O)
{
	Fvector p;
	owner->Center(p);
	note("%d touches %d at %08x %08x %08x", O->ID(), owner->ID(), HX3(p));
	return p.distance_to(O->Position()) < sphere.R * .9f + O->Radius();
}
void Feel::Touch::feel_touch_update(Fvector& P, float R)
{
	note("looks at %08x %08x %08x size %08x", HX3(P), hx(R));
	for (CGameObject* O : things)
	{
		const auto i = std::find(feel_touch.begin(), feel_touch.end(), O);
		const bool in = !O->getDestroy() && P.distance_to(O->Position()) < R + O->Radius() && feel_touch_contact(O);
		if (in && i == feel_touch.end()) { feel_touch.push_back(O); note("in %d", O->ID()); feel_touch_new(O); }
		if (!in && i != feel_touch.end()) { feel_touch.erase(i); note("out %d", O->ID()); feel_touch_delete(O); }
	}
}

static void put(CGameObject& it)
{
	it.xform.setHPB(real(-3, 3), real(-1.5f, 1.5f), real(-1, 1));
	it.xform.c = place(3);
	it.form->sphere.set(place(3), real(1, 8));
}

void set_up()
{
	zone = new CScriptZone;
	zone->id = 1;
	zone->form = new CCF_Shape;
	zone->form->owner = zone;
	put(*zone);
	for (int i = 0; i < 4; ++i)
	{
		things.push_back(i < 2 ? (CGameObject*)new CActor : new CPhysicsShellHolder);
		things.back()->id = u16(10 + i);
		things.back()->xform.identity();
	}
	Device.fTimeGlobal = real(0, 100);
	Device.dwTimeGlobal = 1;
}

void step()
{
	Device.fTimeGlobal += chance(5) ? real(0, 10) : real(0, .5f);
	if (chance(5)) put(*zone);
	for (auto* thing : things)
	{
		if (chance(20)) thing->xform.c = place(8);
		thing->destroyed = chance(2);
		if (auto* a = thing->cast_actor())
			((CEntityAlive*)a)->alive = chance(90);
	}
	zone->shedule_Update(30);
	if (chance(3)) zone->net_Relcase(things[pick(4)]);
}

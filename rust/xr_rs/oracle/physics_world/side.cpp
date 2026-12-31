// One side of the comparison: the physics world of its time with objects made up here. Built twice, see build.sh.
#include "side_start.h"

#ifdef THEN
static void find_touches() { ph_world->StepTouch(); }
#else
extern "C" void xr_rs_ph_world_touch(XrRsPhWorld* w);
static void find_touches() { xr_rs_ph_world_touch(ph_world->m_rust); }
#endif

static CDB::TRI* any_triangle();

// ---- objects ----

enum { MOST = 9, PARTS = 3 };
struct Told;

static IKinematics g_model;
// The shapes of a part, and what CPHElement does with them
struct Shapes : CPHGeometryOwner
{
	Shapes() { m_volume = 0; }
	void mass(const Fvector& center, float density, dMass& m)
	{
		dMassSetZero(&m);
#ifdef THEN
		MassOfShapes(center, density, m);
#else
		xr_rs_ph_geoms_mass(m_shapes, &center, density, &m);
#endif
	}
	void pass(u16 from, u16 to, Shapes* dest)
	{
#ifdef THEN
		GEOM_I i_from = m_geoms.begin() + from, e = m_geoms.begin() + to;
		u16 shift = to - from;
		GEOM_I i = i_from;
		for (; i != e; ++i)
		{
			group_remove(*(*i));
			(*i)->set_body(0);
			u16& element_pos = (*i)->element_position();
			element_pos = element_pos - shift;
		}
		GEOM_I last = m_geoms.end();
		for (; i != last; ++i)
		{
			u16& element_pos = (*i)->element_position();
			element_pos = element_pos - shift;
		}
		dest->m_geoms.insert(dest->m_geoms.end(), i_from, e);
		dest->b_builded = true;
		m_geoms.erase(i_from, e);
#else
		xr_rs_ph_geoms_pass(m_shapes, from, to, dest->m_shapes);
#endif
	}
	void shift(const Fmatrix& way)
	{
#ifdef THEN
		for (CODEGeom* g : m_geoms) g->move_local_basis(way);
#else
		xr_rs_ph_geoms_shift(m_shapes, &way);
#endif
	}
	void enter(dBodyID body)
	{
#ifdef THEN
		for (CODEGeom* g : m_geoms) g->set_build_position(m_mass_center), g->set_body(body), group_add(*g);
#else
		xr_rs_ph_geoms_enter(m_shapes, body);
#endif
	}
	void take(CODEGeom* g, dBodyID body)
	{
		Fmatrix at, body_at, diff;
		g->get_xform(at);
		const dReal *r = dBodyGetRotation(body), *p = dBodyGetPosition(body);
		body_at.i.set(r[0], r[4], r[8]), body_at.j.set(r[1], r[5], r[9]), body_at.k.set(r[2], r[6], r[10]), body_at.c.set(p[0], p[1], p[2]);
		body_at._14 = body_at._24 = body_at._34 = 0, body_at._44 = 1;
		diff.mul_43(Fmatrix().invert(body_at), at);
		const dMatrix3 to = {diff.i.x, diff.j.x, diff.k.x, 0, diff.i.y, diff.j.y, diff.k.y, 0, diff.i.z, diff.j.z, diff.k.z, 0};
		dGeomSetPosition(g->geom(), diff.c.x, diff.c.y, diff.c.z);
		dGeomSetRotation(g->geom(), to);
		g->set_body(body);
		add_geom(g);
	}
	void give(CODEGeom* g) { g->set_body(0), remove_geom(g); }
#ifndef THEN
	// Only Rust asks for these now.
	void get_mc_data() { xr_rs_ph_geoms_find_center(m_shapes); }
	void get_mc_vs_transform(Fvector& mc, const Fmatrix& at) { at.transform_tiny(mc, m_mass_center); }
	void get_mc_kinematics(IKinematics* K, Fvector& mc, float& mass) // ../physics_objects has the one in Rust.
	{
		mass = 0, mc.set(0, 0, 0);
		for (u16 i = 0; i < numberOfGeoms(); ++i)
		{
			const IBoneData& data = K->GetBoneData(Geom(i)->bone_id());
			mass += data.get_mass();
			mc.add(Fvector().mul(data.get_center_of_mass(), data.get_mass()));
		}
		mc.mul(1.f / mass);
		calc_volume_data();
	}
#endif
};
static dGeomID way_of(CPHMoveStorage& ways, u32 i, const Fvector*& from, const Fvector*& to)
{
#ifdef THEN
	CPHMoveStorage::iterator way = ways.begin();
	while (i--) ++way;
	way.Positions(from, to);
	return way.dGeom();
#else
	return ways.way(i, &from, &to);
#endif
}
static void cut(dBodyID body, float speed, float turn) // ../physics_objects has what the parts of real objects do
{
	Fvector force = cast_fv(dBodyGetForce(body)), torque = cast_fv(dBodyGetTorque(body));
	if (force.magnitude() > speed * 1000) force.mul(speed * 1000 / force.magnitude()), dBodySetForce(body, force.x, force.y, force.z);
	if (torque.magnitude() > turn * 100) torque.mul(turn * 100 / torque.magnitude()), dBodySetTorque(body, torque.x, torque.y, torque.z);
}
#ifndef THEN
struct XrRsAsks // Asks of kinds.rs
{
	dGeomID (*shape)(CPHObject* o);
	void (*meets)(CPHObject* o);
	void (*tune)(CPHObject* o, float step);
	void (*update)(CPHObject* o, float step);
	void (*moves)(CPHObject* o, bool is);
	void (*freezes)(CPHObject* o, bool is);
	void (*forget_near)(CPHObject* o);
	void (*cut_speed)(CPHObject* o, float speed, float turn);
	void (*is_near)(CPHObject* o, CPHObject* other);
	void (*wake)(CPHObject* o);
	void (*touches)(CPHObject* o, dContact* c, bool* does, u16 a, u16 b);
	bool (*is_player)(CPHObject* o);
	const XrRsPhGeom* (*fast_shape)(CPHObject* o, u32 i);
};
extern "C" void xr_rs_ph_object_is_any(XrRsPhObject* o, const XrRsAsks* asks);
#endif
static struct Thing* g_things[MOST];
static Told* g_told[4];
static int g_thing_count;
static bool g_is_calm; // nobody does anything on their own

struct Thing
{
	int id, parts;
	dBodyID bodies[PARTS];
	dJointID joints[PARTS];
	Shapes* shapes[PARTS + 1] = {}; // the last one has some that broke off the first part, now and then
	dSpaceID space;
	CPHMoveStorage ways;
	u32 way_count;
	CPHSynchronize sync;
	bool is_player, bounces, is_restless, feels;
	CPHObject* object;
	virtual void enable() = 0;
	std::vector<dJointFeedback*> felt;

	float self() const { return float(id); }
	template <class Act> void each(Act act)
	{
		for (Shapes* part : shapes)
			for (u16 i = 0; part && i < part->numberOfGeoms(); ++i) act(*part->Geom(i), *part);
	}
	void find_ways() { way_count = 0, ways.clear(), each([&](CODEGeom& g, Shapes&) { ++way_count, ways.add(&g); }); }
	void into_space()
	{
		for (Shapes* part : shapes)
			if (part && part->group_space() && !((dxGeom*)part->group_space())->parent_space) dSpaceAdd(space, (dGeomID)part->group_space());
	}
	void touch_all() // as for one that has just been built
	{
		each([&](CODEGeom& g, Shapes&)
		{
			dxGeomUserData& data = *dGeomGetUserData(g.geom());
			data.neg_tri = any_triangle(), data.b_neg_tri = any_triangle();
			if (!below(8)) data.b_static_colide = false;
			if (!below(6)) dGeomSetCollideBits(g.geometry_transform(), dGeomGetCollideBits(g.geometry_transform()) & ~1ul);
		});
	}
	void ask_shapes();
	int act_on_shapes();
};
static float id_of(CPHObject* o);

static void changes_material(bool& does, bool is_first, dContact& c, SGameMtl* a, SGameMtl* b)
{
	note(20, {float(does), float(is_first), float(a->ID), float(b->ID), c.surface.mu, c.geom.depth});
	c.surface.mu *= 0.5f;
	if (!below(9)) does = !does;
}
static void only_looks(bool& does, bool is_first, dContact& c, SGameMtl* a, SGameMtl* b)
{
	note(21, {float(does), float(is_first), float(a->ID), float(b->ID), c.surface.soft_cfm, c.surface.soft_erp, float(c.surface.mode)});
	if (!below(20)) c.surface.mode &= ~dContactApprox1;
}
static void takes_another(bool& does, bool is_first, dContact& c, SGameMtl* a, SGameMtl*)
{
	note(22, {float(does), float(is_first), float(a->ID)});
	// Not itself: the C++ went on from freed memory then.
	dGeomUserDataRemoveObjectContactCallback(retrieveGeom(is_first ? c.geom.g1 : c.geom.g2), below(2) ? changes_material : only_looks);
}
static void touches_level(CDB::TRI* t, dContactGeom* c)
{
	note(23, {float(t - g_level.model.tris), c->depth, c->pos[0], c->pos[1], c->pos[2], c->normal[0], c->normal[1], c->normal[2]});
}

static void about(Shapes& part)
{
	const Fvector axis = Fvector().set(span(1), span(1), span(1)).normalize_safe();
	float low, high;
	part.get_Extensions(axis, span(3), low, high);
	Fvector dir = axis;
	part.get_MaxAreaDir(dir);
	note(50, {low, high, dir.x, dir.y, dir.z, part.getRadius(), float(part.numberOfGeoms()), float(part.dSpacedGeometry() != 0), float(part.has_geoms())});
	const Fmatrix at = any_pose(5);
	part.get_mc_vs_transform(dir, at);
	put(&dir.x, 3);
	for (u16 bone = 0; bone < 8; ++bone)
	{
		CODEGeom* const found = part.GeomByBoneID(bone);
		put(found ? float(found->element_position()) : -1);
	}
	if (part.has_geoms()) put(float(size_t(part.get_CallbackData()))), put(float(part.last_geom()->bone_id()));
	put(float(part.get_ObjectContactCallback() == changes_material)), put(float(size_t(part.PhysicsRefObject())));
	dMass m;
	part.mass(axis, unit() * 1000, m);
	put(&m.mass, sizeof m / 4);
}
void Thing::ask_shapes()
{
	for (Shapes* part : shapes) if (part) about(*part);
	each([&](CODEGeom& g, Shapes&)
	{
		Fmatrix at, box;
		Fvector size;
		g.get_xform(at), g.get_Box(box, size);
		put(&at._11, 16), put(&box._11, 16), put(&size.x, 3), put(float(g.collide_fluids()));
	});
}
int Thing::act_on_shapes()
{
	const int part = below(parts);
	Shapes& p = *shapes[part];
	const u16 count = p.numberOfGeoms();
	CODEGeom* const g = count ? p.Geom(u16(below(count))) : 0;
	const int what = below(14);
	put(float(what));
	switch (what)
	{
	case 0: ask_shapes(); break;
	case 1:
		if (!g) break;
		if (CBoxGeom* box = smart_cast<CBoxGeom*>(g))
		{
			Fvector size;
			box->get_size(size);
			put(&size.x, 3);
			box->set_size(size.mul(0.5f + unit()));
		}
		if (CSphereGeom* sphere = smart_cast<CSphereGeom*>(g)) put(sphere->radius()), sphere->set_radius(0.1f + unit() * 0.4f);
		if (CCylinderGeom* cylinder = smart_cast<CCylinderGeom*>(g))
		{
			put(cylinder->radius()), put(cylinder->height());
			if (below(2)) cylinder->set_radius(0.1f + unit() * 0.4f);
			if (below(2)) cylinder->set_height(0.1f + unit());
		}
		break;
	case 2: // a shape of this part to another one
		if (!g) break;
		{
			const int other = below(parts);
			p.give(g);
			g->set_bone_id(u16(below(8)));
			shapes[other]->take(g, bodies[other]);
		}
		break;
	case 3: // the first part breaks, or is whole again
		if (Shapes* off = shapes[PARTS])
		{
			while (CODEGeom* last = off->last_geom()) off->give(last), shapes[0]->take(last, bodies[0]);
			delete off;
			shapes[PARTS] = 0;
		}
		else
		{
			const u16 all = shapes[0]->numberOfGeoms(), from = u16(below(all + 1)), to = u16(from + below(all - from + 1));
			off = shapes[PARTS] = new Shapes;
			off->SetMaterial(u16(below(8)));
			shapes[0]->pass(from, to, off);
			off->shift(any_pose(0.3f));
			if (from != to) off->get_mc_data();
			off->enter(bodies[0]);
		}
		break;
	case 4: p.set_ContactCallback(below(2) ? touches_level : 0); break;
	case 5: p.set_ObjectContactCallback(below(3) ? below(2) ? changes_material : only_looks : 0); break;
	case 6:
	{
		ObjectContactCallbackFun* const f = below(2) ? changes_material : only_looks;
		p.remove_ObjectContactCallback(f);
		if (below(2)) p.add_ObjectContactCallback(f);
		break;
	}
	case 7:
		p.set_CallbackData((void*)size_t(below(1000)));
		p.SetMaterial(u16(below(8)));
		p.set_PhysicsRefObject((IPhysicsShellHolder*)size_t(below(1000)));
		p.SetPhObjectInGeomData(below(4) ? object : 0);
		break;
	case 8: below(3) ? p.clear_motion_history(below(2)) : p.clear_cashed_tries(); break;
	case 9: p.setPosition(Fvector().add(p.m_mass_center, Fvector().set(span(0.2f), span(0.2f), span(0.2f)))); break;
	case 10: if (g) g->set_local_form_bt(any_pose(0.4f)); break;
	case 11:
		put(p.get_volume());
		if (g)
		{
			float mass;
			if (below(2)) p.get_mc_data();
			else p.get_mc_kinematics(&g_model, p.m_mass_center, mass), put(mass);
			p.setPosition(p.m_mass_center);
			dMass m;
			dMassSetZero(&m);
			g->add_self_mass(m, p.m_mass_center, 1 + unit() * 100);
			put(&m.mass, sizeof m / 4);
		}
		break;
	case 12: // rebuilt
		p.destroy();
		put(float(p.dSpacedGeometry() != 0));
		if (below(2)) p.DestroyGroupSpace();
		p.shift(any_pose(0.2f));
		p.build(), p.build();
		p.set_body(bodies[part]);
		touch_all();
		break;
	default: p.setStaticForm(any_pose(3));
	}
	into_space();
	find_ways();
	return SHAPE;
}

#ifdef THEN
template <class Base> using Asked = Base;
#else
// What a CPHObject had to have before its kinds were in Rust. Rust asks these objects as if they were still like that.
template <class Base>
struct Asked : Base
{
	virtual dGeomID dSpacedGeom() = 0;
	virtual void PhTune(dReal) = 0;
	virtual void PhDataUpdate(dReal) = 0;
	virtual void InitContact(dContact*, bool&, u16, u16) = 0;
	virtual void CutVelocity(float, float) = 0;
	virtual void EnableObject(CPHObject*) { this->activate(); }
	virtual void FreezeContent() {}
	virtual void UnFreezeContent() {}
	virtual void ClearRecentlyDeactivated() = 0;
	virtual void near_callback(CPHObject* o) = 0;
	virtual void vis_update_activate() = 0;
	virtual void vis_update_deactivate() = 0;
	virtual void Collide() {}
	virtual CPHMoveStorage* MoveStorage() = 0;
	virtual bool plays() { return false; }

	static Asked& of(CPHObject* o) { return *static_cast<Asked*>(o); }
	Asked()
	{
		static const XrRsAsks asks = {
			[](CPHObject* o) { return of(o).dSpacedGeom(); },
			[](CPHObject* o) { of(o).Collide(); },
			[](CPHObject* o, float step) { of(o).PhTune(step); },
			[](CPHObject* o, float step) { of(o).PhDataUpdate(step); },
			[](CPHObject* o, bool is) { is ? of(o).vis_update_activate() : of(o).vis_update_deactivate(); },
			[](CPHObject* o, bool is) { is ? of(o).FreezeContent() : of(o).UnFreezeContent(); },
			[](CPHObject* o) { of(o).ClearRecentlyDeactivated(); },
			[](CPHObject* o, float speed, float turn) { of(o).CutVelocity(speed, turn); },
			[](CPHObject* o, CPHObject* other) { of(o).near_callback(other); },
			[](CPHObject* o) { of(o).EnableObject(0); },
			[](CPHObject* o, dContact* c, bool* does, u16 a, u16 b) { of(o).InitContact(c, *does, a, b); },
			[](CPHObject* o) { return of(o).plays(); },
			[](CPHObject* o, u32 i) -> const XrRsPhGeom* { CPHMoveStorage& ways = *of(o).MoveStorage(); return i < ways.count() ? &ways.m_trace_geometries[i]->m_rust : 0; }
		};
		xr_rs_ph_object_is_any(this->Rust(), &asks);
	}
};
#endif

template <class Base>
struct ThingOf : Asked<Base>, Thing
{
	ThingOf() { object = this; }
	void enable() override { this->EnableObject(0); }
	dGeomID dSpacedGeom() override { return (dGeomID)space; }
#ifdef THEN
	void get_spatial_params() override
	{
		dReal box[6];
		dGeomGetAABB((dGeomID)space, box);
		Fsphere& s = this->SpatialComponent->spatial.sphere;
		s.P.set((box[0] + box[1]) / 2, (box[2] + box[3]) / 2, (box[4] + box[5]) / 2);
		this->AABB.set(box[1] - s.P.x, box[3] - s.P.y, box[5] - s.P.z);
		s.R = _max(this->AABB.x, _max(this->AABB.y, this->AABB.z));
	}
#endif
	void PhTune(dReal step) override
	{
		note(1, {self(), step});
		if (!g_is_calm && !below(20)) g_things[below(g_thing_count)]->object->activate();
		for (int i = 0; i < parts; ++i)
		{
#ifdef THEN
			CPHContactBodyEffector* e = (CPHContactBodyEffector*)dBodyGetData(bodies[i]);
			if (e) e->Apply();
#else
			xr_rs_ph_slow_down(bodies[i]);
#endif
			put(dBodyGetForce(bodies[i]), 3);
			if (is_restless && !below(4)) dBodyAddForce(bodies[i], span(200), unit() * 200, span(200));
			if (is_restless && !below(4)) dBodyAddTorque(bodies[i], span(20), span(20), span(20));
			if (!feels) continue;
			for (int j = 0; j < dBodyGetNumJoints(bodies[i]); ++j)
			{
				const dJointID joint = dBodyGetJoint(bodies[i], j);
				put(float(dJointGetType(joint)));
				if (dJointGetType(joint) != dJointTypeContact) continue;
#ifdef THEN
				dJointFeedback* f = ContactFeedBacks.add();
#else
				dJointFeedback* f = xr_rs_ph_feedback();
#endif
				dJointSetFeedback(joint, f);
				felt.push_back(f);
			}
		}
	}
	void PhDataUpdate(dReal step) override
	{
		note(2, {self(), step, float(this->Island().nb)});
		for (dJointFeedback* f : felt) put(f->f1, 3), put(f->t1, 3), put(f->f2, 3), put(f->t2, 3);
		felt.clear();
		// Like CPHGeometryOwner: where the shapes are now is where they come from in the next step.
		for (u32 i = 0; i < way_count; ++i)
		{
			const Fvector *from, *to;
			const dGeomID shape = retrieveGeom(way_of(ways, i, from, to));
			dxGeomUserData* data = dGeomGetUserData(shape);
			memcpy(data->last_pos, to, sizeof(Fvector));
			if (!below(8)) dGeomUserDataResetLastPos(shape);
			if (!below(20)) dGeomUserDataClearCashedTries(shape);
			if (!below(6)) data->pushing_neg = below(2), data->pushing_b_neg = below(2);
		}
		if (g_is_calm) return;
		if (!below(12)) this->deactivate(), put(77);
		if (!below(12) && !this->is_active() && !this->IsFreezed()) this->put_in_recently_deactivated();
		if (!below(30)) g_things[below(g_thing_count)]->object->activate();
	}
	void InitContact(dContact* c, bool& does, u16 a, u16 b) override
	{
		note(3, {self(), float(does), float(a), float(b), c->surface.mu, c->surface.soft_erp, c->surface.soft_cfm, c->surface.bounce, c->surface.bounce_vel,
		         float(c->surface.mode)});
		put(c->geom.pos, 3), put(c->geom.normal, 3), put(c->geom.depth);
		if (!bounces) return;
		if (!below(5)) does = false;
		c->surface.mu *= 2;
	}
	void CutVelocity(float speed, float turn) override { note(4, {self(), speed, turn}); for (int i = 0; i < parts; ++i) cut(bodies[i], speed, turn); }
	void EnableObject(CPHObject* by) override { note(5, {self()}); Asked<Base>::EnableObject(by); }
	void FreezeContent() override { note(6, {self()}); Asked<Base>::FreezeContent(); }
	void UnFreezeContent() override { note(7, {self()}); Asked<Base>::UnFreezeContent(); }
	void ClearRecentlyDeactivated() override { note(8, {self()}); }
	void spatial_move() override { note(13, {self(), float(this->Island().nb)}); CPHObject::spatial_move(); }
	void near_callback(CPHObject* o) override { note(9, {self(), id_of(o)}); }
	void vis_update_activate() override { note(10, {self()}); }
	void vis_update_deactivate() override { note(11, {self()}); }
	void Collide() override { note(12, {self()}); Asked<Base>::Collide(); }
	CPHMoveStorage* MoveStorage() override { return &ways; }
	u16 get_elements_number() override { return u16(parts); }
	CPHSynchronize* get_element_sync(u16 i) override { sync.body = bodies[i]; return &sync; }

	void make()
	{
		parts = 1 + below(PARTS);
		is_restless = below(2), bounces = !below(3), feels = !below(3);
		space = dSimpleSpaceCreate(0);
		const float x = span(3), y = unit() * 3, z = span(3);
		for (int i = 0; i < parts; ++i)
		{
			Shapes& p = *(shapes[i] = new Shapes);
			for (int count = 1 + below(3); count--;)
			{
				const SBoneShape shape = any_shape();
				below(3) ? p.add_Shape(shape) : p.add_Shape(shape, any_pose(0.3f));
				p.last_geom()->set_bone_id(u16(below(8)));
				p.last_geom()->set_shape_flags(shape.flags);
			}
			float unused;
			below(4) ? void(p.get_mc_data()) : p.get_mc_kinematics(&g_model, p.m_mass_center, unused);
			dMass m;
			p.mass(p.m_mass_center, 100 + unit() * 1000, m);
			p.SetMaterial(u16(below(8)));
			if (!below(3)) p.set_ContactCallback(touches_level);
			if (below(3)) p.set_ObjectContactCallback(below(2) ? changes_material : only_looks);
			if (below(2)) p.set_PhysicsRefObject((IPhysicsShellHolder*)size_t(below(1000)));

			bodies[i] = dBodyCreate(0);
			dBodySetMass(bodies[i], &m);
			dBodySetPosition(bodies[i], p.m_mass_center.x, p.m_mass_center.y, p.m_mass_center.z);
			p.build();
			p.set_body(bodies[i]);
			if (below(5)) p.SetPhObjectInGeomData(this);
			if (!below(3)) p.add_ObjectContactCallback(takes_another);
			dBodySetPosition(bodies[i], x + i * 0.5f, y, z);
			dBodySetLinearVel(bodies[i], span(8), span(8), span(8));
			if (below(2)) dBodySetAngularVel(bodies[i], span(5), span(5), span(5));
			this->Island().AddBody(bodies[i]);
		}
		into_space();
		touch_all();
		find_ways();
		for (int i = 1; i < parts; ++i)
		{
			joints[i] = dJointCreateBall(0, 0);
			dJointAttach(joints[i], bodies[i - 1], bodies[i]);
			dJointSetBallAnchor(joints[i], x + i * 0.5f - 0.25f, y, z);
			this->Island().AddJoint(joints[i]);
		}
		if (!below(3)) this->SetPrefereExactIntegration();
		if (!below(6)) this->SetForceExactIntegration();
		if (!below(3)) this->SetRayMotions();
		if (!below(6)) this->SetDeadBody();
		if (!below(3)) this->collide_class_bits().set(1 << (2 + below(12)), true); // a kind, or a kind that it does not collide with
		if (!below(3)) this->collide_class_bits().set(3 << 12, true);
		this->spatial_register();
	}
	~ThingOf()
	{
		for (int i = 1; i < parts; ++i) this->Island().RemoveJoint(joints[i]), dJointDestroy(joints[i]);
		for (int i = 0; i < parts; ++i) this->Island().RemoveBody(bodies[i]);
		for (Shapes* part : shapes) delete part;
		dSpaceDestroy(space);
		for (int i = 0; i < parts; ++i) dBodyDestroy(bodies[i]);
	}
};
struct Person : ThingOf<CPHCharacter>
{
#ifdef THEN
	CPHActorCharacter* CastActorCharacter() override { return is_player ? (CPHActorCharacter*)this : 0; }
#else
	bool plays() override { return is_player; }
#endif
};
static float id_of(CPHObject* o) { return dynamic_cast<Thing*>(o)->self(); }

struct Told : CPHUpdateObject
{
	int id;
	void PhDataUpdate(float step) override
	{
		note(30, {float(id), step});
		if (g_is_calm || below(8)) return;
		Told* other = g_told[below(4)];
		below(2) ? other->Activate() : other->Deactivate();
	}
	void PhTune(float step) override { note(31, {float(id), step}); if (!g_is_calm && !below(20)) Deactivate(); }
	void NetRelcase(CPhysicsShell* s) override { note(32, {float(id), float(size_t(s))}); if (!below(3)) g_told[below(4)]->Deactivate(); }
};
#include "physics_everybody.h"
struct Everybody : RigEverybody
{
	void update_step() override { note(40, {}); if (!below(5)) g_things[below(g_thing_count)]->object->activate(); }
	void phys_shell_relcase(CPhysicsShell* s) override { note(41, {float(size_t(s))}); }
} g_everybody;

// ---- the world ----

static u32 g_group;
#ifndef THEN
static u32 RegisterGroup() { return CPHCollideValidator::RegisterGroup(); }
#endif

static CDB::TRI* any_triangle() { return g_level.model.tris + below(512); }
// The level: 16 x 16 squares of two triangles each of all materials, flat, hilly or with steps
extern "C" void world_begin(unsigned seed, int style)
{
	begin_side(seed, style);
	for (IBoneData& bone : g_model.bones) bone.center.set(span(0.4f), span(0.4f), span(0.4f)), bone.mass = 0.1f + unit() * 20;
	create_physics_world(false, &g_level, 0, &g_device);
	TELL_EVERYBODY(&g_everybody);
	g_group = RegisterGroup();
	g_thing_count = 2 + below(MOST - 1);
	for (int i = 0; i < g_thing_count; ++i)
	{
		if (below(3))
		{
			auto* thing = new ThingOf<CPHObject>;
			g_things[i] = thing, thing->id = i, thing->make();
		}
		else
		{
			Person* person = new Person;
			g_things[i] = person, person->id = i, person->is_player = below(2), person->make();
		}
		if (below(4)) g_things[i]->object->activate();
	}
	for (int i = 0; i < 4; ++i) g_told[i] = new Told, g_told[i]->id = i;
	g_is_calm = below(3) == 0;
	g_out = 0;
}

static void write()
{
	put(-1), put(float(ph_world->StepsNum())), put(float(ph_world->StepsShortCnt())), put(float(count_down()));
	put(time_left()), put(ph_world->FrameTime(false)), put(ph_world->FrameTime(true)), put(ph_world->Gravity());
	put(float(ph_world->IsFreezed())), put(float(ph_world->Processing())), put(float(ph_world->Exist()));
	put(fixed_step), put(world_cfm), put(world_erp), put(world_spring), put(world_damping);
	V_PH_WORLD_STATE state; // this also shows the order of those that are awake
	ph_world->GetState(state);
	for (auto& s : state) put(s.second.v, 3);
	for (Told* t : g_told) put(t->IsActive());
	for (int i = 0; i < g_thing_count; ++i)
	{
		Thing& t = *g_things[i];
		CPHObject& o = *t.object;
		CPHIsland& island = o.Island();
		put(-2), put(float(o.is_active() | o.IsFreezed() << 1 | o.IsRayMotion() << 2 | o.NetInterpolation() << 3)), put(float(o.collide_bits()));
		put(float(o.collide_class_bits().flags)), put(float(island.nb)), put(float(island.nj)), put(float(island.IsActive())), put(float(island.DActiveIsland() == &island));
#ifdef THEN
		put(float(o.m_flags.flags)), put(float(o.m_check_count)), put(*(const u8*)&island.m_flags);
#else
		put(float(o.m_rust.flags)), put(float(o.m_rust.checks)), put(island.m_flags);
#endif
		for (int j = 0; j < t.parts; ++j)
		{
			put(dBodyGetPosition(t.bodies[j]), 3), put(dBodyGetQuaternion(t.bodies[j]), 4), put(dBodyGetLinearVel(t.bodies[j]), 3);
			put(dBodyGetAngularVel(t.bodies[j]), 3), put(dBodyGetForce(t.bodies[j]), 3), put(float(dBodyIsEnabled(t.bodies[j]))), put(dBodyGetData(t.bodies[j]) != 0);
		}
		put(o.SpatialComponent->spatial.sphere.P.x);
		for (Shapes* part : t.shapes) if (part) put(&part->m_mass_center.x, 3), put(part->m_volume), put(float(dSpaceGetNumGeoms(part->group_space() ? part->group_space() : t.space)));
		t.each([&](CODEGeom& g, Shapes&)
		{
			const dGeomID shape = g.geom();
			const dxGeomUserData& data = *dGeomGetUserData(shape);
			put(&g.local_center().x, 3), put(dGeomGetPosition(shape), 3);
			for (int row = 0; row < 3; ++row) put(dGeomGetRotation(shape) + row * 4, 3);
			put(data.element_position), put(data.bone_id), put(data.material), put(float(size_t(data.ph_ref_object))), put(float(size_t(data.callback_data)));
			put(data.ph_object != 0), put(data.callback != 0), put(float(dGeomGetCollideBits(g.geometry_transform()) & 1));
			put(data.last_pos, 3), put(data.pushing_neg | data.pushing_b_neg << 1 | data.b_static_colide << 2), put(data.tri_material);
			put(float(data.neg_tri - g_level.model.tris)), put(float(data.b_neg_tri - g_level.model.tris));
		});
	}
}

extern "C" int world_act(Numbers* out)
{
	g_out = out;
	Thing& t = *g_things[below(g_thing_count)];
	CPHObject& o = *t.object;
	Told& told = *g_told[below(4)];
	const int what = below(37);
	put(float(what));
	int type;
	switch (what)
	{
	case 0: told.Activate(), type = UPDATING; break;
	case 1: told.Deactivate(), type = UPDATING; break;
	case 2: ph_world->NetRelcase((CPhysicsShell*)size_t(below(100))), type = UPDATING; break;
	case 3: o.activate(), type = WAKING; break;
	case 4: t.enable(), type = WAKING; break;
	case 5: o.deactivate(), type = WAKING; break;
	case 6: if (!o.is_active() && !o.IsFreezed()) o.put_in_recently_deactivated(); type = WAKING; break;
	case 7: o.remove_from_recently_deactivated(), type = WAKING; break;
	case 8: if (!ph_world->IsFreezed()) o.Freeze(); type = FREEZING; break;
	case 9: if (!ph_world->IsFreezed()) o.UnFreeze(); type = FREEZING; break;
	case 10:
		// All wait but one, as when a body that gets up looks for room
		{
			bool is_any = false;
			for (int i = 0; i < g_thing_count; ++i) is_any |= g_things[i]->object->IsFreezed();
			type = FREEZING;
			if (is_any) break;
			ph_world->Freeze();
			write();
			o.activate();
			for (int i = below(4); i--;) ph_world->Step();
			if (below(2)) find_touches();
			write();
			ph_world->FrameStep(0.1f); // does nothing
			o.Freeze();
			ph_world->UnFreeze();
		}
		break;
	case 11: below(2) ? o.collision_disable() : o.collision_enable();
		if (!below(3)) o.spatial_register(); // in the grid, but switched off
		type = SWITCHING;
		break;
	case 12: o.SetDeadBody(), type = SWITCHING; break;
	case 13: o.collide_class_bits().set(1 << below(14), below(2)), type = SWITCHING; break;
	case 14: below(2) ? o.SetRayMotions() : o.UnsetRayMotions(), type = SWITCHING; break;
	case 15: case 16: case 17: o.step(fixed_step), type = SINGLE; break;
	case 18:
		put(float(RegisterGroup())), put(float(CPHCollideValidator::LastGroupRegistred()));
		if (below(2)) CPHCollideValidator::RegisterObjToGroup(below(2), o);
		else CPHCollideValidator::RegisterObjToLastGroup(o);
		put(CPHCollideValidator::IsGroupObject(o)), put(float(CPHCollideValidator::GetGroup(o)));
		type = GROUPS;
		break;
	case 19:
		{
			void (*const all[])(CPHObject&) = {
				CPHCollideValidator::SetStaticNotCollide, CPHCollideValidator::SetNonDynamicObject, CPHCollideValidator::SetDynamicNotCollide,
				CPHCollideValidator::SetCharacterClass, CPHCollideValidator::SetCharacterClassNotCollide, CPHCollideValidator::SetRagDollClass,
				CPHCollideValidator::SetRagDollClassNotCollide, CPHCollideValidator::SetAnimatedClass, CPHCollideValidator::SetAnimatedClassNotCollide,
				CPHCollideValidator::SetClassSmall, CPHCollideValidator::SetClassSmallNotCollide
			};
			all[below(11)](o);
			put(CPHCollideValidator::IsAnimatedObject(o));
			type = GROUPS;
		}
		break;
	case 20: ph_world->SetStep(0.005f + unit() * 0.02f), type = WORLD; break;
	case 21: ph_world->SetGravity(unit() * 20), type = WORLD; break;
	case 22: ph_world->CutVelocity(unit() * 5, unit() * 5), type = WORLD; break;
	case 23: find_touches(), type = WORLD; break;
	case 25: o.CPHObject::spatial_move(), o.Island().Repair(), dBodyDisable(t.bodies[0]), type = SWITCHING; break;
	case 26: // as somebody who carries a thing does before a step
		for (int i = below(5); i--;) g_things[below(g_thing_count)]->object->Island().Merge(&g_things[below(g_thing_count)]->object->Island());
		write();
		for (int i = 0; i < g_thing_count; ++i) g_things[i]->object->Island().Step(fixed_step);
		for (int i = 0; i < g_thing_count; ++i) g_things[i]->object->Island().Unmerge();
		type = SINGLE;
		break;
	case 27: case 28: case 29: case 30: case 31: case 32: type = t.act_on_shapes(); break;
	default: g_device.fTimeDelta = unit() * 0.06f, ph_world->OnFrame(), type = FRAME;
	}
	// An object that steps alone frees those that its box has met, but not those that only the way of a fast shape has. Both versions
	// then fall over them in a later step.
	if (type == SINGLE) for (int i = 0; i < g_thing_count; ++i) g_things[i]->object->Island().Unmerge();
	write();
	g_out = 0;
	return type;
}

extern "C" void world_over(Numbers* out)
{
	g_out = out;
	for (int i = 0; i < g_thing_count; ++i)
	{
		CPHObject& o = *g_things[i]->object;
		if (o.IsFreezed()) o.UnFreeze();
		o.deactivate();
		o.remove_from_recently_deactivated();
	}
	write();
	for (Told* t : g_told) delete t;
	for (int i = 0; i < g_thing_count; ++i) delete g_things[i]->object;
	destroy_physics_world();
	xr_rs_cdb_model_free(g_level.model.rust);
	put(float(g_objects.all.size()));
	g_out = 0;
}

// The world tells Rust how to ask the holders of shapes. Here nobody has one (../physics_people has).
void tell_rust_about_holders() {}

// What the programs for things with bones start with, after main.h
#pragma once
RigDeviceWithCamera DeviceWithCamera;
Fmatrix Fidentity = Fmatrix().identity();

static Fvector place(float r) { Fvector v; v.x = real(-r, r); v.y = real(-r, r); v.z = real(-r, r); return v; }
static Fvector direction()
{
	Fvector v = place(1);
	if (chance(4)) v.set(0, chance(50) ? 1.f : -1.f, 0);
	if (chance(4)) v.set(chance(50) ? 1.f : -1.f, 0, 0);
	return v;
}
static Fmatrix frame(float r)
{
	Fmatrix m;
	m.setHPB(real(-3, 3), real(-1.5f, 1.5f), real(-1, 1));
	if (chance(5)) m.setHPB(chance(50) ? 0.f : PI_DIV_2, chance(50) ? 0.f : PI_DIV_2, 0);
	if (chance(5)) m.k.mul(real(.5f, 2.f));
	m.c = place(r);
	return m;
}
// A tree of bones, whose numbers are in no order
static void grow(IKinematics& K, u32 count)
{
	std::vector<u16> order;
	for (u32 i = 0; i < count; ++i) order.insert(order.begin() + pick(i + 1), u16(i));
	K.bones.resize(count);
	K.instances.resize(count);
	K.root = order[0];
	const u32 back = 1 + pick(8);
	for (u32 i = 0; i < count; ++i)
	{
		K.bones[order[i]].parent = i ? order[i - 1 - pick(std::min(i, back))] : BI_NONE;
		K.instances[order[i]].mTransform = frame(1);
		K.names["bone" + std::to_string(i)] = order[i];
	}
}
static void move_bones(IKinematics& K)
{
	for (u32 i = pick(6); i; --i) K.instances[pick(K.instances.size())].mTransform = frame(1);
}

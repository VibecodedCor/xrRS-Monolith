// Levels by chance: rooms with openings between them, the file they are loaded from, what hides things, and a way to look at them.
#pragma once
#include <algorithm>
#include <random>

static std::mt19937 g_random;
static u32 below(u32 n) { return g_random() % n; }
static float unit() { return float(g_random() >> 8) / float(1 << 24); }
static float between(float a, float b) { return a + (b - a) * unit(); }

// ---- levels ----
static const float Room = 10, Height = 4;
static Fvector v3(float x, float y, float z) { return Fvector().set(x, y, z); }
struct Rooms
{
	int w, d;
	int at(int x, int z) const { return x < 0 || z < 0 || x >= w || z >= d ? -1 : x + z * w; }
	int count() const { return w * d; }
	Fvector inside(int room) const { return v3((room % w + unit()) * Room, unit() * Height, (room / w + unit()) * Room); }
};

struct FilePortal // b_portal
{
	u16 front, back;
	Fvector corners[6];
	u32 count;
	Fvector middle() const { return Fvector().average(corners[0], corners[count / 2]); }
};
static_assert(sizeof(FilePortal) == 80, "layout differs from the level file");
struct FileOccluder
{
	Fvector v[3];
	u32 flags;
};

struct Level : LevelData
{
	Rooms rooms;
	std::vector<FilePortal> portals;
	std::vector<FileOccluder> occluders;
	bool nowhere = false; // a portal has nothing behind it
	bool cut = false; // the last sector says that it is larger than it is
};

// kind: along x, along z, or lying
static FilePortal opening(Fvector center, int kind, int low, int high)
{
	FilePortal p = {};
	p.count = below(5) ? 3 + below(4) : 6;
	const float rx = between(0.3f, below(3) ? 3 : 8), ry = between(0.5f, 3), bend = below(4) ? 0 : 0.05f;
	const bool turned = below(2);
	for (u32 i = 0; i < p.count; ++i)
	{
		const float a = (turned ? p.count - i : i) * PI_MUL_2 / p.count + 0.3f;
		const float u = cosf(a) * rx, v = sinf(a) * ry, off = bend * unit();
		p.corners[i] = center;
		p.corners[i].add(kind == 0 ? v3(u, v, off) : kind == 1 ? v3(off, v, u) : v3(u, off, v));
	}
	if (p.count > 3 && !below(20)) p.corners[below(p.count)] = p.corners[below(p.count)];
	Fvector N;
	N.mknormal_non_normalized(p.corners[0], p.corners[1], p.corners[2]);
	bool up = (kind == 0 ? N.z : kind == 1 ? N.x : N.y) > 0;
	if (!below(20)) up = !up;
	p.front = u16(up ? high : low);
	p.back = u16(up ? low : high);
	return p;
}

static void chunk(std::vector<u8>& file, u32 id, const void* data, u32 size)
{
	const u32 head[2] = {id, size};
	file.insert(file.end(), (const u8*)head, (const u8*)(head + 2));
	file.insert(file.end(), (const u8*)data, (const u8*)data + size);
}
static u32 marked(u32 id) { return id | (below(30) ? 0 : 1u << 31); }

static void quad(Level& level, const Fvector& at, const Fvector& u, const Fvector& v, u32 sector)
{
	const u32 first = u32(level.verts.size());
	level.verts.insert(level.verts.end(), {at, Fvector().add(at, u), Fvector().add(at, v), Fvector().add(at, u).add(v)});
	level.tris.insert(level.tris.end(), {first, first + 1, first + 2, below(1 << 16) | sector << 16});
	level.tris.insert(level.tris.end(), {first + 1, first + 3, first + 2, below(1 << 16) | sector << 16});
}

static Level make_level(bool sound)
{
	Level level;
	const Rooms rooms = level.rooms = {1 + int(below(8)), 1 + int(below(8))};
	const int count = rooms.count();
	std::vector<std::vector<u16>> of_sector(count);
	for (int z = 0; z < rooms.d; ++z)
		for (int x = 0; x < rooms.w; ++x)
			for (int along_x = 0; along_x < 2; ++along_x)
			{
				const int a = rooms.at(x, z);
				const int b = along_x ? rooms.at(x, z + 1) : rooms.at(x + 1, z);
				if (b < 0 && below(12)) continue;
				for (u32 k = below(8) ? 1 + below(3) : 0; k > 0; --k)
				{
					const Fvector c = v3(along_x ? (x + unit()) * Room : (x + 1) * Room, unit() * Height, along_x ? (z + 1) * Room : (z + unit()) * Room);
					const FilePortal p = opening(c, below(4) ? !along_x : 2, a, b < 0 ? 0xFFFF : b);
					for (int s : {a, b})
						if (s >= 0) of_sector[s].push_back(u16(level.portals.size()));
					level.portals.push_back(p);
					level.nowhere |= b < 0;
				}
			}
	const auto dimmed = [&](float share) { return between(0, 1) < share; };
	const int broken_sector = !sound && dimmed(0.1f) ? int(below(count)) : -1;
	if (!sound && !level.portals.empty() && dimmed(0.1f)) // no shape
		for (auto& v : level.portals[below(u32(level.portals.size()))].corners) v = v3(1, 2, 3);

	// Next to the portals or right at them, and with the numbers that the triangles of the portals have in their own model
	if (!below(3))
		for (const FilePortal& p : level.portals)
		{
			const Fvector off = v3(0, below(2) ? 0 : between(-0.4f, 0.4f), 0);
			for (u32 k = 2; k < p.count; ++k)
			{
				const u32 first = u32(level.verts.size());
				for (u32 c : {0u, k - 1, k}) level.verts.push_back(Fvector().add(p.corners[c], off));
				level.tris.insert(level.tris.end(), {first, first + 1, first + 2, below(count + 1) << 16});
			}
		}

	std::vector<u8> sectors;
	for (int i = 0; i < count; ++i)
	{
		auto& ids = of_sector[i];
		std::shuffle(ids.begin(), ids.end(), g_random);
		if (!ids.empty() && !below(20)) ids.push_back(ids[0]);
		std::vector<u8> file;
		const u32 root = count - 1 - i;
		const int broken = i != broken_sector ? -1 : int(below(6));
		const bool root_first = !below(4);
		const auto portals = [&] { if (broken != 0) chunk(file, marked(1), ids.data(), u32(ids.size() * 2) - (broken == 1 && !ids.empty())); };
		if (!root_first) portals();
		if (!below(5)) chunk(file, 5, "other data", 10);
		const u32 two[2] = {root, root};
		if (broken != 2) chunk(file, marked(2), two, broken == 3 ? 8 : 4);
		if (root_first) portals();
		level.cut |= broken == 4 && i == count - 1;
		if (broken == 4) file.resize(file.size() - 1 - below(u32(file.size()) - 1));
		if (broken == 5) file.clear(); // the list ends here
		chunk(sectors, i, file.data(), u32(file.size()));

		// The floor, the ceiling, and what else is there
		const Fvector corner = v3((i % rooms.w) * Room, 0, (i / rooms.w) * Room);
		Fbox box;
		box.min = corner;
		box.max.add(corner, v3(Room * between(0.5f, 1), Height, Room * between(0.5f, 1)));
		level.boxes.push_back(box);
		const auto sector = [&] { return below(20) ? u32(i) : below(count + 2); };
		if (below(5)) quad(level, corner, v3(Room, 0, 0), v3(0, 0, Room), sector());
		if (below(4)) quad(level, v3(corner.x, Height, corner.z), v3(Room, 0, 0), v3(0, 0, Room), sector());
		for (u32 k = below(4); k > 0; --k) quad(level, rooms.inside(i), v3(between(-3, 3), between(-1, 1), between(-3, 3)), v3(between(-3, 3), between(-3, 3), between(-3, 3)), sector());
		for (u32 k = below(3); k > 0; --k)
		{
			const Fvector at = rooms.inside(i), u = v3(between(-5, 5), 0, between(-5, 5)), v = v3(0, between(1, 4), 0);
			const Fvector a = Fvector().add(at, u), b = Fvector().add(at, v), c = Fvector().add(a, v);
			level.occluders.push_back({{at, a, b}, 1});
			level.occluders.push_back({{a, c, b}, 1});
		}
	}
	if (level.tris.size() < 8) quad(level, v3(0, -5, 0), v3(1, 0, 0), v3(0, 0, 1), 0);
	if (level.occluders.empty()) level.occluders.push_back({{v3(0, -100, 0), v3(1, -100, 0), v3(0, -100, 1)}, 1});
	const u32 portal_bytes = u32(level.portals.size() * sizeof(FilePortal));
	std::vector<u8> bytes((const u8*)level.portals.data(), (const u8*)level.portals.data() + portal_bytes);
	if (!sound && !below(40)) bytes.resize(bytes.size() + 4);
	const bool portals_first = below(2);
	if (portals_first) chunk(level.file, 4, bytes.data(), u32(bytes.size()));
	chunk(level.file, 8, sectors.data(), u32(sectors.size()));
	if (!portals_first) chunk(level.file, 4, bytes.data(), u32(bytes.size()));
	return level;
}

// `hides`: it is that of the camera, from where things hide each other
static WalkData make_walk(const Level& level, bool hides = true)
{
	const Rooms& rooms = level.rooms;
	WalkData w;
	w.start = below(rooms.count());
	Fvector camera = rooms.inside(w.start);
	const FilePortal* p = level.portals.empty() ? nullptr : &level.portals[below(u32(level.portals.size()))];
	Camera.near_plane = between(0.01f, 0.3f);
	if (p && !below(4))
	{
		camera = p->middle();
		camera.mad(v3(unit() - 0.5f, unit() - 0.5f, unit() - 0.5f), below(2) ? 0.5f : 2);
		w.start = below(2) || p->front == 0xFFFF ? w.start : p->front;
	}
	w.eye = below(4) ? camera : rooms.inside(w.start);
	Fvector dir;
	dir.setHP(unit() * PI_MUL_2, (unit() - 0.5f) * (below(4) ? 0.3f : 3));
	if (p && !below(3)) dir.sub(p->corners[0], w.eye).normalize_safe();
	Fmatrix &view = w.view, &project = w.project;
	view.build_camera_dir(w.eye, dir, v3(0, 1, 0));
	project.build_projection(deg2rad(between(20, 120)), between(0.5f, 1.2f), Camera.near_plane, between(20, 300));
	w.xform.mul(project, view);
	w.options = below(3) ? below(8) : 0;
	w.draw_all = !below(12);
	w.stats = !below(3);
	w.clear = !below(8);
	w.fade = below(5) != 0;
	const float big = unit() * unit();
	w.ssa[0] = big * big * big * 0.2f;
	w.ssa[2] = w.ssa[0] * between(0.8f, 2);
	w.ssa[1] = w.ssa[2] * between(0.8f, 4);
	w.ambient.set(between(-0.1f, 1.2f), unit(), unit());
	w.far_plane = between(20, 2000);
	w.detail = below(6) ? unit() * 0.3f : 1;
	for (u32 i = below(12); i > 0; --i)
	{
		ThingData t;
		const int room = below(rooms.count());
		t.sphere.P = rooms.inside(room);
		t.sphere.R = below(3) ? unit() : unit() * 10;
		if (!below(3)) // near the edge of what has full detail
		{
			const float reach = std::max(100.f, w.far_plane * w.detail) + t.sphere.R;
			t.sphere.P.mad(w.eye, dir.random_dir(), reach * between(0.99999f, 1.00001f));
		}
		if (!below(200)) t.sphere.P.x = NAN;
		t.sector = below(12) ? room : -1;
		t.lamp = !below(4), t.hud = !below(2), t.lost = !below(8);
		w.things.push_back(t);
	}

	if (!hides) return w;
	Camera.vCameraPosition_saved = camera;
	Camera.vCameraPosition = w.eye;
	Camera.dwFrame += below(4) != 0;
	const XrRsHomFrame frame = {&w.xform, w.eye, Camera.dwFrame};
	xr_rs_hom_render(g_hom, &frame);
	return w;
}

static void load_occluders(const Level& level)
{
	xr_rs_hom_unload(g_hom);
	xr_rs_hom_load(g_hom, level.occluders.data(), u32(level.occluders.size() * sizeof(FileOccluder)), [](const Fvector*) {});
}

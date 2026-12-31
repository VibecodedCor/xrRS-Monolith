// As the game has it.
#include "scene.h"
#include "../common/visuals.h"
#include "../common/models.h"
#include <thread>
extern "C" void xr_rs_bones_sort_for_rigs(IKinematics* K); // what CalculateBones does about the parts
extern "C" int psSkeletonUpdate;
namespace
{
std::vector<u32>* the_log;
void put(u32 x) { the_log->push_back(x); }
void put(const void* f, size_t bytes)
{
	for (size_t i = 0; i < bytes / 4; ++i) put(((const float*)f)[i] != ((const float*)f)[i] ? 0x7FC00000 : ((const u32*)f)[i]);
}
void put(const char* s)
{
	u32 h = 0x811C9DC5;
	for (; s && *s; ++s) h = (h ^ u8(*s)) * 0x01000193;
	put(h);
}
models::Bytes file_of(const ModelData& m)
{
	models::Header h;
	h.kind = 10;
	Fbox box;
	Fsphere sphere;
	box.invalidate(), sphere.identity();
	memcpy(h.box, &box, 24), memcpy(h.sphere, &sphere, 16);
	std::vector<models::Bytes> parts;
	for (const PartData& p : m.parts)
	{
		// A vertex for each bone, with a triangle if it has some
		std::vector<u32> verts; // vertBoned1W
		std::vector<u16> indices;
		for (auto& f : p.faces)
		{
			if (!f.second.empty()) indices.insert(indices.end(), 3, u16(verts.size() / 15));
			verts.insert(verts.end(), 14, 0), verts.push_back(f.first);
		}
		parts.push_back(models::skin(1, {(u8*)verts.data(), (u8*)(verts.data() + verts.size())}, indices));
	}
	models::Bytes all = models::with_parts(h, parts);
	all.insert(all.end(), m.file.begin(), m.file.begin() + m.size);
	return all;
}
u32 below_and(IKinematics& K, u16 bone)
{
	u32 n = 1;
	for (u16 i = 0; i < K.LL_BoneCount(); ++i) if (K.LL_GetData(i).GetParentID() == bone) n += below_and(K, i);
	return n;
}

struct TheSide : Side
{
	IRenderVisual* models_[2] = {}; // copies of the only ones in their files
	std::vector<PartData> made_of[2];
	std::vector<u32> settings;
	IKinematics& the(u32 which) { return *models_[which]->dcast_PKinematics(); }
	static std::string name_of(u32 which) { return "model" + std::to_string(which); }
	bool is_seen(u32 which, IRenderVisual* V)
	{
		for (u16 bone : made_of[which][V->getID() - 1].bones) if (the(which).LL_GetBoneVisible(bone)) return true;
		return false;
	}
	TheSide()
	{
		models::begin();
		models::the_models.now = {0, 1}; // as if the bones were always calculated already: the rig in ../bones has that
		models::the_models.settings = [this](const std::string& s) { settings.push_back(u32(s.size())); };
		models::Header h;
		h.kind = 1;
		models::the_models.files["lod"] = models::without_parts(h);
	}
	void state(u32 which)
	{
		IKinematics& K = the(which);
		put(u32(K.LL_GetBonesVisible())), put(u32(K.LL_GetBonesVisible() >> 32));
		put(K.parts_due != 0), put(K.time), put(K.until_bounds);
		for (u16 i = 0; i < K.LL_BoneCount(); ++i) put(&K.LL_GetBoneInstance(i), 3 * sizeof(Fmatrix));
		put(&models_[which]->vis.box, 24), put(&models_[which]->vis.sphere, 16);
		K.time = 1, K.until_bounds = 0;
	}
	void parts_state(u32 which)
	{
		IRenderVisual& V = *models_[which];
		put(V.children.size()), put(V.children_invisible.size()), put(the(which).parts_due != 0);
		for (auto* P : V.children) put(P->getID());
		for (auto* P : V.children_invisible) put(P->getID());
	}
	u32 load(u32 which, const ModelData& m) override
	{
		the_log = &out;
		made_of[which] = m.parts, settings.clear();
		const std::string name = name_of(which);
		models::the_models.files[name] = file_of(m);
		if (models::ends_the_game([&] { xr_rs_pool_create(name.c_str(), false); })) return out.assign(1, 0x5709), 0;
		IRenderVisual* V = models_[which] = xr_rs_pool_create(name.c_str(), false);
		IKinematics& K = the(which);
		const u16 root = models::root_in_file(name.c_str());
		if (V->m_lod) put(xr_rs_model_text(V->m_lod, 0));
		for (u32 size : settings) put(size);
		put(K.LL_BoneCount()), put(root);
		for (u16 n = 0; n < K.LL_BoneCount(); ++n)
		{
			const CBoneData& B = K.LL_GetData(n);
			put(B.name), put(B.game_mtl_name), put(B.GetSelfID()), put(B.GetParentID());
			put(&B.obb, sizeof(B.obb)), put(&B.bind_transform, sizeof(Fmatrix)), put(&B.m2b_transform, sizeof(Fmatrix));
			for (u32 i = 0; i < sizeof(B.shape) / 4; ++i) put(((u32*)&B.shape)[i]);
			for (u32 i = 0; i < sizeof(B.IK_data) / 4; ++i) put(((u32*)&B.IK_data)[i]);
			put(&B.mass, 4), put(&B.center_of_mass, 12);
			for (u16 i = 0; i < K.LL_BoneCount(); ++i) if (K.LL_GetData(i).GetParentID() == n) put(i);
			if (&B != &K.LL_GetData(n) || K.Body()->parents[n] != B.GetParentID()) printf("DIFFERS: the parents of the bones\n"), exit(1);
		}
		for (u16 n = 0; n < K.LL_BoneCount(); ++n) put(K.LL_ByName(n).name), put(K.LL_ByName(n).GetSelfID());
		V->vis.box.min.set(float(which), 2, 3);
		state(which);
		// Bones in a circle: the game never comes back from such a branch.
		return below_and(K, root) == K.LL_BoneCount() ? K.LL_BoneCount() : 0;
	}
	void unload() override
	{
		the_log = &out;
		for (auto& m : models_) if (m) xr_rs_pool_give_back(m, true), m = nullptr;
		xr_rs_pool_clear(true);
		auto& all = models::the_models;
		if (all.geometries || all.buffers || all.shaders || all.settings_alive || all.locks)
			printf("DIFFERS: something of a model is left: %d %d %d %d %d\n", all.geometries, all.buffers, all.shaders, all.settings_alive, all.locks), exit(1);
	}
	void name(u32 which, const char* name) override
	{
		the_log = &out;
		put(the(which).LL_BoneID(name)), put(the(which).LL_BoneID(shared_str(name)));
	}
	void pose(u32 which, const std::vector<Fmatrix>& m) override
	{
		IKinematics& K = the(which);
		for (u16 i = 0; i < K.LL_BoneCount(); ++i)
			K.LL_GetBoneInstance(i).mTransform = m[i * 3], K.LL_GetBoneInstance(i).mTransformHidden = m[i * 3 + 1], K.LL_GetBoneInstance(i).mRenderTransform = m[i * 3 + 2];
	}
	void show(u32 which, u32 bone, int show, int branch) override { the_log = &out, the(which).LL_SetBoneVisible(u16(bone), show, branch), state(which); }
	void show_only(u32 which, u64 mask) override { the_log = &out, the(which).LL_SetBonesVisible(mask), state(which); }
	void bind(u32 which, u32 root) override
	{
		the_log = &out;
		the(which).LL_SetBoneRoot(u16(root));
		xr_vector<Fmatrix> m;
		the(which).LL_GetBindTransform(m);
		put(m.data(), m.size() * sizeof(Fmatrix));
	}
	void copy(u32 which, u32 from) override { the_log = &out, put(the(which).CopyBonesFrom(&the(from))), state(which); }
	void parts(u32 which) override { the_log = &out, xr_rs_bones_sort_for_rigs(&the(which)), parts_state(which); }
	void bounds(u32 which) override { the_log = &out, the(which).CalculateBBox(), state(which); }
	void depart(u32 which) override // the game gives it back, and gets the same one again
	{
		the_log = &out;
		xr_rs_pool_give_back(models_[which], false);
		if (xr_rs_pool_create(name_of(which).c_str(), false) != models_[which]) printf("DIFFERS: another model\n"), exit(1);
		state(which), parts_state(which);
	}
	// One thread hides and shows bones, one sorts the parts as CalculateBones does, one goes through the drawn ones.
	bool threads(u32 frames, u32 seed) override
	{
		IKinematics& K = the(0);
		IRenderVisual& V = *models_[0];
		const u32 parts = V.children.size() + V.children_invisible.size();
		std::atomic<u32> round{0}, done{0};
		std::atomic<bool> stop{false};
		std::thread hider([&]
		{
			u32 x = seed * 2 + 1;
			for (u32 f = 1; f <= frames; ++f)
			{
				while (round.load(std::memory_order_acquire) != f) _mm_pause();
				for (u32 times = 4; times--;)
				{
					x = x * 1664525 + 1013904223;
					for (u32 wait = (x >> 12) % 60; wait--;) _mm_pause();
					if (x >> 31) K.LL_SetBonesVisible(u64(x) * 0x9E3779B97F4A7C15);
					else K.LL_SetBoneVisible(u16((x >> 8) % K.LL_BoneCount()), x >> 30 & 1, x >> 29 & 1);
				}
				done.store(f, std::memory_order_release);
			}
		});
		u64 nulls = 0, read = 0, wrong = 0;
		std::thread reader([&]
		{
			while (!stop)
			{
				IRenderVisual* const volatile* list = V.children.begin();
				for (u32 i = 0; i < *(const volatile u32*)&V.children.count; ++i) nulls += !list[i], ++read;
			}
		});
		for (u32 f = 1; f <= frames; ++f)
		{
			round.store(f, std::memory_order_release);
			for (bool over = false; !over;)
			{
				over = done.load(std::memory_order_acquire) == f;
				for (int n = 0; n < 100 && *(volatile s32*)&K.parts_due; ++n) xr_rs_bones_sort_for_rigs(&K);
			}
			// What is drawn has a bone that is seen, all others have none.
			for (auto* P : V.children) wrong += !is_seen(0, P);
			for (auto* P : V.children_invisible) wrong += is_seen(0, P);
			wrong += V.children.size() + V.children_invisible.size() != parts;
		}
		stop = true;
		hider.join(), reader.join();
		printf("threads: %u frames, %llu parts looked at, %llu of them null, %llu parts in the wrong list\n", frames, (unsigned long long)read, (unsigned long long)nulls, (unsigned long long)wrong);
		out.clear();
		return !nulls && !wrong && read > frames;
	}
};
}
Side* new_side_engine() { return new TheSide(); }

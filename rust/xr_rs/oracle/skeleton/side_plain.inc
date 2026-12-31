// What the C++ needs of the renderer.
#define smart_cast dynamic_cast
#define fast_dynamic_cast dynamic_cast
static std::vector<u32>* the_log;
static void put(u32 x) { the_log->push_back(x); }
static void put(const void* f, size_t bytes)
{
	for (size_t i = 0; i < bytes / 4; ++i) put(((const float*)f)[i] != ((const float*)f)[i] ? 0x7FC00000 : ((const u32*)f)[i]);
}
static void put(const char* s)
{
	u32 h = 0x811C9DC5;
	for (; s && *s; ++s) h = (h ^ u8(*s)) * 0x01000193;
	put(h);
}

struct IRenderVisual { virtual ~IRenderVisual() {} };
struct dxRender_Visual : IRenderVisual
{
	struct { Fbox box; Fsphere sphere; } vis;
	virtual void Load(const char*, IReader*, u32) {}
	virtual void Copy(dxRender_Visual*) {}
	virtual void Spawn() {}
	virtual void Depart() {}
	virtual void Release() {}
	virtual struct CKinematics* dcast_PKinematics() { return nullptr; }
};
struct FHierrarhyVisual : dxRender_Visual { xr_vector<IRenderVisual*> children, children_invisible; };
struct IKinematics
{
	typedef xr_vector<std::pair<shared_str, u16>> accel;
	virtual ~IKinematics() {}
};
static struct { dxRender_Visual* model_CreateChild(const char* name, IReader*) { put(name); return nullptr; } dxRender_Visual* model_Duplicate(dxRender_Visual*) { return nullptr; } } the_render, *Render = &the_render;
struct Path { const char* m_Path; };
static struct { Path path; Path* get_path(const char*) { return &path; } } FS;
struct CInifile { CInifile(IReader* r, const char*) { put(u32(r->length())); } };
static int psSkeletonUpdate = 32;

struct CSkeletonX;
struct CKinematics : FHierrarhyVisual, IKinematics
{
	typedef FHierrarhyVisual inherited;
	dxRender_Visual* m_lod;
	bool m_is_original_lod, UCalc_ThisFrame;
	u32 wm_frame;
	CInifile* pUserData = nullptr;
	CBoneInstance* bone_instances = nullptr;
	vecBones* bones = nullptr;
	accel* bone_map_N = nullptr;
	BOOL Update_Visibility = FALSE;
	u32 UCalc_Time = 1;
	s32 UCalc_Visibox = 0;
	void* Update_Callback;
	shared_str dbg_name;
	CKinematics* dcast_PKinematics() override { return this; }
	CSkeletonX* LL_GetChild(u32 idx);
	void LoadBones(IReader* data);
	void Load(const char* N, IReader* data, u32 dwFlags);
	void Copy(dxRender_Visual* P);
	accel* bone_map_P = nullptr;
	u16 bones_size, iRoot;
	Flags64 visimask, hidden_bones;
	void LoadBonesCpp(IReader* data);
	u16 BoneIDCpp(LPCSTR B);
	void HideBone(CBoneInstance* I, u16 bone_id);
	void ShowBoneCpp(CBoneInstance* I, u64& visible, u16 bone_id, BOOL val, BOOL bRecursive);
	u64 seen() { return visimask.flags; }
	u32 root() { return iRoot; }
	u16 LL_GetBoneRoot() { return iRoot; }
	void LL_SetBoneRoot(u16 i) { iRoot = i; }
	BOOL LL_GetBoneVisible(u16 bone_id) { return visimask.is((u64(1) << bone_id)); }
	void IBoneInstances_Create();
	void IBoneInstances_Destroy();
#include "box.inc"
	void BonesBox()
	{
		Fbox box;
		Fsphere sphere;
		if (BonesBoxCpp(box, sphere)) vis.box.min = box.min, vis.box.max = box.max, vis.sphere = sphere;
	}

	CKinematics();
	CBoneData* CreateBoneData(u16 ID)
	{
		CBoneData* B = xr_new<CBoneData>(ID);
		// Some numbers are never set.
		B->IK_data.friction = 0;
		B->bind_transform.identity(), B->m2b_transform.identity();
		B->mass = 0, B->center_of_mass.set(0, 0, 0);
		return B;
	}
	void Visibility_Invalidate() { Update_Visibility = TRUE; }
	void Visibility_Update();
	IRenderVisual* GetVisualByBone(u16 bone_id);
	IRenderVisual* GetVisualByBone(LPCSTR bone_name);
	void LL_Validate();
	int LL_GetBoneGroups(xr_vector<xr_vector<u16>>& groups);
	u16 LL_BoneID(LPCSTR B);
	u16 LL_BoneID(const shared_str& B);
	LPCSTR LL_BoneName_dbg(u16 ID);
	CBoneInstance& LL_GetBoneInstance(u16 i) { return bone_instances[i]; }
	CBoneData& LL_GetData(u16 i) { return *(*bones)[i]; }
	u16 LL_BoneCount() const { return u16(bones->size()); }
	Fmatrix& LL_GetTransform(u16 i) { return LL_GetBoneVisible(i) ? bone_instances[i].mTransform : bone_instances[i].mTransformHidden; }
	void LL_SetBoneVisible(u16 bone_id, BOOL val, BOOL bRecursive);
	void LL_SetBonesVisible(u64 mask);
	bool CopyBonesFrom(IKinematics* from);
	void LL_GetBindTransform(xr_vector<Fmatrix>& matrices);
	void CalculateBones_Invalidate();
	void CalculateBones(BOOL) {} // the rig in ../bones has this
	void ClearWallmarks() {}
	void Spawn();
	void Depart();
	void Release();
};

struct CSkeletonX
{
	struct Bones
	{
		std::vector<u16> list;
		u32 size() { return u32(list.size()); }
		u16& operator[](size_t i) { return list[i]; }
	} BonesUsed;
	struct { u32 bone_count; const u16* bones; const auto* operator->() const { return this; } } Part; // as it is now
	enum { RM_SKINNING_SOFT, RM_SINGLE };
	u16 RenderMode;
	u32 RMS_boneid;
	const PartData* data;
	u32 number;
	CKinematics* Parent;
	virtual ~CSkeletonX() {}
	void SetParent(CKinematics* K) { Parent = K; }
	void AfterLoad(CKinematics* parent, u16 child_idx)
	{
		Parent = parent;
		for (auto& f : data->faces)
			for (u16 n : f.second)
				if (f.first < parent->LL_BoneCount()) parent->LL_GetData(f.first).AppendFace(child_idx, n);
	}
	bool has_bone_id(u16) { return false; }
	BOOL has_visible_bones();
#include "moved_by.inc"
};
struct Part : dxRender_Visual, CSkeletonX {};

#include "skeleton.inc"
#include "seen.inc"

struct TheSide : Side
{
	struct Model
	{
		CKinematics original, copy;
		std::vector<std::unique_ptr<Part>> parts;
	};
	std::unique_ptr<Model> models[2];
	CKinematics& the(u32 which) { return models[which]->copy; }
	static u32 number(IRenderVisual* V) { return dynamic_cast<CSkeletonX*>(V)->number; }
	static bool is_seen(CKinematics&, IRenderVisual* V) { return dynamic_cast<CSkeletonX*>(V)->has_visible_bones(); }

	void state(CKinematics& K)
	{
		put(u32(K.seen())), put(u32(K.seen() >> 32));
		put(K.Update_Visibility != 0), put(K.UCalc_Time), put(K.UCalc_Visibox);
		for (u32 i = 0; i < K.bones->size(); ++i) put(&K.bone_instances[i], 3 * sizeof(Fmatrix));
		put(&K.vis.box, 24), put(&K.vis.sphere, 16);
		K.UCalc_Time = 1, K.UCalc_Visibox = 0;
	}
	void parts_state(CKinematics& K)
	{
		put(u32(K.children.size())), put(u32(K.children_invisible.size())), put(K.Update_Visibility != 0);
		for (auto* V : K.children) put(number(V));
		for (auto* V : K.children_invisible) put(number(V));
	}

	u32 load(u32 which, const ModelData& m) override
	{
		the_log = &out;
		models[which].reset(new Model());
		Model& model = *models[which];
		for (const PartData& p : m.parts)
		{
			model.parts.emplace_back(new Part());
			Part& part = *model.parts.back();
			part.number = u32(model.parts.size());
			part.data = &p;
			part.BonesUsed.list = p.bones;
			part.CSkeletonX::Part = {u32(p.bones.size()), p.bones.data()};
			part.RenderMode = p.bones.size() == 1 ? CSkeletonX::RM_SINGLE : CSkeletonX::RM_SKINNING_SOFT;
			part.RMS_boneid = p.bones.size() == 1 ? p.bones[0] : 77;
			model.original.children.push_back(&part);
		}
		CKinematics& K = model.original;
		g_file_begin = (const char*)m.file.data(), g_file_end = g_file_begin + m.size;
		IReader file((void*)m.file.data(), m.size);
		try { K.Load("model", &file, 0); }
		catch (const Stopped&)
		{
			out.assign(1, 0x5709);
			return 0;
		}
		catch (const Past&) { return Anything; }
		put(K.bones->size()), put(K.root());
		for (CBoneData* B : *K.bones)
		{
			put(*B->name), put(*B->game_mtl_name), put(B->GetSelfID()), put(B->GetParentID());
			put(&B->obb, sizeof(B->obb)), put(&B->bind_transform, sizeof(Fmatrix)), put(&B->m2b_transform, sizeof(Fmatrix));
			for (u32 i = 0; i < sizeof(B->shape) / 4; ++i) put(((u32*)&B->shape)[i]);
			for (u32 i = 0; i < sizeof(B->IK_data) / 4; ++i) put(((u32*)&B->IK_data)[i]);
			put(&B->mass, 4), put(&B->center_of_mass, 12);
			for (CBoneData* C : B->children) put(C->GetSelfID());
		}
		for (auto& p : *K.bone_map_N) put(*p.first), put(p.second);

		model.copy.children = K.children;
		model.copy.vis.box.invalidate(), model.copy.vis.sphere.identity();
		model.copy.Copy(&K);
		model.copy.Spawn();
		the(which).vis.box.min.set(float(which), 2, 3);
		state(the(which));
		// Bones in a circle: the game never comes back from such a branch.
		return below_and(K, u16(K.root())) == K.bones->size() ? K.bones->size() : 0;
	}
	static u32 below_and(CKinematics& K, u16 bone)
	{
		u32 n = 1;
		for (CBoneData* C : K.LL_GetData(bone).children) n += below_and(K, C->GetSelfID());
		return n;
	}
	void unload() override
	{
		the_log = &out;
		for (auto& m : models)
			if (m)
			{
				if (m->original.bones && m->copy.bones) m->copy.IBoneInstances_Destroy(), m->original.Release();
				m.reset();
			}
	}
	void name(u32 which, const char* name) override
	{
		the_log = &out;
		put(the(which).LL_BoneID(name)), put(the(which).LL_BoneID(shared_str(name)));
	}
	void pose(u32 which, const std::vector<Fmatrix>& m) override
	{
		CKinematics& K = the(which);
		for (u32 i = 0; i < K.bones->size(); ++i)
			K.bone_instances[i].mTransform = m[i * 3], K.bone_instances[i].mTransformHidden = m[i * 3 + 1], K.bone_instances[i].mRenderTransform = m[i * 3 + 2];
	}
	void show(u32 which, u32 bone, int show, int branch) override { the_log = &out, the(which).LL_SetBoneVisible(u16(bone), show, branch), state(the(which)); }
	void show_only(u32 which, u64 mask) override { the_log = &out, the(which).LL_SetBonesVisible(mask), state(the(which)); }
	void bind(u32 which, u32 root) override
	{
		the_log = &out;
		the(which).LL_SetBoneRoot(u16(root));
		xr_vector<Fmatrix> m;
		the(which).LL_GetBindTransform(m);
		put(m.data(), m.size() * sizeof(Fmatrix));
	}
	void copy(u32 which, u32 from) override { the_log = &out, put(the(which).CopyBonesFrom(&the(from))), state(the(which)); }
	void parts(u32 which) override { the_log = &out, the(which).Visibility_Update(), parts_state(the(which)); }
	bool threads(u32, u32) override { return true; }
	void bounds(u32 which) override { the_log = &out, the(which).BonesBox(), state(the(which)); }
	void depart(u32 which) override // the game gives it back, and gets the same one again
	{
		the_log = &out;
		the(which).Depart(), the(which).Spawn();
		state(the(which)), parts_state(the(which));
	}
};

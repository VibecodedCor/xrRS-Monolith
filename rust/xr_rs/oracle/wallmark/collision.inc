// The functions of collision.h, for one file of a rig.
extern "C"
{
	void* xr_rs_cdb_model_new(const Fvector* verts, u32 verts_count, const CDB::TRI* tris, u32 tris_count, Fvector** own_verts, CDB::TRI** own_tris);
	void xr_rs_cdb_model_free(void* model);
	u32 xr_rs_cdb_model_build_tree(void* model);
	void xr_rs_cdb_ray_query(const void* model, const Fvector* start, const Fvector* dir, float range, u32 mode, void (*emit)(void* ctx, const CDB::RESULT* hit), void* ctx);
	void xr_rs_cdb_frustum_query(const void* model, const CFrustum* frustum, u32 mode, void (*emit)(void* ctx, const CDB::RESULT* hit), void* ctx);
	void xr_rs_cdb_box_query(const void* model, const Fvector* center, const Fvector* dim, u32 mode, void (*emit)(void* ctx, const CDB::RESULT* hit), void* ctx);
}
CDB::MODEL::~MODEL() { xr_rs_cdb_model_free(rust); }
void CDB::MODEL::build(const Fvector* v, int v_count, const TRI* t, int t_count)
{
	verts_count = v_count;
	tris_count = t_count;
	rust = xr_rs_cdb_model_new(v, verts_count, t, tris_count, &verts, &tris);
	xr_rs_cdb_model_build_tree(rust);
}
void CDB::MODEL::set(const std::vector<Fvector>& v, const std::vector<u32>& t) { build(v.data(), int(v.size()), (const TRI*)t.data(), int(t.size() / 4)); }
static void keep_hit(void* rd, const CDB::RESULT* hit) { ((std::vector<CDB::RESULT>*)rd)->push_back(*hit); }
void xrXRC::box_query(const CDB::MODEL* m, const Fvector& center, const Fvector& half)
{
	rd.clear();
	xr_rs_cdb_box_query(m->handle(), &center, &half, options, keep_hit, &rd);
}
void xrXRC::ray_query(const CDB::MODEL* m, const Fvector& start, const Fvector& dir, float range)
{
	rd.clear();
	xr_rs_cdb_ray_query(m->handle(), &start, &dir, range, for_rays, keep_hit, &rd);
}
void xrXRC::frustum_query(const CDB::MODEL* m, const CFrustum& F)
{
	rd.clear();
	xr_rs_cdb_frustum_query(m->handle(), &F, for_frustums, keep_hit, &rd);
}

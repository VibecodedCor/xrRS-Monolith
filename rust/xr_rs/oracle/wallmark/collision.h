// Stand-in for the collision library. The queries themselves are those of the engine, in Rust: they are the business of the
// rig in ../cdb.
#pragma once
#include "scene.h"
#define XRCDB_API
namespace CDB
{
#include "cdb_excerpt.h"
	struct MODEL
	{
		void* rust = nullptr;
		TRI* tris = nullptr;
		Fvector* verts = nullptr;
		int tris_count = 0, verts_count = 0;
		MODEL() {}
		MODEL(const MODEL&) = delete;
		~MODEL();
		void build(const Fvector* v, int v_count, const TRI* t, int t_count);
		// three corners and TRI::dummy each
		void set(const std::vector<Fvector>& v, const std::vector<u32>& t);
		const TRI* get_tris() const { return tris; }
		TRI* get_tris() { return tris; }
		const Fvector* get_verts() const { return verts; }
		Fvector* get_verts() { return verts; }
		int get_tris_count() const { return tris_count; }
		int get_verts_count() const { return verts_count; }
		const void* handle() const { return rust; }
		void syncronize() {}
	};
}
class CFrustum;
class xrXRC
{
	std::vector<CDB::RESULT> rd;
	u32 options = 0, for_rays = 0, for_frustums = 0;

public:
	void ray_options(u32 f) { for_rays = f; }
	void ray_query(const CDB::MODEL* m, const Fvector& start, const Fvector& dir, float range);
	void frustum_options(u32 f) { for_frustums = f; }
	void frustum_query(const CDB::MODEL* m, const CFrustum& F);
	void box_options(u32 f) { options = f; }
	void box_query(const CDB::MODEL* m, const Fvector& center, const Fvector& half);
	CDB::RESULT* r_begin() { return rd.data(); }
	int r_count() { return int(rd.size()); }
};

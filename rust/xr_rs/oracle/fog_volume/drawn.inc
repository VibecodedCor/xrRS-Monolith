// How the engine did it for Rust before Rust drew fog itself: with the backend that the old code uses too, which notes everything.
struct XrRsFogDrawer
{
	void* (*make_texture)(LPCSTR name, CTexture*& texture);
	void (*show)(CTexture* texture, ID3D11Resource* surface, ID3D11ShaderResourceView* view); // null: nothing
	void (*drop_texture)(void* owner);
	void* (*make_picture)(LPCSTR name, u32 w, u32 h, u32 format, ID3D11RenderTargetView*& target);
	void (*drop_picture)(void* owner);
	void* (*make_shader)(u32 effect);
	u32 (*place_of)(void* shader, u32 element, LPCSTR texture);
	void (*drop_shader)(void* owner);
	void* (*make_mesh)(const void* corners, u32 size, u32 count, const u16* indices, u32 index_count);
	void (*drop_mesh)(void* owner);

	void (*set_target)(u32 which, ID3D11RenderTargetView* view);
	void (*no_depth)();
	void (*into_picture)(const XrRsFogNow&, void* picture);
	void (*into_scene)(const XrRsFogNow&);
	void (*whole_view)();
	void (*element)(void* shader, u32 number);
	void (*bind)(CTexture* texture, u32 place);
	void (*number)(LPCSTR name, float v);
	void (*vector)(LPCSTR name, const Fvector4& v);
	void (*vector_at)(LPCSTR name, u32 at, const Fvector4& v);
	void (*matrix)(LPCSTR name, const Fmatrix& m);
	void (*world)(const Fmatrix& m);
	void (*draw)(void* mesh, bool strip, u32 triangles);
};
extern "C" void xr_rs_fog_watched(const XrRsFogDrawer&); // stays

namespace drawn
{
	// Things by name

	template <class T>
	void drop(void* owner)
	{
		T* t = (T*)owner;
		xr_delete(t);
	}
	void* make_texture(LPCSTR name, CTexture*& texture)
	{
		ref_texture* t = xr_new<ref_texture>();
		t->create(name);
		texture = t->_get();
		return t;
	}
	void show(CTexture* texture, ID3D11Resource* surface, ID3D11ShaderResourceView* view)
	{
		if (surface) texture->view_set(surface, view);
		else texture->surface_set(nullptr);
	}
	void* make_picture(LPCSTR name, u32 w, u32 h, u32 format, ID3D11RenderTargetView*& target)
	{
		ref_rt* rt = xr_new<ref_rt>();
		rt->create(name, w, h, D3DFORMAT(format));
		target = (*rt)->pRT;
		return rt;
	}
	void* make_shader(u32 effect)
	{
		ref_shader* shader = xr_new<ref_shader>();
		shader->create(CBlender_Effect(RenderEffect(effect)).get(), "null");
		return shader;
	}
	const ref_selement& element_of(void* shader, u32 number) { return (*(ref_shader*)shader)->E[number]; }
	u32 place_of(void* shader, u32 element, LPCSTR texture) { return element_of(shader, element)->passes[0]->T->find_texture_stage(texture); }

	struct Mesh
	{
		ID3DVertexBuffer* corners = nullptr;
		ID3DIndexBuffer* indices = nullptr;
		ref_geom geom;
		u32 corner_count;

		~Mesh()
		{
			geom = nullptr;
			_RELEASE(corners);
			_RELEASE(indices);
		}
	};
	void* make_mesh(const void* corners, u32 size, u32 count, const u16* indices, u32 index_count)
	{
		static D3DVERTEXELEMENT9 place[] = {{0, 0, D3DDECLTYPE_FLOAT3, D3DDECLMETHOD_DEFAULT, D3DDECLUSAGE_POSITION, 0}, D3DDECL_END()};
		static D3DVERTEXELEMENT9 place_and_cell[] =
		{
			{0, 0, D3DDECLTYPE_FLOAT3, D3DDECLMETHOD_DEFAULT, D3DDECLUSAGE_POSITION, 0},
			{0, 12, D3DDECLTYPE_FLOAT3, D3DDECLMETHOD_DEFAULT, D3DDECLUSAGE_TEXCOORD, 0},
			D3DDECL_END()
		};
		Mesh* mesh = xr_new<Mesh>();
		mesh->corner_count = count;
		CHK_DX(dx10BufferUtils::CreateVertexBuffer(&mesh->corners, corners, size * count));
		if (indices) CHK_DX(dx10BufferUtils::CreateIndexBuffer(&mesh->indices, indices, index_count * sizeof(u16)));
		mesh->geom.create(size == sizeof(Fvector) ? place : place_and_cell, mesh->corners, mesh->indices);
		return mesh;
	}

	// Drawing

	void set_target(u32 which, ID3D11RenderTargetView* view) { RCache.set_RT(view, which); }
	void no_depth() { RCache.set_ZB(nullptr); }
	void into_picture(const XrRsFogNow&, void* picture) { RImplementation.Target->u_setrt(*(ref_rt*)picture, nullptr, nullptr, nullptr); }
	void into_scene(const XrRsFogNow&)
	{
		CRenderTarget& T = *RImplementation.Target;
		if (RImplementation.o.dx10_msaa) T.u_setrt(T.rt_Generic_0_r, nullptr, nullptr, T.rt_MSAADepth->pZRT);
		else T.u_setrt(T.rt_Generic_0, nullptr, nullptr, HW.pBaseZB);
	}
	void whole_view() { RImplementation.rmNormal(); }
	void element(void* shader, u32 number) { RCache.set_Element(&*element_of(shader, number)); }
	void bind(CTexture* texture, u32 place) { texture->bind(place); }
	void number(LPCSTR name, float v) { RCache.set_c(name, v); }
	void vector(LPCSTR name, const Fvector4& v) { RCache.set_c(name, v); }
	void vector_at(LPCSTR name, u32 at, const Fvector4& v) { RCache.set_ca(name, at, v); }
	void matrix(LPCSTR name, const Fmatrix& m) { RCache.set_c(name, m); }
	void world(const Fmatrix& m) { RCache.set_xform_world(m); }
	void draw(void* owner, bool strip, u32 triangles)
	{
		const Mesh& mesh = *(Mesh*)owner;
		RCache.set_Geometry(&*mesh.geom);
		if (mesh.indices) RCache.Render(D3DPT_TRIANGLELIST, 0, 0, mesh.corner_count, 0, triangles);
		else RCache.Render(strip ? D3DPT_TRIANGLESTRIP : D3DPT_TRIANGLELIST, 0, triangles);
	}
	const XrRsFogDrawer drawer = {make_texture, show, drop<ref_texture>, make_picture, drop<ref_rt>, make_shader, place_of, drop<ref_shader>,
		make_mesh, drop<Mesh>, set_target, no_depth, into_picture, into_scene, whole_view, element, bind, number, vector, vector_at, matrix, world, draw};
}

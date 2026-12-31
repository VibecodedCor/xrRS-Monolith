// All that the models in Rust ask for, for rigs that give it themselves: `Host` in rust/xr_rs/src/graphics/model/mod.rs. In the game
// Rust does most of it (model/real.rs) and asks C++ only for what is in XrRsModelEngine. Expects the engine's xr_rs_model.h.
#pragma once

struct XrRsModelHost // what is counted is counted for the caller
{
	IRenderVisual* (*make)(u32 kind); // MT_*
	void (*remove)(IRenderVisual* model);
	bool (*hud_loading)(); // what is loaded now will be in the hand
	Shader* (*shader)(LPCSTR name, LPCSTR textures, int skinning, bool is_hud);
	Shader* (*level_shader)(u32 number);
	void (*drop_shader)(Shader* shader);
	void (*pin_shader)(Shader* shader); // it stays until the end of the level: somebody may draw with it right now
	SGeometry* (*geometry)(D3DVERTEXELEMENT9* format, ID3DVertexBuffer* vertices, ID3DIndexBuffer* indices); // null: those written in every frame; those for quads
	void (*drop_geometry)(SGeometry* geometry);
	void (*format)(u32 fvf, D3DVERTEXELEMENT9* to);
	void* (*device)();
	const XrRsGeometry* (*level)(bool positions); // the second one has positions only
	void (*mark)(Shader* shader, u32 which, bool on); // its first texture, 0: as hot, 1: as glowing
	bool (*file)(LPCSTR name, void* to, void (*read)(void* to, const void* data, u32 size)); // false if there is none
	void (*know)(IRenderVisual* model); // it was read from its file
	// Of those with bones
	void* (*settings)(const void* text, u32 size); // CInifile
	void (*drop_settings)(void* ini);
	xrCriticalSection* (*new_lock)();
	void (*drop_lock)(xrCriticalSection* lock);
	void (*enter)(xrCriticalSection* lock);
	void (*leave)(xrCriticalSection* lock);
	bool (*instead)(IUpdateTracksCallback* game, float seconds, IKinematicsAnimated* K); // false: not now
	void (*ended)(IBlendDestroyCallback* game, CBlend* blend);
	CRandom* (*random)();
	XrRsMoment (*now)();
	XrRsHands (*hands)();
	bool (*is_drawing)(); // perhaps with any of them
};
static_assert(sizeof(XrRsModelHost) == 216, "xr_rs: layout differs from the host of models in Rust");

extern "C"
{
	void xr_rs_models_begin(const XrRsModelHost& host); // instead of xr_rs_models_engine. Which has to stay
	void xr_rs_pool_dump_for_rigs(void (*say)(LPCSTR line), u32 (*memory)(IRenderVisual* model, bool is_base));
}

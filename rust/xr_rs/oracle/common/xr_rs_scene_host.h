#pragma once
#include "xr_rs_scene.h"
#include "FVF.h"
// What a test gives the lists of a picture to draw them with, and all that it can ask of them. In the game Rust does both,
// rust/xr_rs/src/graphics/renderer/things.rs. Keep in step with scene.rs, scene/draw.rs and bus_mask.rs.
struct XrRsDrawing; // xr_rs_drawing.h
struct ShaderElement;

// name in Rust, member of CRenderTarget, name of the picture
#define XR_RS_MASK_TARGETS(X) \
	X(Tags, rt_bus_mask, "$user$bus_engine_mask") X(Ids, rt_bus_object_id, "$user$bus_engine_object_id") X(Layer, rt_bus_mask_layer, "$user$bus_engine_mask_layer") \
	X(Particles, rt_bus_particle_mask, "$user$bus_engine_particle_mask") X(Cover, rt_bus_cover_mask, "$user$bus_engine_cover_mask") \
	X(CoverIds, rt_bus_cover_object_id, "$user$bus_engine_cover_object_id") X(CoverLayer, rt_bus_cover_layer, "$user$bus_engine_cover_layer") \
	X(HiddenDepth, rt_bus_hidden_depth, "$user$bus_hidden_depth")

enum class XrRsMaskTarget : u32
{
#define X(name, member, picture) name,
	XR_RS_MASK_TARGETS(X)
#undef X
};
enum class XrRsMaskPaint : u32 { Seen, Particle, ParticleAdd, ParticleAlphaAdd, Mesh, Cutout, Blend, Depth };
enum class XrRsMaskDepth : u32 { Scene, None, Hidden };
struct XrRsMaskFacts
{
	enum { Particle = 1, InHands = 2, Additive = 4, Depth = 8, Blended = 16, AddOne = 32, AddAlpha = 64, Picture = 128, Holes = 256, Moved = 512, Strict = 1024 };
	u32 is, id; // of these, and the number of the object + 1 or 0
};
struct XrRsItem // a thing in a list
{
	float key, size; // what the list is sorted by, and how large it looks
	IRenderable* object;
	dxRender_Visual* visual;
	const Fmatrix* place;
	ShaderElement* element;
	float fov; // its own, or 0
	u32 tag;
};

enum class XrRsSceneView : u32 { Scene, Hands, Camera };
enum class XrRsSceneShader : u32 { LensMask, LensEdge, WaterMirrors, Water, Ice, Icon };
enum class XrRsSceneNumbers : u32 { None, LensMask, LensEdge, Mirrors, Wind, Still };
enum class XrRsSceneAct : u32 { KeepScene, ScopeTarget, ScopeTargetEnd, MaskBegin, MaskEnd, EmptyDepth, OwnPicture };
enum XrRsSceneHas : u32 { XrRsHasWater = 1, XrRsHasBent = 2, XrRsHasLenses = 4, XrRsHasAfterUpscaling = 8, XrRsHasSolid = 16, XrRsHasSeenThrough = 32 };

struct XrRsSceneDrawer // what is done here while it is drawn
{
	void (*states)(ID3DState* state);
	void (*constants)(R_constant_table* table);
	void (*textures)(STextureList* list);
	void (*element)(ShaderElement* element);
	void (*shader)(XrRsSceneShader which, dxRender_Visual* visual);
	void (*place)(const Fmatrix* place); // null: the world itself
	void (*object)(IRenderable* object);
	void (*thing)(const XrRsItem& item); // both
	void (*numbers)(XrRsSceneNumbers which, dxRender_Visual* visual);
	void (*render)(dxRender_Visual* visual, float LOD); // a model of another kind than those in drawing.rs
	void (*fov_begin)(float fov, bool near_too);
	void (*fov_end)();
	void (*view)(XrRsSceneView which);
	void (*near_)(bool on);
	void (*act)(XrRsSceneAct what);
	void (*screen)(IRenderable* object);
	// Pictures of distant trees
	u32 (*tree_room)(dxRender_Visual* first); // how many fit into the buffer at once
	void* (*tree_lock)(dxRender_Visual* first, u32 trees, u32& offset); // four vertices of 76 bytes for each
	void (*tree_unlock)(dxRender_Visual* first, u32 trees);
	void (*tree_draw)(dxRender_Visual* first, dxRender_Visual* visual, u32 pass, u32 offset, u32 trees);
	// Masks of mods
	u32 (*mask_targets)(); // bits of XrRsMaskTarget: those that there are
	void (*target)(int target); // -1: nothing but depth
	void (*depth)(XrRsMaskDepth which);
	void (*look)(const XrRsItem& item, XrRsMaskFacts& facts);
	void (*paint)(XrRsMaskPaint how, u32 value, ShaderElement* element);
	u32 (*object_id)(IRenderable* object); // + 1, or 0
	void (*scene_depth)(const FVF::TL* corners, u32 rectangles);
};
static_assert(sizeof(FVF::TL) == 28 && sizeof(XrRsSceneDrawer) == 216 && sizeof(XrRsItem) == 48 && offsetof(XrRsItem, fov) == 40, "xr_rs: layout differs from drawing.rs");

extern "C"
{
	u32 xr_rs_bus_mask_targets(const XrRsMaskWants& wants); // bits of XrRsMaskTarget
	void xr_rs_scene_begin(CDSGraphManager* scene, const u32 (&tags)[4], bool second); // a picture. ShaderBus::mask_live_bits: live, layer, hidden, not solid
	void xr_rs_scene_look(CDSGraphManager* scene, u32 sector, const XrRsHom* hom, const XrRsRooms* rooms, const CFrustum& view, const Fvector& eye, const Fmatrix& xform);
	void xr_rs_scene_clear_level(CDSGraphManager* scene);
	void xr_rs_scene_clear_things(CDSGraphManager* scene);
	void xr_rs_scene_find_level(CDSGraphManager* scene); // another thread can do this while this one finds the things
	void xr_rs_scene_find_things(CDSGraphManager* scene, CObject* ignore);
	void xr_rs_scene_find_beside(CDSGraphManager* scene, u32 sector, const XrRsHom* hom, const XrRsRooms* rooms, const CFrustum& view, const Fvector& eye, const Fmatrix& xform); // look and find_level, on another thread
	void xr_rs_scene_draw(CDSGraphManager* scene, const XrRsDrawing& drawing, XrRsSceneStep step, bool mask); // mask: the hands also into that of mods
	void xr_rs_scene_draw_level(CDSGraphManager* scene, const XrRsDrawing& drawing, bool second, bool keep);
	void xr_rs_scene_draw_things(CDSGraphManager* scene, const XrRsDrawing& drawing, bool second);
	u32 xr_rs_scene_has(CDSGraphManager* scene); // of XrRsSceneHas
	u32 xr_rs_scene_fade_corners(CDSGraphManager* scene); // of dark portals; the next one writes them and forgets the portals
	void xr_rs_scene_fade(CDSGraphManager* scene, u32 ambient, FVF::L* to);
}

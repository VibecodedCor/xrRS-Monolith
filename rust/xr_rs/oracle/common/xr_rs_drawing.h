#pragma once
// Draws the lists of a frame that are sorted by what the graphics card has to change, and the models of the level, in Rust:
// buildings and terrain, those with levels of detail, and trees. Used by xr_rs_scene.h and in ModelDraw.cpp.
// Keep in step with rust/xr_rs/src/graphics/drawing.rs.
//
// There is no other way to draw them, so no option.
#include "../../xrEngine/Fmesh.h"
struct XrRsConstants;

struct XrRsDrawFields // where things are, in bytes
{
	u32 geometry, layouts; // SGeometry::dcl, SDeclaration::layouts
	u32 vertex_shader, signature, signature_code; // SVS::vs, SVS::signature, SInputSignature::signature

	static const XrRsDrawFields& get();
};
struct XrRsDrawing
{
	XrRsCard card;
	XrRsBinding* binding;
	const XrRsConstants* constants;
	R_constant* const* detail;
	const R_tree* tree;
	const Fmatrix* view;
	u32* counts; // CBackend::stat: polys, verts, calls, vs, ps
	R_statistics_element *level_sum, *tree_sum;
	const Fvector *camera, *shared_camera;
	const XrRsDrawFields* fields;
	void (*share)(); // tells the shaders what all trees share
	u32 frame, shadows, can_tessellate;
	float tree_light;
};

static_assert(sizeof(XrRsDrawFields) == 20 && sizeof(XrRsDrawing) == 168, "xr_rs: layout differs from drawing.rs");
static_assert(offsetof(SGeometry, vb) == offsetof(SGeometry, dcl) + 8 && offsetof(SGeometry, ib) == offsetof(SGeometry, dcl) + 16 && offsetof(SGeometry, vb_stride) == offsetof(SGeometry, dcl) + 24,
              "xr_rs: layout of a geometry differs from drawing.rs");
static_assert(sizeof(R_tree) == 72 && offsetof(R_tree, c_m_xform) == 8 && offsetof(R_tree, c_c_scale) == 40 && offsetof(R_tree, c_c_bias) == 48 && offsetof(R_tree, c_c_sun) == 56 &&
              offsetof(R_tree, shared_frame) == 64 && sizeof(R_statistics_element) == 8 && offsetof(R_statistics_element, dips) == 4, "xr_rs: layout of the numbers for trees differs from drawing.rs");
static_assert(offsetof(CBackend::_stats, polys) == 0 && offsetof(CBackend::_stats, verts) == 4 && offsetof(CBackend::_stats, calls) == 8 && offsetof(CBackend::_stats, vs) == 12 &&
              offsetof(CBackend::_stats, ps) == 16, "xr_rs: layout of the statistics differs from drawing.rs");
static_assert(MT_NORMAL == 0 && MT_PROGRESSIVE == 2 && MT_TREE_ST == 7 && MT_TREE_PM == 11 && MT_HIERRARHY == 1 && MT_SKELETON_ANIM == 3 && MT_SKELETON_GEOMDEF_PM == 4 && MT_SKELETON_GEOMDEF_ST == 5 && MT_LOD == 6 && MT_PARTICLE_EFFECT == 8 &&
              MT_PARTICLE_GROUP == 9 && MT_SKELETON_RIGID == 10 && D3DPT_TRIANGLELIST == 4 && RC_1x1 == 0 && RC_1x4 == 1 && RC_1x3 == 2 && RC_1x2 == 3,
              "xr_rs: numbers differ from drawing.rs or model/mod.rs");

extern "C"
{
	void xr_rs_drawing_model(const XrRsDrawing* drawing, const IRenderVisual* visual, float LOD); // LOD below 0: as last time
}

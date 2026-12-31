#pragma once
// Draws a part of a model with bones, in Rust: tells the shaders where the bones are and were in the picture before, or moves the
// vertices on the processor. Used in ModelDraw.cpp. Keep in step with rust/xr_rs/src/graphics/skin_draw.rs.
//
// There is no other way to draw them, so no option. Include after FBasicVisual.h, xr_rs_buffers.h and xr_rs_drawing.h.

struct XrRsSkinDrawing // what is the same for many of them
{
	R_xforms* transforms;
	XrRsStream* stream; // RCache.Vertex
	R_statistics_element* sums; // s_dynamic to s_dynamic_4B
	const R_constant *full_before, *bones, *bones_before; // of the shaders in use, or null. The last only for the picture itself
	u32 motion; // the shaders want to know what moved
};
static_assert(sizeof(XrRsSkinDrawing) == 56 && sizeof(CBoneInstance) == 360 &&
              offsetof(CBoneInstance, mRenderTransform) == 128 && offsetof(CBoneInstance, mRenderTransform_prev) == 192 && offsetof(CBoneInstance, mRenderTransform_temp) == 256,
              "xr_rs: layout differs from skin_draw.rs");
static_assert(offsetof(R_statistics, s_dynamic_sw) == offsetof(R_statistics, s_dynamic) + 8 && offsetof(R_statistics, s_dynamic_4B) == offsetof(R_statistics, s_dynamic) + 48,
              "xr_rs: layout of the statistics differs from skin_draw.rs");

extern "C"
{
	// A part of a model with bones. LOD below 0: as last time
	void xr_rs_skin_draw(const XrRsDrawing* drawing, const XrRsSkinDrawing* with, const IRenderVisual* part, float LOD);
}

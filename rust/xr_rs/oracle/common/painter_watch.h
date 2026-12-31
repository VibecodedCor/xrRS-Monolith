// The painter of Rust (rust/xr_rs/src/graphics/painter.rs) as a table that a rig fills in, to note what is drawn instead of
// drawing it. What a rig does not fill in must not be called. Fvector4, Fmatrix and Shader come from the rig.
#pragma once
class CTexture;
struct PainterWatch
{
	void* (*vertices)(u32 stream, u32 count, u32* first);
	void (*vertices_done)(u32 stream, u32 count);
	u16* (*indices)(u32 count, u32* first);
	void (*indices_done)(u32 count);
	void (*draw)(u32 stream, u32 shape, u32 first, u32 vertices, u32 first_index, u32 shapes);
	void (*shader)(Shader* shader, u32 element);
	void (*pictures)(const void* list, u32 count);
	void (*transform)(u32 which, const Fmatrix* m);
	void (*state)(u32 what, u32 to);
	void (*number)(const char* name, const float* v);
	void (*range)(u32 range);
	CTexture* (*picture_now)();
	Shader* (*make_shader)(const char* name, const char* texture);
	Shader* (*make_effect)(u32 effect, const char* name);
	void (*hold_shader)(Shader*);
	void (*drop_shader)(Shader*);
	bool (*can_wait)(Shader*);
	CTexture* (*make_texture)(const char* name, bool stays);
	void (*hold_texture)(CTexture*);
	void (*drop_texture)(CTexture*);
	void (*share)(CTexture* to, CTexture* from);
	void* random;
};
static_assert(sizeof(PainterWatch) == 176, "differs from Painter in painter.rs");
extern "C" void xr_rs_painter_watched(const PainterWatch*);

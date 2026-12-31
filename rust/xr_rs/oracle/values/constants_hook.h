// The buffers as Rust has them now, `Constants` in graphics/constants.rs: only where the numbers of each are counts. For side.inc.
struct XrRsConstants { char* of[6][14]; };
static_assert(sizeof(R_constant) == 104 && offsetof(R_constant, destination) == 28 && offsetof(R_constant, ps) == 36, "a constant as in constant_table.rs");
static_assert(offsetof(dx10ConstantBuffer, m_uiBufferSize) == offsetof(dx10ConstantBuffer, m_pBuffer) + 8 && offsetof(dx10ConstantBuffer, m_pBufferData) == offsetof(dx10ConstantBuffer, m_pBuffer) + 16 &&
	offsetof(dx10ConstantBuffer, m_bChanged) == offsetof(dx10ConstantBuffer, m_pBuffer) + 24, "a buffer as in binding.rs");
extern "C" void xr_rs_constants_transform(R_xforms* x, u32 which, const Fmatrix* m, const XrRsConstants* to);
struct XrRsConstantsHook
{
	static const XrRsConstants& target()
	{
		static XrRsConstants t; // the world of values.inc keeps its address, and the buffers come later
		const ref_cbuffer* const all[] = {RCache.m_aPixelConstants, RCache.m_aVertexConstants, RCache.m_aGeometryConstants, RCache.m_aHullConstants, RCache.m_aDomainConstants, RCache.m_aComputeConstants};
		for (u32 k = 0; k < 6; ++k) for (u32 i = 0; i < 14; ++i) t.of[k][i] = all[k][i].p ? (char*)&all[k][i].p->m_pBuffer - 40 : nullptr;
		return t;
	}
};

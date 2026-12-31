// Direct3D 11 as Rust calls it: by the number of a function in the table of an object. For rigs in which a GpuThing is anything
// on the graphics card; it begins with THING_SLOTS. A rig overrides what it wants to see of CardSlots.
#pragma once
#define UNUSED_SLOT(n) virtual void unused_##n() { abort(); }
#define UNUSED_4_SLOTS(n) UNUSED_SLOT(n##0) UNUSED_SLOT(n##1) UNUSED_SLOT(n##2) UNUSED_SLOT(n##3)
#define UNUSED_10_SLOTS(n) UNUSED_4_SLOTS(n) UNUSED_SLOT(n##4) UNUSED_SLOT(n##5) UNUSED_SLOT(n##6) UNUSED_SLOT(n##7) UNUSED_SLOT(n##8) UNUSED_SLOT(n##9)
#define THING_SLOTS(release, resource) \
	UNUSED_SLOT(0) UNUSED_SLOT(1) virtual void Release() { release; } UNUSED_4_SLOTS(1_) virtual void GetResource(GpuThing** r) { resource; }

struct GpuThing;
struct D3D_VIEWPORT { float TopLeftX, TopLeftY, Width, Height, MinDepth, MaxDepth; };
struct CardSlots
{
	UNUSED_10_SLOTS(0_) UNUSED_10_SLOTS(1_) UNUSED_4_SLOTS(20_) UNUSED_SLOT(24) UNUSED_SLOT(25) UNUSED_SLOT(26)
	virtual void Begin(GpuThing* question) { abort(); } // 27
	virtual void End(GpuThing* question) { abort(); } // 28
	virtual int GetData(GpuThing* question, void* to, u32 size, u32 flags) { abort(); } // 29
	UNUSED_SLOT(30) UNUSED_SLOT(31) UNUSED_SLOT(32)
	virtual void OMSetRenderTargets(u32 count, GpuThing* const* t, GpuThing* depth) {} // 33
	UNUSED_10_SLOTS(34_)
	virtual void RSSetViewports(u32 count, const D3D_VIEWPORT* v) {} // 44
	UNUSED_SLOT(45) UNUSED_SLOT(46)
	virtual void CopyResource(GpuThing* to, GpuThing* from) {} // 47
	UNUSED_SLOT(48) UNUSED_SLOT(49)
	virtual void ClearRenderTargetView(GpuThing* t, const float* color) {} // 50
	UNUSED_SLOT(51) UNUSED_SLOT(52)
	virtual void ClearDepthStencilView(GpuThing* t, u32 what, float depth, u8 stencil) {} // 53
	virtual void GenerateMips(GpuThing* t) {} // 54
	UNUSED_SLOT(55) UNUSED_SLOT(56)
	virtual void ResolveSubresource(GpuThing* to, u32, GpuThing* from, u32, u32 format) {} // 57
	UNUSED_SLOT(58) UNUSED_SLOT(59) UNUSED_4_SLOTS(60_) UNUSED_SLOT(64) UNUSED_SLOT(65) UNUSED_SLOT(66)
	virtual void CSSetShaderResources(u32 at, u32 count, GpuThing* const* t) {} // 67
	virtual void CSSetUnorderedAccessViews(u32 at, u32 count, GpuThing* const* t, const u32* counts) {} // 68
	UNUSED_10_SLOTS(69_) UNUSED_10_SLOTS(79_)
	virtual void OMGetRenderTargets(u32 count, GpuThing** t, GpuThing** depth) {} // 89
};
struct DeviceSlots
{
	UNUSED_10_SLOTS(0_) UNUSED_10_SLOTS(1_) UNUSED_4_SLOTS(20_)
	virtual int CreateQuery(const void* what, GpuThing** to) { abort(); } // 24
};

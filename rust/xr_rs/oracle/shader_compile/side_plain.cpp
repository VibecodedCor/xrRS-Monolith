// The C++, without Rust.
#include "scene.h"
#undef XR_USE_RUST
#define Msg(...) disk->log.push_back(make_text(__VA_ARGS__))
namespace plain
{
#include "gen/cpp/plain/side.inc"
#define Render plain::Render
#include "gen/cpp/plain/shader.inc"
#undef Render
}
HRESULT plain_compile(const Job& job)
{
	void* result = nullptr;
	plain::RImplementation.m_ShaderOptions = job.options;
	return plain::RImplementation.shader_compile(job.name, (const u32*)job.text, job.size, job.entry, job.target, 8, result); // 8: rows first, as all callers said
}

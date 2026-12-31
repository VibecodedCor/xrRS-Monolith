// As it was: a class for each value.
#include "scene.h"
namespace plain
{
// A few values had Rust next to the C++. Here the C++ is what counts.
struct ShaderJitterInput { const Fvector2* halton; u32 larger, real[2], drawn[2], smooth; float strength; u32 frame; };
struct ShaderJitter { Fvector2 now, before; };
namespace xr_rs_shader_make { template <class T, class Cpp, class Rust> void value(T& out, Cpp cpp, Rust) { cpp(out); } }
#define SHADER_RUST(...)
#include "gen/cpp/plain/side.inc"
void bus_alias(LPSTR out, u32 size, LPCSTR id, bool buffer, bool uint_rows) { ::bus_alias(out, size, id, buffer, uint_rows); }
}
Side* new_side_plain() { return new plain::TheSide(); }

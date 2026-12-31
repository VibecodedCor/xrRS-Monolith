// The original.
#include "scene.h"
namespace plain
{
#include "gen/cpp/plain/side_plain.inc"
}
Side* new_side_plain() { return new plain::TheSide(); }

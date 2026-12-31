// The original. In a namespace, so that it can live next to side_engine.cpp.
#include "side_common.h"
namespace plain
{
#include "gen/cpp/plain/side.inc"
}
Side* new_side_plain(const LevelData& level) { return new plain::TheSide(level); }

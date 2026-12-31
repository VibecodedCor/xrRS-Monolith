// The original. In a namespace, so that it can live next to side_engine.cpp.
#include "side_common.h"
#include "gen/cpp/plain/collector.inc"
namespace plain
{
#include "gen/cpp/plain/side.inc"
}
Side* new_side_plain() { return new plain::TheSide; }

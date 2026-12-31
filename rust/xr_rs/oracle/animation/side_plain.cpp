// The original. In a namespace, so that it can live next to side_engine.cpp.
#include "model.h"
namespace plain
{
#include "plain/Animation.h"
#include "plain/AnimationKeyCalculate.h"
#include "plain/side.inc"
}
Side* new_side_plain(const ModelData& data) { return new plain::TheSide(data); }

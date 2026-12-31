// The original. In a namespace, so that it can live next to side_engine.cpp.
#include "side.h"
#define private public
namespace plain
{
#include "gen/cpp/plain/side.inc"
}
const Side plain_side = {plain::load};

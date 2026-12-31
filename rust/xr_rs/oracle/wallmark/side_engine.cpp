// As the game has it.
#define XR_USE_RUST
#include "side_common.h"
#include "gen/cpp/engine/side.inc"
Side* new_side_engine(const LevelData& level) { return new TheSide(level); }

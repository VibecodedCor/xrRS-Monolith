# Leaves out what stands between #ifdef XR_USE_RUST and its #else or #endif: engine code without its Rust hooks.
/^[ \t]*#[ \t]*if/ { ++depth }
/^[ \t]*#[ \t]*ifdef XR_USE_RUST/ && !at { at = depth; off = 1; next }
at && depth == at && /^[ \t]*#[ \t]*else/ { off = !off; next }
/^[ \t]*#[ \t]*endif/ { if (at && depth-- == at) { at = off = 0; next } else if (!at) --depth }
!off

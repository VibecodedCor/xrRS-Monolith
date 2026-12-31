# What the renderer decides when it starts

Runs the part of `CRender::create` that fills `CRender::o` as it is, with `graphics/options.rs`, and as it was, on made-up
settings, graphics cards and sets of installed shaders, and compares every option, the log and the places within a pixel.

    ./run.sh [starts] [first seed]
    ./mistakes.sh [numbers]

`-r4xx` is left out: it asked for shadow maps that the renderer has not had since DX10, so the game did not run with it.

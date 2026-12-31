# Films (Theora)

Compares `rust/xr_rs/src/films` with what the engine had before: `xrTheora_Stream.cpp` and `xrTheora_Surface.cpp` of
commit a80a0f32b^, with libogg and libtheora of the sdk. The encoder of libtheora makes films of moving noise in every
size, format and quality. Some are damaged, some lose pages, and some have headers and pictures of nonsense that no
encoder would write. Both sides are played, stopped and looped at the same moments, with and without a second film for
the alpha, and every texture has to be the same.

    ./run.sh [films] [first seed]
    ./mistakes.sh [text]
    ./rig speed 1280 720

Rust differs on purpose: damaged headers are an error and not the end of the game, a film that ends too early does not
hang, a film with only one key picture is no division by zero, a tree of codes may have more nodes, and nothing is written behind the picture.

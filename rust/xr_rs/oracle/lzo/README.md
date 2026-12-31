# Packing and unpacking LZO1X

Compares `src/lzo1x.rs`, behind `rtc_decompress` (files in the game's archives, saved games), with the C++ of 8b49064a.
Texts of many kinds are packed by both packers of the engine (`lzo1x_1` and `lzo1x_999`), some with bytes behind the end marker,
and unpacked by both sides. Then the packed data is damaged, cut off, or given too little room:

- Whole data: the same bytes as the unpacker that the game used, which had no checks.
- Damaged data: that unpacker could write past its memory, so the comparison is with LZO's own one with checks. Both must agree on
  which data is damaged and on the bytes that both have made. The rest is zeroes in Rust, and nothing is written behind the end.

`./run.sh [texts] [first seed]` compares and measures, `./mistakes.sh` proves that mistakes are noticed.

What `src/lzo1x_pack.rs` packs, both unpackers of the old C++ must read: texts of 0 bytes to 20 MB, and with a dictionary as for
messages of the network. It must fit into the room that callers give (`rtc_csize`). `./lzo_rig files <files>` does that with real
files, whole and in blocks, and says how large they get and how long it takes, for the old packer and the new one.

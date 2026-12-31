#!/usr/bin/env python3
"""Puts lines into a copy of an engine file that the engine itself has not any more, since only Rust asks for them now,
so that a rig can go on asking both sides.

    ./put_back.py file 'part of a line' 'what comes after it' ['part of a line' 'what comes after it']..."""
import sys

# Entries of rust/xr_rs/src/npc_memory that only rigs call now
NPC_MEMORY = """\
	int xr_rs_npc_notices(const xr_rs_npc_mind* mind, const CObject* object, float time_delta, const xr_rs_npc_host* host);
	void xr_rs_npc_see(const xr_rs_npc_mind* mind, const CObject* object, float time_delta, const xr_rs_npc_host* host);
	void xr_rs_npc_expect(const xr_rs_npc_mind* mind, const CObject* object, const xr_rs_npc_host* host);
	float xr_rs_npc_rate_enemy(const xr_rs_npc_mind* mind, const CObject* enemy, const xr_rs_npc_host* host);
	float xr_rs_npc_rate_danger(const xr_rs_npc_mind* mind, const CDangerObject* danger, const xr_rs_npc_host* host);
	int xr_rs_npc_is_useful_danger(const xr_rs_npc_mind* mind, const CDangerObject* danger);
	void xr_rs_npc_ignore_danger(const xr_rs_npc_mind* mind, const CObject* object);
	void xr_rs_npc_forget_dangers(const xr_rs_npc_mind* mind);
	void xr_rs_npc_set_sound_factor(xr_rs_npc_hearing* hearing, u32 sound_type, float factor);
	int xr_rs_npc_in_view(const Fvector* from, const Fvector* to, float yaw, float field_of_view);
"""


def put_back(text, *pairs):
	for at, lines in zip(pairs[::2], pairs[1::2]):
		i = text.find(at)
		if i < 0:
			sys.exit(f"put_back.py: no line with: {at}")
		end = text.index("\n", i) + 1
		text = text[:end] + lines + "\n" + text[end:]
	return text


if __name__ == "__main__":
	name = sys.argv[1]
	text = put_back(open(name, encoding="latin-1", newline="").read(), *sys.argv[2:])
	open(name, "w", encoding="latin-1", newline="").write(text)

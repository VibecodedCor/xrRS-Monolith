#pragma once
// Instead of src/xrGame/xr_rs_config.h: Rust reads the config of the rig, which is no Rust. What the rig throws waits until Rust has
// returned.
#include "ai/monsters/mutant_guard.h"

struct SRustConfig
{
	void* ctx;
	// The text of a line, null if it is not there. If it is needed, the game stops then. 1 as an address: the game threw.
	LPCSTR (*line)(void* ctx, LPCSTR section, LPCSTR key, int needed);
};

class CRustConfig
{
	const CInifile& m_ini;
	CMutantGuard m_guard;
	const SRustConfig m_config = {this, line};

	static LPCSTR line(void* ctx, LPCSTR section, LPCSTR key, int needed)
	{
		CRustConfig& self = *static_cast<CRustConfig*>(ctx);
		LPCSTR text = LPCSTR(1);
		self.m_guard([&]
		{
			if (!needed && !self.m_ini.line_exist(section, key))
			{
				text = nullptr;
				return;
			}
			const LPCSTR found = self.m_ini.r_string(section, key);
			text = found ? found : "";
		});
		return text;
	}

public:
	explicit CRustConfig(const CInifile& ini) : m_ini(ini) {}
	~CRustConfig() noexcept(false) { m_guard.finish(); }
	operator const SRustConfig*() const { return &m_config; }
};

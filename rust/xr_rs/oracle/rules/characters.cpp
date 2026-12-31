// Reads files with characters and profiles, and gives them to people: `rig <seed> <steps>`. What is in them, what scripts are given,
// who the people become and what A-Life hears goes to stdout, to be compared between modes.
#include "game.h"
#include "main.h"
#include "character_info.h"
#ifdef XR_USE_RUST
#include "_cast.h"
#endif

RigDebug Debug;
static RigAI the_ai;
RigAI& ai() { return the_ai; }
static CALifeSimulator simulator;
RigLevelObject* g_pGameLevel = nullptr;
LPCSTR const CHARACTER_COMMUNITY::names[4] = {"stalker", "bandit", "army", "monolith"};
#ifdef XR_USE_RUST
// The settings as Rust has them in the game
extern "C" struct XrRsStrings* xr_rs_strings_new(u32 node_size, void (*make)(void* node, char* text, u64 hash, u32 len));
extern "C" XrRsConfig* xr_rs_config_new(const XrRsStrings*, const void* container);
extern "C" LPCSTR xr_rs_config_load(XrRsConfig*, const u8* data, u32 size, LPCSTR path);
static const XrRsConfig* rust_config(const std::string& text)
{
	static XrRsStrings* const strings = xr_rs_strings_new(sizeof(str_value), [](void* to, char* text, u64 hash, u32 len) { *(str_value*)to = {0, text, hash, len}; });
	XrRsConfig* const made = xr_rs_config_new(strings, strings);
	if (const LPCSTR why = xr_rs_config_load(made, (const u8*)text.data(), u32(text.size()), nullptr)) printf("settings: %s\n", why), exit(4);
	return made;
}
struct SRustConfig { void* ctx; LPCSTR (*line)(void*, LPCSTR, LPCSTR, int); };
extern "C" xr_rs_people* xr_rs_people_new(const SRustConfig*);
static LPCSTR people_line(void*, LPCSTR section, LPCSTR key, int)
{
	if (!strcmp(section, "communities_sympathy"))
		for (int i = 0; i < 4; ++i)
			if (!strcmp(key, CHARACTER_COMMUNITY::names[i])) { static LPCSTR const all[] = {"0", "0.25", "0.5", "0.75"}; return all[i]; }
	return strcmp(key, "communities") ? "0,0" : "stalker,5,bandit,6,army,7,monolith,8";
}
static const SRustConfig people_config = {nullptr, people_line};
xr_rs_people* g_people = xr_rs_people_new(&people_config);
#else
void _destroy_item_data_vector_cont(T_VECTOR* all)
{
	xr_vector<CUIXml*> files;
	for (const ITEM_DATA& item : *all)
		if (std::find(files.begin(), files.end(), item._xml) == files.end())
			files.push_back(item._xml);
	delete_data(files);
}
#endif

// For copies of the crate that have only a part of it
#undef atoi
#undef atof
extern "C"
{
	__attribute__((weak)) int xr_rs_atoi(LPCSTR s) { return int(std::min(std::max(strtoll(s, nullptr, 10), -2147483648ll), 2147483647ll)); }
	__attribute__((weak)) double xr_rs_atof(LPCSTR s) { return strtod(s, nullptr); }
}
#define atoi xr_rs_atoi
#define atof xr_rs_atof

// ---- files ----

static std::map<std::string, std::string> files;
void CXml::Load(LPCSTR, LPCSTR, LPCSTR name)
{
	strcpy(m_xml_file_name, name);
	parse(files.at(name).c_str());
}

static std::string number(int from, int to) { return std::to_string(from + int(pick(u32(to - from + 1)))); }
template <int N> static LPCSTR one_of(LPCSTR const (&all)[N]) { return all[pick(N)]; }

static std::string some_number()
{
	static LPCSTR const odd[] = {"", " 12", "0x10", "-", "7abc", "99999999999", "-99999999999", "-2147483647", "2147483647", "+3", "1.9", " ", "abc", "-0"};
	return chance(8) ? one_of(odd) : number(-30, 30);
}
static std::string some_text(LPCSTR name)
{
	static LPCSTR const odd[] = {"", " ", "\\n", " a  b ", "&lt;x&gt;", "&amp;", "<b>x</b>", "<!-- c -->t", "<![CDATA[ c\\n]]>", "\xcf\xf0\xe8", "A&b", "<b/>t"};
	return chance(12) ? one_of(odd) : std::string(name) + "_" + number(0, 9);
}
// Of a name that is made from parts, and of terrain. Without a section for it the game would end.
static std::string some_name(LPCSTR field)
{
	if (!strcmp(field, "name") && chance(50))
		return chance(10) ? "A GENERATE_NAME_x" : std::string("GENERATE_NAME_") + (chance(50) ? "stalker" : chance(80) ? "Bandit" : "nobody");
	return some_text(field);
}
static std::string tag(const std::string& name, const std::string& text, const std::string& attributes = "")
{
	const std::string head = "<" + name + attributes;
	if (text.empty() && chance(50))
		return head + "/>\n";
	return head + ">" + text + "</" + name + ">" + (chance(80) ? "\n" : "");
}
static std::string level(LPCSTR name)
{
	std::string a;
	if (chance(60)) a += " min=\"" + some_number() + "\"";
	if (chance(70)) a += " max=\"" + some_number() + "\"";
	return chance(3) ? "" : tag(name, chance(a.empty() ? 95 : 50) ? some_number() : "", a);
}

static LPCSTR const classes[] = {"stalker_1", "Stalker_2", "TRADER", "guard", "\xc0\xc1Z"};

static std::string write_character(const std::string& id)
{
	std::vector<std::string> parts;
	for (LPCSTR name : {"start_dialog", "icon", "name", "bio", "critical_wound_weights", "visual", "npc_config", "snd_config", "terrain_sect"})
		if (chance(75))
			parts.push_back(tag(name, some_name(name)));
	for (u32 i = pick(4); i; --i)
		parts.push_back(tag("actor_dialog", some_text("talk")));
	for (u32 i = pick(4); i; --i)
		parts.push_back(tag("class", chance(5) ? "" : one_of(classes)));
	for (LPCSTR name : {"panic_threshold", "hit_probability_factor", "crouch_type", "mechanic_mode"})
		if (chance(60))
			parts.push_back(tag(name, chance(50) ? number(0, 1) : chance(50) ? some_number() : "0." + number(0, 9999)));
	if (chance(80))
	{
		static LPCSTR const words[] = {"[spawn]", "\\n", "\\", "n", "\\n\\n", " wpn_pm = 1", "\n", "\\\\n"};
		std::string s;
		for (u32 i = pick(12); i; --i)
			s += one_of(words);
		parts.push_back(tag("supplies", s));
	}
	if (!chance(1))
	{
		std::string c = CHARACTER_COMMUNITY::names[pick(4)];
		if (chance(20)) c[0] = char(toupper(c[0]));
		if (chance(1)) c = "nobody";
		parts.push_back(tag("community", c));
	}
	parts.push_back(level("rank"));
	parts.push_back(level("reputation"));
	if (chance(70))
	{
		std::string a;
		for (LPCSTR name : {"min", "max", "infinitive"})
			if (chance(80))
				a += std::string(" ") + name + "=\"" + (chance(40) ? number(0, 900) : some_number()) + "\"";
		parts.push_back(tag("money", "", a));
	}
	if (chance(10))
		parts.push_back("<!--rank-->");
	if (chance(10))
		parts.push_back(tag("rank", "5")); // twice
	for (size_t i = parts.size(); i > 1; --i)
		std::swap(parts[i - 1], parts[pick(u32(i))]);
	std::string s;
	for (auto& part : parts)
		s += part;
	std::string a = " id=\"" + id + "\"";
	if (chance(15)) a += " no_random=\"" + number(0, 2) + "\"";
	if (chance(15)) a += " team_default=\"" + number(0, 2) + "\"";
	return "<specific_character" + a + ">" + s + "</specific_character>\n";
}

static std::string write_profile(const std::string& id)
{
	std::string s;
	if (chance(25)) s += tag("specific_character", some_text("person"));
	if (chance(70)) s += tag("class", one_of(classes));
	return "<character id=\"" + id + "\">" + s + level("rank") + level("reputation") + "</character>\n";
}

// Two lists of files. `ids` are those in them.
static std::vector<std::string> people, profiles;
static std::string file_names[2];
static std::string write_files(int which, LPCSTR name, std::vector<std::string>& ids, std::string (*one)(const std::string&))
{
	ids.clear();
	std::string names;
	for (u32 f = 0, count = 1 + pick(4); f < count; ++f)
	{
		std::string s = "<xml>\n";
		for (u32 i = pick(8); i; --i)
		{
			std::string id = name + std::to_string(ids.size());
			if (chance(1) && !ids.empty()) id = ids[pick(u32(ids.size()))];
			ids.push_back(id);
			s += one(id);
			if (chance(10)) s += "<!-- between --><other id=\"x\"/>";
			if (chance(1) && chance(20)) s += which ? "<character/>" : "<specific_character/>";
		}
		const std::string file = std::string(name) + "file_" + std::to_string(f);
		files[file + ".xml"] = s + "</xml>";
		names += (f ? "," : "") + file;
	}
	return file_names[which] = names;
}

// ---- scripts ----

static bool has_script[2];
bool RigScripts::functor(LPCSTR name, luabind::functor<luabind::object>& to)
{
	to.name = name;
	return has_script[!!strstr(name, "Init")];
}
static void show(const std::string& name, const luabind::object& o)
{
	if (o.type() == LUA_TSTRING) note("   %s '%s'", name.c_str(), o.v->text.c_str());
	else if (o.type() == LUA_TTABLE)
	{
		for (auto& i : o.v->list) show(name + "." + std::to_string(i.first), i.second);
		for (auto& i : o.v->named) show(name + "." + i.first, i.second);
	}
	else note("   %s %d %.17g", name.c_str(), o.type(), o.v->number);
}
template <> luabind::object luabind::functor<luabind::object>::operator()(LPCSTR who, const object& table) const
{
	note("  script %s for %s", name.c_str(), who);
	show("given", table);
	if (chance(20)) return object();
	if (chance(5)) return object(5);
	if (!strstr(name.c_str(), "Init"))
	{
		for (u32 i = pick(3); i; --i)
			table[int(pick(6))] = chance(80) ? object(some_text("said").c_str()) : object(7);
		return table;
	}
	for (auto& i : table.v->named)
	{
		if (!chance(30)) continue;
		if (i.first == "community") i.second = object(chance(1) ? "nobody" : CHARACTER_COMMUNITY::names[pick(4)]);
		else if (i.first == "supplies") i.second = object(chance(50) ? "a\\nb\\\\n\\n" : "");
		else if (i.second.type() == LUA_TSTRING) i.second = object(some_text("script").c_str());
		else if (i.second.type() == LUA_TBOOLEAN) i.second = object(chance(50));
		else if (i.second.type() == LUA_TNUMBER) i.second = object(int(pick(2001)) - 1000);
		else if (chance(50)) i.second = object("a_dialog"); // start_dialog
	}
	return table;
}

// ---- the game ----

#ifdef XR_USE_RUST
static const XmlItems& list(int which) { return xr_rs_cast::lists[which]; }
static bool begin(int which)
{
	try { xr_rs_cast::lists[which].read(config.r_string("", which ? "files" : "specific_characters_files"), which ? "character" : "specific_character"); }
#else
template <class T> static void again()
{
	T::DeleteSharedData();
	T::DeleteIdToIndexData();
}
struct TheItems
{
	int which;
	int count() const { return (which ? CCharacterInfo::GetMaxIndex() : CSpecificCharacter::GetMaxIndex()) + 1; }
	const ITEM_DATA* at(int i) const { return which ? CCharacterInfo::GetByIndex(i) : CSpecificCharacter::GetByIndex(i); }
};
static TheItems list(int which) { return {which}; }
static bool begin(int which)
{
	try { which ? CCharacterInfo::InitInternal() : CSpecificCharacter::InitInternal(); }
#endif
	catch (RigFailure) { note(" the engine gives up on the files"); return false; }
	note(" %d of them", list(which).count());
	for (int i = 0; i < list(which).count(); ++i)
		note("  %s", *list(which).at(i)->id);
	return true;
}
static std::string masks(u32 numbers)
{
	std::string s;
	for (; numbers; --numbers)
		s += (chance(80) ? number(0, 255) : chance(50) ? " 255 " : some_number()) + (numbers > 1 ? "," : "");
	return s;
}
static std::vector<std::string> sections;
static void new_settings()
{
	std::map<std::string, std::map<std::string, std::string>> all;
	for (LPCSTR name : {"stalker_names_stalker", "stalker_names_bandit", "stalker_names_nobody", "stalker_names_e_x"})
		all[name] = {{"name_cnt", ""}, {"last_name_cnt", ""}};
	config.lines["name_cnt"] = std::to_string(1 + pick(50));
	config.lines["last_name_cnt"] = std::to_string(1 + pick(50));
	sections.clear();
	for (int i = 0; i < 10; ++i)
	{
		auto& one = all["terrain_sect_" + std::to_string(i)];
		sections.push_back("terrain_sect_" + std::to_string(i));
		for (u32 n = pick(5); n; --n)
			one["" + (chance(80) ? number(0, 255) + "," + number(0, 255) + "," + number(200, 300) + ",255" : number(0, 9) + (chance(50) ? ",1,2" : ",1,2,3,4"))];
	}
	config.parts.clear();
	std::string text;
	for (auto& section : all)
	{
		text += "[" + section.first + "]\n";
		auto& data = config.parts[section.first].Data;
		for (auto& line : section.second)
		{
			data.push_back({line.first.c_str()});
			text += line.first + (line.second.empty() && config.lines.count(line.first) ? " = " + config.lines[line.first] : "") + "\n";
		}
	}
#ifdef XR_USE_RUST
	config.rust_side = rust_config(text);
#endif
}

#ifdef XR_USE_RUST
static void read_all() { xr_rs_cast_read_all(); }
#else
static void read_all() { CSpecificCharacter::PreloadAll(); }
#endif
static bool is_there[2];
static bool started;
static std::string profile_files, people_files;
static void new_files()
{
	files.clear();
	people_files = write_files(0, "person_", people, write_character);
	profile_files = write_files(1, "profile_", profiles, write_profile);
	config.lines["specific_characters_files"] = people_files;
	config.lines["files"] = profile_files;
	simulator.people.used.clear();
	new_settings();
#ifdef XR_USE_RUST
	if (started) xr_rs_cast_close();
#else
	if (started)
	{
		again<CSpecificCharacter>();
		again<CCharacterInfo>();
	}
	// They keep the names for good
	CXML_IdToIndex<CSpecificCharacter>::file_str = people_files.c_str();
	CXML_IdToIndex<CCharacterInfo>::file_str = profile_files.c_str();
#endif
	started = true;
	is_there[0] = begin(0);
	is_there[1] = begin(1);
}

// ---- people ----

struct Human : CSE_ALifeCreatureAbstract, CSE_ALifeMonsterAbstract, CSE_Visual, CSE_ALifeTraderAbstract { Human() { owner = (CSE_ALifeCreatureAbstract*)this; } };
struct Creature : CSE_ALifeCreatureAbstract, CSE_Visual, CSE_ALifeTraderAbstract { Creature() { owner = this; } };
struct Trader : virtual CSE_Abstract, CSE_Visual, CSE_ALifeTraderAbstract { Trader() { owner = this; } };

#ifdef XR_USE_RUST
static int places[xr_rs_entity::KindCount][xr_rs_entity::KindCount + 1];
template <class T> static void has_places(xr_rs_entity::Kind kind)
{
	using namespace xr_rs_entity;
	T one;
	const auto far = [&](void* part) { return int((char*)part - (char*)static_cast<AbstractFields*>(one.owner)); };
	places[kind][Visual] = far(static_cast<VisualFields*>(&one));
	places[kind][ALifeTraderAbstract] = far(static_cast<ALifeTraderAbstractFields*>(&one));
	if constexpr (std::is_base_of_v<CSE_ALifeCreatureAbstract, T>) places[kind][ALifeCreatureAbstract] = far(static_cast<ALifeCreatureAbstractFields*>(&one));
	if constexpr (std::is_base_of_v<CSE_ALifeMonsterAbstract, T>) places[kind][KindCount] = far(static_cast<MovementFields*>(&one));
}
template <class T> constexpr xr_rs_entity::Kind kind_of = std::is_same_v<T, Human> ? xr_rs_entity::ALifeHumanStalker : std::is_same_v<T, Creature> ? xr_rs_entity::ALifeCreatureActor : xr_rs_entity::ALifeTrader;
extern "C" void xr_rs_entity_start(const XrRsEntityGame*);
static void start_objects()
{
	has_places<Human>(kind_of<Human>);
	has_places<Creature>(kind_of<Creature>);
	has_places<Trader>(kind_of<Trader>);
	XrRsEntityGame game = {};
	game.places = places;
	game.text = [](shared_str* text, LPCSTR to) { *text = to; };
	game.resize = [](void* list, u32 what, u32 count)
	{
		if (what == 2) static_cast<xr_vector<shared_str>*>(list)->resize(count);
		else if (what == 8) static_cast<GameGraph::TERRAIN_VECTOR*>(list)->resize(count);
		else abort();
	};
	game.set_name = [](xr_rs_entity::ALifeTraderAbstractFields* of, LPCSTR to) { static_cast<CSE_ALifeTraderAbstract*>(of)->m_character_name_str = to; };
	game.set_visual = [](xr_rs_entity::VisualFields* of, LPCSTR to) { static_cast<CSE_Visual*>(of)->set_visual(to); };
	xr_rs_entity_start(&game);
	xr_rs_cast_start(&xr_rs_cast::game);
}
#endif

void set_up()
{
	rig_survives = true;
#ifdef XR_USE_RUST
	start_objects();
#endif
	new_files();
}

static void text(LPCSTR name, LPCSTR s) { note("   %s: %s", name, s ? s : "(none)"); }
static LPCSTR operator*(const xr_string& s) { return s.c_str(); } // the original has some of them
static void show(const CSpecificCharacter& c)
{
#ifdef XR_USE_RUST
	const CSpecificCharacter& d = c;
	const int limits[] = {d.rank_min, d.rank_max, d.reputation_min, d.reputation_max, int(d.min_money), int(d.max_money), d.inf_money};
#else
	const SSpecificCharacterData& d = *c.data();
	const int limits[] = {d.rank_def.min, d.rank_def.max, d.reputation_def.min, d.reputation_def.max, int(d.money_def.min_money), int(d.money_def.max_money), d.money_def.inf_money};
#endif
	text("name", *d.m_sGameName);
	text("bio", *d.m_sBioText);
	text("supplies", *d.m_sSupplySpawn);
	text("config", *d.m_sNpcConfigSect);
	text("voice", c.sound_voice_prefix());
	text("wounds", c.critical_wound_weights());
	text("terrain", *c.terrain_sect());
	text("visual", *d.m_sVisual);
	text("icon", *c.IconName());
	text("start", *d.m_StartDialog);
	for (auto& s : d.m_ActorDialogs) text("dialog", *s);
	for (auto& s : d.m_Classes) text("class", *s);
	note("   %.9g %.9g %d %d %d %d %d", c.panic_threshold(), c.hit_probability_factor(), c.crouch_type(), c.upgrade_mechanic(), d.m_Community.index(), d.m_bNoRandom, d.m_bDefaultForCommunity);
	for (int limit : limits) note("   %d", limit);
}
static void show(const GameGraph::TERRAIN_VECTOR& all)
{
	for (GameGraph::STerrainPlace one : all) note("   to %d %d %d %d", one.tMask[0], one.tMask[1], one.tMask[2], one.tMask[3]);
}
template <class T> static void show(const T& t)
{
	note("  %s: %s, looks like %s, %s %s, community %d, rank %d, reputation %d, money %u", t.m_SpecificCharacter.size() ? *t.m_SpecificCharacter : "nobody",
	     t.m_character_name.c_str(), t.visual.c_str(), t.m_character_name_str.c_str(), t.m_icon_name.size() ? *t.m_icon_name : "", t.m_community_index,
	     t.m_rank, t.m_reputation, t.m_dwMoney);
	if (auto* c = dynamic_cast<CSE_ALifeCreatureAbstract*>(t.owner)) note("  team %d", c->s_team);
	if (auto* m = dynamic_cast<CSE_ALifeMonsterAbstract*>(t.owner)) show(m->m_tpaTerrain);
}

static shared_str some_id(const std::vector<std::string>& ids) { return ids.empty() || chance(3) ? "nobody" : ids[pick(u32(ids.size()))].c_str(); }

template <class T> static void live()
{
	T t;
#ifdef XR_USE_RUST
	t.owner->m_kind = kind_of<T>;
#endif
	t.m_sCharacterProfile = some_id(profiles);
	t.m_rank = chance(70) ? NO_RANK : int(pick(9));
	t.m_reputation = chance(70) ? NO_REPUTATION : int(pick(9));
	t.m_community_index = chance(70) ? -1 : int(pick(4));
	t.m_dwMoney = pick(99);
	if (chance(10)) t.m_SpecificCharacter = some_id(people);
	if (chance(50))
	{
		t.specific_character();
		show(t);
		if (chance(30)) // as for a PDA
		{
			t.m_SpecificCharacter = shared_str();
			t.m_community_index = NO_COMMUNITY_INDEX;
			t.specific_character();
			show(t);
		}
	}
	if (chance(60)) return;
	CCharacterInfo c;
	if (chance(40)) c.m_StartDialog = chance(30) ? "" : "good day";
	for (u32 i = 1 + pick(2); i; --i)
	{
#ifdef XR_USE_RUST
		c.Init(t.base());
		const auto& p = *static_cast<xr_rs_entity::ProfileFields*>(xr_rs_cast::lists[1].find(t.m_sCharacterProfile)->_shared_data);
#else
		c.Init(&t);
		const SCharacterProfile& p = *c.data();
#endif
		note("   %s: %s, %s, %d %d", *c.Profile(), p.m_CharacterId.size() ? *p.m_CharacterId : "anybody", p.m_Class.size() ? *p.m_Class : "any class", p.m_Rank, p.m_Reputation);
		note("  met %s: rank %d, reputation %d, community %d %f, says %s", *c.GetSpecificCharacterId(), c.Rank().value(), c.Reputation().value(), c.Community().index(),
			c.Sympathy(), c.StartDialog().size() ? *c.StartDialog() : "nothing");
		text("bio", *c.Bio());
		text("icon", *c.IconName());
		for (auto& s : c.ActorDialogs()) text("dialog", *s);
		if (chance(30)) c.SetCommunity(int(pick(4)));
		note("  cares %f", c.Sympathy());
		show(t);
	}
}

static void terrain()
{
	GameGraph::TERRAIN_VECTOR to;
	for (u32 i = 1 + pick(3); i; --i)
	{
		const bool more = chance(40);
		const std::string from = !more && chance(50) ? sections[pick(u32(sections.size()))] : chance(20) ? some_number() : masks(pick(14));
#ifdef XR_USE_RUST
		if (more) xr_rs_terrain_add(&to, from.c_str());
		else xr_rs_terrain_read(&to, config.rust(), from.c_str());
#else
		if (more) setup_location_types_line(to, from.c_str());
		else setup_location_types(to, &config, from.c_str());
#endif
		note("  from %s", from.c_str());
		show(to);
	}
}

void step()
{
	if (chance(6))
		new_files();
	has_script[0] = chance(50);
	has_script[1] = chance(50);
	the_ai.sim = chance(80) ? &simulator : nullptr;
	try
	{
		const u32 what = pick(10);
		if (what == 0) terrain();
		else if (what == 1)
		{
			static LPCSTR const names[] = {"Joe", "name_a_1:lname_a_2", " x :lname_ y", "a:lname_b:c", ":lname_", "a:b", ":lname_a:", ""};
			note("  %s", TranslateName(one_of(names)).c_str());
		}
		else if (what == 2)
		{
			if (is_there[0] && chance(20)) read_all();
		}
		else if (what < 5)
		{
			if (!is_there[0]) return;
			const shared_str id = some_id(people);
			note("  person %s", *id);
#ifdef XR_USE_RUST
			show(CSpecificCharacter::get(id));
#else
			CSpecificCharacter c;
			c.Load(id);
			show(c);
#endif
		}
		else if (!is_there[0] || !is_there[1]) return;
		else if (what < 6) live<Trader>();
		else if (what < 7) live<Creature>();
		else live<Human>();
	}
	catch (RigFailure)
	{
		note(" the engine gives up");
	}
	note(" random %d", Random.randI());
}

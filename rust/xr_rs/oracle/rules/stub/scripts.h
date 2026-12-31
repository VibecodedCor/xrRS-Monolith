// Test-rig stand-in for what descriptions of smart covers are read from: tables of scripts that the rig makes up, and a
// graph that finds the first of several equal ways like the engine's.
#pragma once
#include <memory>

inline bool operator!=(const shared_str& a, LPCSTR b) { return strcmp(*a, b); }
namespace xray { class noncopyable {}; }
template <class T> void delete_data(T* p) { delete p; }
template <class T> void delete_data(xr_vector<T*>& list) { for (T* i : list) delete i; }
template <class K, class T, class P> void delete_data(associative_vector<K, T*, P>& list) { for (auto& i : list) delete i.second; }

// ---- who uses it ----
struct intrusive_base_deferred { u32 users = 0; u32 intrusive_ref_count() const { return users; } };
namespace RestrictionSpace
{
	struct CTimeIntrusiveBase : intrusive_base_deferred { u32 m_last_time_dec = 0; };
}
template <class T, class Base = void> struct intrusive_ptr
{
	T* p;
	intrusive_ptr(T* _p = nullptr) : p(_p) { if (p) ++p->users; }
	intrusive_ptr(const intrusive_ptr& o) : intrusive_ptr(o.p) {}
	~intrusive_ptr() { set(nullptr); }
	void operator=(const intrusive_ptr& o) { set(o.p); }
	void set(T* to)
	{
		if (to) ++to->users;
		if (p && !--p->users) p->m_last_time_dec = Device.dwTimeGlobal;
		p = to;
	}
	T* operator->() const { return p; }
};

// ---- ways ----
template <class Data, class Weight, class Id, class EdgeData>
struct CGraphAbstract
{
	struct CEdge { Id to; Weight w; EdgeData d; Weight weight() const { return w; } EdgeData& data() { return d; } const EdgeData& data() const { return d; } };
	typedef xr_vector<CEdge> EDGES;
	struct CVertex { xr_empty d; EDGES ways; xr_empty& data() { return d; } const EDGES& edges() const { return ways; } };
	typedef std::map<Id, CVertex*> VERTICES;
	VERTICES all;
	~CGraphAbstract() { for (auto& i : all) delete i.second; }
	VERTICES& vertices() { return all; }
	CVertex* vertex(const Id& i) const { auto f = all.find(i); return f == all.end() ? nullptr : f->second; }
	void add_vertex(const Data&, const Id& i) { all.insert({i, new CVertex}); }
	void add_edge(const Id& a, const Id& b, Weight w) { vertex(a)->ways.push_back({b, w}); }
	const CEdge* edge(const Id& a, const Id& b) const { return const_cast<CGraphAbstract*>(this)->edge(a, b); }
	CEdge* edge(const Id& a, const Id& b)
	{
		if (CVertex* v = vertex(a))
			for (CEdge& e : v->ways)
				if (e.to == b) return &e;
		return nullptr;
	}
};
// The cheapest way. Which one of several equal ones the engine takes is compared in ../navigation, so there are none here
template <class G>
bool rig_search(const G& graph, const shared_str& from, const shared_str& to, xr_vector<shared_str>* path, float& cost)
{
	std::map<shared_str, float> costs;
	std::map<shared_str, shared_str> before;
	std::set<shared_str> done;
	if (!graph.vertex(from) || !graph.vertex(to))
		return false;
	costs[from] = 0;
	while (true)
	{
		const shared_str* next = nullptr;
		for (auto& c : costs)
			if (!done.count(c.first) && (!next || c.second < costs[*next]))
				next = &c.first;
		if (!next)
			return false;
		const shared_str at = *next;
		if (at == to)
			break;
		done.insert(at);
		for (auto& e : graph.vertex(at)->edges())
			if (!costs.count(e.to) || costs[at] + e.w < costs[e.to])
				costs[e.to] = costs[at] + e.w, before[e.to] = at;
	}
	cost = costs[to];
	path->clear();
	for (shared_str at = to;; at = before[at])
	{
		path->insert(path->begin(), at);
		if (at == from)
			break;
	}
	return true;
}
inline void delete_data(xr_empty&) {}
template <class W, class I> void delete_data(CGraphAbstract<xr_empty, W, I, xr_vector<shared_str>>&) {} // has no pointers

// ---- scripts ----
#define LUA_TNIL 0
#define LUA_TBOOLEAN 1
#define LUA_TNUMBER 3
#define LUA_TSTRING 4
#define LUA_TTABLE 5
#define LUA_TUSERDATA 7
namespace luabind
{
	struct object
	{
		struct Value
		{
			int type = LUA_TNIL;
			double number = 0;
			std::string text;
			Fvector vector = {0, 0, 0};
			std::vector<std::pair<std::string, object>> lines;
		};
		std::shared_ptr<Value> value = std::make_shared<Value>();
		object() {}
		object(bool v) { value->type = LUA_TBOOLEAN; value->number = v; }
		object(double v) { value->type = LUA_TNUMBER; value->number = v; }
		object(const std::string& v) { value->type = LUA_TSTRING; value->text = v; }
		object(const Fvector& v) { value->type = LUA_TUSERDATA; value->vector = v; }
		static object table() { object o; o.value->type = LUA_TTABLE; return o; }
		int type() const { return value->type; }
		void add(const std::string& name, const object& v) { value->lines.push_back({name, v}); }
		object operator[](LPCSTR name) const { for (auto& l : value->lines) if (l.first == name) return l.second; return object(); }
		struct iterator
		{
			const Value* of;
			size_t at;
			object key() const { return of->lines[at].first; }
			object operator*() const { return of->lines[at].second; }
			void operator++() { ++at; }
			bool operator!=(const iterator& o) const { return at != o.at; }
		};
		iterator begin() const { return {value.get(), 0}; }
		iterator end() const { return {value.get(), value->lines.size()}; }
	};
	template <class T> T object_cast(const object& o)
	{
		if constexpr (std::is_same_v<T, Fvector>) return o.value->vector;
		else if constexpr (std::is_same_v<T, LPCSTR>) return *shared_str(o.value->text.c_str()); // scripts keep their texts
		else return T(o.value->number);
	}
	template <class T> struct functor { std::string name; T operator()(LPCSTR what) const; };
}

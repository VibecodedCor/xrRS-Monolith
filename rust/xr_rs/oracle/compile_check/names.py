#!/usr/bin/env python3
"""How Visual Studio and g++ write the names of what the engine's headers declare, for `for_cpp!` in Rust. See README.md.

	./names.py xrCore FS.h LocatorAPI.h        # what these headers of a project declare without a body

check.py --link asks for the names of HEADERS, so it knows what Rust has, and finds names that no header declares.
"""
import glob, os, re, subprocess, sys
from check import Project, Tree, NAMES, REPO, CACHE, HERE, plugin

# Where C++ declares what Rust has or needs by such a name: the headers of a project, and what only .cpp files declare. With a space behind
# the name: outside libraries of it, and where Rust expects parts of their structs
HEADERS = {
	"xrCore": ("""FS.h _math.h log.h xrDebug.h xrSyncronize.h FTimer.h xrMemory.h xrstring.h net_utils.h
		xr_ini.h LocatorAPI.h LocatorAPI_defs.h xrCore.h clsid.h _std_extensions.h 		_random.h _matrix.h xr_rs.h""".split(), """
		namespace crash_saving { extern void (*save_impl)(); }
		LPCSTR get_modded_exes_name();
		LPCSTR get_modded_exes_date();"""),
	"xrEngine": ("device.h x_ray.h Render.h ISpatial.h models.h IGame_Persistent.h".split(), """
		struct lua_State;
		int luaopen_lua_extensions(lua_State* L, bool IsDebug);
		bool init_reshade();
		void unregister_reshade();
		extern CInifile* pGameIni;
		extern BOOL g_appLoaded, g_bootComplete, g_bLoaded, bShowPauseString;
		extern bool use_reshade;
		void render_reshade_effects();
		extern float sens_multiple, czoom;
		int luaopen_lua_extensions(struct lua_State* L, bool IsDebug); // of the outside libraries
		BOOL DllMainXrGame(HANDLE hModule, u32 ul_reason_for_call, LPVOID lpReserved);"""),
	"xrGame": ([], "class CActor; extern CActor* g_actor; struct lua_State; void export_classes(lua_State* L);"),
	"xrEngine ": ("imgui.h imgui_internal.h implot.h implot_internal.h".split(), """
		template <> void ImPlot::PlotLine<double>(const char*, const double*, const double*, int, const ImPlotSpec&);
		template <> void ImPlot::PlotShaded<double>(const char*, const double*, const double*, int, double, const ImPlotSpec&);
		template <> void ImPlot::PlotShaded<double>(const char*, const double*, const double*, const double*, int, const ImPlotSpec&);
		template <> void ImPlot::PlotScatter<double>(const char*, const double*, const double*, int, const ImPlotSpec&);
		template <> void ImPlot::PlotBars<double>(const char*, const double*, const double*, int, double, const ImPlotSpec&);
		#define AT(type, name, at) static_assert(offsetof(type, name) == at, "dear_imgui.rs has it elsewhere");
		AT(ImGuiIO, ConfigFlags, 0) AT(ImGuiIO, BackendFlags, 4) AT(ImGuiIO, DisplaySize, 8) AT(ImGuiIO, DeltaTime, 16) AT(ImGuiIO, IniFilename, 24)
		AT(ImGuiIO, LogFilename, 32) AT(ImGuiIO, Fonts, 48) AT(ImGuiIO, MouseDrawCursor, 95) AT(ImGuiIO, BackendPlatformName, 144)
		AT(ImGuiIO, BackendRendererName, 152) AT(ImGuiIO, WantTextInput, 186) AT(ImGuiIO, WantSetMousePos, 187) AT(ImGuiIO, MousePos, 232)
		AT(ImGuiPlatformIO, Platform_OpenInShellFn, 24) AT(ImFontAtlas, TexID, 8) AT(ImGuiStyle, FramePadding, 60) AT(ImGuiStyle, ItemSpacing, 76)
		AT(ImGuiViewport, ID, 0) AT(ImGuiViewport, WorkPos, 24) AT(ImGuiViewport, WorkSize, 32) AT(ImGuiTableSortSpecs, SpecsCount, 8)
		AT(ImGuiTableColumnSortSpecs, SortDirection, 8) AT(ImFontConfig, FontDataOwnedByAtlas, 12) AT(ImFontConfig, MergeMode, 13)
		AT(ImFontConfig, PixelSnapH, 14) AT(ImFontConfig, OversampleH, 20) AT(ImFontConfig, SizePixels, 28) AT(ImFontConfig, GlyphExtraSpacing, 32)
		AT(ImFontConfig, GlyphRanges, 48) AT(ImFontConfig, GlyphMinAdvanceX, 56) AT(ImFontConfig, RasterizerMultiply, 68)
		AT(ImFontConfig, EllipsisChar, 76) AT(ImFontConfig, Name, 78)
		static_assert(sizeof(ImFontConfig) == 128 && sizeof(ImTextureID) == 8 && sizeof(ImWchar) == 2, "dear_imgui.rs has another size");
		// scripts/implot.rs
		AT(ImPlotPlot, Axes, 24) AT(ImPlotPlot, SetupLocked, 2550) AT(ImPlotAxis, Enabled, 364) AT(ImPlotSpec, Marker, 60) AT(ImPlotSpec, Flags, 140)
		static_assert(sizeof(ImPlotAxis) == 376 && sizeof(ImPlotSpec) == 144 && ImAxis_COUNT == 6 && ImPlotMarker_None == -2, "implot.rs has it elsewhere");
		// graphics/editor_windows.rs
		AT(ImDrawData, CmdLists, 16) AT(ImDrawData, DisplayPos, 32) AT(ImDrawCmd, TextureId, 16) AT(ImDrawCmd, VtxOffset, 24)
		AT(ImDrawCmd, UserCallback, 40) AT(ImDrawVert, col, 16) AT(ImDrawList, CmdBuffer, 0) AT(ImDrawList, IdxBuffer, 16) AT(ImDrawList, VtxBuffer, 32)
		static_assert(sizeof(ImDrawData) == 64 && sizeof(ImDrawCmd) == 64 && sizeof(ImDrawVert) == 20 && sizeof(ImDrawIdx) == 2, "editor_windows.rs has another size");"""),
}


def folder_of_start(folder):
	"""The project whose common header and settings a folder uses: its own, or those of the engine if only headers are left there"""
	return folder if glob.glob(f"{REPO}/src/{folder}/*.vcxproj") else "xrEngine"


def settings(tree, folder):
	p = Project(tree, folder_of_start(folder), "Release-AVX")
	if p.folder != folder: p.includes.append("/v/src/" + folder)
	return p


def declared(folder, headers, more="", keep=False):
	"""[file, name, type, Visual Studio's name, g++'s name]"""
	so = plugin("names.cpp")
	if not so: sys.exit("names.cpp could not be built, see README.md")
	tree = Tree(REPO + "/src", REPO + "/sdk")
	flags = [f for f in settings(tree, folder).flags() if not f.startswith("-fplugin")]
	text = NAMES + f'#include "/v/src/{folder_of_start(folder)}/stdafx.h"\n' + "".join(f'#include "{h}"\n' for h in headers) + '# 1 "/v/src/cpp"\n' + more + "\n"
	r = subprocess.run(flags + ["-fsyntax-only", "-Xclang", "-load", "-Xclang", so, "-Xclang", "-plugin", "-Xclang", "engine-names", "-x", "c++", "-"], input=text, capture_output=True, text=True, errors="replace")
	if not keep: os.remove(tree.map)  # check.py has the same one
	if "error:" in r.stderr: print(r.stderr[:3000], file=sys.stderr)
	# g++'s library has its strings in a namespace that Visual Studio does not have
	return [[*l.split("\t")[:3], l.split("\t")[3].replace("@__cxx11@std@@", "@std@@"), l.split("\t")[4]] for l in r.stdout.splitlines()]


def in_rust():
	"""Two dicts from Visual Studio's names to the files of Rust they stand in: what Rust has, and what it needs from C++"""
	has, needs, twice = {}, {}, set()
	for place, _, names in os.walk(REPO + "/rust/xr_rs/src"):
		for name in names:
			if name == "cpp.rs": continue
			path = os.path.join(place, name)
			with open(path, encoding="utf8", errors="replace") as f: text = f.read()
			from_cpp = [m.span() for m in re.finditer(r"^([ \t]*)(?:from_cpp|table)! \{.*?^\1\}", text, re.M | re.S)]
			for m in re.finditer(r'"((?:\?\?\$|\?\??[\w@])[^"\s]*@[^"\s]*)"', text):
				needed = "link_name" in text[max(0, m.start() - 20):m.start()] or any(a < m.start() < b for a, b in from_cpp)
				path_here = os.path.relpath(path, REPO)
				if not needed and has.get(m.group(1), path_here) != path_here: twice.add(f"{path_here}: {has[m.group(1)]} has {m.group(1)} too")
				(needs if needed else has)[m.group(1)] = path_here
	return has, needs, sorted(twice)


def of_rust():
	"""(g++'s names of what Rust has, those of what it needs from C++, names that nothing declares)"""
	has, needs, twice = in_rust()
	known = {l[3]: l[4] for folder, (headers, more) in HEADERS.items() for l in declared(folder.strip(), headers, more, True)}
	wrong = [f"{path}: no header declares {name}" for name, path in {**has, **needs}.items() if name not in known]
	# g++ has two names for a constructor or destructor: of the whole object, and of a base
	both = lambda n: {n, re.sub(r"([CD])1E", r"\g<1>2E", n), re.sub(r"([CD])2E", r"\g<1>1E", n)}
	return {b for n in has if n in known for b in both(known[n])}, {known[n] for n in needs if n in known}, wrong + twice


if __name__ == "__main__":
	headers = [h.lower() for h in sys.argv[2:]]
	for file, name, kind, visual, other in declared(sys.argv[1], sys.argv[2:]):
		if any(file.lower().endswith("/" + h.split("/")[-1]) for h in headers): print(f'{name}  {kind}\n    "{visual}" "{other}"')

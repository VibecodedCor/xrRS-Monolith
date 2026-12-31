// A plugin for clang: writes down what C++ hands to Rust and takes from it, for layout.py, which compares it with Rust's side.
//
// One line of JSON each, into the file that the variable LAYOUT_OUT names:
//   {"f": name, "at": place, "r": type, "a": [types]}          a function with C linkage, or one that LAYOUT_NAMES lists (a file, one
//                                                              name of Visual Studio per line)
//   {"v": name, "at": place, "t": type}                        a variable of that kind
//   {"s": name, "at": place, "n": bytes, "m": [[offset, name, type], ...], "u": is it a union}      a struct one of these leads to
// Types: ["v"] nothing, ["i", bytes] a whole number, ["b"] bool, ["f", bytes], ["p", type] an address, ["c", type, [types]] an address of a
// function, ["a", count, type], ["s", name], ["?", bytes].
//
// clang runs with the headers of mingw, whose classes have other sizes than Visual Studio's, and it places base classes in g++'s way.
// So a class with a base, or with something of the library in it, is laid out here, by the rules of Visual Studio.
#include "clang/AST/ASTConsumer.h"
#include "clang/AST/ASTContext.h"
#include "clang/AST/DeclCXX.h"
#include "clang/AST/DeclTemplate.h"
#include "clang/AST/Mangle.h"
#include "clang/AST/RecordLayout.h"
#include "clang/Frontend/CompilerInstance.h"
#include "clang/Frontend/FrontendPluginRegistry.h"
#include "llvm/Support/JSON.h"
#include <fstream>
#include <map>
#include <set>
using namespace clang;
using llvm::json::Array;
using llvm::json::Value;

namespace
{
struct Place { uint64_t size = 0, align = 1; Array members; bool known = true, simple = true; };

class Layout : public ASTConsumer
{
	ASTContext* context = nullptr;
	DiagnosticsEngine quiet{new DiagnosticIDs, new DiagnosticOptions, new IgnoringDiagConsumer}; // no error of this plugin may stop clang
	std::unique_ptr<MangleContext> visual;
	std::set<std::string> names, plain; // the whole ones, and what stands between ? and @
	std::set<const void*> seen;
	std::map<const CXXRecordDecl*, Place> places;
	std::vector<Decl*> all;
	std::string out;

	std::string at(SourceLocation where)
	{
		const PresumedLoc place = context->getSourceManager().getPresumedLoc(context->getSourceManager().getExpansionLoc(where));
		if (!place.isValid()) return "";
		std::string file = place.getFilename();
		const size_t start = file.find("/src/");
		return (start == std::string::npos ? file : file.substr(start + 5)) + ":" + std::to_string(place.getLine());
	}
	std::string name(const CXXRecordDecl* record)
	{
		return context->getTypeDeclType(record).getCanonicalType().getAsString(PrintingPolicy(context->getLangOpts()));
	}
	bool ours(SourceLocation where)
	{
		const SourceManager& files = context->getSourceManager();
		const llvm::StringRef file = files.getFilename(files.getSpellingLoc(where));
		return (file.contains("/v/src/") || file.contains("/spelled/") || file.contains("/src/")) && !file.contains("3rd party") && !file.contains("/sdk/");
	}
	static bool shared(const CXXRecordDecl* record, const std::string& file) { return record->getName().starts_with("XrRs") || file.find("xr_rs") != std::string::npos; }

	// Sizes in Visual Studio's library, for a program without its checks for debugging
	static bool library(const CXXRecordDecl* record, uint64_t& size)
	{
		if (!record->isInStdNamespace() || !record->getIdentifier()) return false;
		static const std::map<llvm::StringRef, uint64_t> SIZES = {{"vector", 24}, {"basic_string", 32}, {"map", 16}, {"multimap", 16}, {"set", 16}, {"multiset", 16}, {"list", 16},
			{"unordered_map", 64}, {"unordered_set", 64}, {"unordered_multimap", 64}, {"deque", 40}, {"function", 64}, {"shared_ptr", 16}, {"weak_ptr", 16}, {"mutex", 80},
			{"recursive_mutex", 80}, {"condition_variable", 72}, {"thread", 16}, {"stack", 40}, {"queue", 40}, {"priority_queue", 32}};
		const auto found = SIZES.find(record->getName());
		if (found == SIZES.end()) return false;
		size = found->second;
		return true;
	}

	std::pair<uint64_t, uint64_t> size(QualType type, bool& known, bool& simple)
	{
		type = type.getCanonicalType();
		if (type->isReferenceType()) return {8, 8};
		if (const auto* list = context->getAsConstantArrayType(type))
		{
			auto one = size(list->getElementType(), known, simple);
			return {one.first * list->getSize().getZExtValue(), one.second};
		}
		if (const CXXRecordDecl* record = type->getAsCXXRecordDecl())
		{
			if (!(record = record->getDefinition()) || record->isDependentType() || record->isInvalidDecl()) { known = false; return {0, 1}; }
			const Place& place = lay(record);
			known &= place.known, simple &= place.simple;
			return {place.size, place.align};
		}
		if (type->isIncompleteType() || type->isDependentType()) { known = type->isIncompleteArrayType() && known; return {0, 1}; }
		const TypeInfoChars info = context->getTypeInfoInChars(type);
		return {(uint64_t)info.Width.getQuantity(), (uint64_t)info.Align.getQuantity()};
	}

	const Place& lay(const CXXRecordDecl* record)
	{
		if (const auto there = places.find(record); there != places.end()) return there->second;
		Place now;
		uint64_t fixed;
		if (library(record, fixed)) { now.size = fixed, now.align = 8, now.simple = false; now.members.push_back(Array{0, "(library)", Array{"?", (int64_t)fixed}}); return places[record] = std::move(now); }
		now.simple = !record->getNumBases() && !record->isDynamicClass();
		uint64_t pack = ~0ull, wanted = 1;
		if (const auto* most = record->getAttr<MaxFieldAlignmentAttr>()) pack = most->getAlignment() / 8;
		if (record->hasAttr<PackedAttr>()) pack = 1;
		for (const auto* one : record->specific_attrs<AlignedAttr>()) wanted = std::max<uint64_t>(wanted, one->getAlignment(*context) / 8);
		uint64_t end = 0;
		if (record->getNumVBases()) now.known = false;
		// The table of functions stands first, unless a base class has one already. That base goes first then.
		const CXXRecordDecl* first = nullptr;
		if (record->isDynamicClass())
		{
			for (const CXXBaseSpecifier& base : record->bases())
				if (const CXXRecordDecl* b = base.getType()->getAsCXXRecordDecl(); b && b->isDynamicClass() && !first) first = b;
			if (!first) { now.members.push_back(Array{0, "(table of functions)", Array{"p", Array{"v"}}}); end = 8, now.align = std::min<uint64_t>(8, pack); }
		}
		auto put = [&](uint64_t bytes, uint64_t align, const std::string& name, Value type) {
			end = (end + align - 1) / align * align;
			now.members.push_back(Array{(int64_t)end, name, std::move(type)});
			now.align = std::max(now.align, align);
			if (!record->isUnion()) end += bytes;
			else now.size = std::max(now.size, bytes);
		};
		auto below = [&](const CXXRecordDecl* b) {
			auto [bytes, align] = size(context->getTypeDeclType(b), now.known, now.simple);
			if (b->isEmpty()) return;
			put(bytes, std::min(align, pack), "(base)", type(context->getTypeDeclType(b)));
		};
		if (first) below(first);
		for (const CXXBaseSpecifier& base : record->bases())
			if (const CXXRecordDecl* b = base.getType()->getAsCXXRecordDecl(); b && b != first) below(b->getDefinition() ? b->getDefinition() : b);
		uint64_t unit = 0, left = 0; // of a row of bit fields
		for (const FieldDecl* field : record->fields())
		{
			auto [bytes, align] = size(field->getType(), now.known, now.simple);
			uint64_t own = 1;
			for (const auto* one : field->specific_attrs<AlignedAttr>()) own = std::max<uint64_t>(own, one->getAlignment(*context) / 8);
			align = std::max(std::min(align, field->hasAttr<PackedAttr>() ? 1 : pack), own);
			if (field->isBitField())
			{
				const uint64_t bits = field->getBitWidthValue(*context);
				if (!bits) { left = 0; continue; }
				if (unit == bytes && left >= bits) { left -= bits; continue; }
				unit = bytes, left = bytes * 8 - bits;
			}
			else unit = left = 0;
			put(bytes, align, field->getNameAsString(), type(field->getType()));
		}
		now.align = std::max(now.align, wanted);
		now.size = (std::max(end, now.size) + now.align - 1) / now.align * now.align;
		if (!now.size) now.size = 1;
		// Where both ways must agree, clang itself has the last word
		if (now.simple && now.known && !record->isInvalidDecl())
		{
			const ASTRecordLayout& real = context->getASTRecordLayout(record);
			if ((uint64_t)real.getSize().getQuantity() != now.size) { now.known = false; now.size = real.getSize().getQuantity(); }
		}
		return places[record] = std::move(now);
	}

	Value type(QualType what)
	{
		what = what.getCanonicalType();
		QualType to;
		if (what->isReferenceType() || what->isPointerType())
		{
			to = what->getPointeeType().getCanonicalType();
			if (const auto* function = to->getAs<FunctionProtoType>()) return called(function);
			if (to->isPointerType() && to->getPointeeType()->isPointerType()) return Array{"p", Array{"p", Array{"v"}}};
			return Array{"p", type(to)};
		}
		if (what->isVoidType()) return Array{"v"};
		if (what->isNullPtrType()) return Array{"p", Array{"v"}};
		if (const auto* list = context->getAsConstantArrayType(what)) return Array{"a", (int64_t)list->getSize().getZExtValue(), type(list->getElementType())};
		if (const auto* list = context->getAsIncompleteArrayType(what)) return Array{"a", 0, type(list->getElementType())};
		if (const CXXRecordDecl* record = what->getAsCXXRecordDecl())
		{
			if (record->getDefinition()) record = record->getDefinition();
			return Array{"s", name(record)};
		}
		bool known = true, simple = true;
		if (what->isDependentType() || what->isIncompleteType()) return Array{"?", 0};
		const int64_t bytes = size(what, known, simple).first;
		if (what->isBooleanType()) return Array{"b"};
		if (what->isIntegralOrEnumerationType()) return Array{"i", bytes};
		if (what->isFloatingType()) return Array{"f", bytes};
		return Array{"?", bytes};
	}
	Value called(const FunctionProtoType* function)
	{
		Array taken;
		for (QualType one : function->getParamTypes()) taken.push_back(type(one));
		return Array{"c", type(function->getReturnType()), std::move(taken)};
	}

	// Writes the structs that a type leads to. Through an address it goes on only from what is shared by its name.
	void reach(QualType what, std::ofstream& to)
	{
		what = what.getCanonicalType();
		if (what->isReferenceType() || what->isPointerType()) return reach(what->getPointeeType(), to);
		if (const auto* list = context->getAsArrayType(what)) return reach(list->getElementType(), to);
		if (const auto* function = what->getAs<FunctionProtoType>())
		{
			reach(function->getReturnType(), to);
			for (QualType one : function->getParamTypes()) reach(one, to);
			return;
		}
		const CXXRecordDecl* record = what->getAsCXXRecordDecl();
		if (!record || !(record = record->getDefinition()) || record->isDependentType() || record->isInvalidDecl() || !seen.insert(record).second) return;
		const std::string where = at(record->getLocation());
		const Place& place = lay(record);
		if (!place.known) return;
		Array members = place.members;
		say(llvm::json::Object{{"s", name(record)}, {"at", where}, {"n", (int64_t)place.size}, {"m", std::move(members)}, {"u", record->isUnion()}}, to);
		if (record->isInStdNamespace()) return;
		for (const CXXBaseSpecifier& base : record->bases()) reach(base.getType(), to);
		for (const FieldDecl* field : record->fields())
		{
			QualType type = field->getType().getCanonicalType();
			while (const auto* list = context->getAsArrayType(type)) type = list->getElementType().getCanonicalType();
			if (type->getAsCXXRecordDecl() || shared(record, where)) reach(type, to);
		}
	}
	static void say(llvm::json::Object what, std::ofstream& to)
	{
		std::string text;
		llvm::raw_string_ostream(text) << Value(std::move(what));
		to << text << '\n';
	}

	void look(Decl* what, std::ofstream& to)
	{
		if (const auto* function = dyn_cast<FunctionDecl>(what))
		{
			if (!function->getType()->getAs<FunctionProtoType>() || function->isDependentContext() || function->getTemplatedKind() == FunctionDecl::TK_FunctionTemplate) return;
			std::string known;
			if (function->isExternC()) { if (!function->getDeclName().isIdentifier() || !ours(function->getLocation())) return; known = function->getNameAsString(); }
			else
			{
				// Only what can be on the list is worth its long name, and clang cannot make one for everything.
				if (function->isInlined() || !ours(function->getLocation())) return;
				if (function->getDeclName().isIdentifier() ? !plain.count(function->getNameAsString()) : !isa<CXXMethodDecl>(function)) return;
				llvm::raw_string_ostream text(known);
				if (const auto* made = dyn_cast<CXXConstructorDecl>(function)) visual->mangleName(GlobalDecl(made, Ctor_Complete), text);
				else if (const auto* gone = dyn_cast<CXXDestructorDecl>(function)) visual->mangleName(GlobalDecl(gone, Dtor_Base), text);
				else visual->mangleName(GlobalDecl(function), text);
				text.flush();
				if (!names.count(known)) return;
			}
			const auto* type_ = function->getType()->getAs<FunctionProtoType>();
			Array taken;
			Value result = type(function->getReturnType());
			if (const auto* method = dyn_cast<CXXMethodDecl>(function); method && !method->isStatic())
			{
				taken.push_back(Array{"p", type(context->getTypeDeclType(method->getParent()))});
				reach(context->getTypeDeclType(method->getParent()), to);
				if (isa<CXXConstructorDecl>(method)) result = Array{"p", type(context->getTypeDeclType(method->getParent()))};
			}
			for (QualType one : type_->getParamTypes()) taken.push_back(type(one));
			say(llvm::json::Object{{"f", known}, {"at", at(function->getLocation())}, {"r", std::move(result)}, {"a", std::move(taken)}}, to);
			reach(function->getType(), to);
		}
		else if (const auto* variable = dyn_cast<VarDecl>(what))
		{
			if (!ours(variable->getLocation()) || variable->getType()->isDependentType() || isa<VarTemplateSpecializationDecl>(variable)) return;
			std::string known = variable->getNameAsString();
			if (!variable->isExternC())
			{
				if (!variable->hasExternalFormalLinkage() || !plain.count(known) || !visual->shouldMangleDeclName(variable)) return;
				known.clear();
				llvm::raw_string_ostream text(known);
				visual->mangleName(GlobalDecl(variable), text);
				text.flush();
				if (!names.count(known)) return;
			}
			say(llvm::json::Object{{"v", known}, {"at", at(variable->getLocation())}, {"t", type(variable->getType())}}, to);
			reach(variable->getType(), to);
		}
		else if (const auto* record = dyn_cast<CXXRecordDecl>(what))
		{
			if (!record->isThisDeclarationADefinition() || record->isDependentType() || record->getDescribedClassTemplate() || !ours(record->getLocation())) return;
			if (record->getIdentifier() && shared(record, at(record->getLocation()))) reach(context->getTypeDeclType(record), to);
			for (Decl* inner : record->decls()) if (isa<CXXMethodDecl>(inner) || isa<VarDecl>(inner)) look(inner, to);
		}
		else if (isa<NamespaceDecl>(what) || isa<LinkageSpecDecl>(what))
			for (Decl* inner : cast<DeclContext>(what)->decls()) look(inner, to);
	}

public:
	Layout()
	{
		if (const char* to = getenv("LAYOUT_OUT")) out = to;
		if (const char* from = getenv("LAYOUT_NAMES")) { std::ifstream file(from); for (std::string line; std::getline(file, line);) names.insert(line), plain.insert(line.substr(1, line.find('@') - 1)); }
	}
	bool HandleTopLevelDecl(DeclGroupRef group) override { for (Decl* one : group) if (one) all.push_back(one); return true; }
	void HandleTranslationUnit(ASTContext& now) override
	{
		if (out.empty()) return;
		context = &now;
		visual.reset(MicrosoftMangleContext::create(now, quiet));
		std::ofstream to(out);
		for (size_t n = 0; n < all.size(); n++) look(all[n], to);
	}
};
struct Action : PluginASTAction
{
	std::unique_ptr<ASTConsumer> CreateASTConsumer(CompilerInstance&, llvm::StringRef) override { return std::make_unique<Layout>(); }
	bool ParseArgs(const CompilerInstance&, const std::vector<std::string>&) override { return true; }
	ActionType getActionType() override { return AddBeforeMainAction; }
};
FrontendPluginRegistry::Add<Action> added("layout", "what C++ and Rust hand each other, written down");
}

// A plugin for clang: writes the names that Visual Studio and g++ give to what is declared below src and has no body in this file.
// One line each: the file, the name in C++, the type, Visual Studio's name, g++'s name. names.py asks for it.
#include "clang/AST/ASTConsumer.h"
#include "clang/AST/ASTContext.h"
#include "clang/AST/DeclCXX.h"
#include "clang/AST/Mangle.h"
#include "clang/AST/RecursiveASTVisitor.h"
#include "clang/Frontend/CompilerInstance.h"
#include "clang/Frontend/FrontendPluginRegistry.h"
using namespace clang;

namespace
{
class Names : public ASTConsumer, public RecursiveASTVisitor<Names>
{
	std::unique_ptr<MangleContext> visual, other;
	SourceManager* files = nullptr;

	static std::string name(MangleContext& how, GlobalDecl what)
	{
		if (!how.shouldMangleDeclName(cast<NamedDecl>(what.getDecl()))) return cast<NamedDecl>(what.getDecl())->getNameAsString();
		std::string text;
		llvm::raw_string_ostream to(text);
		how.mangleName(what, to);
		return to.str();
	}

	void tell(const NamedDecl* what, GlobalDecl whole, QualType type, GlobalDecl visually = {})
	{
		std::string file = files->getPresumedLoc(files->getExpansionLoc(what->getLocation())).getFilename();
		// check.py has its own copy of some headers, in a folder with a number for a name
		if (const size_t copy = file.find("/spelled/"); copy != std::string::npos) file = "/src" + file.substr(file.find('/', copy + 9));
		if (file.find("/src/") == std::string::npos || (file.find("3rd party") != std::string::npos && file.find("3rd party/im") == std::string::npos)) return;
		llvm::outs() << file.substr(file.rfind("/src/") + 5) << '\t' << what->getQualifiedNameAsString() << '\t' << type.getAsString() << '\t'
			<< name(*visual, visually.getDecl() ? visually : whole) << '\t' << name(*other, whole) << '\n';
	}

public:
	bool VisitFunctionDecl(FunctionDecl* what)
	{
		const bool special = what->getTemplateSpecializationKind() == TSK_ExplicitSpecialization;
		if ((what != what->getCanonicalDecl() && !special) || what->isDependentContext() || what->hasBody() || what->isDefaulted() || what->isDeleted() || what->isImplicit()) return true;
		if (what->isInlined() || what->isExternC() || what->isPureVirtual()) return true;
		// Of templates only what names.py asks for
		if (what->getTemplatedKind() != FunctionDecl::TK_NonTemplate && !special) return true;
		if (what->getDeclContext()->isDependentContext()) return true;
		if (const auto* made = dyn_cast<CXXConstructorDecl>(what)) tell(what, GlobalDecl(made, Ctor_Complete), what->getType());
		else if (const auto* gone = dyn_cast<CXXDestructorDecl>(what)) tell(what, GlobalDecl(gone, Dtor_Complete), what->getType(), GlobalDecl(gone, Dtor_Base));
		else tell(what, GlobalDecl(what), what->getType());
		return true;
	}
	bool VisitVarDecl(VarDecl* what)
	{
		if (what->isExternC() || !what->hasGlobalStorage() || what->isStaticLocal() || what->getDeclContext()->isDependentContext()) return true;
		if (what->hasDefinition() == VarDecl::DeclarationOnly && !isa<ParmVarDecl>(what)) tell(what, GlobalDecl(what), what->getType());
		return true;
	}
	void HandleTranslationUnit(ASTContext& all) override
	{
		files = &all.getSourceManager();
		visual.reset(MicrosoftMangleContext::create(all, all.getDiagnostics()));
		other.reset(ItaniumMangleContext::create(all, all.getDiagnostics()));
		TraverseDecl(all.getTranslationUnitDecl());
	}
};

class Plugin : public PluginASTAction
{
	std::unique_ptr<ASTConsumer> CreateASTConsumer(CompilerInstance&, llvm::StringRef) override { return std::make_unique<Names>(); }
	bool ParseArgs(const CompilerInstance&, const std::vector<std::string>&) override { return true; }
	ActionType getActionType() override { return ReplaceAction; }
};
}

static FrontendPluginRegistry::Add<Plugin> plugin("engine-names", "names of functions for the linker");

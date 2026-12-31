// A plugin for clang: what C++ and Rust hand each other must be the same for both.
//
// Shared are the functions with C linkage of the engine, and what they take: structs, and the functions in these. Rust knows no
// destructors and constructors of C++, so
//   * whatever is handed over by value has to be trivial to copy. Otherwise C++ hands over an address, and Rust takes it for the thing.
//   * a result of 1, 2, 4 or 8 bytes also must not have constructors, base classes or hidden members. Visual Studio writes such a
//     result to an address that the caller gives, and Rust returns it in a register.
//
// It also looks for two uses of what a Lua function answers, luabind's proxy_..._caller, that clang takes and that went wrong before:
//   * in "?:" Visual Studio does not join it with another one or with NULL (C2446). Write an if.
//   * assigned to a luabind::object that exists already the game crashed. Make a new const object of it first.
#include "clang/AST/ASTConsumer.h"
#include "clang/AST/ASTContext.h"
#include "clang/AST/DeclCXX.h"
#include "clang/AST/RecursiveASTVisitor.h"
#include "clang/Frontend/CompilerInstance.h"
#include "clang/Frontend/FrontendPluginRegistry.h"
#include <set>
using namespace clang;

namespace
{
class Answers : public RecursiveASTVisitor<Answers>
{
	DiagnosticsEngine& said;
	ASTContext* context;
	unsigned error;

	// Is this what a Lua function answers, not yet turned into a value?
	static bool answer(const Expr* what)
	{
		while (true)
		{
			what = what->IgnoreParenImpCasts();
			if (const auto* kept = dyn_cast<MaterializeTemporaryExpr>(what)) { what = kept->getSubExpr(); continue; }
			if (const auto* bound = dyn_cast<CXXBindTemporaryExpr>(what)) { what = bound->getSubExpr(); continue; }
			if (const auto* made = dyn_cast<CXXConstructExpr>(what); made && made->getNumArgs() == 1 && !isa<CXXTemporaryObjectExpr>(made)) { what = made->getArg(0); continue; }
			if (const auto* turned = dyn_cast<CXXMemberCallExpr>(what); turned && isa_and_nonnull<CXXConversionDecl>(turned->getMethodDecl())) { what = turned->getImplicitObjectArgument(); continue; }
			break;
		}
		const CXXRecordDecl* record = what->getType()->getAsCXXRecordDecl();
		if (!record || !record->getIdentifier()) return false;
		const llvm::StringRef name = record->getName();
		return name.starts_with("proxy_") && name.ends_with("caller") && !name.contains("void");
	}

public:
	Answers(DiagnosticsEngine& said, ASTContext* context, unsigned error) : said(said), context(context), error(error) {}
	bool shouldVisitTemplateInstantiations() const { return true; }
	bool VisitConditionalOperator(ConditionalOperator* what)
	{
		const auto nothing = [this](const Expr* one) { return one->IgnoreParenImpCasts()->isNullPointerConstant(*context, Expr::NPC_ValueDependentIsNotNull) != Expr::NPCK_NotNull; };
		const Expr *one = what->getTrueExpr(), *other = what->getFalseExpr();
		if ((answer(one) && (answer(other) || nothing(other))) || (answer(other) && nothing(one))) said.Report(what->getQuestionLoc(), error) << "the answer of a Lua function in ?:, which Visual Studio does not take";
		return true;
	}
	bool VisitCXXOperatorCallExpr(CXXOperatorCallExpr* what)
	{
		if (what->getOperator() != OO_Equal || what->getNumArgs() != 2) return true;
		const CXXRecordDecl* to = what->getArg(0)->getType()->getAsCXXRecordDecl();
		if (to && to->getQualifiedNameAsString() == "luabind::object" && answer(what->getArg(1))) said.Report(what->getOperatorLoc(), error) << "the answer of a Lua function assigned to a luabind::object that exists already";
		return true;
	}
};

class Shared : public ASTConsumer
{
	DiagnosticsEngine& said;
	ASTContext* context = nullptr;
	std::set<const void*> seen;
	unsigned error;

	// Members that Rust never copies: C++ makes and destroys the struct, and Rust only has its address.
	static bool known_as_fine(const std::string& name)
	{
		return name == "XrRsTabState::m_btn_id"      // Rust compares the address of its text
		    || name == "XrRsTutorialScript::function" // Rust does not look into it
		    || name.rfind("XrRsQuest::", 0) == 0 || name.rfind("XrRsPhraseRules::", 0) == 0 || name.rfind("XrRsItem::", 0) == 0 || name.rfind("XrRsOwner::", 0) == 0; // Rust changes texts and lists by calls to the game
	}
	void wrong(SourceLocation at, const std::string& what) { said.Report(at, error) << what; }

	bool of_engine(SourceLocation at)
	{
		const SourceManager& files = context->getSourceManager();
		const llvm::StringRef name = files.getFilename(files.getSpellingLoc(at));
		return (name.contains("/v/src/") || name.contains("/spelled/") || name.contains("/src/")) && !name.contains("3rd party") && !name.contains("/sdk/");
	}
	static bool in_register(uint64_t bytes) { return bytes == 1 || bytes == 2 || bytes == 4 || bytes == 8; }

	void value(QualType type, bool result, SourceLocation at, const std::string& where)
	{
		type = type.getCanonicalType();
		if (type->isDependentType()) return;
		const CXXRecordDecl* record = type->getAsCXXRecordDecl();
		if (record && (record = record->getDefinition()))
		{
			if (!type.isTriviallyCopyableType(*context) || record->hasNonTrivialDestructor())
				return wrong(at, where + " is " + type.getAsString() + " by value, which has a copy constructor or destructor");
			if (result && in_register(context->getTypeSizeInChars(type).getQuantity()) && (record->hasUserDeclaredConstructor() || record->getNumBases() || !record->isAggregate()))
				wrong(at, where + " is " + type.getAsString() + " as a result, which Visual Studio does not return in a register");
		}
		reached(type, at);
	}
	// What a pointer or a struct leads to
	void reached(QualType type, SourceLocation at)
	{
		type = type.getCanonicalType();
		while (true)
		{
			if (type->isMemberPointerType()) return;
			if (const auto* p = type->getAs<PointerType>()) type = p->getPointeeType();
			else if (const auto* r = type->getAs<ReferenceType>()) type = r->getPointeeType();
			else if (const auto* a = type->getAsArrayTypeUnsafe()) type = a->getElementType();
			else break;
			type = type.getCanonicalType();
		}
		if (const auto* function = type->getAs<FunctionProtoType>()) return call(function, at, "of a function that is handed over");
		const CXXRecordDecl* record = type->getAsCXXRecordDecl();
		if (!record || !(record = record->getDefinition()) || !record->getName().starts_with("XrRs") || !seen.insert(record).second) return;
		struct_(record);
	}
	void struct_(const CXXRecordDecl* record)
	{
		if (record->isDependentType()) return;
		for (const FieldDecl* field : record->fields())
		{
			const std::string name = record->getNameAsString() + "::" + field->getNameAsString();
			QualType type = field->getType().getCanonicalType();
			if (const auto* p = type->getAs<PointerType>())
				if (const auto* function = p->getPointeeType()->getAs<FunctionProtoType>()) { call(function, field->getLocation(), "of " + name); continue; }
			while (const auto* a = type->getAsArrayTypeUnsafe()) type = a->getElementType().getCanonicalType();
			if (!known_as_fine(name)) value(type, false, field->getLocation(), name);
		}
	}
	void call(const FunctionProtoType* function, SourceLocation at, const std::string& name)
	{
		value(function->getReturnType(), true, at, "the result " + name);
		unsigned n = 0;
		for (QualType type : function->getParamTypes()) value(type, false, at, "argument " + std::to_string(++n) + " " + name);
	}
	void look(Decl* what)
	{
		if (const auto* function = dyn_cast<FunctionDecl>(what))
		{
			if (!function->isExternC() || !function->getDeclName().isIdentifier() || (!function->getName().starts_with("xr_rs") && !of_engine(function->getLocation()))) return;
			call(function->getType()->getAs<FunctionProtoType>(), function->getLocation(), "of " + function->getNameAsString());
		}
		else if (const auto* record = dyn_cast<CXXRecordDecl>(what))
		{
			if (record->isThisDeclarationADefinition() && record->getName().starts_with("XrRs") && of_engine(record->getLocation()) && !record->isDependentType() && !record->getDescribedClassTemplate())
			{
				bool functions = false;
				for (const FieldDecl* field : record->fields()) functions |= field->getType()->isFunctionPointerType();
				if (functions && seen.insert(record).second) struct_(record);
			}
		}
		else if (isa<NamespaceDecl>(what) || isa<LinkageSpecDecl>(what))
			for (Decl* inner : cast<DeclContext>(what)->decls()) look(inner);
	}

	std::vector<Decl*> all;

public:
	Shared(CompilerInstance& compiler) : said(compiler.getDiagnostics()), error(said.getCustomDiagID(DiagnosticsEngine::Error, "shared with Rust: %0")) {}
	bool HandleTopLevelDecl(DeclGroupRef group) override { for (Decl* one : group) if (one) all.push_back(one); return true; }
	void HandleTranslationUnit(ASTContext& now) override
	{
		context = &now;
		Answers answers(said, context, error);
		// By number, since looking can read further ones from the prepared headers
		for (size_t n = 0; n < all.size(); n++)
		{
			Decl* const one = all[n];
			look(one);
			if (of_engine(one->getLocation())) answers.TraverseDecl(one);
		}
	}
};
struct Action : PluginASTAction
{
	std::unique_ptr<ASTConsumer> CreateASTConsumer(CompilerInstance& compiler, llvm::StringRef) override { return std::make_unique<Shared>(compiler); }
	bool ParseArgs(const CompilerInstance&, const std::vector<std::string>&) override { return true; }
	ActionType getActionType() override { return AddBeforeMainAction; }
};
FrontendPluginRegistry::Add<Action> added("shared-with-rust", "what C++ and Rust hand each other");
}

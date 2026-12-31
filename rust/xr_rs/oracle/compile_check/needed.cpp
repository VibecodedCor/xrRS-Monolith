// A plugin for clang: writes which names of the engine's C++ need which others, for needed.py.
// "D name kind file line column line column": a declaration and where it stands. "E name name": the first needs the second. "R name" is needed by
// itself. A class has two names: C:x is that there is such a class, W:x its whole description.
#include "clang/AST/ASTConsumer.h"
#include "clang/AST/ASTContext.h"
#include "clang/AST/DeclCXX.h"
#include "clang/AST/DeclTemplate.h"
#include "clang/AST/RecursiveASTVisitor.h"
#include "clang/Frontend/CompilerInstance.h"
#include "clang/Frontend/FrontendPluginRegistry.h"
#include "clang/Lex/Lexer.h"
#include <set>
using namespace clang;

namespace
{
class Needs : public ASTConsumer, public RecursiveASTVisitor<Needs>
{
	typedef RecursiveASTVisitor<Needs> inherited;
	SourceManager* files = nullptr;
	ASTContext* all = nullptr;
	std::string within; // empty: nothing around it
	std::set<std::string> said;

	void say(const std::string& line) { if (said.insert(line).second) llvm::outs() << line << '\n'; }
	std::string file(SourceLocation at)
	{
		std::string name = files->getFilename(files->getExpansionLoc(at)).str();
		if (const size_t copy = name.find("/spelled/"); copy != std::string::npos) return name.substr(name.find('/', copy + 9) + 1);
		const size_t src = name.rfind("/src/");
		return src == std::string::npos ? "" : name.substr(src + 5);
	}
	bool ours(const Decl* what)
	{
		const std::string name = file(what->getLocation());
		return !name.empty() && name.find("3rd party") == std::string::npos;
	}
	static const CXXRecordDecl* pattern(const CXXRecordDecl* what)
	{
		if (const auto* from = what->getTemplateInstantiationPattern()) return from;
		return what;
	}
	std::string name(const NamedDecl* what)
	{
		std::string text = what->getQualifiedNameAsString();
		if (text.find("operator") == std::string::npos) // a template has one name, whatever it is given
		{
			std::string plain;
			int depth = 0;
			for (char c : text) if (c == '<') ++depth; else if (c == '>') --depth; else if (!depth) plain += c;
			text = plain;
		}
		if (!what->isExternallyVisible() || text.find("(anonymous") != std::string::npos || text.find("(unnamed") != std::string::npos) text += "@" + file(what->getLocation());
		if (text.find("(unnamed") != std::string::npos) text += ":" + std::to_string(files->getExpansionLineNumber(what->getLocation()));
		return text;
	}
	std::string id(const FunctionDecl* what)
	{
		if (const auto* from = what->getTemplateInstantiationPattern()) what = from;
		return "F:" + name(what) + " " + what->getType().getCanonicalType().getAsString();
	}
	std::string spaceless(std::string text) { for (char& c : text) if (c == ' ') c = '`'; return text; }

	void need(const std::string& what) { if (within.empty()) say("R " + spaceless(what)); else if (within != what) say("E " + spaceless(within) + " " + spaceless(what)); }
	void edge(const std::string& from, const std::string& to) { say("E " + spaceless(from) + " " + spaceless(to)); }

	void need_class(const CXXRecordDecl* what, bool whole)
	{
		if (!what || what->isLambda()) return;
		what = pattern(what);
		if (const auto* full = what->getDefinition()) what = full;
		if (ours(what)) need((whole ? "W:" : "C:") + name(what));
	}
	void need_type(QualType type, bool whole) // by value; what templates are given counts as by value too
	{
		if (type.isNull()) return;
		type = type.getCanonicalType();
		while (const auto* list = all->getAsArrayType(type)) type = list->getElementType();
		if (const auto* set = type->getAs<EnumType>()) { if (ours(set->getDecl())) need("N:" + name(set->getDecl())); return; }
		if (const auto* what = type->getAsCXXRecordDecl())
		{
			need_class(what, whole);
			if (const auto* made = dyn_cast<ClassTemplateSpecializationDecl>(what)) for (const auto& given : made->getTemplateArgs().asArray())
			{
				if (given.getKind() == TemplateArgument::Type) need_type(given.getAsType(), true);
				if (given.getKind() == TemplateArgument::Declaration) need_decl(given.getAsDecl());
			}
		}
	}
	void need_pointed(QualType type) { if (!type.isNull()) { need_type(type, true); if (!type->getPointeeType().isNull()) need_type(type->getPointeeType(), true); } }
	void need_decl(const ValueDecl* what)
	{
		if (const auto* owner = dyn_cast<CXXRecordDecl>(what->getDeclContext())) need_class(owner, true);
		if (const auto* f = dyn_cast<FunctionDecl>(what)) { if (ours(f)) need(id(f)); }
		else if (const auto* c = dyn_cast<EnumConstantDecl>(what)) { const auto* set = cast<EnumDecl>(c->getDeclContext()); if (ours(set)) need("N:" + name(set)); }
		else if (const auto* v = dyn_cast<VarDecl>(what)) { if (v->hasGlobalStorage() && !v->isStaticLocal() && ours(v)) need("V:" + name(v)); }
	}

	void stands(const NamedDecl* what, const std::string& as, const char* kind, SourceRange range)
	{
		if (!ours(what) || range.isInvalid()) return;
		if (what->getParentFunctionOrMethod()) return;
		if (what->getLocation().isMacroID()) { say("R " + spaceless(as)); return; }
		if (const auto* made = dyn_cast<CXXMethodDecl>(what); made && (made->getParent()->isLambda() || made->getParent()->getParentFunctionOrMethod())) return;
		if (const auto* made = dyn_cast<CXXRecordDecl>(what); made && made->getTemplateInstantiationPattern()) return;
		if (const auto* made = dyn_cast<FunctionDecl>(what); made && made->getTemplateInstantiationPattern()) return;
		if (const auto* made = dyn_cast<VarDecl>(what); made && made->getTemplateInstantiationPattern()) return;
		SourceLocation begin = range.getBegin(), end = Lexer::getLocForEndOfToken(files->getExpansionRange(range.getEnd()).getEnd(), 0, *files, all->getLangOpts());
		const TemplateDecl* around = nullptr;
		if (const auto* f = dyn_cast<FunctionDecl>(what)) around = f->getDescribedFunctionTemplate();
		else if (const auto* c = dyn_cast<CXXRecordDecl>(what)) around = c->getDescribedClassTemplate();
		else if (const auto* a = dyn_cast<TypeAliasDecl>(what)) around = a->getDescribedAliasTemplate();
		if (around) begin = around->getBeginLoc();
		begin = files->getExpansionLoc(begin); // IC
		if (files->getFileID(begin) != files->getFileID(end)) return;
		say(std::string("D ") + spaceless(as) + " " + kind + " " + spaceless(file(begin)) + " " + std::to_string(files->getSpellingLineNumber(begin)) + " " + std::to_string(files->getSpellingColumnNumber(begin))
			+ " " + std::to_string(files->getSpellingLineNumber(end)) + " " + std::to_string(files->getSpellingColumnNumber(end)));
	}

public:
	bool shouldVisitTemplateInstantiations() const { return true; }
	bool shouldVisitImplicitCode() const { return true; }

	bool TraverseDecl(Decl* what)
	{
		if (!what || isa<FriendDecl>(what)) return true;
		const std::string before = within;
		if (const auto* f = dyn_cast<FunctionDecl>(what))
		{
			const auto* of = dyn_cast<CXXMethodDecl>(f);
			if (ours(f) && !(of && of->getParent()->isLambda()))
			{
				const std::string as = id(f);
				const auto* method = dyn_cast<CXXMethodDecl>(f);
				const bool stays = isa<CXXConstructorDecl>(f) || isa<CXXDestructorDecl>(f) || isa<CXXConversionDecl>(f) || f->isOverloadedOperator() || method && method->getParent()->isDependentContext();
				const bool inherits = method && method->isVirtual();
				if (!f->isImplicit()) stands(f, as, stays ? "stays" : inherits ? (method->size_overridden_methods() ? "overrides" : "virtual") : f->isExternC() ? (f->doesThisDeclarationHaveABody() ? "c-body" : "c") : f->doesThisDeclarationHaveABody() ? "body" : "function", f->getSourceRange());
				if (method && (stays || inherits)) edge("W:" + name(pattern(method->getParent())), as);
				if (!method && stays) say("R " + spaceless(as));
				if (f->hasAttr<UsedAttr>() || f->hasAttr<DLLExportAttr>()) say("R " + spaceless(as));
				within = as;
				if (method) need_class(method->getParent(), true);
				if (f->doesThisDeclarationHaveABody()) { need_type(f->getReturnType(), true); }
			}
		}
		else if (const auto* c = dyn_cast<CXXRecordDecl>(what))
		{
			if (ours(c) && !c->isLambda() && !c->isInjectedClassName())
			{
				const std::string as = name(pattern(c));
				if (!c->isImplicit()) stands(c, (c->isThisDeclarationADefinition() ? "W:" : "C:") + as, c->isThisDeclarationADefinition() ? "class" : "ahead", c->getSourceRange());
				edge("W:" + as, "C:" + as);
				if (const auto* out = dyn_cast<CXXRecordDecl>(c->getDeclContext())) if (c->isThisDeclarationADefinition() && !c->getIdentifier()) edge("W:" + name(pattern(out)), "W:" + as);
				if (const auto* out = dyn_cast<CXXRecordDecl>(c->getDeclContext())) edge("C:" + as, "W:" + name(pattern(out)));
				within = "W:" + as;
				if (c->isThisDeclarationADefinition()) for (const auto& base : c->bases()) need_type(base.getType(), true);
			}
		}
		else if (const auto* e = dyn_cast<EnumDecl>(what))
		{
			if (ours(e))
			{
				const std::string as = "N:" + name(e);
				stands(e, as, e->isThisDeclarationADefinition() ? "enum" : "ahead", e->getSourceRange());
				if (const auto* out = dyn_cast<CXXRecordDecl>(e->getDeclContext()))
				{
					edge(as, "W:" + name(pattern(out)));
					if (out->isDependentContext()) edge("W:" + name(pattern(out)), as);
				}
				within = as;
			}
		}
		else if (const auto* t = dyn_cast<TypedefNameDecl>(what))
		{
			if (ours(t) && !t->isImplicit() && !t->getDeclContext()->isFunctionOrMethod())
			{
				const std::string as = "T:" + name(t);
				stands(t, as, "typedef", t->getSourceRange());
				if (const auto* out = dyn_cast<CXXRecordDecl>(t->getDeclContext()))
				{
					edge(as, "W:" + name(pattern(out)));
					if (out->isDependentContext()) edge("W:" + name(pattern(out)), as);
				}
				within = as;
			}
		}
		else if (const auto* v = dyn_cast<VarDecl>(what); v && !isa<ParmVarDecl>(what) && v->hasGlobalStorage() && !v->isStaticLocal())
		{
			if (ours(v))
			{
				const std::string as = "V:" + name(v);
				stands(v, as, v->isExternC() ? "c-variable" : "variable", v->getSourceRange());
				if (v->isThisDeclarationADefinition() && !v->isTemplated() && (v->getType()->isRecordType() && !v->getType()->getAsCXXRecordDecl()->hasTrivialDefaultConstructor() && v->getInit() || v->getInit() && !v->getInit()->isValueDependent() && !v->getInit()->isConstantInitializer(*all, v->getType()->isReferenceType())))
					say("S " + spaceless(as));
				if (v->hasAttr<DLLExportAttr>()) say("R " + spaceless(as));
				within = as;
			}
		}
		else if (isa<StaticAssertDecl>(what))
		{
			if (!ours(what)) return true;
			const SourceRange range = what->getSourceRange();
			const std::string as = "A:" + file(range.getBegin()) + ":" + std::to_string(files->getExpansionLineNumber(range.getBegin()));
			within = as;
		}
		const bool on = inherited::TraverseDecl(what);
		within = before;
		return on;
	}

	bool VisitTypeLoc(TypeLoc at)
	{
		const Type* type = at.getTypePtr();
		if (const auto* t = dyn_cast<TypedefType>(type)) { if (ours(t->getDecl())) need("T:" + name(t->getDecl())); }
		else if (const auto* c = dyn_cast<RecordType>(type)) need_class(dyn_cast<CXXRecordDecl>(c->getDecl()), false);
		else if (const auto* i = dyn_cast<InjectedClassNameType>(type)) need_class(i->getDecl(), false);
		else if (const auto* e = dyn_cast<EnumType>(type)) { if (ours(e->getDecl())) need("N:" + name(e->getDecl())); }
		else if (const auto* s = dyn_cast<TemplateSpecializationType>(type))
		{
			if (const auto* from = s->getTemplateName().getAsTemplateDecl())
			{
				if (const auto* c = dyn_cast<ClassTemplateDecl>(from)) need_class(c->getTemplatedDecl(), true);
				if (const auto* a = dyn_cast<TypeAliasTemplateDecl>(from); a && ours(a)) need("T:" + name(a->getTemplatedDecl()));
			}
			for (const auto& given : s->template_arguments()) if (given.getKind() == TemplateArgument::Type) need_type(given.getAsType(), true);
		}
		else if (const auto* d = dyn_cast<DependentNameType>(type)) need("name:" + d->getIdentifier()->getName().str());
		return true;
	}
	bool VisitValueDecl(ValueDecl* what)
	{
		if (isa<FieldDecl>(what) || isa<VarDecl>(what)) need_type(what->getType(), true);
		return true;
	}
	bool VisitUsingShadowDecl(UsingShadowDecl* what) { if (const auto* v = dyn_cast<ValueDecl>(what->getTargetDecl())) need_decl(v); return true; }
	bool VisitExpr(Expr* what) { need_type(what->getType(), true); return true; }
	bool VisitDeclRefExpr(DeclRefExpr* what) { need_decl(what->getDecl()); return true; }
	bool VisitMemberExpr(MemberExpr* what) { need_decl(what->getMemberDecl()); need_pointed(what->getBase()->getType()); return true; }
	bool VisitCXXConstructExpr(CXXConstructExpr* what) { need_decl(what->getConstructor()); return true; }
	bool VisitCXXNewExpr(CXXNewExpr* what) { need_type(what->getAllocatedType(), true); if (what->getOperatorNew()) need_decl(what->getOperatorNew()); return true; }
	bool VisitCXXDeleteExpr(CXXDeleteExpr* what) { need_pointed(what->getArgument()->getType()); if (what->getOperatorDelete()) need_decl(what->getOperatorDelete()); return true; }
	bool VisitUnaryExprOrTypeTraitExpr(UnaryExprOrTypeTraitExpr* what) { need_type(what->getTypeOfArgument(), true); return true; }
	bool VisitCXXTypeidExpr(CXXTypeidExpr* what) { if (what->isTypeOperand()) need_type(what->getTypeOperand(*all), true); return true; }
	bool VisitTypeTraitExpr(TypeTraitExpr* what) { for (auto* t : what->getArgs()) need_type(t->getType(), true); return true; }
	bool VisitCastExpr(CastExpr* what)
	{
		switch (what->getCastKind())
		{
		case CK_DerivedToBase: case CK_UncheckedDerivedToBase: case CK_BaseToDerived: case CK_Dynamic: case CK_DerivedToBaseMemberPointer: case CK_BaseToDerivedMemberPointer:
			need_pointed(what->getType());
			need_pointed(what->getSubExpr()->getType());
		default: break;
		}
		if (const auto* by = what->getConversionFunction()) if (const auto* v = dyn_cast<ValueDecl>(by)) need_decl(v);
		return true;
	}
	bool VisitBinaryOperator(BinaryOperator* what) { if (what->isAdditiveOp()) need_pointed(what->getType()); return true; }
	bool VisitUnaryOperator(UnaryOperator* what) { if (what->isIncrementDecrementOp()) need_pointed(what->getType()); return true; }
	bool VisitOffsetOfExpr(OffsetOfExpr* what) { need_type(what->getTypeSourceInfo()->getType(), true); return true; }
	bool VisitOverloadExpr(OverloadExpr* what)
	{
		for (const auto* one : what->decls())
		{
			one = one->getUnderlyingDecl();
			if (const auto* t = dyn_cast<FunctionTemplateDecl>(one)) one = t->getTemplatedDecl();
			if (const auto* v = dyn_cast<ValueDecl>(one)) need_decl(v);
		}
		need("name:" + what->getName().getAsString());
		return true;
	}
	bool VisitCXXDependentScopeMemberExpr(CXXDependentScopeMemberExpr* what) { need("name:" + what->getMember().getAsString()); return true; }
	bool VisitDependentScopeDeclRefExpr(DependentScopeDeclRefExpr* what) { need("name:" + what->getDeclName().getAsString()); return true; }

	void HandleTranslationUnit(ASTContext& context) override
	{
		all = &context;
		files = &context.getSourceManager();
		TraverseDecl(context.getTranslationUnitDecl());
	}
};

class Plugin : public PluginASTAction
{
	std::unique_ptr<ASTConsumer> CreateASTConsumer(CompilerInstance&, llvm::StringRef) override { return std::make_unique<Needs>(); }
	bool ParseArgs(const CompilerInstance&, const std::vector<std::string>&) override { return true; }
	ActionType getActionType() override { return ReplaceAction; }
};
}

static FrontendPluginRegistry::Add<Plugin> plugin("engine-needs", "what needs what in the engine's C++");

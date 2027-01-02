use super::lexer::Literal;
use crate::diag::Span;

#[derive(Clone, Debug)]
pub struct File {
    pub declarations: Vec<Decl>,
    pub recovery: super::recovery::Recovery,
}

#[derive(Clone, Debug)]
pub struct Decl {
    pub span: Span,
    pub public: bool,
    pub attributes: Vec<Attribute>,
    pub kind: DeclKind,
}

#[derive(Clone, Debug)]
pub enum Attribute {
    Derive(Vec<String>),
    ReprC,
    MustUse,
}

#[derive(Clone, Debug)]
pub enum DeclKind {
    Import(Import),
    Const {
        name: String,
        ty: Option<Type>,
        value: Expr,
    },
    Struct {
        name: String,
        view: bool,
        generics: Vec<Generic>,
        fields: Vec<Field>,
        regions: Vec<Region>,
    },
    Enum {
        name: String,
        view: bool,
        generics: Vec<Generic>,
        variants: Vec<Variant>,
    },
    Trait {
        name: String,
        generics: Vec<Generic>,
        bounds: Vec<Type>,
        members: Vec<Decl>,
    },
    Impl {
        generics: Vec<Generic>,
        target: Type,
        trait_: Option<Type>,
        predicates: Vec<(Type, Vec<Type>)>,
        members: Vec<Decl>,
    },
    Type {
        name: String,
        generics: Vec<Generic>,
        bounds: Vec<Type>,
        value: Option<Type>,
    },
    Function(Box<Function>),
    Test {
        name: String,
        result: Option<Type>,
        body: Block,
    },
}

impl Decl {
    pub fn name(&self) -> Option<&str> {
        match &self.kind {
            DeclKind::Const { name, .. }
            | DeclKind::Struct { name, .. }
            | DeclKind::Enum { name, .. }
            | DeclKind::Trait { name, .. }
            | DeclKind::Type { name, .. } => Some(name),
            DeclKind::Function(function) => Some(&function.name),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Import {
    pub origin: ImportOrigin,
    pub path: Vec<String>,
    pub items: Vec<ImportItem>,
    pub alias: Option<String>,
}

#[derive(Clone, Debug)]
pub enum ImportOrigin {
    Named,
    Relative(usize),
    Quoted(String),
}

#[derive(Clone, Debug)]
pub enum ImportItem {
    Named { name: String, alias: Option<String> },
    Wildcard,
}

#[derive(Clone, Debug)]
pub struct Generic {
    pub name: String,
    pub constant: bool,
    pub pack: bool,
    pub bounds: Vec<Type>,
    pub default: Option<TypeArgument>,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub span: Span,
    pub public: bool,
    pub ty: Type,
}

#[derive(Clone, Debug)]
pub struct Region {
    pub name: String,
    pub public: bool,
    pub fields: Vec<String>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub name: String,
    pub span: Span,
    pub payload: VariantPayload,
}

#[derive(Clone, Debug)]
pub enum VariantPayload {
    Unit,
    Tuple(Vec<Type>),
    Record(Vec<Field>),
}

#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub flavor: FunctionFlavor,
    pub generics: Vec<Generic>,
    pub parameters: Vec<Parameter>,
    pub result_intent: Option<Intent>,
    pub result: Option<Type>,
    pub from: Option<ResultSources>,
    pub lends: Vec<LendingClause>,
    pub predicates: Vec<(Type, Vec<Type>)>,
    pub requires: Option<Expr>,
    pub body: Option<Block>,
}

/// Written additions only. The signature supplies the rest of the ceiling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AdditionalCapabilities {
    pub f64: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FunctionFlavor {
    Native {
        pure: bool,
        portable: Option<(AdditionalCapabilities, Span)>,
    },
    Via(String),
    Const,
    Accessor {
        always: bool,
    },
    Kernel((String, Span), AdditionalCapabilities),
    Unsafe,
    ExternC,
}

impl FunctionFlavor {
    pub const PLAIN: Self = Self::Native {
        pure: false,
        portable: None,
    };
}

#[derive(Clone, Debug)]
pub struct Parameter {
    pub span: Span,
    pub name: String,
    pub accesses: Vec<Access>,
    pub ty: Option<Type>,
    pub writeback_from: Vec<DependencyTerm>,
    pub lends: Vec<LendingClause>,
    pub default: Option<Expr>,
}

/// Absence requests elision. A present clause with no terms forbids scoped sources.
#[derive(Clone, Debug)]
pub struct ResultSources {
    pub span: Span,
    pub terms: Vec<DependencyTerm>,
}

/// Field-specific result sources on a nominal view struct result.
#[derive(Clone, Debug)]
pub struct FieldSources {
    pub span: Span,
    pub fields: Vec<ResultField>,
}

/// One field path and its `from` clause in a result field list.
#[derive(Clone, Debug)]
pub struct ResultField {
    pub span: Span,
    pub path: Vec<(String, Span)>,
    pub sources: ResultSources,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SourceKind {
    Broad,
    Value,
    Shape,
}

impl SourceKind {
    pub fn inherited(self) -> bool {
        self != Self::Broad
    }

    pub fn prefix(self) -> &'static str {
        match self {
            Self::Broad => "",
            Self::Value => "value ",
            Self::Shape => "shape ",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LendingClause {
    pub path: Vec<String>,
    pub growth: bool,
    pub terms: Vec<DependencyTerm>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct DependencyTerm {
    pub name: String,
    pub operation: Vec<String>,
    pub substitutions: Vec<(String, Vec<DependencyTerm>)>,
    pub kind: SourceKind,
    pub selector: Vec<DependencySelector>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum DependencySelector {
    /// Field name, or tuple index digits (resolved in the header).
    Field(String, Span),
    /// `[*]` — all elements of a checked array or span.
    Element(Span),
}

#[derive(Clone, Debug)]
pub struct Access {
    pub intent: Intent,
    pub regions: Vec<String>,
    pub writeback_from: Vec<DependencyTerm>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Intent {
    Read,
    Mut,
    Take,
}

#[derive(Clone, Debug)]
pub struct Type {
    pub span: Span,
    pub kind: TypeKind,
}

impl Type {
    /// A callback interface, with any guarantees on the environment.
    /// Function pointers have a different representation and no environment.
    pub(crate) fn callback_parts(&self) -> Option<(&Type, &[Type])> {
        let (inner, markers) = match &self.kind {
            TypeKind::CallableResult(inner, markers) => (inner.as_ref(), markers.as_slice()),
            _ => (self, &[][..]),
        };
        match inner.kind {
            TypeKind::Callable {
                mode:
                    None | Some("pure" | "mut" | "once" | "own" | "own mut" | "own once" | "pure own"),
                ..
            } => Some((inner, markers)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum TypeKind {
    BorrowedRange(Box<Type>),
    RangeView {
        mutable: bool,
        elem: Box<Type>,
    },
    Sourced(Box<Type>, ResultSources),
    FieldSourced(Box<Type>, FieldSources),
    Path(Vec<TypeSegment>),
    Tuple(Vec<Type>),
    Void,
    Never,
    Pack(Box<Type>),
    Projection {
        receiver: Box<Type>,
        trait_: Box<Type>,
        name: String,
    },
    Option(Box<Type>),
    /// Written only in a result header; ordinary Result types are paths.
    Fallible(Box<Type>, Box<Type>),
    Bound {
        mode: &'static str,
        bounds: Vec<Type>,
    },
    /// A grouped invocation signature and guarantees about its environment.
    CallableResult(Box<Type>, Vec<Type>),
    Callable {
        lends: Vec<LendingClause>,
        mode: Option<&'static str>,
        parameters: Vec<Parameter>,
        result: Box<Type>,
        from: Option<ResultSources>,
    },
}

#[derive(Clone, Debug)]
pub struct TypeSegment {
    pub name: String,
    pub arguments: Vec<TypeArgument>,
}

#[derive(Clone, Debug)]
pub enum TypeArgument {
    /// Unapplied path, interpreted only at a parameter of known kind.
    PathArg(Type),
    Type(Type),
    Constant(Expr),
    Named(String, Box<TypeArgument>),
}

#[derive(Clone, Debug)]
pub struct Block {
    pub span: Span,
    pub statements: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub span: Span,
    pub kind: StmtKind,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Import(Import),
    Binding {
        mutable: bool,
        pattern: Pattern,
        ty: Option<Type>,
        value: Expr,
        otherwise: Option<Block>,
    },
    Assign {
        op: &'static str,
        place: Expr,
        value: Expr,
    },
    Defer(Expr),
    Yield(Expr),
    Expression(Expr),
}

#[derive(Clone, Debug)]
pub struct Pattern {
    pub span: Span,
    pub kind: PatternKind,
}

#[derive(Clone, Debug)]
pub enum PatternKind {
    Wildcard,
    Path {
        contextual: bool,
        names: Vec<String>,
    },
    Literal(Literal),
    Negative(Literal),
    Range {
        inclusive: bool,
        start: Box<Pattern>,
        end: Box<Pattern>,
    },
    Tuple(Vec<Pattern>),
    Constructor(Box<Pattern>, Vec<Pattern>),
    Record(Box<Pattern>, Vec<(String, Pattern)>),
    Rest,
    Access(Intent, Box<Pattern>),
    Or(Vec<Pattern>),
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub span: Span,
    pub kind: ExprKind,
}

impl Expr {
    /// The member token rather than the qualified path. Synthesized paths
    /// can have a single source span shared by every segment.
    pub(crate) fn member_span(&self) -> Span {
        match &self.kind {
            ExprKind::Field(base, name) if base.span.end < self.span.end => Span {
                start: self.span.end - name.len() as u32,
                ..self.span
            },
            _ => self.span,
        }
    }
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    /// Zero-width hole in a discarded declaration, never a checked value.
    Missing,
    Literal(Literal),
    Interpolated(Vec<Interpolation>),
    Name(String),
    Group(Box<Expr>),
    Tuple(Vec<Expr>),
    Array(Vec<Expr>),
    Repeat(Box<Expr>, Box<Expr>),
    Block(Block),
    Record {
        constructor: Box<Expr>,
        fields: Vec<Argument>,
    },
    Case(String),
    Field(Box<Expr>, String),
    Index(Box<Expr>, Vec<Expr>),
    Specialize(Box<Expr>, Vec<TypeArgument>),
    Spread(Box<Expr>),
    Call(Box<Expr>, Vec<Argument>),
    Propagate(Box<Expr>),
    Unary(&'static str, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Range {
        inclusive: bool,
        start: Option<Box<Expr>>,
        end: Option<Box<Expr>>,
    },
    Catch {
        value: Box<Expr>,
        handler: Box<Arm>,
    },
    With {
        pattern: Box<Pattern>,
        source: Box<Expr>,
        body: Block,
    },
    If {
        condition: Box<Condition>,
        body: Block,
        otherwise: Option<Box<Expr>>,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<Arm>,
    },
    For {
        label: Option<String>,
        head: Box<ForHead>,
        body: Block,
    },
    Transfer {
        kind: &'static str,
        label: Option<String>,
        value: Option<Box<Expr>>,
    },
    Closure {
        captures: Option<Vec<String>>,
        mode: Option<&'static str>,
        parameters: Vec<ClosureParam>,
        result: Option<Type>,
        body: Box<Expr>,
    },
    Unsafe(Block),
    Scope {
        name: Option<String>,
        options: Vec<Argument>,
        body: Block,
    },
    Comptime(Box<Expr>),
}

#[derive(Clone, Debug)]
pub enum ForHead {
    Repeat,
    Condition(Condition),
    In(Pattern, Expr),
}

#[derive(Clone, Debug)]
pub enum Interpolation {
    Text(String),
    Expression(Expr),
}

#[derive(Clone, Debug)]
pub enum Condition {
    Value(Expr),
    Let(Pattern, Expr),
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub pattern: Pattern,
    pub guard: Option<Expr>,
    pub body: Expr,
}

#[derive(Clone, Debug)]
pub struct Argument {
    pub name: Option<String>,
    pub value: Expr,
}

#[derive(Clone, Debug)]
pub struct ClosureParam {
    pub name: String,
    pub intent: Option<Intent>,
    pub ty: Option<Type>,
}

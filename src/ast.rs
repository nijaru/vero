use crate::source::{Diagnostic, Result, Span};
use std::cell::OnceCell;

#[derive(Clone, Debug)]
pub struct OriginExpr {
    pub name: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct GenericBound {
    pub subject: TypeArg,
    pub requirement: TypeArg,
    pub callable_access: Option<CallableAccess>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallableAccess {
    Shared,
    Exclusive,
}

#[derive(Clone, Debug)]
pub struct Invocation {
    pub origins: Vec<OriginExpr>,
    pub bounds: Vec<GenericBound>,
}

#[derive(Clone, Debug)]
pub struct TypeExpr {
    pub kind: TypeExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeExprKind {
    Tuple(Vec<TypeExpr>),
    FunctionPointer {
        invocation: Option<Invocation>,
        params: Vec<TypeExpr>,
        result: Box<TypeExpr>,
    },
    Named {
        path: Vec<String>,
        args: Option<Vec<TypeArg>>,
    },
    Reference {
        origin: Option<OriginExpr>,
        exclusive: bool,
        referent: Box<TypeExpr>,
    },
    Projection {
        subject: Box<TypeExpr>,
        contract: Box<TypeExpr>,
        member: String,
    },
}

#[derive(Clone, Debug)]
pub enum TypeArg {
    Type(TypeExpr),
    Origin(OriginExpr),
    ConstInteger(IntegerBound),
}

impl TypeArg {
    pub fn span(&self) -> Span {
        match self {
            Self::Type(ty) => ty.span,
            Self::Origin(origin) => origin.span,
            Self::ConstInteger(integer) => integer.span,
        }
    }

    #[cfg(test)]
    pub fn origin(&self) -> crate::source::Result<&OriginExpr> {
        match self {
            Self::Origin(origin) => Ok(origin),
            Self::Type(ty) => Err(crate::source::Diagnostic::new(
                ty.span,
                "T001",
                "expected an origin argument",
            )),
            Self::ConstInteger(integer) => Err(crate::source::Diagnostic::new(
                integer.span,
                "T001",
                "expected an origin argument",
            )),
        }
    }
}

/// Brackets are syntactically neutral. Declaration lookup, not parsing, chooses
/// application versus indexing. Reification is cached separately from inference.
#[derive(Clone, Debug, Default)]
pub struct BracketArgs {
    pub terms: Vec<BracketArg>,
    types: OnceCell<Option<Vec<TypeArg>>>,
}

#[derive(Clone, Debug)]
pub enum BracketArg {
    Origin(OriginExpr),
    Term(Expr),
}

impl BracketArgs {
    pub fn new(terms: Vec<BracketArg>) -> Self {
        Self {
            terms,
            types: OnceCell::new(),
        }
    }

    pub fn types(&self) -> Option<&[TypeArg]> {
        self.types
            .get_or_init(|| {
                self.terms
                    .iter()
                    .map(|arg| match arg {
                        BracketArg::Origin(origin) => Some(TypeArg::Origin(origin.clone())),
                        BracketArg::Term(term) => Some(TypeArg::Type(term.type_form()?)),
                    })
                    .collect()
            })
            .as_deref()
    }

    pub fn application(&self, span: Span) -> Result<&[TypeArg]> {
        self.types().ok_or_else(|| {
            Diagnostic::new(
                span,
                "T001",
                "expected a type or origin argument, not a runtime expression",
            )
        })
    }
}

#[derive(Clone, Debug)]
pub struct Module {
    pub imports: Vec<Import>,
    pub declarations: Vec<Decl>,
}

// Not a source identifier. Only the parser can introduce this import.
pub(crate) const ITERATION_MODULE: &str = "$iteration";
pub(crate) const DERIVE_DEBUG_MODULE: &str = "$derive_debug";

#[derive(Clone, Debug)]
pub struct Import {
    pub path: ImportPath,
    pub alias: Option<String>,
    pub span: Span,
    pub statement_start: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportPath {
    File(String),
    Standard(Vec<String>),
    Dependency(String),
    Member {
        module: String,
        member: String,
        public: bool,
    },
}

#[derive(Clone, Debug)]
pub enum Decl {
    Alias {
        name: String,
        public: bool,
        parameters: Vec<TypeArg>,
        bounds: Vec<GenericBound>,
        ty: TypeExpr,
        span: Span,
    },
    Record {
        name: String,
        public: bool,
        must_use: bool,
        copy: bool,
        debug: Option<Span>,
        parameters: Vec<TypeArg>,
        bounds: Vec<GenericBound>,
        fields: Vec<Field>,
        span: Span,
    },
    Enum {
        name: String,
        public: bool,
        must_use: bool,
        copy: bool,
        debug: Option<Span>,
        parameters: Vec<TypeArg>,
        bounds: Vec<GenericBound>,
        variants: Vec<Variant>,
        span: Span,
    },
    Function(Function),
    Trait {
        name: String,
        public: bool,
        parameters: Vec<TypeArg>,
        bounds: Vec<GenericBound>,
        associated: Vec<AssociatedType>,
        methods: Vec<FunctionHeader>,
        span: Span,
    },
    Implementation {
        kind: ImplementationKind,
        parameters: Vec<TypeArg>,
        bounds: Vec<GenericBound>,
        ty: TypeExpr,
        functions: Vec<Function>,
        span: Span,
    },
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub public: bool,
    pub ty: TypeExpr,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub name: String,
    pub payload: VariantPayload,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum VariantPayload {
    Unit,
    Positional(TypeExpr),
    Named(Vec<Field>),
}

#[derive(Clone, Debug)]
pub enum ImplementationKind {
    Inherent,
    Drop,
    Trait {
        contract: TypeExpr,
        associated: Vec<AssociatedType>,
    },
}

#[derive(Clone, Debug)]
pub struct AssociatedType {
    pub name: String,
    pub value: Option<TypeExpr>,
    pub bound: Option<AssociatedBound>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct AssociatedBound {
    pub trait_path: Vec<String>,
    pub equalities: Vec<(String, TypeExpr, Span)>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub header: FunctionHeader,
    pub body: Block,
}

impl std::ops::Deref for Function {
    type Target = FunctionHeader;

    fn deref(&self) -> &Self::Target {
        &self.header
    }
}

#[derive(Clone, Debug)]
pub struct FunctionHeader {
    pub name: String,
    pub public: bool,
    pub parameters: Vec<TypeArg>,
    pub bounds: Vec<GenericBound>,
    pub params: Vec<Param>,
    pub result: Option<TypeExpr>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub mutable: bool,
    /// Absent only when the parameter type is inherited in an implementation.
    pub ty: Option<TypeExpr>,
    pub default: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub statements: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Let {
        name: String,
        mutable: bool,
        annotation: Option<TypeExpr>,
        value: Expr,
    },
    Destructure {
        pattern: BindingPattern,
        mutable: bool,
        annotation: Option<TypeExpr>,
        value: Expr,
        otherwise: Option<Block>,
    },
    Assign {
        operator: Option<Binary>,
        target: Expr,
        value: Expr,
    },
    Return(Expr),
    Break {
        label: Option<OriginExpr>,
        value: Option<Expr>,
    },
    Continue {
        label: Option<OriginExpr>,
    },
    While {
        label: Option<OriginExpr>,
        condition: Expr,
        body: Block,
    },
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub struct BindingPattern {
    pub kind: BindingPatternKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum BindingPatternKind {
    Tuple(Vec<BindingPattern>),
    Alternatives(Vec<BindingPattern>),
    Bool(bool),
    Integer(IntegerPattern),
    Name {
        name: String,
        mutable: bool,
    },
    Record(RecordPattern),
    Constructor {
        path: ConstructorPath,
        payload: Option<Box<BindingPattern>>,
    },
}

#[derive(Clone, Debug)]
pub enum ConstructorPath {
    Qualified(Box<Expr>),
    Contextual(String),
}

#[derive(Clone, Debug)]
pub struct RecordPattern {
    pub path: Box<Expr>,
    pub fields: Vec<RecordPatternField>,
}

#[derive(Clone, Debug)]
pub enum RecordPatternField {
    Field {
        name: String,
        pattern: BindingPattern,
        span: Span,
    },
    Remainder(Span),
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Closure {
    pub captures: Vec<Capture>,
    pub function: Function,
}

#[derive(Clone, Debug)]
pub struct Capture {
    pub name: String,
    pub name_span: Span,
    pub initializer: Expr,
    pub mode: CaptureMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureMode {
    Snapshot,
    State,
    Shared,
    Exclusive,
}

impl CaptureMode {
    pub fn borrowed(self) -> bool {
        matches!(self, Self::Shared | Self::Exclusive)
    }

    pub fn writable(self) -> bool {
        matches!(self, Self::State | Self::Exclusive)
    }
}

pub struct Application<'a> {
    pub prefix: usize,
    pub arguments: &'a [TypeArg],
}

pub struct ValuePath<'a> {
    pub names: Vec<String>,
    pub applications: Vec<Application<'a>>,
}

impl<'a> ValuePath<'a> {
    pub fn arguments(
        &self,
        prefix: usize,
        span: Span,
    ) -> crate::source::Result<Option<&'a [TypeArg]>> {
        self.check_applications(&[prefix], span)?;
        Ok(self.arguments_for(prefix))
    }

    pub fn check_applications(&self, prefixes: &[usize], span: Span) -> crate::source::Result<()> {
        if self
            .applications
            .iter()
            .any(|application| !prefixes.contains(&application.prefix))
        {
            return Err(crate::source::Diagnostic::new(
                span,
                "T001",
                "application arguments must follow the declaration name",
            ));
        }
        Ok(())
    }

    pub fn arguments_for(&self, prefix: usize) -> Option<&'a [TypeArg]> {
        self.applications
            .iter()
            .find(|application| application.prefix == prefix)
            .map(|application| application.arguments)
    }
}

impl Expr {
    pub fn type_form(&self) -> Option<TypeExpr> {
        let kind = match &self.kind {
            ExprKind::TypeForm(ty) => return Some(ty.clone()),
            ExprKind::Unit => TypeExprKind::Tuple(vec![]),
            ExprKind::Tuple(items) => {
                TypeExprKind::Tuple(items.iter().map(Expr::type_form).collect::<Option<_>>()?)
            }
            ExprKind::Bracket { base, arguments } if matches!(&base.kind, ExprKind::Name(name) if name == "Array") =>
            {
                let args = arguments
                    .terms
                    .iter()
                    .map(|argument| match argument {
                        BracketArg::Term(term) => term
                            .integer_bound()
                            .map(TypeArg::ConstInteger)
                            .or_else(|| term.type_form().map(TypeArg::Type)),
                        BracketArg::Origin(origin) => Some(TypeArg::Origin(origin.clone())),
                    })
                    .collect::<Option<_>>()?;
                TypeExprKind::Named {
                    path: vec!["Array".into()],
                    args: Some(args),
                }
            }
            ExprKind::Borrow { exclusive, place } => TypeExprKind::Reference {
                origin: None,
                exclusive: *exclusive,
                referent: Box::new(place.type_form()?),
            },
            _ => {
                let path = self.path()?;
                // Named types have one terminal application, never an applied
                // declaration prefix silently flattened into a different type.
                if path
                    .applications
                    .iter()
                    .any(|a| a.prefix != path.names.len())
                {
                    return None;
                }
                TypeExprKind::Named {
                    args: path
                        .arguments_for(path.names.len())
                        .map(<[TypeArg]>::to_vec),
                    path: path.names,
                }
            }
        };
        Some(TypeExpr {
            kind,
            span: self.span,
        })
    }

    fn integer_bound(&self) -> Option<IntegerBound> {
        let (value, negative) = match &self.kind {
            ExprKind::Unary(Unary::Neg, value) => (value.as_ref(), true),
            _ => (self, false),
        };
        let ExprKind::Number(literal) = &value.kind else {
            return None;
        };
        (literal.kind == NumberKind::Integer).then(|| IntegerBound {
            literal: literal.clone(),
            negative,
            span: self.span,
        })
    }

    pub fn path(&self) -> Option<ValuePath<'_>> {
        match &self.kind {
            ExprKind::Name(name) => Some(ValuePath {
                names: vec![name.clone()],
                applications: vec![],
            }),
            ExprKind::Field(base, name) if !name.bytes().all(|byte| byte.is_ascii_digit()) => {
                let mut path = base.path()?;
                path.names.push(name.clone());
                Some(path)
            }
            ExprKind::Bracket { base, arguments } => {
                let mut path = base.path()?;
                if path
                    .applications
                    .iter()
                    .any(|application| application.prefix == path.names.len())
                {
                    return None;
                }
                path.applications.push(Application {
                    prefix: path.names.len(),
                    arguments: arguments.types()?,
                });
                Some(path)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberKind {
    Integer,
    Float,
    Byte,
}

#[derive(Clone, Debug)]
pub struct NumberLiteral {
    pub kind: NumberKind,
    pub(crate) suffix: Option<crate::ir::NumericType>,
    pub digits: String,
    pub radix: u32,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Tuple(Vec<Expr>),
    Array(Vec<Expr>),
    RepeatArray {
        value: Box<Expr>,
        length: IntegerBound,
    },
    Number(NumberLiteral),
    Bool(bool),
    Bytes(Vec<u8>),
    Text(Vec<u8>),
    Unit,
    Name(String),
    ContextualCase(String),
    Move(Box<Expr>),
    Borrow {
        exclusive: bool,
        place: Box<Expr>,
    },
    Deref(Box<Expr>),
    Unary(Unary, Box<Expr>),
    Binary(Binary, Box<Expr>, Box<Expr>),
    Pipe {
        input: std::rc::Rc<Expr>,
        stage: Box<Expr>,
        slot: Span,
    },
    Field(Box<Expr>, String),
    Bracket {
        base: Box<Expr>,
        arguments: BracketArgs,
    },
    Closure(Box<Closure>),
    // Unambiguous reference-origin and function-pointer signature syntax only.
    TypeForm(TypeExpr),
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
        labels: Vec<(usize, String, Span)>,
    },
    Record {
        path: Box<Expr>,
        fields: Vec<(String, Expr)>,
    },
    Try(Box<Expr>),
    If {
        condition: Box<Expr>,
        then_block: Block,
        else_block: Option<Block>,
    },
    Match {
        value: Box<Expr>,
        arms: Vec<Arm>,
        style: MatchStyle,
    },
    Loop {
        label: Option<OriginExpr>,
        body: Block,
        statement: Option<LoopStatement>,
    },
    // Elaborated lexical scope containing a cursor local and ordinary loop.
    For(Block),
    Block(Block),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopStatement {
    While,
    For,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchStyle {
    Arms,
    Catch,
    IfLet { has_else: bool },
    WhileLet,
    For,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unary {
    Neg,
    Not,
    BitNot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binary {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Shl,
    Shr,
    BitAnd,
    BitXor,
    BitOr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl Binary {
    pub fn is_comparison(self) -> bool {
        matches!(
            self,
            Self::Eq | Self::Ne | Self::Lt | Self::Le | Self::Gt | Self::Ge
        )
    }
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub pattern: Pattern,
    pub guard: Option<Expr>,
    pub body: Block,
}

#[derive(Clone, Debug)]
pub struct Pattern {
    pub kind: PatternKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum PatternKind {
    Tuple(Vec<BindingPattern>),
    Alternatives(Vec<Pattern>),
    Record(RecordPattern),
    Constructor {
        path: ConstructorPath,
        payload: Option<BindingPattern>,
    },
    Wildcard,
    Binding {
        name: String,
        mutable: bool,
    },
    Bool(bool),
    Integer(IntegerPattern),
}

#[derive(Clone, Debug)]
pub struct IntegerPattern {
    pub low: IntegerBound,
    pub high: Option<IntegerBound>,
}

impl IntegerPattern {
    pub fn span(&self) -> Span {
        self.high
            .as_ref()
            .map_or(self.low.span, |high| self.low.span.join(high.span))
    }
}

#[derive(Clone, Debug)]
pub struct IntegerBound {
    pub literal: NumberLiteral,
    pub negative: bool,
    pub span: Span,
}

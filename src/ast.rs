use crate::source::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Read,
    Mut,
    Take,
}

#[derive(Clone, Debug)]
pub struct OriginExpr {
    pub name: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct OriginBound {
    pub longer: OriginExpr,
    pub shorter: OriginExpr,
}

#[derive(Clone, Debug)]
pub struct TypeExpr {
    pub kind: TypeExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeExprKind {
    Named {
        path: Vec<String>,
        args: Vec<TypeArg>,
    },
    Reference {
        origin: Option<OriginExpr>,
        exclusive: bool,
        referent: Box<TypeExpr>,
    },
}

#[derive(Clone, Debug)]
pub enum TypeArg {
    Type(TypeExpr),
    Origin(OriginExpr),
}

#[derive(Clone, Debug)]
pub struct Module {
    pub imports: Vec<Import>,
    pub declarations: Vec<Decl>,
}

#[derive(Clone, Debug)]
pub struct Import {
    pub path: String,
    pub alias: Option<String>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Decl {
    Alias {
        name: String,
        public: bool,
        origins: Vec<OriginExpr>,
        bounds: Vec<OriginBound>,
        ty: TypeExpr,
        span: Span,
    },
    Record {
        name: String,
        public: bool,
        origins: Vec<OriginExpr>,
        bounds: Vec<OriginBound>,
        fields: Vec<Field>,
        span: Span,
    },
    Enum {
        name: String,
        public: bool,
        origins: Vec<OriginExpr>,
        bounds: Vec<OriginBound>,
        variants: Vec<Variant>,
        span: Span,
    },
    Function(Function),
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
    pub payload: Option<TypeExpr>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub public: bool,
    pub origins: Vec<OriginExpr>,
    pub bounds: Vec<OriginBound>,
    pub params: Vec<Param>,
    pub result: TypeExpr,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub mode: Mode,
    pub mutable: bool,
    pub ty: TypeExpr,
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
        path: Vec<String>,
        fields: Vec<FieldBinding>,
        mutable: bool,
        value: Expr,
    },
    Assign {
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
pub struct FieldBinding {
    pub field: String,
    pub binding: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct IntegerLiteral {
    pub digits: String,
    pub radix: u32,
    pub negative: bool,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Int(IntegerLiteral),
    Bool(bool),
    Bytes(Vec<u8>),
    Unit,
    Name(String),
    Move(Box<Expr>),
    Borrow {
        exclusive: bool,
        place: Box<Expr>,
    },
    Deref(Box<Expr>),
    Unary(Unary, Box<Expr>),
    Binary(Binary, Box<Expr>, Box<Expr>),
    Field(Box<Expr>, String),
    Call {
        callee: Box<Expr>,
        origins: Option<Vec<OriginExpr>>,
        args: Vec<Expr>,
    },
    Record {
        path: Vec<String>,
        fields: Vec<(String, Expr)>,
    },
    Try(Box<Expr>),
    If {
        condition: Box<Expr>,
        then_block: Block,
        else_block: Option<Block>,
    },
    Match {
        mode: MatchMode,
        value: Box<Expr>,
        arms: Vec<Arm>,
    },
    Loop {
        label: Option<OriginExpr>,
        body: Block,
    },
    Block(Block),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchMode {
    Read,
    Move,
    Mut,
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
    pub body: Block,
}

#[derive(Clone, Debug)]
pub struct Pattern {
    pub path: Vec<String>,
    pub binding: Option<String>,
    pub span: Span,
}

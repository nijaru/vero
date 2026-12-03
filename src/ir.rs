pub(crate) mod borrowing;
mod builtin_enums;
pub(crate) use builtin_enums::{BuiltinEnum, BuiltinVariant};
pub(crate) mod capabilities;
pub(crate) mod cleanup;
mod floats;
mod function_pointers;
pub(crate) use floats::FloatType;
pub(crate) use function_pointers::PointerContract;
pub(crate) mod incoming;
mod inhabitation;
pub(crate) mod instances;
mod integers;
pub(crate) use integers::IntegerType;
pub(crate) mod loans;
pub(crate) mod origins;
pub(crate) mod parameters;
mod presence;
mod properties;
pub(crate) mod traits;
mod type_names;
pub(crate) use type_names::TypeSpelling;

use crate::ast::{Binary, Unary};
use crate::source::Span;
use loans::Access;
use origins::{Origin, Owner};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum TypeVariable {
    TypeArgument(Span, usize),
    Call(Span, usize),
    Result(Span, bool),
    Expression(Span),
    Input(Span),
    Pattern(Span, usize),
    Payload(Span),
    Case(Span),
}

impl TypeVariable {
    pub fn span(self) -> Span {
        match self {
            Self::Result(span, _)
            | Self::Expression(span)
            | Self::Input(span)
            | Self::Pattern(span, _)
            | Self::Payload(span)
            | Self::Case(span)
            | Self::TypeArgument(span, _)
            | Self::Call(span, _) => span,
        }
    }

    pub fn component(self) -> bool {
        matches!(
            self,
            Self::Result(..) | Self::TypeArgument(..) | Self::Call(..) | Self::Payload(_)
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Ty {
    Unit,
    Never,
    Integer(IntegerType),
    Float(FloatType),
    NumericVariable(Span),
    TypeVariable(TypeVariable),
    Parameter(parameters::TypeParameter),
    Bool,
    Bytes,
    TextBacking,
    ByteView(Origin),
    TextView(Origin),
    Reference {
        origin: Origin,
        access: Access,
        referent: Box<Ty>,
    },
    BuiltinEnum(BuiltinEnum),
    FunctionPointer(Box<PointerContract>),
    List(Box<Ty>),
    Slice(Box<Ty>),
    Array(Box<Ty>, usize),
    Result(Box<Ty>, Box<Ty>),
    Tuple(Vec<Ty>),
    Record(usize, Vec<parameters::Argument>),
    Enum(usize, Vec<parameters::Argument>),
}

#[derive(Clone, Debug)]
pub(crate) struct Record {
    pub module: usize,
    pub name: String,
    pub parameters: parameters::Parameters,
    pub bounds: origins::Bounds,
    pub type_requirements: Vec<parameters::TypeRequirement>,
    pub fields: Vec<Field>,
    pub marker: bool,
    pub copy_marker: bool,
    pub destructor: Option<usize>,
    pub inhabited: bool,
    pub copyable: bool,
    pub needs_drop: bool,
    pub has_drop_hook: bool,
    pub contains_borrow: bool,
    pub must_use: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Field {
    pub name: String,
    pub ty: Ty,
    pub public: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Enum {
    pub module: usize,
    pub name: String,
    pub parameters: parameters::Parameters,
    pub bounds: origins::Bounds,
    pub type_requirements: Vec<parameters::TypeRequirement>,
    pub variants: Vec<(String, Option<Ty>)>,
    // Named products share tuple layout, transfer and cleanup. Their labels
    // are checked at the source boundary and do not add another runtime type.
    pub named_fields: std::collections::BTreeMap<usize, Vec<String>>,
    pub marker: bool,
    pub copy_marker: bool,
    pub destructor: Option<usize>,
    pub inhabited: bool,
    pub copyable: bool,
    pub needs_drop: bool,
    pub has_drop_hook: bool,
    pub contains_borrow: bool,
    pub must_use: bool,
}

// Resolved during checking, never reclassified by native lowering. Taking
// always passes an owned value; its concrete Copy/affine representation affects
// cleanup, not whether caller storage is borrowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Passing {
    Shared,
    Exclusive,
    Take,
}

impl Passing {
    pub fn borrowed(self) -> bool {
        matches!(self, Self::Shared | Self::Exclusive)
    }
}

// Acquisition is an explicit Copy/Move/value expression before preparation.
// Neither instance substitution nor emission may choose it from a passing mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OperandStorage {
    Owned,
    // Capture only address bits during preparation; deliver the owned exclusive
    // descriptor after the checked whole-boundary activation.
    ReservedReference { adjusted: bool },
}

pub(crate) struct PreparedOperand {
    pub value: Expr,
    pub storage: OperandStorage,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum ScalarDefault {
    Int(u64),
    Float(u64),
    Bool(bool),
}

impl ScalarDefault {
    pub(crate) fn expression_kind(self) -> ExprKind {
        match self {
            Self::Int(bits) => ExprKind::Int(bits),
            Self::Float(bits) => ExprKind::Float(bits),
            Self::Bool(value) => ExprKind::Bool(value),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum ParameterDefault {
    Scalar(ScalarDefault),
    View(Vec<u8>),
}

#[derive(Clone, Debug)]
pub(crate) struct Param {
    pub name: String,
    pub mutable: bool,
    pub ty: Ty,
    pub default: Option<ParameterDefault>,
}

#[derive(Clone, Debug)]
pub(crate) struct Signature {
    pub implementation: Option<usize>,
    // A nested function literal can name Self and its equations without
    // being a member, or inheriting receiver and destructor privileges.
    pub lexical_implementation: Option<usize>,
    // Only a compiler-declared primitive may expose this operation's effect.
    pub list_operation: Option<ListOperation>,
    pub name: String,
    // Written slots retain declaration order; origins also include inherited
    // and elided binders, which are never additional explicit call slots.
    pub parameters: parameters::Parameters,
    pub type_requirements: Vec<parameters::TypeRequirement>,
    pub bounds: origins::Bounds,
    pub params: Vec<Param>,
    pub result: Ty,
}

impl Signature {
    pub fn implementation_scope(&self) -> Option<usize> {
        self.implementation.or(self.lexical_implementation)
    }

    pub fn pointer(contract: &PointerContract) -> Self {
        Self {
            implementation: None,
            lexical_implementation: None,
            list_operation: None,
            name: "function pointer".into(),
            parameters: parameters::Parameters {
                origins: vec![String::new(); contract.origin_count],
                ..Default::default()
            },
            type_requirements: contract.type_requirements.clone(),
            bounds: contract.bounds.clone(),
            params: contract
                .params
                .iter()
                .map(|ty| Param {
                    name: String::new(),
                    mutable: false,
                    ty: ty.clone(),
                    default: None,
                })
                .collect(),
            result: contract.result.clone(),
        }
    }
}

pub(crate) struct Implementation {
    pub associated_types: Option<std::collections::BTreeMap<String, Ty>>,
    pub parameters: parameters::Parameters,
    pub type_requirements: Vec<parameters::TypeRequirement>,
    pub bounds: origins::Bounds,
    pub ty: Ty,
}

pub(crate) struct Entry {
    pub function: usize,
    pub output: EntryOutput,
}

#[derive(Clone, Copy)]
pub(crate) enum EntrySuccess {
    Unit,
    Integer,
}

pub(crate) enum EntryOutput {
    Success(EntrySuccess),
    Result {
        success: EntrySuccess,
        error: EntryError,
    },
}

pub(crate) struct EntryError {
    pub name: String,
    // None for non-enums; an empty enum has Some([]), not a scalar report.
    pub variants: Option<Vec<String>>,
}

pub struct CheckedProgram {
    pub(crate) implementations: Vec<Implementation>,
    pub(crate) alias_parameters: Vec<parameters::Parameters>,
    pub(crate) records: Vec<Record>,
    pub(crate) enums: Vec<Enum>,
    pub(crate) signatures: Vec<Signature>,
    pub(crate) trait_signatures: Vec<Signature>,
    pub(crate) traits: traits::Traits,
    pub(crate) functions: Vec<Function>,
    pub(crate) entry: Option<Entry>,
    pub(crate) warnings: Vec<crate::source::Diagnostic>,
}

impl CheckedProgram {
    pub fn warnings(&self) -> &[crate::source::Diagnostic] {
        &self.warnings
    }

    pub(crate) fn destructor(&self, ty: &Ty) -> Option<usize> {
        match ty {
            Ty::Parameter(_) => None,
            Ty::Record(id, _) => self.records[*id].destructor,
            Ty::Enum(id, _) => self.enums[*id].destructor,
            _ => None,
        }
    }

    pub(crate) fn implementation_target(&self, function: usize) -> Option<Ty> {
        let id = self.signatures[function].implementation?;
        Some(self.implementations[id].ty.substitute_parameters(
            &|origin| origin.reparent(Owner::Implementation(id), Owner::Function(function)),
            &|parameter| match parameter.owner {
                Owner::Implementation(owner) if owner == id => {
                    Ty::Parameter(parameters::TypeParameter {
                        owner: Owner::Function(function),
                        index: parameter.index,
                    })
                }
                _ => Ty::Parameter(parameter),
            },
        ))
    }

    pub(crate) fn copyable(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Tuple(items) => items.iter().all(|item| self.copyable(item)),
            Ty::Array(item, count) => *count == 0 || self.copyable(item),
            Ty::Bytes | Ty::TextBacking | Ty::List(_) | Ty::Slice(_) => false,
            Ty::TypeVariable(_) => unreachable!("copyability follows component resolution"),
            Ty::Parameter(parameter) => self.parameter_copyable(*parameter),
            Ty::Reference { access, .. } => *access == Access::Shared,
            Ty::Record(..) | Ty::Enum(..) => self.generic_properties(ty).copyable,
            Ty::Result(ok, error) => self.copyable(ok) && self.copyable(error),
            _ => true,
        }
    }

    pub(crate) fn must_use(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Parameter(_) => false,
            Ty::List(_) => false,
            Ty::Result(..) => true,
            Ty::Record(..) | Ty::Enum(..) => self.generic_properties(ty).must_use,
            _ => false,
        }
    }

    pub(crate) fn contains_borrow(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Tuple(items) => items.iter().any(|item| self.contains_borrow(item)),
            Ty::Array(item, count) => *count != 0 && self.contains_borrow(item),
            Ty::Parameter(_) => true,
            Ty::ByteView(_) | Ty::TextView(_) | Ty::Reference { .. } => true,
            Ty::List(item) | Ty::Slice(item) => self.contains_borrow(item),
            Ty::Result(ok, error) => self.contains_borrow(ok) || self.contains_borrow(error),
            Ty::Record(..) | Ty::Enum(..) => self.generic_properties(ty).contains_borrow,
            _ => false,
        }
    }

    pub(crate) fn needs_drop(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Tuple(items) => items.iter().any(|item| self.needs_drop(item)),
            Ty::Array(item, count) => *count != 0 && self.needs_drop(item),
            Ty::Parameter(parameter) => !self.parameter_copyable(*parameter),
            Ty::Bytes | Ty::TextBacking | Ty::List(_) => true,
            Ty::Record(..) | Ty::Enum(..) => self.generic_properties(ty).needs_drop,
            Ty::Result(ok, error) => self.needs_drop(ok) || self.needs_drop(error),
            _ => false,
        }
    }

    // Transitive owned hooks, unlike builtin cleanup or borrowed referents.
    pub(crate) fn has_drop_hook(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Tuple(items) => items.iter().any(|item| self.has_drop_hook(item)),
            Ty::Array(item, count) => *count != 0 && self.has_drop_hook(item),
            Ty::Parameter(parameter) => !self.parameter_copyable(*parameter),
            Ty::Record(..) | Ty::Enum(..) => self.generic_properties(ty).has_drop_hook,
            Ty::List(item) => self.has_drop_hook(item),
            Ty::Result(ok, error) => self.has_drop_hook(ok) || self.has_drop_hook(error),
            _ => false,
        }
    }

    pub(crate) fn origin_labels(&self, owner: Owner) -> &[String] {
        match owner {
            Owner::Alias(id) => &self.alias_parameters[id].origins,
            Owner::Implementation(id) => &self.implementations[id].parameters.origins,
            Owner::Function(id) => &self.signatures[id].parameters.origins,
            Owner::TraitMethod(id) => &self.trait_signatures[id].parameters.origins,
            Owner::Record(id) => &self.records[id].parameters.origins,
            Owner::Enum(id) => &self.enums[id].parameters.origins,
            Owner::Invocation(_) => unreachable!("invocation labels belong to elaboration scope"),
        }
    }

    pub(crate) fn parameters(&self, owner: Owner) -> &parameters::Parameters {
        match owner {
            Owner::Alias(id) => &self.alias_parameters[id],
            Owner::Record(id) => &self.records[id].parameters,
            Owner::Enum(id) => &self.enums[id].parameters,
            Owner::Function(id) => &self.signatures[id].parameters,
            Owner::TraitMethod(id) => &self.trait_signatures[id].parameters,
            Owner::Implementation(id) => &self.implementations[id].parameters,
            Owner::Invocation(_) => {
                unreachable!("invocation parameters belong to elaboration scope")
            }
        }
    }

    pub(crate) fn instantiate(&self, ty: &Ty, owner: Owner, args: &[parameters::Argument]) -> Ty {
        parameters::Substitution::new(owner, self.parameters(owner), args).ty(ty)
    }

    pub(crate) fn product_len(&self, ty: &Ty) -> Option<usize> {
        match ty {
            Ty::Tuple(items) => Some(items.len()),
            Ty::Record(id, _) => Some(self.records[*id].fields.len()),
            _ => None,
        }
    }

    pub(crate) fn field_type(&self, ty: &Ty, field: usize) -> Ty {
        if let Ty::Array(item, len) = ty {
            assert!(field < *len);
            return *item.clone();
        }
        if let Ty::Tuple(items) = ty {
            return items[field].clone();
        }
        let Ty::Record(id, args) = ty else {
            unreachable!("checked product field");
        };
        self.instantiate(
            &self.records[*id].fields[field].ty,
            Owner::Record(*id),
            args,
        )
    }

    pub(crate) fn variant_type(&self, ty: &Ty, variant: usize) -> Option<Ty> {
        let Ty::Enum(id, args) = ty else {
            unreachable!("checked enum variant");
        };
        self.enums[*id].variants[variant]
            .1
            .as_ref()
            .map(|ty| self.instantiate(ty, Owner::Enum(*id), args))
    }

    pub(crate) fn variant_tags(&self, ty: &Ty) -> Vec<Tag> {
        match ty {
            Ty::Result(..) => vec![Tag::Ok, Tag::Err],
            Ty::Enum(id, _) => (0..self.enums[*id].variants.len())
                .map(|variant| Tag::Variant { id: *id, variant })
                .collect(),
            Ty::BuiltinEnum(kind) => kind.variants().iter().copied().map(Tag::Builtin).collect(),
            _ => unreachable!("checked sum type"),
        }
    }

    pub(crate) fn variant_fields(&self, tag: Tag) -> Option<&[String]> {
        let Tag::Variant { id, variant } = tag else {
            return None;
        };
        self.enums[id].named_fields.get(&variant).map(Vec::as_slice)
    }

    pub(crate) fn payload_type(&self, ty: &Ty, tag: Tag) -> Option<Ty> {
        match (ty, tag) {
            (Ty::Result(ok, _), Tag::Ok) => Some(*ok.clone()),
            (Ty::Result(_, error), Tag::Err) => Some(*error.clone()),
            (Ty::Enum(id, _), Tag::Variant { id: owner, variant }) if *id == owner => {
                self.variant_type(ty, variant)
            }
            (Ty::BuiltinEnum(kind), Tag::Builtin(variant)) if *kind == variant.owner() => {
                variant.payload()
            }
            _ => unreachable!("checked variant belongs to sum"),
        }
    }

    pub(crate) fn application_bounds(&self, ty: &Ty) -> Vec<(Origin, Origin)> {
        let (owner, args, bounds) = match ty {
            Ty::Record(id, args) => (Owner::Record(*id), args, &self.records[*id].bounds),
            Ty::Enum(id, args) => (Owner::Enum(*id), args, &self.enums[*id].bounds),
            _ => return vec![],
        };
        let substitution = parameters::Substitution::new(owner, self.parameters(owner), args);
        bounds
            .iter()
            .map(|(longer, shorter)| (substitution.origin(longer), substitution.origin(shorter)))
            .collect()
    }

    pub(crate) fn application_type_requirements(
        &self,
        ty: &Ty,
    ) -> Vec<parameters::TypeRequirement> {
        let (owner, arguments, requirements) = match ty {
            Ty::Record(id, arguments) => (
                Owner::Record(*id),
                arguments,
                &self.records[*id].type_requirements,
            ),
            Ty::Enum(id, arguments) => (
                Owner::Enum(*id),
                arguments,
                &self.enums[*id].type_requirements,
            ),
            _ => return vec![],
        };
        let substitution = parameters::Substitution::new(owner, self.parameters(owner), arguments);
        requirements
            .iter()
            .map(|required| required.substitute(&substitution))
            .collect()
    }

    pub(crate) fn origin_name(&self, origin: Origin) -> String {
        match origin {
            Origin::Static => "static".into(),
            Origin::Bound { depth, index } => format!("@{depth}.{index}"),
            Origin::Parameter {
                owner: Owner::Invocation(span),
                index,
            } => {
                format!("@{span:?}.{index}")
            }
            Origin::Parameter { owner, index } => {
                let name = &self.origin_labels(owner)[index];
                if name.is_empty() {
                    "_".into()
                } else {
                    name.clone()
                }
            }
            Origin::Inferred { .. } => "_".into(),
        }
    }
}

fn substitute_arguments(
    arguments: &[parameters::Argument],
    origins: &impl Fn(Origin) -> Origin,
    type_term: &impl Fn(&Ty) -> Ty,
) -> Vec<parameters::Argument> {
    arguments
        .iter()
        .map(|argument| match argument {
            parameters::Argument::Origin(origin) => parameters::Argument::Origin(origins(*origin)),
            parameters::Argument::Type(ty) => parameters::Argument::Type(type_term(ty)),
        })
        .collect()
}

impl Ty {
    // Children of a written type term, not the fields of a nominal value.
    pub fn terms(&self) -> impl Iterator<Item = &Ty> {
        let (first, second, arguments, parameters) = match self {
            Ty::Tuple(items) => (None, None, &[][..], items.as_slice()),
            Ty::FunctionPointer(contract) => (
                Some(&contract.result),
                None,
                &[][..],
                contract.params.as_slice(),
            ),
            Ty::Reference { referent, .. }
            | Ty::List(referent)
            | Ty::Slice(referent)
            | Ty::Array(referent, _) => (Some(referent.as_ref()), None, &[][..], &[][..]),
            Ty::Result(ok, error) => (Some(ok.as_ref()), Some(error.as_ref()), &[][..], &[][..]),
            Ty::Record(_, arguments) | Ty::Enum(_, arguments) => {
                (None, None, arguments.as_slice(), &[][..])
            }
            _ => (None, None, &[][..], &[][..]),
        };
        first
            .into_iter()
            .chain(second)
            .chain(parameters)
            .chain(arguments.iter().filter_map(|argument| match argument {
                parameters::Argument::Type(ty) => Some(ty),
                parameters::Argument::Origin(_) => None,
            }))
            .chain(
                match self {
                    Self::FunctionPointer(contract) => contract.type_requirements.as_slice(),
                    _ => &[],
                }
                .iter()
                .flat_map(parameters::TypeRequirement::terms),
            )
    }

    pub fn is_open(&self) -> bool {
        let mut pending = vec![self];
        while let Some(ty) = pending.pop() {
            if matches!(ty, Ty::Parameter(_) | Ty::TypeVariable(_)) {
                return true;
            }
            pending.extend(ty.terms());
        }
        false
    }

    pub fn has_variables(&self) -> bool {
        let mut pending = vec![self];
        while let Some(ty) = pending.pop() {
            if matches!(ty, Self::TypeVariable(_)) {
                return true;
            }
            pending.extend(ty.terms());
        }
        false
    }

    pub fn has_parameters(&self) -> bool {
        let mut pending = vec![self];
        while let Some(ty) = pending.pop() {
            if matches!(ty, Self::Parameter(_)) {
                return true;
            }
            pending.extend(ty.terms());
        }
        false
    }

    pub fn integer(&self) -> Option<IntegerType> {
        match self {
            Self::Integer(kind) => Some(*kind),
            _ => None,
        }
    }

    pub fn array_scalar(&self) -> bool {
        matches!(
            self,
            Self::Unit
                | Self::Never
                | Self::Bool
                | Self::Integer(_)
                | Self::Float(_)
                | Self::NumericVariable(_)
        )
    }

    pub fn borrow(&self) -> Option<(Origin, Access)> {
        match self {
            Self::ByteView(origin) | Self::TextView(origin) => Some((*origin, Access::Shared)),
            Self::Reference { origin, access, .. } => Some((*origin, *access)),
            _ => None,
        }
    }

    // Component inference may freshen stored descriptor/application origins,
    // never the fixed invocation contract of a function pointer.
    pub fn substitute_embedded_origins(&self, origins: &impl Fn(Origin) -> Origin) -> Self {
        match self {
            Self::ByteView(origin) => Self::ByteView(origins(*origin)),
            Self::TextView(origin) => Self::TextView(origins(*origin)),
            Self::Reference {
                origin,
                access,
                referent,
            } => Self::Reference {
                origin: origins(*origin),
                access: *access,
                referent: Box::new(referent.substitute_embedded_origins(origins)),
            },
            Self::Tuple(items) => Self::Tuple(
                items
                    .iter()
                    .map(|item| item.substitute_embedded_origins(origins))
                    .collect(),
            ),
            Self::List(item) => Self::List(Box::new(item.substitute_embedded_origins(origins))),
            Self::Slice(item) => Self::Slice(Box::new(item.substitute_embedded_origins(origins))),
            Self::Array(item, len) => {
                Self::Array(Box::new(item.substitute_embedded_origins(origins)), *len)
            }
            Self::Result(ok, error) => Self::Result(
                Box::new(ok.substitute_embedded_origins(origins)),
                Box::new(error.substitute_embedded_origins(origins)),
            ),
            Self::Record(id, args) | Self::Enum(id, args) => {
                let args = substitute_arguments(args, origins, &|ty| {
                    ty.substitute_embedded_origins(origins)
                });
                if matches!(self, Self::Record(..)) {
                    Self::Record(*id, args)
                } else {
                    Self::Enum(*id, args)
                }
            }
            _ => self.clone(),
        }
    }

    pub fn substitute(&self, origins: &impl Fn(Origin) -> Origin) -> Self {
        self.substitute_parameters(origins, &Self::Parameter)
    }

    pub fn is_slice_reference(&self) -> bool {
        matches!(self, Self::Reference { referent, .. } if matches!(referent.as_ref(), Self::Slice(_)))
    }

    pub fn reference_depth(&self) -> usize {
        match self {
            Self::Reference { referent, .. } => 1 + referent.reference_depth(),
            _ => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Place {
    pub root: PlaceRoot,
    pub fields: Vec<borrowing::Component>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PlaceRoot {
    Local(usize),
    Through {
        loans: Vec<loans::LoanId>,
        // Persistent validity of borrowed descriptor slots, not access parents.
        storage: Vec<loans::LoanId>,
        positions: Vec<capabilities::Position>,
        access: Access,
        holder: Option<borrowing::Holder>,
    },
    Incoming(incoming::Incoming),
    Temporary(Span),
    // One universally checked owned occurrence, visible only during cleanup.
    Member(capabilities::Shared<capabilities::MemberScope>),
}

impl Place {
    pub fn binding(local: usize) -> Self {
        Self {
            root: PlaceRoot::Local(local),
            fields: vec![],
        }
    }

    pub fn selected_target(&self) -> Option<Self> {
        let PlaceRoot::Through { positions, .. } = &self.root else {
            return None;
        };
        let [capabilities::Position::Selected(_, _, target)] = positions.as_slice() else {
            return None;
        };
        assert!(
            !matches!(target.root, PlaceRoot::Through { .. }),
            "canonical selected base"
        );
        let mut target = target.clone();
        target.fields.extend_from_slice(&self.fields);
        Some(target)
    }

    pub fn local(&self) -> Option<usize> {
        match self.root {
            PlaceRoot::Local(id) => Some(id),
            _ => None,
        }
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        if self.root != other.root {
            return false;
        }
        for (a, b) in self.fields.iter().zip(&other.fields) {
            if a == b {
                continue;
            }
            match (a, b) {
                // Different payload layouts may overlap at any suffix offset.
                (borrowing::Component::Variant(_), borrowing::Component::Variant(_)) => {
                    return true;
                }
                (borrowing::Component::Element, _) | (_, borrowing::Component::Element) => {}
                _ => return false,
            }
        }
        true
    }
}

pub(crate) struct Local {
    pub name: String,
    pub ty: Ty,
    pub mutable: bool,
    pub parameter: bool,
    pub depth: usize,
}

pub(crate) struct Function {
    pub capabilities: capabilities::Capabilities,
    pub loans: loans::Loans,
    pub locals: Vec<Local>,
    pub body: Block,
}

pub(crate) struct Block {
    pub span: Span,
    pub statements: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub ty: Ty,
}

pub(crate) enum Stmt {
    Let {
        local: usize,
        value: Expr,
    },
    Discard {
        local: usize,
        value: Expr,
    },
    Destructure {
        bindings: Vec<PatternBinding>,
        value: Expr,
    },
    Assign {
        target: Box<Expr>,
        value: Expr,
    },
    Return(Expr),
    Break {
        target: Span,
        value: Option<Expr>,
    },
    Continue {
        target: Span,
    },
    While {
        target: Span,
        condition: Expr,
        body: Block,
        continuing: bool,
    },
    Expr(Expr),
}

pub(crate) struct Expr {
    pub ty: Ty,
    pub kind: ExprKind,
    pub span: Span,
    pub place: Option<Place>,
    // Actual completed-value cleanup storage, not inferred from a diagnostic
    // span or a source place. Synthetic operands may share spans with owners.
    pub temporary: Option<Span>,
    pub borrowing: borrowing::Borrowing,
    // Checked targets of a whole pointer value, never inferred from its type.
    // Lowering still invokes the evaluated pointer.
    pub case_targets: Option<std::collections::BTreeSet<Tag>>,
}

impl Expr {
    pub fn is_value(&self) -> bool {
        match &self.kind {
            ExprKind::Local(_)
            | ExprKind::Field(..)
            | ExprKind::Deref(_)
            | ExprKind::Index { .. } => false,
            ExprKind::Coerce(value) => value.is_value(),
            ExprKind::Pipe { stage, .. } => stage.is_value(),
            ExprKind::Call { target, .. } => match target {
                Call::Function(_)
                | Call::Pointer(_)
                | Call::PreparedPointer
                | Call::Bound(_)
                | Call::Callable(_) => true,
                Call::Builtin(builtin) => match builtin {
                    Builtin::Replace
                    | Builtin::Swap
                    | Builtin::PrimitiveAssign(_)
                    | Builtin::Bytes
                    | Builtin::List
                    | Builtin::Argument
                    | Builtin::ArgumentCount
                    | Builtin::ReadFile
                    | Builtin::ReadStdin
                    | Builtin::StdinReadInto
                    | Builtin::PrintView
                    | Builtin::StdoutWriteAll
                    | Builtin::StderrWriteAll
                    | Builtin::StdoutWriteInt
                    | Builtin::StderrWriteInt
                    | Builtin::PrintI64
                    | Builtin::PrintU64
                    | Builtin::PrintInt
                    | Builtin::PrintUint
                    | Builtin::Len
                    | Builtin::ByteAt
                    | Builtin::AsBytes
                    | Builtin::CountScalars
                    | Builtin::ValidateText
                    | Builtin::TrustedTextView
                    | Builtin::FrozenTextView
                    | Builtin::FrozenTextLen
                    | Builtin::EmptyTextBacking
                    | Builtin::FreezeTextBacking
                    | Builtin::ShareTextBacking
                    | Builtin::RecoverTextBytes
                    | Builtin::TryExtendBytes
                    | Builtin::TryAppendTextWithin
                    | Builtin::TryPushBytes
                    | Builtin::TryReserveBytes
                    | Builtin::ListOperation(_)
                    | Builtin::Trap(_)
                    | Builtin::Slice
                    | Builtin::TrySlice
                    | Builtin::TrySliceElements
                    | Builtin::View
                    | Builtin::ViewMut
                    | Builtin::SplitAtMut
                    | Builtin::Set
                    | Builtin::Integer { .. }
                    | Builtin::MulAdd
                    | Builtin::NumericConversion { .. } => true,
                },
            },
            ExprKind::Sequence { .. }
            | ExprKind::PipeInput { .. }
            | ExprKind::Function { .. }
            | ExprKind::VariantFunction(_)
            | ExprKind::NumericLiteral
            | ExprKind::Float(_)
            | ExprKind::Int(_)
            | ExprKind::Bool(_)
            | ExprKind::Bytes(_)
            | ExprKind::Unit
            | ExprKind::Copy(_)
            | ExprKind::Move(_)
            | ExprKind::Borrow(_)
            | ExprKind::Unary(..)
            | ExprKind::Binary(..)
            | ExprKind::Record { .. }
            | ExprKind::RepeatArray(_)
            | ExprKind::Construct { .. }
            | ExprKind::Try { .. }
            | ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::Declaration { .. }
            | ExprKind::Loop { .. }
            | ExprKind::Block(_) => true,
        }
    }
}

pub(crate) enum ExprKind {
    Pipe {
        input: Box<PreparedOperand>,
        slot: Span,
        stage: Box<Expr>,
    },
    PipeInput {
        slot: Span,
        integer: Option<u64>,
    },
    // Completed argument/field preparations stay owned or borrowed until the
    // terminal expression exits; the enclosing operation is never invoked.
    Sequence {
        prefix: Vec<PreparedOperand>,
        terminal: Box<Expr>,
    },
    NumericLiteral,
    Float(u64),
    Int(u64),
    Bool(bool),
    Bytes(Vec<u8>),
    Unit,
    Local(usize),
    Function {
        function: usize,
        types: Vec<Ty>,
        origins: Vec<Origin>,
    },
    // A checked unary constructor; the expression's pointer type specifies the
    // acquired payload and resulting nominal application.
    VariantFunction(Tag),
    Copy(Box<Expr>),
    Move(Box<Expr>),
    // Checked origin/callable adaptation; storage and acquisition are unchanged.
    Coerce(Box<Expr>),
    Borrow(Box<Expr>),
    Deref(Box<Expr>),
    Unary(Unary, Box<Expr>),
    Binary(Binary, Box<Expr>, Box<Expr>),
    Field(Box<Expr>, usize),
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    Call {
        target: Call,
        types: Vec<Ty>,
        origins: Vec<Origin>,
        args: Vec<PreparedOperand>,
        // Preparation is in args order; delivery lists indices in parameter order.
        // Empty means the orders coincide.
        delivery: Vec<usize>,
    },
    Record {
        fields: Vec<(usize, PreparedOperand)>,
    },
    RepeatArray(Box<Expr>),
    Construct {
        tag: Tag,
        payload: Option<Box<Expr>>,
    },
    Try {
        operand: Box<Expr>,
        plan: Propagation,
    },
    If {
        condition: Box<Expr>,
        then_block: Block,
        else_block: Option<Block>,
    },
    Match {
        // Checked inspection expression. Its outer `dereferences` Deref nodes
        // project from the acquired scrutinee; a catchall binds that original
        // value, and constructors inspect the projection. Evaluate the root once.
        value: Box<Expr>,
        dereferences: usize,
        consuming: bool,
        retain_support: bool,
        arms: Vec<Arm>,
    },
    // Scope-completing declaration choice. This checked control expression is
    // the enclosing block's result, not a new source expression or lexical scope.
    Declaration {
        value: Box<Expr>,
        candidates: Vec<DeclarationCandidate>,
        failure: Option<DeclarationFailure>,
    },
    Loop {
        target: Span,
        body: Block,
    },
    Block(Block),
}

pub(crate) enum Call {
    Pointer(Box<Expr>),
    /// Native instance only: load the code pointer through the first prepared input.
    PreparedPointer,
    Function(usize),
    Bound(traits::BoundMethod),
    Callable(usize),
    Builtin(Builtin),
}

#[derive(Clone, Copy)]
pub(crate) enum Builtin {
    Replace,
    Swap,
    PrimitiveAssign(crate::ast::Binary),
    Bytes,
    List,
    Argument,
    ArgumentCount,
    ReadFile,
    ReadStdin,
    StdinReadInto,
    PrintView,
    StdoutWriteAll,
    StderrWriteAll,
    StdoutWriteInt,
    StderrWriteInt,
    PrintI64,
    PrintU64,
    PrintInt,
    PrintUint,
    Len,
    ByteAt,
    AsBytes,
    CountScalars,
    ValidateText,
    TrustedTextView,
    FrozenTextView,
    FrozenTextLen,
    EmptyTextBacking,
    FreezeTextBacking,
    ShareTextBacking,
    RecoverTextBytes,
    TryExtendBytes,
    TryAppendTextWithin,
    TryPushBytes,
    TryReserveBytes,
    ListOperation(ListOperation),
    Trap(TrapKind),
    Slice,
    TrySlice,
    TrySliceElements,
    View,
    ViewMut,
    SplitAtMut,
    Set,
    Integer {
        operation: IntegerOperation,
        policy: ArithmeticPolicy,
    },
    MulAdd,
    NumericConversion {
        destination: NumericType,
        policy: ConversionPolicy,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum TrapKind {
    Precondition,
    OutOfMemory,
    CapacityOverflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AllocationVariants {
    pub out_of_memory: Tag,
    pub capacity_overflow: Tag,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListOperation {
    Reserve,
    Push,
    TryReserve(AllocationVariants),
    TryPush {
        allocation: AllocationVariants,
        item: usize,
        error: usize,
    },
    Pop {
        some: Tag,
        none: Tag,
        front: bool,
    },
    Clear,
    Remove {
        swap: bool,
    },
}

impl ListOperation {
    pub fn intrinsic_name(self) -> &'static str {
        match self {
            Self::Reserve => "_reserve_list_or_trap",
            Self::Push => "_push_list_or_trap",
            Self::TryReserve(_) => "_try_reserve_list",
            Self::TryPush { .. } => "_try_push_list",
            Self::Pop { front: false, .. } => "_pop_list",
            Self::Pop { front: true, .. } => "_pop_list_front",
            Self::Clear => "_clear_list",
            Self::Remove { swap: false } => "_remove_list",
            Self::Remove { swap: true } => "_swap_remove_list",
        }
    }

    pub fn arity(self) -> usize {
        match self {
            Self::Pop { .. } | Self::Clear => 1,
            Self::Reserve
            | Self::Push
            | Self::TryReserve(_)
            | Self::TryPush { .. }
            | Self::Remove { .. } => 2,
        }
    }
}

impl Builtin {
    pub fn free_function(name: &str) -> Option<Self> {
        Some(match name {
            "replace" => Self::Replace,
            "swap" => Self::Swap,
            "print_view" => Self::PrintView,
            "print_i64" => Self::PrintI64,
            "print_u64" => Self::PrintU64,
            "print_int" => Self::PrintInt,
            "print_uint" => Self::PrintUint,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum IntegerOperation {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Neg,
    Shl,
    Shr,
    RotateLeft,
    RotateRight,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArithmeticPolicy {
    Try,
    Wrapping,
    Saturating,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConversionPolicy {
    Checked,
    Try,
    Wrapping,
    Saturating,
    Round,
    Truncate,
    TryTruncate,
}

impl ConversionPolicy {
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "from" => Some(Self::Checked),
            "try_from" => Some(Self::Try),
            "wrapping_from" => Some(Self::Wrapping),
            "saturating_from" => Some(Self::Saturating),
            "round_from" => Some(Self::Round),
            "from_trunc" => Some(Self::Truncate),
            "try_from_trunc" => Some(Self::TryTruncate),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NumericType {
    Integer(IntegerType),
    Float(FloatType),
}

impl NumericType {
    pub fn ty(self) -> Ty {
        match self {
            Self::Integer(kind) => Ty::Integer(kind),
            Self::Float(kind) => Ty::Float(kind),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Propagation {
    pub success: Tag,
    pub residual: Tag,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tag {
    Ok,
    Err,
    Variant { id: usize, variant: usize },
    Builtin(BuiltinVariant),
}

impl Tag {
    pub fn number(self) -> usize {
        match self {
            Self::Ok => 0,
            Self::Err => 1,
            Self::Variant { variant, .. } => variant,
            Self::Builtin(variant) => variant.number(),
        }
    }

    pub fn component(self) -> borrowing::Component {
        borrowing::Component::Variant(self.number())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PatternProjection {
    Field(usize),
    Variant(Tag),
    Deref,
}

#[derive(Clone)]
pub(crate) struct PatternBinding {
    pub projection: Vec<PatternProjection>,
    pub local: usize,
    pub passing: Passing,
    pub discard: bool,
    pub span: Span,
}
impl PatternBinding {
    pub fn discarded(bindings: &[Self]) -> Vec<&Self> {
        let mut discarded = bindings
            .iter()
            .filter(|binding| binding.discard)
            .collect::<Vec<_>>();
        discarded.sort_by(|left, right| left.projection.cmp(&right.projection));
        discarded
    }
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MatchTest {
    Record,
    Variant(Tag),
    Bool(bool),
    Integer { low: i128, high: i128 },
    Catchall,
}

#[derive(Clone)]
pub(crate) struct PatternTest {
    pub projection: Vec<PatternProjection>,
    pub ty: Ty,
    pub borrow: Option<crate::ir::loans::Access>,
    pub kind: MatchTest,
    pub span: Span,
}

pub(crate) struct DeclarationFailure {
    pub reachable: bool,
    pub body: Block,
}

pub(crate) struct DeclarationCandidate {
    pub tests: Vec<PatternTest>,
    pub reachable: bool,
    pub bindings: Vec<PatternBinding>,
    pub continuation: Block,
}

pub(crate) struct Arm {
    // Successful conditional selection retains operand support.
    pub retain_selected_support: bool,
    pub test: MatchTest,
    pub tests: Vec<PatternTest>,
    pub reachable: bool,
    pub bindings: Vec<PatternBinding>,
    pub guard: Option<Expr>,
    // Distinct checked states: no pattern match versus a false guard after
    // its real side effects and cleanup. Indices refer to this match's arms.
    pub next_pattern: Vec<Option<usize>>,
    pub next_guard: Option<usize>,
    pub body: Block,
}

#[cfg(test)]
mod tests {
    use super::borrowing::Component;

    #[test]
    fn alternative_payloads_do_not_prove_suffix_disjointness() {
        use crate::ir::{Place, PlaceRoot};
        let place = |variant, field| Place {
            root: PlaceRoot::Local(0),
            fields: vec![Component::Variant(variant), Component::Field(field)],
        };
        assert!(place(0, 0).overlaps(&place(1, 1)));
        assert!(place(1, 1).overlaps(&place(0, 0)));
        assert!(!place(0, 0).overlaps(&place(0, 1)));
    }
}

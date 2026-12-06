//! Monomorphization / specialization of a check-once `CheckedProgram` into a
//! fully concrete `CheckedProgram` for MLIR lowering.
//!
//! Invariant: consumes ONLY `&CheckedProgram` and performs pure type substitution
//! and trait dispatch resolution — never rescans source or rechecks generic bodies.

use crate::checked::types::{find_matching_impl, stable_traversal};
use crate::checked::{
    Acquisition, BinaryOp, Builtins, CallTarget, Capture, CheckedArgument, CheckedArm,
    CheckedBlock, CheckedCondition, CheckedConst, CheckedEnum, CheckedExpr, CheckedExprKind,
    CheckedField, CheckedFunction, CheckedLocal, CheckedLoopHead, CheckedParam, CheckedPattern,
    CheckedPatternKind, CheckedPlace, CheckedProgram, CheckedStmt, CheckedStruct, CheckedTest,
    CheckedVariant, Constant, EnumId, Exit, ExprId, FnId, FunctionBoundary, GenericParams,
    LoanProjection, LocalId, LoopId, OriginSet, ParamIntent, PoolKind, Projection, StructId,
    TraitId, Type, VariantId, VariantPayload,
};
use crate::diag::{DiagClass, Diagnostic, FileId, Result, Span};
use std::collections::BTreeMap;

const MAX_SPECIALIZATION_DEPTH: usize = 32;
const MAX_SPECIALIZATION_TYPE_NODES: usize = 4096;

struct FnJob {
    key: FunctionInstance,
    mono_id: FnId,
    depth: usize,
    requested_at: Option<Span>,
}
mod erasure;
mod hash;
pub(crate) use erasure::Vtable;
pub struct NativeProgram {
    pub checked: CheckedProgram,
    pub drop_hooks: BTreeMap<Type, FnId>,
    pub(crate) vtables: Vec<Vtable>,
}
pub fn specialize(program: &CheckedProgram) -> Result<NativeProgram> {
    let mut spec = Specializer {
        src: program,
        out: CheckedProgram {
            modules: program.modules.clone(),
            structs: Vec::new(),
            enums: Vec::new(),
            traits: Vec::new(),
            impls: Vec::new(),
            consts: Vec::new(),
            functions: Vec::new(),
            opaques: Vec::new(),
            tests: Vec::new(),
            entry: None,
            inspected_exprs: Vec::new(),
            partial_initializations: program.partial_initializations.clone(),
            builtins: Builtins::default(),
        },
        drop_hooks: BTreeMap::new(),
        vtables: Vec::new(),
        vtable_ids: BTreeMap::new(),
        struct_map: BTreeMap::new(),
        enum_map: BTreeMap::new(),
        fn_map: BTreeMap::new(),
        derive_eq_map: BTreeMap::new(),
        derive_hash_map: BTreeMap::new(),
        native_hasher_write: None,
        derive_cmp_map: BTreeMap::new(),
        derive_clone_map: BTreeMap::new(),
        functions: Vec::new(),
        worklist: Vec::new(),
        active_shapes: BTreeMap::new(),
        depth: 0,
        call_site: None,
        next_expr: 1_000_000,
    };

    // Monomorphize constants (always concrete, 1-to-1 ConstId preservation).
    for c in &program.consts {
        let ty = spec.mono_type(&c.ty);
        spec.out.consts.push(CheckedConst {
            name: c.name.clone(),
            is_pub: c.is_pub,
            ty,
            value: c.value.clone(),
            span: c.span,
        });
    }

    // Seed roots: entry point, all tests, and public non-generic library functions.
    if let Some(entry) = program.entry {
        spec.out.entry = Some(spec.request_fn(entry, Vec::new()));
    }
    for (i, f) in program.functions.iter().enumerate() {
        if f.boundary == FunctionBoundary::CExport
            || (program.entry.is_none()
                && !f.is_builtin
                && f.generics.params.is_empty()
                && f.is_pub
                && f.params.iter().all(|p| !matches!(p.ty, Type::Callable(_))))
        {
            spec.request_fn(FnId(i), Vec::new());
        }
    }

    for test in &program.tests {
        let err_ty = test.err_ty.as_ref().map(|t| spec.mono_type(t));
        let locals = test
            .locals
            .iter()
            .map(|l| CheckedLocal {
                name: l.name.clone(),
                ty: spec.mono_type(&l.ty),
                mutable: l.mutable,
                borrowed: l.borrowed,
                span: l.span,
            })
            .collect();
        let body = spec.lower_block(&test.body, &[]);
        spec.out.tests.push(CheckedTest {
            name: test.name.clone(),
            id_json: test.id_json.clone(),
            err_ty,
            locals,
            body,
            span: test.span,
        });
    }

    // Explore depth first so a branching expansion hits the path limit
    // without first materializing an entire breadth-first frontier.
    while let Some(job) = spec.worklist.pop() {
        spec.specialize_fn(job)?;
    }

    spec.out.functions = spec
        .functions
        .into_iter()
        .map(|f| f.expect("every reserved function slot was filled"))
        .collect();
    Ok(NativeProgram {
        checked: spec.out,
        drop_hooks: spec.drop_hooks,
        vtables: spec.vtables,
    })
}

// Depth alone does not contain substitutions such as T -> (T, T).
// Count the concrete argument tree, not the layout of nominal types.
fn specialization_args_fit<'a>(args: impl IntoIterator<Item = &'a Type>) -> bool {
    let mut pending: Vec<&Type> = args.into_iter().collect();
    for _ in 0..MAX_SPECIALIZATION_TYPE_NODES {
        let Some(ty) = pending.pop() else {
            return true;
        };
        match ty {
            Type::Array { elem, .. }
            | Type::Span(elem)
            | Type::MutSpan(elem)
            | Type::Table(_, elem)
            | Type::ArenaVal(elem)
            | Type::List(elem)
            | Type::Box(elem)
            | Type::Range(elem)
            | Type::Option(elem)
            | Type::Pool(_, elem)
            | Type::Sync(_, elem)
            | Type::TaskHandle(elem)
            | Type::RawPtr(_, elem) => pending.push(elem),
            Type::Dyn(interface) => pending.extend(interface.types()),
            Type::Map { key, value } => pending.extend([key.as_ref(), value.as_ref()]),
            Type::Result { ok, err } => pending.extend([ok.as_ref(), err.as_ref()]),
            Type::Tuple(args) | Type::Struct(_, args) | Type::Enum(_, args) => pending.extend(args),
            Type::Callable(sig) | Type::FnPointer(sig) => {
                pending.extend(sig.params.iter().map(|(_, t)| t));
                pending.push(&sig.result);
            }
            Type::Closure(shape) => {
                pending.extend(&shape.type_args);
                pending.extend(shape.fields.iter().map(|(_, t)| t));
                pending.extend(shape.signature.params.iter().map(|(_, t)| t));
                pending.push(&shape.signature.result);
            }
            _ => {}
        }
    }
    pending.is_empty()
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct FunctionInstance {
    function: FnId,
    type_args: Vec<Type>,
    shapes: BTreeMap<LocalId, Type>,
}

struct Specializer<'a> {
    src: &'a CheckedProgram,
    out: CheckedProgram,
    drop_hooks: BTreeMap<Type, FnId>,
    struct_map: BTreeMap<(StructId, Vec<Type>), StructId>,
    enum_map: BTreeMap<(EnumId, Vec<Type>), EnumId>,
    fn_map: BTreeMap<FunctionInstance, FnId>,
    vtables: Vec<Vtable>,
    vtable_ids: BTreeMap<(Type, crate::checked::DynTrait), usize>,
    derive_eq_map: BTreeMap<Type, FnId>,
    derive_hash_map: BTreeMap<(Type, Type), FnId>,
    native_hasher_write: Option<FnId>,
    derive_cmp_map: BTreeMap<Type, FnId>,
    derive_clone_map: BTreeMap<Type, FnId>,
    // Requests reserve stable IDs before their signatures or bodies are lowered.
    functions: Vec<Option<CheckedFunction>>,
    worklist: Vec<FnJob>,
    active_shapes: BTreeMap<LocalId, Type>,
    depth: usize,
    // The checked call currently being resolved, also used by its derived helpers.
    call_site: Option<Span>,
    next_expr: usize,
}

impl Specializer<'_> {
    fn fresh_expr_id(&mut self) -> ExprId {
        let id = ExprId(self.next_expr);
        self.next_expr += 1;
        id
    }

    fn concrete(&self, ty: &Type, src_subst: &[Type]) -> Type {
        let empty = GenericParams::default();
        self.reveal(&ty.substitute(src_subst))
            .normalize(self.src, &empty)
    }

    fn reveal(&self, ty: &Type) -> Type {
        if let Type::Opaque(id, args) = ty {
            let hidden = self.src.opaques[id.0]
                .hidden
                .as_ref()
                .expect("checked opaque representation");
            self.reveal(&hidden.substitute(args))
        } else {
            ty.map_children(|ty| self.reveal(ty))
        }
    }

    /// Convert a concrete `src`-space type (no `Param`, no `AssocProj`) into an `out`-space monomorphic type.
    fn mono_type(&mut self, ty: &Type) -> Type {
        match ty {
            Type::Closure(shape) => Type::Tuple(
                shape
                    .fields
                    .iter()
                    .map(|(formation, ty)| {
                        if matches!(formation, Acquisition::Read | Acquisition::Mut) {
                            Type::CaptureAddress
                        } else {
                            self.mono_type(ty)
                        }
                    })
                    .collect(),
            ),
            // An address has no stored pointee. In particular, a pointer must
            // not instantiate a potentially unbounded chain of nominal layouts.
            Type::RawPtr(m, _) => Type::RawPtr(*m, Box::new(Type::CVoid)),
            Type::CVoid => Type::CVoid,
            Type::FnPointer(signature) => {
                Type::FnPointer(Box::new(signature.map_types(|t| self.mono_type(t))))
            }
            Type::CaptureAddress | Type::NativeHasher | Type::Arena | Type::Scope => ty.clone(),
            Type::TaskHandle(result) => Type::TaskHandle(Box::new(self.mono_type(result))),
            Type::File | Type::FileLines | Type::Text | Type::TextBuilder => {
                if !self.drop_hooks.contains_key(ty) {
                    self.register_drop_hook(ty.clone(), ty.clone());
                }
                ty.clone()
            }
            Type::Callable(_) => {
                unreachable!("abstract callable must specialize to a checked shape")
            }
            Type::Void
            | Type::Never
            | Type::Bool
            | Type::Int
            | Type::UInt
            | Type::I8
            | Type::I16
            | Type::I32
            | Type::I64
            | Type::U8
            | Type::U16
            | Type::U32
            | Type::U64
            | Type::F32
            | Type::F64
            | Type::Str
            | Type::NumericError
            | Type::SliceError
            | Type::Args => ty.clone(),
            Type::Array { elem, len } => Type::Array {
                elem: Box::new(self.mono_type(elem)),
                len: *len,
            },
            Type::Span(elem) => Type::Span(Box::new(self.mono_type(elem))),
            Type::MutSpan(elem) => Type::MutSpan(Box::new(self.mono_type(elem))),
            Type::Table(kind, row) => Type::Table(*kind, Box::new(self.mono_type(row))),
            Type::ArenaVal(elem) => Type::ArenaVal(Box::new(self.mono_type(elem))),
            Type::List(elem) => Type::List(Box::new(self.mono_type(elem))),
            Type::Box(_) | Type::Dyn(_) => ty.map_children(|t| self.mono_type(t)),
            Type::Sync(kind, elem) => Type::Sync(*kind, Box::new(self.mono_type(elem))),
            Type::Range(elem) => Type::Range(Box::new(self.mono_type(elem))),
            Type::Option(elem) => Type::Option(Box::new(self.mono_type(elem))),
            Type::Result { ok, err } => Type::result(self.mono_type(ok), self.mono_type(err)),
            // The checked token parameter is phantom. Erase it only after
            // type/trait dispatch, without specializing the payload's layout.
            Type::Pool(PoolKind::Id, _) => Type::U32,
            Type::Pool(kind, elem) => Type::pool(*kind, self.mono_type(elem)),
            Type::Map { key, value } => Type::map(self.mono_type(key), self.mono_type(value)),
            Type::Tuple(types) => Type::Tuple(types.iter().map(|t| self.mono_type(t)).collect()),
            Type::Struct(id, args) => {
                let mono_id = self.mono_struct(*id, args);
                Type::Struct(mono_id, Vec::new())
            }
            Type::Enum(id, args) => {
                let mono_id = self.mono_enum(*id, args);
                Type::Enum(mono_id, Vec::new())
            }
            Type::Param(_) | Type::AssocProj { .. } | Type::Opaque(..) => {
                unreachable!("unresolved generic type reached monomorphization: {ty:?}")
            }
        }
    }

    fn mono_struct(&mut self, id: StructId, src_args: &[Type]) -> StructId {
        let key = (id, src_args.to_vec());
        if let Some(&existing) = self.struct_map.get(&key) {
            return existing;
        }
        let s = &self.src.structs[id.0];
        let mono_id = StructId(self.out.structs.len());
        self.struct_map.insert(key, mono_id);
        self.out.structs.push(CheckedStruct {
            name: s.name.clone(),
            is_pub: s.is_pub,
            is_view: s.is_view,
            repr_c: s.repr_c,
            is_copy: s.is_copy,
            is_clone: s.is_clone,
            is_equal: s.is_equal,
            is_hash: s.is_hash,
            is_order: s.is_order,
            is_debug: s.is_debug,
            generics: GenericParams::default(),
            fields: Vec::new(),
            regions: s.regions.clone(),
            span: s.span,
        });
        let fields = s
            .fields
            .iter()
            .map(|f| {
                let concrete_ty = self.concrete(&f.ty, src_args);
                CheckedField {
                    name: f.name.clone(),
                    is_pub: f.is_pub,
                    ty: self.mono_type(&concrete_ty),
                    span: f.span,
                }
            })
            .collect();
        self.out.structs[mono_id.0].fields = fields;
        self.register_drop_hook(
            Type::Struct(id, src_args.to_vec()),
            Type::Struct(mono_id, vec![]),
        );
        mono_id
    }

    fn mono_enum(&mut self, id: EnumId, src_args: &[Type]) -> EnumId {
        let key = (id, src_args.to_vec());
        if let Some(&existing) = self.enum_map.get(&key) {
            return existing;
        }
        let e = &self.src.enums[id.0];
        let mono_id = EnumId(self.out.enums.len());
        self.enum_map.insert(key, mono_id);
        self.out.enums.push(CheckedEnum {
            name: e.name.clone(),
            is_pub: e.is_pub,
            is_builtin: e.is_builtin,
            is_copy: e.is_copy,
            is_clone: e.is_clone,
            is_equal: e.is_equal,
            is_hash: e.is_hash,
            is_order: e.is_order,
            is_debug: e.is_debug,
            generics: GenericParams::default(),
            variants: Vec::new(),
            span: e.span,
        });
        let variants = e
            .variants
            .iter()
            .map(|v| {
                let payload = match &v.payload {
                    VariantPayload::Unit => VariantPayload::Unit,
                    VariantPayload::Tuple(types) => VariantPayload::Tuple(
                        types
                            .iter()
                            .map(|t| {
                                let concrete_ty = self.concrete(t, src_args);
                                self.mono_type(&concrete_ty)
                            })
                            .collect(),
                    ),
                    VariantPayload::Record(fields) => VariantPayload::Record(
                        fields
                            .iter()
                            .map(|f| {
                                let concrete_ty = self.concrete(&f.ty, src_args);
                                CheckedField {
                                    name: f.name.clone(),
                                    is_pub: f.is_pub,
                                    ty: self.mono_type(&concrete_ty),
                                    span: f.span,
                                }
                            })
                            .collect(),
                    ),
                };
                CheckedVariant {
                    name: v.name.clone(),
                    payload,
                }
            })
            .collect();
        self.out.enums[mono_id.0].variants = variants;
        self.register_drop_hook(
            Type::Enum(id, src_args.to_vec()),
            Type::Enum(mono_id, vec![]),
        );
        mono_id
    }

    fn register_drop_hook(&mut self, source: Type, mono: Type) {
        if let Some((id, args)) = find_matching_impl(
            self.src,
            &GenericParams::default(),
            self.src.builtins.drop_trait,
            &source,
            &[],
        ) {
            let hook = self.src.impls[id.0].methods[0].1;
            let function = &self.src.functions[hook.0];
            debug_assert_eq!(function.call_type(), Type::Void);
            debug_assert!(!function.may_suspend);
            let hook = self.request_fn(hook, args);
            self.drop_hooks.insert(mono, hook);
        }
    }

    fn request_fn(&mut self, orig: FnId, src_subst: Vec<Type>) -> FnId {
        self.request_shaped_fn(orig, src_subst, BTreeMap::new())
    }

    fn request_shaped_fn(
        &mut self,
        orig: FnId,
        src_subst: Vec<Type>,
        shapes: BTreeMap<LocalId, Type>,
    ) -> FnId {
        let key = FunctionInstance {
            function: orig,
            type_args: src_subst,
            shapes,
        };
        if let Some(&existing) = self.fn_map.get(&key) {
            return existing;
        }
        let mono_id = self.reserve_fn();
        // Inherit the requester’s path depth, not the number of jobs seen so far.
        // Exact cache hits never extend that path, even when the body is pending.
        let parameterized = !key.type_args.is_empty() || !key.shapes.is_empty();
        let depth = self.depth + usize::from(parameterized);
        self.worklist.push(FnJob {
            key: key.clone(),
            mono_id,
            depth,
            requested_at: self.call_site,
        });
        self.fn_map.insert(key, mono_id);
        mono_id
    }

    fn reserve_fn(&mut self) -> FnId {
        let id = FnId(self.functions.len());
        self.functions.push(None);
        id
    }

    fn specialize_fn(&mut self, job: FnJob) -> Result<()> {
        let FnJob {
            key,
            mono_id,
            depth,
            requested_at,
        } = job;
        let orig = key.function;
        let src_subst = &key.type_args;
        let f = &self.src.functions[orig.0];
        let limit = if depth > MAX_SPECIALIZATION_DEPTH {
            Some(format!(
                "{MAX_SPECIALIZATION_DEPTH} generic instances on one discovery path"
            ))
        } else if !specialization_args_fit(src_subst.iter().chain(key.shapes.values())) {
            Some(format!(
                "{MAX_SPECIALIZATION_TYPE_NODES} type nodes in the substitution"
            ))
        } else {
            None
        };
        if let Some(limit) = limit {
            let mut diagnostic = Diagnostic::new(
                "V0609",
                DiagClass::ImplementationLimit,
                format!("native specialization of `{}` exceeds {limit}", f.name),
            )
            .at(requested_at.unwrap_or(f.span));
            diagnostic
                .related
                .push((f.span, "function being specialized".into()));
            return Err(diagnostic);
        }

        self.depth = depth;
        let params: Vec<CheckedParam> = f
            .params
            .iter()
            .map(|p| {
                let c = key
                    .shapes
                    .get(&p.local)
                    .cloned()
                    .unwrap_or_else(|| self.concrete(&p.ty, src_subst));
                CheckedParam {
                    local: p.local,
                    name: p.name.clone(),
                    intent: p.intent,
                    regions: p.regions.clone(),
                    ty: self.mono_type(&c),
                    span: p.span,
                }
            })
            .collect();
        let ret_c = self.concrete(&f.return_ty, src_subst);
        let return_ty = self.mono_type(&ret_c);
        let result_header_err = f.result_header_err.as_ref().map(|e| {
            let ec = self.concrete(e, src_subst);
            self.mono_type(&ec)
        });
        let locals = f
            .locals
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let lc = key
                    .shapes
                    .get(&LocalId(i))
                    .cloned()
                    .unwrap_or_else(|| self.concrete(&l.ty, src_subst));
                CheckedLocal {
                    name: l.name.clone(),
                    ty: self.mono_type(&lc),
                    mutable: l.mutable,
                    borrowed: l.borrowed,
                    span: l.span,
                }
            })
            .collect();

        let accessor = f
            .accessor
            .as_ref()
            .map(|a| crate::checked::CheckedAccessor {
                ty: self.mono_type(&self.concrete(&a.ty, src_subst)),
                intent: a.intent,
            });
        self.active_shapes = key.shapes;
        let body = self.lower_block(&f.body, src_subst);
        self.functions[mono_id.0] = Some(CheckedFunction {
            accessor,
            name: f.name.clone(),
            inherent_on: None,
            impl_trait: None,
            impl_generic_count: 0,
            is_pub: f.is_pub && src_subst.is_empty() && self.active_shapes.is_empty(),
            is_builtin: f.is_builtin,
            generics: GenericParams::default(),
            params,
            return_ty,
            result_header_err,
            from_params: f.from_params.clone(),
            locals,
            body,
            boundary: f.boundary,
            may_suspend: f.may_suspend,
            once_captures: f.once_captures.clone(),
            span: f.span,
        });
        Ok(())
    }

    fn lower_block(&mut self, block: &CheckedBlock, src_subst: &[Type]) -> CheckedBlock {
        let statements = block
            .statements
            .iter()
            .map(|s| self.lower_stmt(s, src_subst))
            .collect();
        let tail = block
            .tail
            .as_ref()
            .map(|e| Box::new(self.lower_expr(e, src_subst)));
        let ty_c = self.concrete(&block.ty, src_subst);
        CheckedBlock {
            span: block.span,
            statements,
            tail,
            ty: self.mono_type(&ty_c),
            cleanup: block.cleanup.clone(),
            exit: block.exit,
        }
    }

    fn lower_stmt(&mut self, stmt: &CheckedStmt, src_subst: &[Type]) -> CheckedStmt {
        match stmt {
            CheckedStmt::Bind {
                pattern,
                value,
                otherwise,
            } => CheckedStmt::Bind {
                pattern: self.lower_pattern(pattern, src_subst),
                value: self.lower_expr(value, src_subst),
                otherwise: otherwise.as_ref().map(|b| self.lower_block(b, src_subst)),
            },
            CheckedStmt::Assign { place, op, value } => CheckedStmt::Assign {
                place: self.lower_place(place, src_subst),
                op: *op,
                value: self.lower_expr(value, src_subst),
            },
            CheckedStmt::Defer(id, expr) => {
                CheckedStmt::Defer(*id, self.lower_expr(expr, src_subst))
            }
            CheckedStmt::Expression(expr) => {
                CheckedStmt::Expression(self.lower_expr(expr, src_subst))
            }
            CheckedStmt::Yield(place) => CheckedStmt::Yield(self.lower_expr(place, src_subst)),
            CheckedStmt::YieldIfPresent(place) => {
                CheckedStmt::YieldIfPresent(self.lower_expr(place, src_subst))
            }
        }
    }

    fn lower_place(&mut self, place: &CheckedPlace, src_subst: &[Type]) -> CheckedPlace {
        let ty_c = if matches!(place.ty, Type::Callable(_)) {
            self.active_shapes[&place.root].clone()
        } else {
            self.concrete(&place.ty, src_subst)
        };
        CheckedPlace {
            root: place.root,
            projections: place
                .projections
                .iter()
                .map(|p| self.lower_projection(p, src_subst))
                .collect(),
            ty: self.mono_type(&ty_c),
            span: place.span,
        }
    }

    fn lower_projection(&mut self, proj: &Projection, src_subst: &[Type]) -> Projection {
        match proj {
            Projection::BoxPayload => Projection::BoxPayload,
            Projection::Field(i) => Projection::Field(*i),
            Projection::Column(i, ty) => {
                Projection::Column(*i, self.mono_type(&self.concrete(ty, src_subst)))
            }
            Projection::Index(idx) => Projection::Index(Box::new(self.lower_expr(idx, src_subst))),
        }
    }

    fn lower_pattern(&mut self, pattern: &CheckedPattern, src_subst: &[Type]) -> CheckedPattern {
        let ty_c = self.concrete(&pattern.ty, src_subst);
        let mono_ty = self.mono_type(&ty_c);
        let kind = match &pattern.kind {
            CheckedPatternKind::Wildcard => CheckedPatternKind::Wildcard,
            CheckedPatternKind::Bind(id) => CheckedPatternKind::Bind(*id),
            CheckedPatternKind::Literal(c) => CheckedPatternKind::Literal(c.clone()),
            CheckedPatternKind::Tuple(parts) => CheckedPatternKind::Tuple(
                parts
                    .iter()
                    .map(|p| self.lower_pattern(p, src_subst))
                    .collect(),
            ),
            CheckedPatternKind::Record(_, fields) => {
                let Type::Struct(mono_id, _) = &mono_ty else {
                    unreachable!("record pattern must have struct type")
                };
                CheckedPatternKind::Record(
                    *mono_id,
                    fields
                        .iter()
                        .map(|(i, p)| (*i, self.lower_pattern(p, src_subst)))
                        .collect(),
                )
            }
            CheckedPatternKind::Variant(vid, fields) => {
                let mono_vid = match vid {
                    VariantId::Enum(_, vidx) => {
                        let Type::Enum(mono_id, _) = &mono_ty else {
                            unreachable!("enum variant pattern must have enum type")
                        };
                        VariantId::Enum(*mono_id, *vidx)
                    }
                    other => *other,
                };
                CheckedPatternKind::Variant(
                    mono_vid,
                    fields
                        .iter()
                        .map(|(i, p)| (*i, self.lower_pattern(p, src_subst)))
                        .collect(),
                )
            }
        };
        CheckedPattern {
            ty: mono_ty,
            span: pattern.span,
            kind,
        }
    }

    fn lower_condition(&mut self, cond: &CheckedCondition, src_subst: &[Type]) -> CheckedCondition {
        match cond {
            CheckedCondition::Value(e) => CheckedCondition::Value(self.lower_expr(e, src_subst)),
            CheckedCondition::Let(p, e) => CheckedCondition::Let(
                self.lower_pattern(p, src_subst),
                self.lower_expr(e, src_subst),
            ),
        }
    }

    fn lower_arm(&mut self, arm: &CheckedArm, src_subst: &[Type]) -> CheckedArm {
        CheckedArm {
            pattern: self.lower_pattern(&arm.pattern, src_subst),
            guard: arm.guard.as_ref().map(|g| self.lower_expr(g, src_subst)),
            body: self.lower_expr(&arm.body, src_subst),
            cleanup: arm.cleanup.clone(),
        }
    }

    fn request_call_instance(
        &mut self,
        function: FnId,
        type_args: Vec<Type>,
        args: &[CheckedArgument],
        src_subst: &[Type],
    ) -> FnId {
        let f = &self.src.functions[function.0];
        let shapes = args
            .iter()
            .filter_map(|arg| {
                let p = &f.params[arg.parameter];
                matches!(p.ty, Type::Callable(_))
                    .then(|| (p.local, self.expression_type(&arg.value, src_subst)))
            })
            .collect();
        self.request_shaped_fn(function, type_args, shapes)
    }

    fn lower_arguments(
        &mut self,
        args: &[CheckedArgument],
        src_subst: &[Type],
    ) -> Vec<CheckedArgument> {
        args.iter()
            .map(|a| CheckedArgument {
                parameter: a.parameter,
                acquisition: a.acquisition,
                value: self.lower_expr(&a.value, src_subst),
            })
            .collect()
    }

    fn request_closure(&mut self, shape: crate::checked::ClosureShape) -> FnId {
        let f = &self.src.functions[shape.function.0];
        let shapes = shape
            .fields
            .iter()
            .zip(&f.params)
            .filter(|(_, param)| matches!(param.ty, Type::Callable(_)))
            .map(|((_, ty), param)| (param.local, ty.clone()))
            .collect();
        self.request_shaped_fn(shape.function, shape.type_args, shapes)
    }

    fn expression_type(&self, expr: &CheckedExpr, src_subst: &[Type]) -> Type {
        if matches!(expr.ty, Type::Callable(_)) {
            let CheckedExprKind::Place(place) = &expr.kind else {
                unreachable!("scoped parameters are not first-class values")
            };
            return self.active_shapes[&place.root].clone();
        }
        if let CheckedExprKind::Closure(captures) = &expr.kind
            && let Type::Closure(mut shape) = self.concrete(&expr.ty, src_subst)
        {
            for ((_, ty), capture) in shape.fields.iter_mut().zip(captures) {
                if matches!(ty, Type::Callable(_)) {
                    *ty = self.expression_type(&capture.value, src_subst);
                }
            }
            return Type::Closure(shape);
        }
        self.concrete(&expr.ty, src_subst)
    }

    fn lower_expr(&mut self, expr: &CheckedExpr, src_subst: &[Type]) -> CheckedExpr {
        let ty_c = self.expression_type(expr, src_subst);
        let mono_ty = self.mono_type(&ty_c);
        let kind = match &expr.kind {
            CheckedExprKind::Literal(c) => CheckedExprKind::Literal(c.clone()),
            CheckedExprKind::Const(id) => CheckedExprKind::Const(*id),
            CheckedExprKind::Place(place) => {
                CheckedExprKind::Place(self.lower_place(place, src_subst))
            }
            CheckedExprKind::Closure(captures) => CheckedExprKind::Closure(
                captures
                    .iter()
                    .map(|c| Capture {
                        name: c.name.clone(),
                        intent: c.intent,
                        formation: c.formation,
                        value: self.lower_expr(&c.value, src_subst),
                        accesses: c.accesses.clone(),
                    })
                    .collect(),
            ),
            CheckedExprKind::FunctionAddress(id, args) => {
                let args = args.iter().map(|t| self.concrete(t, src_subst)).collect();
                let prev = self.call_site.replace(expr.span);
                let mono = self.request_fn(*id, args);
                self.call_site = prev;
                CheckedExprKind::FunctionAddress(mono, vec![])
            }
            CheckedExprKind::Block(b) | CheckedExprKind::Traversal(b) => {
                CheckedExprKind::Block(self.lower_block(b, src_subst))
            }
            CheckedExprKind::Scope {
                registrar,
                deadline,
                body,
            } => CheckedExprKind::Scope {
                registrar: *registrar,
                deadline: deadline
                    .as_ref()
                    .map(|e| Box::new(self.lower_expr(e, src_subst))),
                body: self.lower_block(body, src_subst),
            },
            CheckedExprKind::Spawn {
                registrar,
                task,
                direct,
            } => {
                let Type::Closure(shape) = self.expression_type(task, src_subst) else {
                    unreachable!("checked task must have a concrete closure environment")
                };
                debug_assert_eq!(shape.function, *direct);
                let prev = self.call_site.replace(expr.span);
                let direct = self.request_closure(*shape);
                self.call_site = prev;
                CheckedExprKind::Spawn {
                    registrar: Box::new(self.lower_expr(registrar, src_subst)),
                    task: Box::new(self.lower_expr(task, src_subst)),
                    direct,
                }
            }
            CheckedExprKind::Tuple(items) => CheckedExprKind::Tuple(
                items
                    .iter()
                    .map(|e| self.lower_expr(e, src_subst))
                    .collect(),
            ),
            CheckedExprKind::Array(items) => CheckedExprKind::Array(
                items
                    .iter()
                    .map(|e| self.lower_expr(e, src_subst))
                    .collect(),
            ),
            CheckedExprKind::Repeat(item, len) => {
                CheckedExprKind::Repeat(Box::new(self.lower_expr(item, src_subst)), *len)
            }
            CheckedExprKind::Record(_, fields) => {
                let Type::Struct(mono_id, _) = &mono_ty else {
                    unreachable!("record expr must have struct type")
                };
                CheckedExprKind::Record(
                    *mono_id,
                    fields
                        .iter()
                        .map(|(i, e)| (*i, self.lower_expr(e, src_subst)))
                        .collect(),
                )
            }
            CheckedExprKind::Variant(vid, fields) => {
                let mono_vid = match vid {
                    VariantId::Enum(_, vidx) => {
                        let Type::Enum(mono_id, _) = &mono_ty else {
                            unreachable!("enum variant expr must have enum type")
                        };
                        VariantId::Enum(*mono_id, *vidx)
                    }
                    other => *other,
                };
                CheckedExprKind::Variant(
                    mono_vid,
                    fields
                        .iter()
                        .map(|(i, e)| (*i, self.lower_expr(e, src_subst)))
                        .collect(),
                )
            }
            CheckedExprKind::Project(base, proj) => CheckedExprKind::Project(
                Box::new(self.lower_expr(base, src_subst)),
                self.lower_projection(proj, src_subst),
            ),
            CheckedExprKind::Call(target, args) => {
                let lowered_args = self.lower_arguments(args, src_subst);
                let prev = self.call_site.replace(expr.span);
                let mono_target = match target {
                    CallTarget::Function(fn_id, call_args) => {
                        let concrete_args: Vec<Type> = call_args
                            .iter()
                            .map(|t| self.concrete(t, src_subst))
                            .collect();
                        let mono_fn =
                            self.request_call_instance(*fn_id, concrete_args, args, src_subst);
                        CallTarget::Function(mono_fn, Vec::new())
                    }
                    CallTarget::Callable {
                        callee,
                        acquisition,
                        signature,
                        ..
                    } => {
                        let direct = match self.expression_type(callee, src_subst) {
                            Type::Closure(shape) => Some(self.request_closure(*shape)),
                            Type::FnPointer(_) => None,
                            _ => unreachable!("invocation needs a concrete callable"),
                        };
                        CallTarget::Callable {
                            callee: Box::new(self.lower_expr(callee, src_subst)),
                            acquisition: *acquisition,
                            signature: signature.map_types(|t| {
                                let t = self.concrete(t, src_subst);
                                self.mono_type(&t)
                            }),
                            direct,
                        }
                    }
                    CallTarget::TraitMethod {
                        trait_id,
                        method_index,
                        receiver_ty,
                        trait_args,
                        fn_args,
                    } => {
                        let concrete_recv = self.concrete(receiver_ty, src_subst);
                        let concrete_trait_args: Vec<Type> = trait_args
                            .iter()
                            .map(|t| self.concrete(t, src_subst))
                            .collect();
                        let concrete_fn_args: Vec<Type> = fn_args
                            .iter()
                            .map(|t| self.concrete(t, src_subst))
                            .collect();
                        if *method_index == 0
                            && stable_traversal(self.src, &concrete_recv, *trait_id)
                                .is_some_and(|tr| tr.args == concrete_trait_args)
                        {
                            let item_intent = if *trait_id == self.src.builtins.each_mut_trait {
                                ParamIntent::Mut
                            } else if *trait_id == self.src.builtins.each_take_trait {
                                ParamIntent::Take
                            } else {
                                ParamIntent::Read
                            };
                            let visitor =
                                &args.iter().find(|arg| arg.parameter == 1).unwrap().value;
                            let visit = match self.expression_type(visitor, src_subst) {
                                Type::Closure(shape) => Some(self.request_closure(*shape)),
                                Type::FnPointer(_) => None,
                                _ => unreachable!("checked traversal callback"),
                            };
                            CallTarget::Builtin(crate::checked::BuiltinOp::Traverse {
                                intent: item_intent,
                                visit,
                            })
                        } else {
                            let mono_fn = self.resolve_trait_dispatch(
                                *trait_id,
                                *method_index,
                                &concrete_recv,
                                &concrete_trait_args,
                                &concrete_fn_args,
                                |spec, function, type_args| {
                                    spec.request_call_instance(function, type_args, args, src_subst)
                                },
                            );
                            CallTarget::Function(mono_fn, Vec::new())
                        }
                    }
                    CallTarget::DynMethod { .. } | CallTarget::Erase(_) => {
                        self.lower_erasure(target, args, src_subst)
                    }
                    CallTarget::Builtin(op) => CallTarget::Builtin(match op {
                        crate::checked::BuiltinOp::DisplayScalar(_) => {
                            let sink = self.concrete(&args[1].value.ty, src_subst);
                            let write = self.resolve_trait_dispatch(
                                self.src.builtins.text_sink_trait,
                                0,
                                &sink,
                                &[],
                                &[],
                                Self::request_fn,
                            );
                            crate::checked::BuiltinOp::DisplayScalar(Some(write))
                        }
                        crate::checked::BuiltinOp::WriteSink(_) => {
                            let writer = self.concrete(&Type::Param(0), src_subst);
                            let write = self.resolve_trait_dispatch(
                                self.src.builtins.write_trait,
                                0,
                                &writer,
                                &[],
                                &[],
                                Self::request_fn,
                            );
                            crate::checked::BuiltinOp::WriteSink(Some(write))
                        }
                        crate::checked::BuiltinOp::Print { trap, to, .. } => {
                            let b = self.src.builtins;
                            let sink = if *to {
                                Type::Struct(
                                    b.writer_sink,
                                    vec![self.concrete(&args[0].value.ty, src_subst)],
                                )
                            } else {
                                Type::Struct(b.stdout_sink, vec![])
                            };
                            let write = self.resolve_trait_dispatch(
                                b.text_sink_trait,
                                0,
                                &sink,
                                &[],
                                &[],
                                Self::request_fn,
                            );
                            let renders = self.render_pack(
                                args.iter().filter(|arg| arg.parameter == 2),
                                src_subst,
                                &sink,
                            );
                            crate::checked::BuiltinOp::Print {
                                trap: *trap,
                                to: *to,
                                sink: Some(self.mono_type(&sink)),
                                write: Some(write),
                                renders,
                            }
                        }
                        crate::checked::BuiltinOp::Interpolate(_) => {
                            crate::checked::BuiltinOp::Interpolate(self.render_pack(
                                args.iter(),
                                src_subst,
                                &Type::TextBuilder,
                            ))
                        }
                        crate::checked::BuiltinOp::HashTraverse { item, intent, .. } => {
                            let visit = match self.expression_type(&args[1].value, src_subst) {
                                Type::Closure(shape) => Some(self.request_closure(*shape)),
                                Type::FnPointer(_) => None,
                                _ => unreachable!("checked traversal callback"),
                            };
                            crate::checked::BuiltinOp::HashTraverse {
                                item: *item,
                                intent: *intent,
                                visit,
                            }
                        }
                        crate::checked::BuiltinOp::Set(op, None) => {
                            use crate::checked::{BuiltinOp, SetOp};
                            let dispatch = if matches!(op, SetOp::New | SetOp::Len) {
                                None
                            } else {
                                let Type::Struct(_, type_args) =
                                    self.concrete(&args[0].value.ty, src_subst)
                                else {
                                    unreachable!()
                                };
                                Some(self.map_dispatch(&type_args[0]))
                            };
                            BuiltinOp::Set(*op, dispatch)
                        }
                        crate::checked::BuiltinOp::SequenceContains(None) => {
                            let elem = self.concrete(&args[1].value.ty, src_subst);
                            let equal = self.resolve_trait_dispatch(
                                self.src.builtins.equal_trait,
                                0,
                                &elem,
                                &[],
                                &[],
                                Self::request_fn,
                            );
                            crate::checked::BuiltinOp::SequenceContains(Some(equal))
                        }
                        crate::checked::BuiltinOp::Map(op, None) => {
                            use crate::checked::{BuiltinOp, MapOp};
                            let dispatch = if matches!(op, MapOp::New | MapOp::Len) {
                                None
                            } else {
                                let key = self.concrete(&args[1].value.ty, src_subst);
                                Some(self.map_dispatch(&key))
                            };
                            BuiltinOp::Map(*op, dispatch)
                        }
                        crate::checked::BuiltinOp::Raw(crate::checked::RawOp::Offset(elem)) => {
                            let concrete = self.concrete(elem, src_subst);
                            crate::checked::BuiltinOp::Raw(crate::checked::RawOp::Offset(
                                self.mono_type(&concrete),
                            ))
                        }
                        crate::checked::BuiltinOp::Convert { target, fallible } => {
                            let c = self.concrete(target, src_subst);
                            crate::checked::BuiltinOp::Convert {
                                target: self.mono_type(&c),
                                fallible: *fallible,
                            }
                        }
                        other => other.clone(),
                    }),
                };
                self.call_site = prev;
                CheckedExprKind::Call(mono_target, lowered_args)
            }
            CheckedExprKind::Unary(op, inner) => {
                CheckedExprKind::Unary(*op, Box::new(self.lower_expr(inner, src_subst)))
            }
            CheckedExprKind::Binary(op, left, right) => CheckedExprKind::Binary(
                *op,
                Box::new(self.lower_expr(left, src_subst)),
                Box::new(self.lower_expr(right, src_subst)),
            ),
            CheckedExprKind::Range {
                inclusive,
                start,
                end,
            } => CheckedExprKind::Range {
                inclusive: *inclusive,
                start: start
                    .as_ref()
                    .map(|e| Box::new(self.lower_expr(e, src_subst))),
                end: end
                    .as_ref()
                    .map(|e| Box::new(self.lower_expr(e, src_subst))),
            },
            CheckedExprKind::Propagate {
                value,
                failure,
                cleanup,
            } => CheckedExprKind::Propagate {
                value: Box::new(self.lower_expr(value, src_subst)),
                failure: *failure,
                cleanup: cleanup.clone(),
            },
            CheckedExprKind::Catch(val, arm) => CheckedExprKind::Catch(
                Box::new(self.lower_expr(val, src_subst)),
                Box::new(self.lower_arm(arm, src_subst)),
            ),
            CheckedExprKind::Coalesce(l, r) => CheckedExprKind::Coalesce(
                Box::new(self.lower_expr(l, src_subst)),
                Box::new(self.lower_expr(r, src_subst)),
            ),
            CheckedExprKind::If(cond, body, otherwise, cleanup) => CheckedExprKind::If(
                Box::new(self.lower_condition(cond, src_subst)),
                self.lower_block(body, src_subst),
                otherwise
                    .as_ref()
                    .map(|e| Box::new(self.lower_expr(e, src_subst))),
                cleanup.clone(),
            ),
            CheckedExprKind::WithProjection {
                accessor,
                type_args,
                args,
                binding,
                body,
                otherwise,
            } => {
                let lowered_args = self.lower_arguments(args, src_subst);
                let prev = self.call_site.replace(expr.span);
                let type_args = type_args
                    .iter()
                    .map(|t| self.concrete(t, src_subst))
                    .collect();
                let accessor = self.request_call_instance(*accessor, type_args, args, src_subst);
                self.call_site = prev;
                CheckedExprKind::WithProjection {
                    accessor,
                    type_args: Vec::new(),
                    args: lowered_args,
                    binding: *binding,
                    body: self.lower_block(body, src_subst),
                    otherwise: otherwise
                        .as_ref()
                        .map(|e| Box::new(self.lower_expr(e, src_subst))),
                }
            }
            CheckedExprKind::Match(scrutinee, arms) => CheckedExprKind::Match(
                Box::new(self.lower_expr(scrutinee, src_subst)),
                arms.iter().map(|a| self.lower_arm(a, src_subst)).collect(),
            ),
            CheckedExprKind::Loop(id, head, body, cleanup) => {
                let lowered_head = match head.as_ref() {
                    CheckedLoopHead::Loop => CheckedLoopHead::Loop,
                    CheckedLoopHead::While(c) => {
                        CheckedLoopHead::While(self.lower_condition(c, src_subst))
                    }
                    CheckedLoopHead::For(p, r) => CheckedLoopHead::For(
                        self.lower_pattern(p, src_subst),
                        self.lower_expr(r, src_subst),
                    ),
                };
                CheckedExprKind::Loop(
                    *id,
                    Box::new(lowered_head),
                    self.lower_block(body, src_subst),
                    cleanup.clone(),
                )
            }
            CheckedExprKind::Transfer {
                exit,
                value,
                cleanup,
            } => CheckedExprKind::Transfer {
                exit: *exit,
                value: value
                    .as_ref()
                    .map(|e| Box::new(self.lower_expr(e, src_subst))),
                cleanup: cleanup.clone(),
            },
        };
        let loans = expr
            .loans
            .iter()
            .map(|loan| crate::checked::CheckedLoan {
                root: loan.root,
                path: loan
                    .path
                    .iter()
                    .map(|p| match p {
                        LoanProjection::Variant(VariantId::Enum(eid, vidx)) => {
                            if let Some(&mono_eid) = self.enum_map.get(&(*eid, Vec::new())) {
                                LoanProjection::Variant(VariantId::Enum(mono_eid, *vidx))
                            } else {
                                *p
                            }
                        }
                        other => *other,
                    })
                    .collect(),
                exclusive: loan.exclusive,
            })
            .collect();
        CheckedExpr {
            id: expr.id,
            span: expr.span,
            ty: mono_ty,
            origins: expr.origins.clone(),
            loans,
            acquisition: expr.acquisition,
            kind,
        }
    }

    fn render_pack<'a>(
        &mut self,
        args: impl Iterator<Item = &'a CheckedArgument>,
        subst: &[Type],
        sink: &Type,
    ) -> Vec<FnId> {
        args.map(|arg| {
            let ty = self.concrete(&arg.value.ty, subst);
            self.resolve_trait_dispatch(
                self.src.builtins.display_trait,
                0,
                &ty,
                &[],
                std::slice::from_ref(sink),
                Self::request_fn,
            )
        })
        .collect()
    }

    fn resolve_trait_dispatch(
        &mut self,
        trait_id: TraitId,
        method_index: usize,
        concrete_recv: &Type,
        concrete_trait_args: &[Type],
        concrete_fn_args: &[Type],
        instantiate: impl FnOnce(&mut Self, FnId, Vec<Type>) -> FnId,
    ) -> FnId {
        let empty = GenericParams::default();
        let tr = &self.src.traits[trait_id.0];
        let method = &tr.methods[method_index];

        // 1. Check explicit CheckedImpl blocks in `self.src.impls`.
        if let Some((impl_id, impl_subst)) = find_matching_impl(
            self.src,
            &empty,
            trait_id,
            concrete_recv,
            concrete_trait_args,
        ) {
            let imp = &self.src.impls[impl_id.0];
            if let Some((_, fn_id)) = imp.methods.iter().find(|(n, _)| *n == method.name) {
                let mut full_subst = impl_subst;
                full_subst.extend(concrete_fn_args.iter().cloned());
                return instantiate(self, *fn_id, full_subst);
            }
            if let Some(default_fn) = method.default_body {
                let mut full_subst = vec![concrete_recv.clone()];
                full_subst.extend(concrete_trait_args.iter().cloned());
                full_subst.extend(concrete_fn_args.iter().cloned());
                return instantiate(self, default_fn, full_subst);
            }
            unreachable!("checked impl missing required method {}", method.name);
        }

        if let Some(default_fn) = method.default_body
            && stable_traversal(self.src, concrete_recv, trait_id)
                .is_some_and(|tr| tr.args == concrete_trait_args)
        {
            let mut full_subst = vec![concrete_recv.clone()];
            full_subst.extend_from_slice(concrete_trait_args);
            full_subst.extend_from_slice(concrete_fn_args);
            return instantiate(self, default_fn, full_subst);
        }

        // 2. Built-in / `@derive` implementations of Equal, Order, Clone.
        let b = self.src.builtins;
        if trait_id == b.equal_trait && method_index == 0 {
            return self.request_derive_eq(concrete_recv);
        }
        if trait_id == b.order_trait && method_index == 0 {
            return self.request_derive_cmp(concrete_recv);
        }
        if trait_id == b.clone_trait && method_index == 0 {
            return self.request_derive_clone(concrete_recv);
        }
        if trait_id == b.hash_trait && method_index == 0 {
            return self.request_derive_hash(concrete_recv, &concrete_fn_args[0]);
        }
        if trait_id == b.hasher_trait && *concrete_recv == Type::NativeHasher {
            return self.request_native_hasher_write();
        }

        unreachable!(
            "checked trait method {}.{} has no concrete impl for {:?}",
            tr.name, method.name, concrete_recv
        );
    }

    // ---- Synthesized monomorphic helpers for `@derive(Equal, Order, Clone)` & built-ins ----

    fn synth_span() -> Span {
        Span {
            file: FileId(u32::MAX),
            start: 0,
            end: 0,
        }
    }

    fn synth_node(&mut self, ty: Type, kind: CheckedExprKind) -> CheckedExpr {
        CheckedExpr {
            id: self.fresh_expr_id(),
            span: Self::synth_span(),
            ty,
            origins: OriginSet::new(),
            loans: Vec::new(),
            acquisition: None,
            kind,
        }
    }

    fn synth_local_place(&mut self, root: LocalId, ty: Type) -> CheckedExpr {
        let span = Self::synth_span();
        self.synth_node(
            ty.clone(),
            CheckedExprKind::Place(CheckedPlace {
                root,
                projections: Vec::new(),
                ty,
                span,
            }),
        )
    }

    fn synth_field_place(&mut self, root: LocalId, field: usize, ty: Type) -> CheckedExpr {
        let span = Self::synth_span();
        self.synth_node(
            ty.clone(),
            CheckedExprKind::Place(CheckedPlace {
                root,
                projections: vec![Projection::Field(field)],
                ty,
                span,
            }),
        )
    }

    fn emit_eq_expr(&mut self, src_ty: &Type, lhs: CheckedExpr, rhs: CheckedExpr) -> CheckedExpr {
        let b = self.src.builtins;
        let empty = GenericParams::default();
        // Explicit impl always wins over structural/primitive.
        if find_matching_impl(self.src, &empty, b.equal_trait, src_ty, &[]).is_some() {
            let fn_id =
                self.resolve_trait_dispatch(b.equal_trait, 0, src_ty, &[], &[], Self::request_fn);
            return self.synth_node(
                Type::Bool,
                CheckedExprKind::Call(
                    CallTarget::Function(fn_id, Vec::new()),
                    vec![
                        CheckedArgument {
                            parameter: 0,
                            acquisition: Acquisition::Read,
                            value: lhs,
                        },
                        CheckedArgument {
                            parameter: 1,
                            acquisition: Acquisition::Read,
                            value: rhs,
                        },
                    ],
                ),
            );
        }
        match src_ty {
            Type::Void | Type::NumericError | Type::SliceError => {
                self.synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(true)))
            }
            Type::Bool
            | Type::Int
            | Type::UInt
            | Type::I8
            | Type::I16
            | Type::I32
            | Type::I64
            | Type::U8
            | Type::U16
            | Type::U32
            | Type::U64
            | Type::RawPtr(..)
            | Type::Str
            | Type::Text => self.synth_node(
                Type::Bool,
                CheckedExprKind::Binary(BinaryOp::Eq, Box::new(lhs), Box::new(rhs)),
            ),
            _ => {
                let fn_id = self.request_derive_eq(src_ty);
                self.synth_node(
                    Type::Bool,
                    CheckedExprKind::Call(
                        CallTarget::Function(fn_id, Vec::new()),
                        vec![
                            CheckedArgument {
                                parameter: 0,
                                acquisition: Acquisition::Read,
                                value: lhs,
                            },
                            CheckedArgument {
                                parameter: 1,
                                acquisition: Acquisition::Read,
                                value: rhs,
                            },
                        ],
                    ),
                )
            }
        }
    }

    fn request_derive_eq(&mut self, src_ty: &Type) -> FnId {
        if let Some(&id) = self.derive_eq_map.get(src_ty) {
            return id;
        }
        let mono_ty = self.mono_type(src_ty);
        let span = Self::synth_span();
        let fn_id = self.reserve_fn();
        self.derive_eq_map.insert(src_ty.clone(), fn_id);
        let params = vec![
            CheckedParam {
                local: LocalId(0),
                name: "self".into(),
                intent: ParamIntent::Read,
                regions: Vec::new(),
                ty: mono_ty.clone(),
                span,
            },
            CheckedParam {
                local: LocalId(1),
                name: "other".into(),
                intent: ParamIntent::Read,
                regions: Vec::new(),
                ty: mono_ty.clone(),
                span,
            },
        ];
        let mut locals = vec![
            CheckedLocal {
                name: "self".into(),
                ty: mono_ty.clone(),
                mutable: false,
                borrowed: false,
                span,
            },
            CheckedLocal {
                name: "other".into(),
                ty: mono_ty.clone(),
                mutable: false,
                borrowed: false,
                span,
            },
        ];
        self.functions[fn_id.0] = Some(CheckedFunction {
            name: format!("__derive_eq_{}", fn_id.0),
            accessor: None,
            inherent_on: None,
            impl_trait: None,
            impl_generic_count: 0,
            is_pub: false,
            is_builtin: true,
            generics: GenericParams::default(),
            params: params.clone(),
            return_ty: Type::Bool,
            result_header_err: None,
            from_params: Vec::new(),
            locals: Vec::new(),
            body: CheckedBlock {
                span,
                statements: Vec::new(),
                tail: None,
                ty: Type::Bool,
                cleanup: Vec::new(),
                exit: Some(Exit::Return),
            },
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            once_captures: Vec::new(),
            span,
        });

        let body_expr = match src_ty {
            Type::Box(elem) => self.synth_box_compare(elem, false),
            Type::Void | Type::NumericError | Type::SliceError | Type::Never => {
                self.synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(true)))
            }
            Type::Bool
            | Type::Int
            | Type::UInt
            | Type::I8
            | Type::I16
            | Type::I32
            | Type::I64
            | Type::U8
            | Type::U16
            | Type::U32
            | Type::U64
            | Type::Str
            | Type::Text
            | Type::RawPtr(..)
            | Type::Pool(PoolKind::Id, _) => {
                let a = self.synth_local_place(LocalId(0), mono_ty.clone());
                let b = self.synth_local_place(LocalId(1), mono_ty.clone());
                self.synth_node(
                    Type::Bool,
                    CheckedExprKind::Binary(BinaryOp::Eq, Box::new(a), Box::new(b)),
                )
            }
            Type::Struct(id, args) => {
                let field_src_types: Vec<Type> = self.src.structs[id.0]
                    .fields
                    .iter()
                    .map(|f| self.concrete(&f.ty, args))
                    .collect();
                self.synth_product_eq(&field_src_types)
            }
            Type::Tuple(types) => self.synth_product_eq(types),
            Type::Enum(id, args) => {
                let Type::Enum(mono_eid, _) = mono_ty else {
                    unreachable!()
                };
                let variants: Vec<(VariantId, Vec<Type>)> = self.src.enums[id.0]
                    .variants
                    .iter()
                    .enumerate()
                    .map(|(vidx, v)| {
                        let pts = match &v.payload {
                            VariantPayload::Unit => Vec::new(),
                            VariantPayload::Tuple(ts) => {
                                ts.iter().map(|t| self.concrete(t, args)).collect()
                            }
                            VariantPayload::Record(fs) => {
                                fs.iter().map(|f| self.concrete(&f.ty, args)).collect()
                            }
                        };
                        (VariantId::Enum(mono_eid, vidx), pts)
                    })
                    .collect();
                self.synth_sum_eq(&mono_ty, &variants, &mut locals)
            }
            Type::Option(elem) => {
                let variants = vec![
                    (VariantId::None, Vec::new()),
                    (VariantId::Some, vec![(**elem).clone()]),
                ];
                self.synth_sum_eq(&mono_ty, &variants, &mut locals)
            }
            Type::Result { ok, err } => {
                let variants = vec![
                    (VariantId::Ok, vec![(**ok).clone()]),
                    (VariantId::Err, vec![(**err).clone()]),
                ];
                self.synth_sum_eq(&mono_ty, &variants, &mut locals)
            }
            Type::Array { elem, len } => self.synth_seq_eq(elem, Some(*len), &mono_ty, &mut locals),
            Type::Span(elem) | Type::MutSpan(elem) => {
                self.synth_seq_eq(elem, None, &mono_ty, &mut locals)
            }
            _ => unreachable!("non-Equal type in derive_eq: {src_ty:?}"),
        };

        let function = self.functions[fn_id.0].as_mut().unwrap();
        function.locals = locals;
        function.body = CheckedBlock {
            span,
            statements: Vec::new(),
            tail: Some(Box::new(body_expr)),
            ty: Type::Bool,
            cleanup: Vec::new(),
            exit: Some(Exit::Return),
        };
        fn_id
    }

    fn synth_product_eq(&mut self, field_src_types: &[Type]) -> CheckedExpr {
        if field_src_types.is_empty() {
            return self.synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(true)));
        }
        let mut acc: Option<CheckedExpr> = None;
        for (i, f_src) in field_src_types.iter().enumerate() {
            let f_mono = self.mono_type(f_src);
            let a = self.synth_field_place(LocalId(0), i, f_mono.clone());
            let b = self.synth_field_place(LocalId(1), i, f_mono);
            let eq = self.emit_eq_expr(f_src, a, b);
            acc = Some(match acc {
                None => eq,
                Some(prev) => self.synth_node(
                    Type::Bool,
                    CheckedExprKind::Binary(BinaryOp::And, Box::new(prev), Box::new(eq)),
                ),
            });
        }
        acc.unwrap()
    }

    fn synth_sum_eq(
        &mut self,
        mono_ty: &Type,
        variants: &[(VariantId, Vec<Type>)],
        locals: &mut Vec<CheckedLocal>,
    ) -> CheckedExpr {
        let span = Self::synth_span();
        let mut outer_arms = Vec::with_capacity(variants.len());
        for (vid, field_src_types) in variants {
            let mut a_bindings = Vec::with_capacity(field_src_types.len());
            let mut a_pats = Vec::with_capacity(field_src_types.len());
            let mut b_bindings = Vec::with_capacity(field_src_types.len());
            let mut b_pats = Vec::with_capacity(field_src_types.len());
            for (i, f_src) in field_src_types.iter().enumerate() {
                let f_mono = self.mono_type(f_src);
                let aid = LocalId(locals.len());
                locals.push(CheckedLocal {
                    name: format!("a{i}"),
                    ty: f_mono.clone(),
                    mutable: false,
                    borrowed: false,
                    span,
                });
                a_bindings.push((aid, f_src.clone(), f_mono.clone()));
                a_pats.push((
                    i,
                    CheckedPattern {
                        ty: f_mono.clone(),
                        span,
                        kind: CheckedPatternKind::Bind(aid),
                    },
                ));
                let bid = LocalId(locals.len());
                locals.push(CheckedLocal {
                    name: format!("b{i}"),
                    ty: f_mono.clone(),
                    mutable: false,
                    borrowed: false,
                    span,
                });
                b_bindings.push((bid, f_src.clone(), f_mono.clone()));
                b_pats.push((
                    i,
                    CheckedPattern {
                        ty: f_mono,
                        span,
                        kind: CheckedPatternKind::Bind(bid),
                    },
                ));
            }
            let same_body = if a_bindings.is_empty() {
                self.synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(true)))
            } else {
                let mut acc: Option<CheckedExpr> = None;
                for ((aid, f_src, f_mono), (bid, _, _)) in a_bindings.iter().zip(&b_bindings) {
                    let a = self.synth_local_place(*aid, f_mono.clone());
                    let b = self.synth_local_place(*bid, f_mono.clone());
                    let eq = self.emit_eq_expr(f_src, a, b);
                    acc = Some(match acc {
                        None => eq,
                        Some(prev) => self.synth_node(
                            Type::Bool,
                            CheckedExprKind::Binary(BinaryOp::And, Box::new(prev), Box::new(eq)),
                        ),
                    });
                }
                acc.unwrap()
            };
            let other_scrut = self.synth_local_place(LocalId(1), mono_ty.clone());
            let inner_arms = vec![
                CheckedArm {
                    pattern: CheckedPattern {
                        ty: mono_ty.clone(),
                        span,
                        kind: CheckedPatternKind::Variant(*vid, b_pats),
                    },
                    guard: None,
                    body: same_body,
                    cleanup: Vec::new(),
                },
                CheckedArm {
                    pattern: CheckedPattern {
                        ty: mono_ty.clone(),
                        span,
                        kind: CheckedPatternKind::Wildcard,
                    },
                    guard: None,
                    body: self
                        .synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(false))),
                    cleanup: Vec::new(),
                },
            ];
            let inner_match = self.synth_node(
                Type::Bool,
                CheckedExprKind::Match(Box::new(other_scrut), inner_arms),
            );
            outer_arms.push(CheckedArm {
                pattern: CheckedPattern {
                    ty: mono_ty.clone(),
                    span,
                    kind: CheckedPatternKind::Variant(*vid, a_pats),
                },
                guard: None,
                body: inner_match,
                cleanup: Vec::new(),
            });
        }
        let self_scrut = self.synth_local_place(LocalId(0), mono_ty.clone());
        self.synth_node(
            Type::Bool,
            CheckedExprKind::Match(Box::new(self_scrut), outer_arms),
        )
    }

    fn synth_seq_eq(
        &mut self,
        elem_src: &Type,
        fixed_len: Option<u64>,
        mono_ty: &Type,
        locals: &mut Vec<CheckedLocal>,
    ) -> CheckedExpr {
        let span = Self::synth_span();
        let elem_mono = self.mono_type(elem_src);
        let idx_local = LocalId(locals.len());
        locals.push(CheckedLocal {
            name: "i".into(),
            ty: Type::Int,
            mutable: false,
            borrowed: false,
            span,
        });
        let mut stmts = Vec::new();
        let len_expr = if let Some(n) = fixed_len {
            self.synth_node(
                Type::Int,
                CheckedExprKind::Literal(Constant::Integer(n as i128)),
            )
        } else {
            let a = self.synth_local_place(LocalId(0), mono_ty.clone());
            let b = self.synth_local_place(LocalId(1), mono_ty.clone());
            let len_a = self.synth_node(
                Type::Int,
                CheckedExprKind::Call(
                    CallTarget::Builtin(crate::checked::BuiltinOp::Len),
                    vec![CheckedArgument {
                        parameter: 0,
                        acquisition: Acquisition::Read,
                        value: a,
                    }],
                ),
            );
            let len_b = self.synth_node(
                Type::Int,
                CheckedExprKind::Call(
                    CallTarget::Builtin(crate::checked::BuiltinOp::Len),
                    vec![CheckedArgument {
                        parameter: 0,
                        acquisition: Acquisition::Read,
                        value: b,
                    }],
                ),
            );
            let ne = self.synth_node(
                Type::Bool,
                CheckedExprKind::Binary(BinaryOp::Ne, Box::new(len_a.clone()), Box::new(len_b)),
            );
            let false_val =
                self.synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(false)));
            let ret_false = self.synth_node(
                Type::Never,
                CheckedExprKind::Transfer {
                    exit: Exit::Return,
                    value: Some(Box::new(false_val)),
                    cleanup: Vec::new(),
                },
            );
            let if_ne = self.synth_node(
                Type::Void,
                CheckedExprKind::If(
                    Box::new(CheckedCondition::Value(ne)),
                    CheckedBlock {
                        span,
                        statements: vec![CheckedStmt::Expression(ret_false)],
                        tail: None,
                        ty: Type::Never,
                        cleanup: Vec::new(),
                        exit: None,
                    },
                    None,
                    Vec::new(),
                ),
            );
            stmts.push(CheckedStmt::Expression(if_ne));
            len_a
        };

        let idx_a = self.synth_local_place(idx_local, Type::Int);
        let idx_b = self.synth_local_place(idx_local, Type::Int);
        let a_elem = self.synth_node(
            elem_mono.clone(),
            CheckedExprKind::Place(CheckedPlace {
                root: LocalId(0),
                projections: vec![Projection::Index(Box::new(idx_a))],
                ty: elem_mono.clone(),
                span,
            }),
        );
        let b_elem = self.synth_node(
            elem_mono.clone(),
            CheckedExprKind::Place(CheckedPlace {
                root: LocalId(1),
                projections: vec![Projection::Index(Box::new(idx_b))],
                ty: elem_mono,
                span,
            }),
        );
        let eq = self.emit_eq_expr(elem_src, a_elem, b_elem);
        let not_eq = self.synth_node(
            Type::Bool,
            CheckedExprKind::Unary(crate::checked::UnaryOp::Not, Box::new(eq)),
        );
        let false_val =
            self.synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(false)));
        let ret_false = self.synth_node(
            Type::Never,
            CheckedExprKind::Transfer {
                exit: Exit::Return,
                value: Some(Box::new(false_val)),
                cleanup: Vec::new(),
            },
        );
        let if_not_eq = self.synth_node(
            Type::Void,
            CheckedExprKind::If(
                Box::new(CheckedCondition::Value(not_eq)),
                CheckedBlock {
                    span,
                    statements: vec![CheckedStmt::Expression(ret_false)],
                    tail: None,
                    ty: Type::Never,
                    cleanup: Vec::new(),
                    exit: None,
                },
                None,
                Vec::new(),
            ),
        );
        let zero = self.synth_node(Type::Int, CheckedExprKind::Literal(Constant::Integer(0)));
        let range = self.synth_node(
            Type::Range(Box::new(Type::Int)),
            CheckedExprKind::Range {
                inclusive: false,
                start: Some(Box::new(zero)),
                end: Some(Box::new(len_expr)),
            },
        );
        let loop_expr = self.synth_node(
            Type::Void,
            CheckedExprKind::Loop(
                LoopId(0),
                Box::new(CheckedLoopHead::For(
                    CheckedPattern {
                        ty: Type::Int,
                        span,
                        kind: CheckedPatternKind::Bind(idx_local),
                    },
                    range,
                )),
                CheckedBlock {
                    span,
                    statements: vec![CheckedStmt::Expression(if_not_eq)],
                    tail: None,
                    ty: Type::Void,
                    cleanup: Vec::new(),
                    exit: None,
                },
                Vec::new(),
            ),
        );
        stmts.push(CheckedStmt::Expression(loop_expr));
        let tail = self.synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(true)));
        self.synth_node(
            Type::Bool,
            CheckedExprKind::Block(CheckedBlock {
                span,
                statements: stmts,
                tail: Some(Box::new(tail)),
                ty: Type::Bool,
                cleanup: Vec::new(),
                exit: None,
            }),
        )
    }

    fn ordering_mono(&mut self) -> (EnumId, Type) {
        let id = self.mono_enum(self.src.builtins.ordering_enum, &[]);
        (id, Type::Enum(id, Vec::new()))
    }

    fn synth_ordering(&mut self, ord_id: EnumId, variant: usize) -> CheckedExpr {
        self.synth_node(
            Type::Enum(ord_id, Vec::new()),
            CheckedExprKind::Variant(VariantId::Enum(ord_id, variant), Vec::new()),
        )
    }

    fn emit_cmp_expr(&mut self, src_ty: &Type, lhs: CheckedExpr, rhs: CheckedExpr) -> CheckedExpr {
        let (_, ord_ty) = self.ordering_mono();
        let b = self.src.builtins;
        let empty = GenericParams::default();
        let fn_id = if find_matching_impl(self.src, &empty, b.order_trait, src_ty, &[]).is_some() {
            self.resolve_trait_dispatch(b.order_trait, 0, src_ty, &[], &[], Self::request_fn)
        } else {
            self.request_derive_cmp(src_ty)
        };
        self.synth_node(
            ord_ty,
            CheckedExprKind::Call(
                CallTarget::Function(fn_id, Vec::new()),
                vec![
                    CheckedArgument {
                        parameter: 0,
                        acquisition: Acquisition::Read,
                        value: lhs,
                    },
                    CheckedArgument {
                        parameter: 1,
                        acquisition: Acquisition::Read,
                        value: rhs,
                    },
                ],
            ),
        )
    }

    fn request_derive_cmp(&mut self, src_ty: &Type) -> FnId {
        if let Some(&id) = self.derive_cmp_map.get(src_ty) {
            return id;
        }
        let mono_ty = self.mono_type(src_ty);
        let (ord_id, ord_ty) = self.ordering_mono();
        let span = Self::synth_span();
        let fn_id = self.reserve_fn();
        self.derive_cmp_map.insert(src_ty.clone(), fn_id);
        let params = vec![
            CheckedParam {
                local: LocalId(0),
                name: "self".into(),
                intent: ParamIntent::Read,
                regions: Vec::new(),
                ty: mono_ty.clone(),
                span,
            },
            CheckedParam {
                local: LocalId(1),
                name: "other".into(),
                intent: ParamIntent::Read,
                regions: Vec::new(),
                ty: mono_ty.clone(),
                span,
            },
        ];
        let mut locals = vec![
            CheckedLocal {
                name: "self".into(),
                ty: mono_ty.clone(),
                mutable: false,
                borrowed: false,
                span,
            },
            CheckedLocal {
                name: "other".into(),
                ty: mono_ty.clone(),
                mutable: false,
                borrowed: false,
                span,
            },
        ];
        self.functions[fn_id.0] = Some(CheckedFunction {
            name: format!("__derive_cmp_{}", fn_id.0),
            accessor: None,
            inherent_on: None,
            impl_trait: None,
            impl_generic_count: 0,
            is_pub: false,
            is_builtin: true,
            generics: GenericParams::default(),
            params,
            return_ty: ord_ty.clone(),
            result_header_err: None,
            from_params: Vec::new(),
            locals: Vec::new(),
            body: CheckedBlock {
                span,
                statements: Vec::new(),
                tail: None,
                ty: ord_ty.clone(),
                cleanup: Vec::new(),
                exit: Some(Exit::Return),
            },
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            once_captures: Vec::new(),
            span,
        });

        let body_expr = match src_ty {
            Type::Box(elem) => self.synth_box_compare(elem, true),
            Type::Void | Type::NumericError | Type::SliceError | Type::Never => {
                self.synth_ordering(ord_id, 1)
            }
            Type::Bool
            | Type::Int
            | Type::UInt
            | Type::I8
            | Type::I16
            | Type::I32
            | Type::I64
            | Type::U8
            | Type::U16
            | Type::U32
            | Type::U64
            | Type::RawPtr(..)
            | Type::Str
            | Type::Text => {
                let a1 = self.synth_local_place(LocalId(0), mono_ty.clone());
                let b1 = self.synth_local_place(LocalId(1), mono_ty.clone());
                let lt = self.synth_node(
                    Type::Bool,
                    CheckedExprKind::Binary(BinaryOp::Lt, Box::new(a1), Box::new(b1)),
                );
                let a2 = self.synth_local_place(LocalId(0), mono_ty.clone());
                let b2 = self.synth_local_place(LocalId(1), mono_ty.clone());
                let gt = self.synth_node(
                    Type::Bool,
                    CheckedExprKind::Binary(BinaryOp::Gt, Box::new(a2), Box::new(b2)),
                );
                let less = self.synth_ordering(ord_id, 0);
                let equal = self.synth_ordering(ord_id, 1);
                let greater = self.synth_ordering(ord_id, 2);
                let inner_if = self.synth_node(
                    ord_ty.clone(),
                    CheckedExprKind::If(
                        Box::new(CheckedCondition::Value(gt)),
                        CheckedBlock {
                            span,
                            statements: Vec::new(),
                            tail: Some(Box::new(greater)),
                            ty: ord_ty.clone(),
                            cleanup: Vec::new(),
                            exit: None,
                        },
                        Some(Box::new(equal)),
                        Vec::new(),
                    ),
                );
                self.synth_node(
                    ord_ty.clone(),
                    CheckedExprKind::If(
                        Box::new(CheckedCondition::Value(lt)),
                        CheckedBlock {
                            span,
                            statements: Vec::new(),
                            tail: Some(Box::new(less)),
                            ty: ord_ty.clone(),
                            cleanup: Vec::new(),
                            exit: None,
                        },
                        Some(Box::new(inner_if)),
                        Vec::new(),
                    ),
                )
            }
            Type::Struct(id, args) => {
                let field_src_types: Vec<Type> = self.src.structs[id.0]
                    .fields
                    .iter()
                    .map(|f| self.concrete(&f.ty, args))
                    .collect();
                self.synth_product_cmp(ord_id, &field_src_types)
            }
            Type::Tuple(types) => self.synth_product_cmp(ord_id, types),
            Type::Enum(id, args) => {
                let Type::Enum(mono_eid, _) = mono_ty else {
                    unreachable!()
                };
                let variants: Vec<(VariantId, Vec<Type>)> = self.src.enums[id.0]
                    .variants
                    .iter()
                    .enumerate()
                    .map(|(vidx, v)| {
                        let pts = match &v.payload {
                            VariantPayload::Unit => Vec::new(),
                            VariantPayload::Tuple(ts) => {
                                ts.iter().map(|t| self.concrete(t, args)).collect()
                            }
                            VariantPayload::Record(fs) => {
                                fs.iter().map(|f| self.concrete(&f.ty, args)).collect()
                            }
                        };
                        (VariantId::Enum(mono_eid, vidx), pts)
                    })
                    .collect();
                self.synth_sum_cmp(ord_id, &mono_ty, &variants, &mut locals)
            }
            Type::Option(elem) => {
                let variants = vec![
                    (VariantId::None, Vec::new()),
                    (VariantId::Some, vec![(**elem).clone()]),
                ];
                self.synth_sum_cmp(ord_id, &mono_ty, &variants, &mut locals)
            }
            Type::Result { ok, err } => {
                let variants = vec![
                    (VariantId::Ok, vec![(**ok).clone()]),
                    (VariantId::Err, vec![(**err).clone()]),
                ];
                self.synth_sum_cmp(ord_id, &mono_ty, &variants, &mut locals)
            }
            _ => unreachable!("unsupported Order type in derive_cmp: {src_ty:?}"),
        };

        let function = self.functions[fn_id.0].as_mut().unwrap();
        function.locals = locals;
        function.body = CheckedBlock {
            span,
            statements: Vec::new(),
            tail: Some(Box::new(body_expr)),
            ty: ord_ty,
            cleanup: Vec::new(),
            exit: Some(Exit::Return),
        };
        fn_id
    }

    fn synth_chain_cmp(&mut self, ord_id: EnumId, comparisons: Vec<CheckedExpr>) -> CheckedExpr {
        let ord_ty = Type::Enum(ord_id, Vec::new());
        let span = Self::synth_span();
        let mut acc = self.synth_ordering(ord_id, 1); // Equal
        for cmp in comparisons.into_iter().rev() {
            let less = self.synth_ordering(ord_id, 0);
            let greater = self.synth_ordering(ord_id, 2);
            acc = self.synth_node(
                ord_ty.clone(),
                CheckedExprKind::Match(
                    Box::new(cmp),
                    vec![
                        CheckedArm {
                            pattern: CheckedPattern {
                                ty: ord_ty.clone(),
                                span,
                                kind: CheckedPatternKind::Variant(
                                    VariantId::Enum(ord_id, 0),
                                    Vec::new(),
                                ),
                            },
                            guard: None,
                            body: less,
                            cleanup: Vec::new(),
                        },
                        CheckedArm {
                            pattern: CheckedPattern {
                                ty: ord_ty.clone(),
                                span,
                                kind: CheckedPatternKind::Variant(
                                    VariantId::Enum(ord_id, 1),
                                    Vec::new(),
                                ),
                            },
                            guard: None,
                            body: acc,
                            cleanup: Vec::new(),
                        },
                        CheckedArm {
                            pattern: CheckedPattern {
                                ty: ord_ty.clone(),
                                span,
                                kind: CheckedPatternKind::Variant(
                                    VariantId::Enum(ord_id, 2),
                                    Vec::new(),
                                ),
                            },
                            guard: None,
                            body: greater,
                            cleanup: Vec::new(),
                        },
                    ],
                ),
            );
        }
        acc
    }

    fn synth_product_cmp(&mut self, ord_id: EnumId, field_src_types: &[Type]) -> CheckedExpr {
        let mut cmps = Vec::with_capacity(field_src_types.len());
        for (i, f_src) in field_src_types.iter().enumerate() {
            let f_mono = self.mono_type(f_src);
            let a = self.synth_field_place(LocalId(0), i, f_mono.clone());
            let b = self.synth_field_place(LocalId(1), i, f_mono);
            cmps.push(self.emit_cmp_expr(f_src, a, b));
        }
        self.synth_chain_cmp(ord_id, cmps)
    }

    fn synth_sum_cmp(
        &mut self,
        ord_id: EnumId,
        mono_ty: &Type,
        variants: &[(VariantId, Vec<Type>)],
        locals: &mut Vec<CheckedLocal>,
    ) -> CheckedExpr {
        let ord_ty = Type::Enum(ord_id, Vec::new());
        let span = Self::synth_span();
        let mut outer_arms = Vec::with_capacity(variants.len());
        for (i_idx, (vid_a, fields_a)) in variants.iter().enumerate() {
            let mut a_bindings = Vec::with_capacity(fields_a.len());
            let mut a_pats = Vec::with_capacity(fields_a.len());
            for (i, f_src) in fields_a.iter().enumerate() {
                let f_mono = self.mono_type(f_src);
                let aid = LocalId(locals.len());
                locals.push(CheckedLocal {
                    name: format!("a{i_idx}_{i}"),
                    ty: f_mono.clone(),
                    mutable: false,
                    borrowed: false,
                    span,
                });
                a_bindings.push((aid, f_src.clone(), f_mono.clone()));
                a_pats.push((
                    i,
                    CheckedPattern {
                        ty: f_mono,
                        span,
                        kind: CheckedPatternKind::Bind(aid),
                    },
                ));
            }
            let mut inner_arms = Vec::with_capacity(variants.len());
            for (j_idx, (vid_b, fields_b)) in variants.iter().enumerate() {
                if i_idx == j_idx {
                    let mut b_pats = Vec::with_capacity(fields_b.len());
                    let mut cmps = Vec::with_capacity(fields_b.len());
                    for (i, (aid, f_src, f_mono)) in a_bindings.iter().enumerate() {
                        let bid = LocalId(locals.len());
                        locals.push(CheckedLocal {
                            name: format!("b{j_idx}_{i}"),
                            ty: f_mono.clone(),
                            mutable: false,
                            borrowed: false,
                            span,
                        });
                        b_pats.push((
                            i,
                            CheckedPattern {
                                ty: f_mono.clone(),
                                span,
                                kind: CheckedPatternKind::Bind(bid),
                            },
                        ));
                        let a = self.synth_local_place(*aid, f_mono.clone());
                        let b = self.synth_local_place(bid, f_mono.clone());
                        cmps.push(self.emit_cmp_expr(f_src, a, b));
                    }
                    let body = self.synth_chain_cmp(ord_id, cmps);
                    inner_arms.push(CheckedArm {
                        pattern: CheckedPattern {
                            ty: mono_ty.clone(),
                            span,
                            kind: CheckedPatternKind::Variant(*vid_b, b_pats),
                        },
                        guard: None,
                        body,
                        cleanup: Vec::new(),
                    });
                } else {
                    let ord_variant = if i_idx < j_idx { 0 } else { 2 };
                    let wild_pats: Vec<_> = fields_b
                        .iter()
                        .enumerate()
                        .map(|(i, f_src)| {
                            (
                                i,
                                CheckedPattern {
                                    ty: self.mono_type(f_src),
                                    span,
                                    kind: CheckedPatternKind::Wildcard,
                                },
                            )
                        })
                        .collect();
                    inner_arms.push(CheckedArm {
                        pattern: CheckedPattern {
                            ty: mono_ty.clone(),
                            span,
                            kind: CheckedPatternKind::Variant(*vid_b, wild_pats),
                        },
                        guard: None,
                        body: self.synth_ordering(ord_id, ord_variant),
                        cleanup: Vec::new(),
                    });
                }
            }
            let other_scrut = self.synth_local_place(LocalId(1), mono_ty.clone());
            let inner_match = self.synth_node(
                ord_ty.clone(),
                CheckedExprKind::Match(Box::new(other_scrut), inner_arms),
            );
            outer_arms.push(CheckedArm {
                pattern: CheckedPattern {
                    ty: mono_ty.clone(),
                    span,
                    kind: CheckedPatternKind::Variant(*vid_a, a_pats),
                },
                guard: None,
                body: inner_match,
                cleanup: Vec::new(),
            });
        }
        let self_scrut = self.synth_local_place(LocalId(0), mono_ty.clone());
        self.synth_node(
            ord_ty,
            CheckedExprKind::Match(Box::new(self_scrut), outer_arms),
        )
    }

    fn emit_clone_expr(&mut self, src_ty: &Type, value: CheckedExpr) -> CheckedExpr {
        let b = self.src.builtins;
        let empty = GenericParams::default();
        if find_matching_impl(self.src, &empty, b.clone_trait, src_ty, &[]).is_some() {
            let fn_id =
                self.resolve_trait_dispatch(b.clone_trait, 0, src_ty, &[], &[], Self::request_fn);
            let mono_ty = value.ty.clone();
            return self.synth_node(
                mono_ty,
                CheckedExprKind::Call(
                    CallTarget::Function(fn_id, Vec::new()),
                    vec![CheckedArgument {
                        parameter: 0,
                        acquisition: Acquisition::Read,
                        value,
                    }],
                ),
            );
        }
        match src_ty {
            Type::Void
            | Type::Never
            | Type::Bool
            | Type::Int
            | Type::UInt
            | Type::I8
            | Type::I16
            | Type::I32
            | Type::I64
            | Type::U8
            | Type::U16
            | Type::U32
            | Type::U64
            | Type::F32
            | Type::F64
            | Type::RawPtr(..)
            | Type::Str
            | Type::Args
            | Type::Span(_)
            | Type::NumericError
            | Type::SliceError => value,
            _ => {
                let fn_id = self.request_derive_clone(src_ty);
                let mono_ty = value.ty.clone();
                self.synth_node(
                    mono_ty,
                    CheckedExprKind::Call(
                        CallTarget::Function(fn_id, Vec::new()),
                        vec![CheckedArgument {
                            parameter: 0,
                            acquisition: Acquisition::Read,
                            value,
                        }],
                    ),
                )
            }
        }
    }

    fn request_derive_clone(&mut self, src_ty: &Type) -> FnId {
        if let Some(&id) = self.derive_clone_map.get(src_ty) {
            return id;
        }
        let mono_ty = self.mono_type(src_ty);
        let span = Self::synth_span();
        let fn_id = self.reserve_fn();
        self.derive_clone_map.insert(src_ty.clone(), fn_id);
        let params = vec![CheckedParam {
            local: LocalId(0),
            name: "self".into(),
            intent: ParamIntent::Read,
            regions: Vec::new(),
            ty: mono_ty.clone(),
            span,
        }];
        let mut locals = vec![CheckedLocal {
            name: "self".into(),
            ty: mono_ty.clone(),
            mutable: false,
            borrowed: false,
            span,
        }];
        self.functions[fn_id.0] = Some(CheckedFunction {
            name: format!("__derive_clone_{}", fn_id.0),
            accessor: None,
            inherent_on: None,
            impl_trait: None,
            impl_generic_count: 0,
            is_pub: false,
            is_builtin: true,
            generics: GenericParams::default(),
            params,
            return_ty: mono_ty.clone(),
            result_header_err: None,
            from_params: Vec::new(),
            locals: Vec::new(),
            body: CheckedBlock {
                span,
                statements: Vec::new(),
                tail: None,
                ty: mono_ty.clone(),
                cleanup: Vec::new(),
                exit: Some(Exit::Return),
            },
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            once_captures: Vec::new(),
            span,
        });

        let body_expr = match src_ty {
            Type::Box(elem) => self.synth_box_clone(elem, &mono_ty),
            Type::Struct(id, args) => {
                let Type::Struct(mono_sid, _) = mono_ty else {
                    unreachable!()
                };
                let field_src_types: Vec<Type> = self.src.structs[id.0]
                    .fields
                    .iter()
                    .map(|f| self.concrete(&f.ty, args))
                    .collect();
                let mut fields = Vec::with_capacity(field_src_types.len());
                for (i, f_src) in field_src_types.iter().enumerate() {
                    let f_mono = self.mono_type(f_src);
                    let place = self.synth_field_place(LocalId(0), i, f_mono);
                    let cloned = self.emit_clone_expr(f_src, place);
                    fields.push((i, cloned));
                }
                self.synth_node(mono_ty.clone(), CheckedExprKind::Record(mono_sid, fields))
            }
            Type::Tuple(types) => {
                let mut items = Vec::with_capacity(types.len());
                for (i, f_src) in types.iter().enumerate() {
                    let f_mono = self.mono_type(f_src);
                    let place = self.synth_field_place(LocalId(0), i, f_mono);
                    items.push(self.emit_clone_expr(f_src, place));
                }
                self.synth_node(mono_ty.clone(), CheckedExprKind::Tuple(items))
            }
            Type::Array { elem, len } => {
                let elem_mono = self.mono_type(elem);
                let mut items = Vec::with_capacity(*len as usize);
                for i in 0..*len {
                    let idx_expr = self.synth_node(
                        Type::Int,
                        CheckedExprKind::Literal(Constant::Integer(i as i128)),
                    );
                    let place = self.synth_node(
                        elem_mono.clone(),
                        CheckedExprKind::Place(CheckedPlace {
                            root: LocalId(0),
                            projections: vec![Projection::Index(Box::new(idx_expr))],
                            ty: elem_mono.clone(),
                            span,
                        }),
                    );
                    items.push(self.emit_clone_expr(elem, place));
                }
                self.synth_node(mono_ty.clone(), CheckedExprKind::Array(items))
            }
            Type::Enum(id, args) => {
                let Type::Enum(mono_eid, _) = mono_ty else {
                    unreachable!()
                };
                let variants: Vec<(VariantId, Vec<Type>)> = self.src.enums[id.0]
                    .variants
                    .iter()
                    .enumerate()
                    .map(|(vidx, v)| {
                        let pts = match &v.payload {
                            VariantPayload::Unit => Vec::new(),
                            VariantPayload::Tuple(ts) => {
                                ts.iter().map(|t| self.concrete(t, args)).collect()
                            }
                            VariantPayload::Record(fs) => {
                                fs.iter().map(|f| self.concrete(&f.ty, args)).collect()
                            }
                        };
                        (VariantId::Enum(mono_eid, vidx), pts)
                    })
                    .collect();
                self.synth_sum_clone(&mono_ty, &variants, &mut locals)
            }
            Type::Option(elem) => {
                let variants = vec![
                    (VariantId::None, Vec::new()),
                    (VariantId::Some, vec![(**elem).clone()]),
                ];
                self.synth_sum_clone(&mono_ty, &variants, &mut locals)
            }
            Type::Result { ok, err } => {
                let variants = vec![
                    (VariantId::Ok, vec![(**ok).clone()]),
                    (VariantId::Err, vec![(**err).clone()]),
                ];
                self.synth_sum_clone(&mono_ty, &variants, &mut locals)
            }
            _ => self.synth_local_place(LocalId(0), mono_ty.clone()),
        };

        let function = self.functions[fn_id.0].as_mut().unwrap();
        function.locals = locals;
        function.body = CheckedBlock {
            span,
            statements: Vec::new(),
            tail: Some(Box::new(body_expr)),
            ty: mono_ty,
            cleanup: Vec::new(),
            exit: Some(Exit::Return),
        };
        fn_id
    }

    fn synth_sum_clone(
        &mut self,
        mono_ty: &Type,
        variants: &[(VariantId, Vec<Type>)],
        locals: &mut Vec<CheckedLocal>,
    ) -> CheckedExpr {
        let span = Self::synth_span();
        let mut arms = Vec::with_capacity(variants.len());
        for (vid, field_src_types) in variants {
            let mut pats = Vec::with_capacity(field_src_types.len());
            let mut values = Vec::with_capacity(field_src_types.len());
            for (i, f_src) in field_src_types.iter().enumerate() {
                let f_mono = self.mono_type(f_src);
                let lid = LocalId(locals.len());
                locals.push(CheckedLocal {
                    name: format!("c{i}"),
                    ty: f_mono.clone(),
                    mutable: false,
                    borrowed: false,
                    span,
                });
                pats.push((
                    i,
                    CheckedPattern {
                        ty: f_mono.clone(),
                        span,
                        kind: CheckedPatternKind::Bind(lid),
                    },
                ));
                let place = self.synth_local_place(lid, f_mono);
                values.push((i, self.emit_clone_expr(f_src, place)));
            }
            arms.push(CheckedArm {
                pattern: CheckedPattern {
                    ty: mono_ty.clone(),
                    span,
                    kind: CheckedPatternKind::Variant(*vid, pats),
                },
                guard: None,
                body: self.synth_node(mono_ty.clone(), CheckedExprKind::Variant(*vid, values)),
                cleanup: Vec::new(),
            });
        }
        let scrut = self.synth_local_place(LocalId(0), mono_ty.clone());
        self.synth_node(
            mono_ty.clone(),
            CheckedExprKind::Match(Box::new(scrut), arms),
        )
    }
}

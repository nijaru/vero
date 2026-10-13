mod literals;
mod numbers;
pub(super) use numbers::Numbers;

use crate::ir::{
    self, Ty,
    loans::LoanId,
    origins::{Bounds, Origin},
    parameters::TypeRequirement,
};
use crate::source::Span;
use std::collections::{BTreeMap, BTreeSet};

// Equality of application arguments is distinct from outlives and from the
// address/authority graph. Only flexible variables acquire substitution links.
pub(super) struct OriginCheckpoint {
    links: BTreeMap<Origin, Origin>,
    suppliers: BTreeMap<Origin, BTreeSet<LoanId>>,
    outlives: BTreeSet<(Origin, Origin)>,
    type_demands: BTreeMap<(Ty, Origin), Span>,
    type_witnesses: BTreeSet<(Ty, Origin)>,
    revision: usize,
}

#[derive(Default)]
pub(super) struct Inference {
    links: BTreeMap<Origin, Origin>,
    suppliers: BTreeMap<Origin, BTreeSet<LoanId>>,
    outlives: BTreeSet<(Origin, Origin)>,
    type_demands: BTreeMap<(Ty, Origin), Span>,
    type_witnesses: BTreeSet<(Ty, Origin)>,
    revision: usize,
    // Lexical numeric facts are independent of conditional origin evidence.
    pub numbers: Numbers,
}

impl Inference {
    pub fn resolve(&self, mut origin: Origin) -> Origin {
        while let Some(&next) = self.links.get(&origin) {
            origin = next;
        }
        origin
    }

    pub fn ty(&self, ty: &Ty) -> Ty {
        self.numbers
            .ty(&ty.substitute(&|origin| self.resolve(origin)))
    }

    pub fn revision(&self) -> usize {
        self.revision + self.numbers.revision
    }

    pub fn with_numbers(numbers: Numbers) -> Self {
        assert!(
            numbers.finalized,
            "lexical numeric selection precedes access checking"
        );
        Self {
            numbers,
            ..Self::default()
        }
    }

    pub fn numeric_compatible(&self, left: &Ty, right: &Ty) -> bool {
        let left = self.numbers.ty(left);
        let right = self.numbers.ty(right);
        match (&left, &right) {
            (
                Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_),
                Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_),
            ) => left == right,
            (
                Ty::Reference { referent: left, .. },
                Ty::Reference {
                    referent: right, ..
                },
            )
            | (Ty::List(left), Ty::List(right)) => self.numeric_compatible(left, right),
            (Ty::Result(a, b), Ty::Result(c, d)) => {
                self.numeric_compatible(a, c) && self.numeric_compatible(b, d)
            }
            _ => true,
        }
    }

    pub fn origin_checkpoint(&self) -> OriginCheckpoint {
        OriginCheckpoint {
            links: self.links.clone(),
            suppliers: self.suppliers.clone(),
            outlives: self.outlives.clone(),
            type_demands: self.type_demands.clone(),
            type_witnesses: self.type_witnesses.clone(),
            revision: self.revision,
        }
    }

    pub fn restore_origins(&mut self, previous: OriginCheckpoint) {
        // Numeric type constraints are lexical facts, not conditional runtime
        // loan evidence. Hypothetical source still constrains the one binding.
        self.links = previous.links;
        self.suppliers = previous.suppliers;
        self.outlives = previous.outlives;
        self.type_demands = previous.type_demands;
        self.type_witnesses = previous.type_witnesses;
        self.revision = previous.revision;
    }

    pub fn compatible(&self, left: Origin, right: Origin, bounds: &Bounds) -> bool {
        let left = self.resolve(left);
        let right = self.resolve(right);
        left == right
            || matches!(left, Origin::Inferred { .. })
            || matches!(right, Origin::Inferred { .. })
            || (bounds.outlives(left, right) && bounds.outlives(right, left))
    }

    pub fn equate(&mut self, left: Origin, right: Origin, bounds: &Bounds) -> bool {
        let left = self.resolve(left);
        let right = self.resolve(right);
        if left == right {
            return true;
        }
        let (from, to) = match (left, right) {
            (Origin::Inferred { .. }, Origin::Inferred { .. }) => {
                (left.max(right), left.min(right))
            }
            (Origin::Inferred { .. }, _) => (left, right),
            (_, Origin::Inferred { .. }) => (right, left),
            _ => return self.compatible(left, right, bounds),
        };
        // Canonical flexible representatives only link towards a smaller
        // representative or a rigid anchor, so links cannot form cycles.
        self.links.insert(from, to);
        self.revision += 1;
        true
    }

    pub fn applications(
        &mut self,
        actual: &Ty,
        expected: &Ty,
        invariant: bool,
        bounds: &Bounds,
    ) -> bool {
        let actual = self.ty(actual);
        let expected = self.ty(expected);
        match (&actual, &expected) {
            (
                Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_),
                Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_),
            ) => actual == expected,
            (Ty::ByteView(a), Ty::ByteView(b)) | (Ty::TextView(a), Ty::TextView(b)) => {
                !invariant || self.equate(*a, *b, bounds)
            }
            (
                Ty::Reference {
                    origin: a,
                    access: x,
                    referent: t,
                },
                Ty::Reference {
                    origin: b,
                    access: y,
                    referent: u,
                },
            ) => {
                x == y
                    && (!invariant || self.equate(*a, *b, bounds))
                    && self.applications(t, u, true, bounds)
            }
            (Ty::List(a), Ty::List(b)) => self.applications(a, b, true, bounds),
            (Ty::Result(a, b), Ty::Result(c, d)) => {
                self.applications(a, c, true, bounds) && self.applications(b, d, true, bounds)
            }
            (Ty::Record(a, x), Ty::Record(b, y)) | (Ty::Enum(a, x), Ty::Enum(b, y)) => {
                a == b
                    && x.len() == y.len()
                    && x.iter().zip(y).all(|(x, y)| match (x, y) {
                        (
                            crate::ir::parameters::Argument::Origin(x),
                            crate::ir::parameters::Argument::Origin(y),
                        ) => self.equate(*x, *y, bounds),
                        (
                            crate::ir::parameters::Argument::Type(x),
                            crate::ir::parameters::Argument::Type(y),
                        ) => self.applications(x, y, true, bounds),
                        _ => false,
                    })
            }
            _ => actual == expected,
        }
    }

    pub fn supply(&mut self, origin: Origin, roots: impl IntoIterator<Item = LoanId>) {
        if !matches!(origin, Origin::Inferred { .. }) {
            return;
        }
        let suppliers = self.suppliers.entry(origin).or_default();
        let before = suppliers.len();
        suppliers.extend(roots);
        self.revision += usize::from(suppliers.len() != before);
    }

    pub fn has_suppliers(&self, origin: Origin, loans: &crate::ir::loans::Loans) -> bool {
        let origin = self.resolve(origin);
        self.suppliers.iter().any(|(&key, roots)| {
            loans.has_data(roots.iter().copied()) && self.resolve(key) == origin
        })
    }

    pub fn require(&mut self, longer: Origin, shorter: Origin) {
        self.revision += usize::from(self.outlives.insert((longer, shorter)));
    }

    pub fn require_type(&mut self, required: &TypeRequirement, span: Span) {
        let TypeRequirement::Outlives { ty, origin } = required else {
            unreachable!("Copy is proved during lexical closing")
        };
        let key = (ty.clone(), *origin);
        if let std::collections::btree_map::Entry::Vacant(entry) = self.type_demands.entry(key) {
            entry.insert(span);
            self.revision += 1;
        }
    }

    // This is validity of an already checked borrow, not a representative
    // origin, loan DATA, or permission for an opaque family.
    pub fn witness_type(&mut self, program: &ir::CheckedProgram, ty: &Ty, origin: Origin) {
        let required = TypeRequirement::Outlives {
            ty: ty.clone(),
            origin,
        };
        let mut scope = super::parameters::Scope::body(0, &[]);
        for required in super::parameters::expand_requirements(program, &[required]) {
            scope.require(required);
        }
        for required in scope.type_requirements {
            if let TypeRequirement::Outlives { ty, origin } = required {
                self.revision += usize::from(self.type_witnesses.insert((ty, origin)));
            }
        }
    }

    pub fn type_outlives(
        &self,
        program: &ir::CheckedProgram,
        ty: &Ty,
        origin: Origin,
        signature: &ir::Signature,
    ) -> bool {
        super::parameters::type_outlives(
            program,
            &self.ty(ty),
            self.resolve(origin),
            &self.type_assumptions(signature),
            &self.constraints(&signature.bounds),
        )
    }

    fn type_assumptions(&self, signature: &ir::Signature) -> Vec<TypeRequirement> {
        let mut assumptions = signature.type_requirements.clone();
        assumptions.extend(self.type_witnesses.iter().map(|(ty, origin)| {
            TypeRequirement::Outlives {
                ty: self.ty(ty),
                origin: self.resolve(*origin),
            }
        }));
        assumptions
    }

    // Call only after relation and supplier validation. Requested shortening
    // edges then relate a checked witness region to the demanded region; they
    // do not become new exported declaration assumptions.
    pub fn validate_types(
        &self,
        program: &ir::CheckedProgram,
        signature: &ir::Signature,
        deferred: Option<&OriginCheckpoint>,
        finalize: bool,
    ) -> crate::source::Result<()> {
        let bounds = self.constraints(&signature.bounds);
        let assumptions = self.type_assumptions(signature);
        for ((ty, origin), &span) in &self.type_demands {
            if deferred
                .is_some_and(|previous| previous.type_demands.contains_key(&(ty.clone(), *origin)))
            {
                continue;
            }
            let origin = self.resolve(*origin);
            if !finalize && matches!(origin, Origin::Inferred { .. }) {
                continue;
            }
            let required = TypeRequirement::Outlives {
                ty: self.ty(ty),
                origin,
            };
            super::parameters::prove_requirements(
                program,
                &[required],
                &assumptions,
                &bounds,
                span,
            )?;
        }
        Ok(())
    }

    fn constraints(&self, header: &Bounds) -> Bounds {
        let mut constraints = header.clone();
        for &(longer, shorter) in &self.outlives {
            constraints.require(self.resolve(longer), self.resolve(shorter));
        }
        constraints
    }

    fn nodes(&self, constraints: &Bounds) -> BTreeSet<Origin> {
        constraints
            .iter()
            .flat_map(|(longer, shorter)| [longer, shorter])
            .chain(self.suppliers.keys().map(|&origin| self.resolve(origin)))
            .collect()
    }

    // Requested outlives edges are obligations, not new header assumptions.
    // Flexible regions remain distinct unless a real static demand forces one
    // to be static. All other shortening is checked against supplying loans.
    pub fn validate_relations(&mut self, header: &Bounds) -> bool {
        loop {
            let constraints = self.constraints(header);
            let nodes = self.nodes(&constraints);
            let before = self.revision;
            for &origin in &nodes {
                if matches!(origin, Origin::Inferred { .. })
                    && constraints.outlives(origin, Origin::Static)
                {
                    self.equate(origin, Origin::Static, header);
                }
            }
            if before != self.revision {
                continue;
            }
            for &longer in &nodes {
                if matches!(longer, Origin::Inferred { .. }) {
                    continue;
                }
                for &shorter in &nodes {
                    if !matches!(shorter, Origin::Inferred { .. })
                        && constraints.outlives(longer, shorter)
                        && !header.outlives(longer, shorter)
                    {
                        return false;
                    }
                }
            }
            return true;
        }
    }

    pub fn demands(&self, header: &Bounds) -> Vec<(Origin, &BTreeSet<LoanId>)> {
        let constraints = self.constraints(header);
        let required = self
            .nodes(&constraints)
            .into_iter()
            .filter(|origin| !matches!(origin, Origin::Inferred { .. }))
            .collect::<Vec<_>>();
        let mut demands = vec![];
        for (&origin, roots) in &self.suppliers {
            if !roots.is_empty() {
                let supplied = self.resolve(origin);
                for &required in &required {
                    if constraints.outlives(supplied, required) {
                        demands.push((required, roots));
                    }
                }
            }
        }
        demands
    }

    // Publish canonical types once, after all body constraints and their
    // provenance evidence have been checked. Lowering needs no inference graph.
    pub fn finish(&self, locals: &mut [ir::Local], body: &mut ir::Block) {
        self.locals(locals);
        self.block(body);
    }

    pub fn finish_operands<'a>(
        &self,
        locals: &mut [ir::Local],
        values: impl IntoIterator<Item = &'a mut ir::Expr>,
    ) {
        self.locals(locals);
        for value in values {
            self.expression(value);
        }
    }

    fn locals(&self, locals: &mut [ir::Local]) {
        for local in locals {
            local.ty = self.ty(&local.ty);
        }
    }

    fn block(&self, block: &mut ir::Block) {
        block.ty = self.ty(&block.ty);
        for statement in &mut block.statements {
            match statement {
                ir::Stmt::Let { value, .. }
                | ir::Stmt::Discard { value, .. }
                | ir::Stmt::Destructure { value, .. }
                | ir::Stmt::Return(value)
                | ir::Stmt::Expr(value) => self.expression(value),
                ir::Stmt::Assign { target, value } => {
                    self.expression(target);
                    self.expression(value);
                }
                ir::Stmt::Break { value, .. } => {
                    if let Some(value) = value {
                        self.expression(value);
                    }
                }
                ir::Stmt::Continue { .. } => {}
                ir::Stmt::While {
                    condition, body, ..
                } => {
                    self.expression(condition);
                    self.block(body);
                }
            }
        }
        if let Some(tail) = &mut block.tail {
            self.expression(tail);
        }
    }

    fn expression(&self, expression: &mut ir::Expr) {
        expression.ty = self.ty(&expression.ty);
        if self.numbers.finalized && matches!(expression.kind, ir::ExprKind::NumericLiteral) {
            expression.kind = match self.numbers.value(expression.span) {
                literals::Value::Integer(bits) => ir::ExprKind::Int(bits),
                literals::Value::Float(bits) => ir::ExprKind::Float(bits),
            };
        }
        match &mut expression.kind {
            ir::ExprKind::Sequence {
                prefix, terminal, ..
            } => {
                for operand in prefix {
                    self.expression(&mut operand.value);
                }
                self.expression(terminal);
            }
            ir::ExprKind::Copy(value)
            | ir::ExprKind::Move(value)
            | ir::ExprKind::Coerce(value)
            | ir::ExprKind::Borrow(value)
            | ir::ExprKind::Deref(value)
            | ir::ExprKind::Unary(_, value)
            | ir::ExprKind::Field(value, _)
            | ir::ExprKind::Try(value) => self.expression(value),
            ir::ExprKind::Binary(_, left, right) => {
                self.expression(left);
                self.expression(right);
            }
            ir::ExprKind::Call {
                types,
                origins,
                args,
                ..
            } => {
                for ty in types {
                    *ty = self.ty(ty);
                }
                for origin in origins {
                    *origin = self.resolve(*origin);
                }
                for operand in args {
                    self.expression(&mut operand.value);
                }
            }
            ir::ExprKind::Record { fields } => {
                for (_, value) in fields {
                    self.expression(value);
                }
            }
            ir::ExprKind::Construct { payload, .. } => {
                if let Some(value) = payload {
                    self.expression(value);
                }
            }
            ir::ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                self.expression(condition);
                self.block(then_block);
                if let Some(block) = else_block {
                    self.block(block);
                }
            }
            ir::ExprKind::Match { value, arms, .. } => {
                self.expression(value);
                for arm in arms {
                    self.block(&mut arm.body);
                }
            }
            ir::ExprKind::Block(block) | ir::ExprKind::Loop { body: block } => self.block(block),
            ir::ExprKind::NumericLiteral
            | ir::ExprKind::Float(_)
            | ir::ExprKind::Int(_)
            | ir::ExprKind::Bool(_)
            | ir::ExprKind::Bytes(_)
            | ir::ExprKind::Unit
            | ir::ExprKind::Local(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ir::origins::Owner, source::Span};

    #[test]
    fn application_equality_preserves_phantoms_and_supplier_demands() {
        let site = Span {
            source: 0,
            start: 0,
            end: 1,
        };
        let a = Origin::inferred(0, site, 0);
        let b = Origin::inferred(0, site, 1);
        let rigid = Origin::Parameter {
            owner: Owner::Function(0),
            index: 0,
        };
        let other = Origin::Parameter {
            owner: Owner::Function(0),
            index: 1,
        };
        let mut bounds = Bounds::default();
        bounds.require(rigid, other);
        let mut inference = Inference::default();
        inference.supply(a, [1]);
        inference.supply(b, [2]);
        assert!(inference.applications(
            &Ty::Record(
                0,
                vec![
                    crate::ir::parameters::Argument::Origin(a),
                    crate::ir::parameters::Argument::Origin(b)
                ]
            ),
            &Ty::Record(
                0,
                vec![
                    crate::ir::parameters::Argument::Origin(b),
                    crate::ir::parameters::Argument::Origin(rigid)
                ]
            ),
            false,
            &bounds
        ));
        assert_eq!(
            inference.ty(&Ty::Record(
                0,
                vec![
                    crate::ir::parameters::Argument::Origin(a),
                    crate::ir::parameters::Argument::Origin(b)
                ]
            )),
            Ty::Record(
                0,
                vec![
                    crate::ir::parameters::Argument::Origin(rigid),
                    crate::ir::parameters::Argument::Origin(rigid)
                ]
            )
        );
        assert_eq!(
            inference
                .demands(&Bounds::default())
                .into_iter()
                .map(|(origin, roots)| (origin, roots.iter().copied().collect::<Vec<_>>()))
                .collect::<Vec<_>>(),
            [(rigid, vec![1]), (rigid, vec![2])]
        );
        assert!(!inference.applications(
            &Ty::Enum(0, vec![crate::ir::parameters::Argument::Origin(rigid)]),
            &Ty::Enum(0, vec![crate::ir::parameters::Argument::Origin(other)]),
            false,
            &bounds
        ));
        assert!(inference.applications(
            &Ty::ByteView(b),
            &Ty::ByteView(Origin::Static),
            false,
            &bounds
        ));
        assert_eq!(
            inference.resolve(b),
            rigid,
            "root descriptor shortening is not application equality"
        );
        let revision = inference.revision();
        assert!(inference.applications(
            &Ty::Record(0, vec![crate::ir::parameters::Argument::Origin(b)]),
            &Ty::Record(0, vec![crate::ir::parameters::Argument::Origin(a)]),
            false,
            &bounds
        ));
        assert_eq!(
            inference.revision(),
            revision,
            "rechecking a stable site converges"
        );
    }

    #[test]
    fn deferred_outlives_rechecks_transitive_demands_without_equating_regions() {
        let site = Span {
            source: 0,
            start: 0,
            end: 1,
        };
        let a = Origin::inferred(0, site, 0);
        let b = Origin::inferred(0, site, 1);
        let c = Origin::inferred(0, site, 2);
        let rigid = Origin::Parameter {
            owner: Owner::Function(0),
            index: 0,
        };
        let other = Origin::Parameter {
            owner: Owner::Function(0),
            index: 1,
        };
        let header = Bounds::default();
        let mut inference = Inference::default();
        inference.supply(a, [1, 2]);
        inference.require(a, b);
        inference.require(b, c);
        inference.equate(c, rigid, &header);
        assert!(inference.validate_relations(&header));
        assert_eq!(inference.resolve(a), a, "outlives is not equality");
        assert_eq!(inference.resolve(b), b);
        assert_eq!(
            inference.demands(&header),
            vec![(rigid, &BTreeSet::from([1, 2]))]
        );
        inference.equate(a, other, &header);
        assert!(
            !inference.validate_relations(&header),
            "requested edges cannot prove missing header bounds"
        );
        let mut bounded = Bounds::default();
        bounded.require(other, rigid);
        assert!(inference.validate_relations(&bounded));

        let mut static_inference = Inference::default();
        static_inference.supply(a, [3]);
        static_inference.require(a, b);
        static_inference.require(b, Origin::Static);
        assert!(static_inference.validate_relations(&header));
        assert_eq!(static_inference.resolve(a), Origin::Static);
        assert_eq!(static_inference.resolve(b), Origin::Static);
        assert_eq!(
            static_inference.demands(&header),
            vec![(Origin::Static, &BTreeSet::from([3]))]
        );
        let revision = static_inference.revision();
        static_inference.require(a, b);
        assert!(static_inference.validate_relations(&header));
        assert_eq!(static_inference.revision(), revision);
    }
}

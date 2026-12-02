//! Instantiate checked declaration contracts, without storage or loan evidence.
use super::{
    Names,
    parameters::Scope,
    type_application::{Obligations, TypeApplication},
    types::Position,
};
use crate::ast;
use crate::ir::{
    CheckedProgram, Signature, Ty, TypeVariable,
    origins::{Origin, Owner},
    parameters::{Argument, Parameter, Substitution},
};
use crate::source::{Diagnostic, Result, Span};

pub(super) enum ApplicationKind<'a> {
    Call(&'a dyn Fn(&Ty) -> Ty),
    Value,
}

#[derive(Clone, Copy)]
enum Effects {
    Ordinary,
    Destruction,
    DeferredRelay,
}

pub(super) struct CallHeader<'a> {
    pub declaration: Option<usize>,
    pub signature: &'a Signature,
    pub types: Vec<Ty>,
    pub origins: Vec<Origin>,
    pub writable_receiver: Option<crate::ir::traits::WritableReceiver>,
    pub activation_types: Vec<crate::ir::parameters::TypeRequirement>,
    effects: Effects,
}

impl<'a> CallHeader<'a> {
    #[expect(
        clippy::too_many_arguments,
        reason = "source application and lexical contexts"
    )]
    pub fn source(
        program: &'a CheckedProgram,
        names: &Names<'_>,
        module: usize,
        caller: usize,
        function: usize,
        explicit: Option<&[ast::TypeArg]>,
        arguments: usize,
        receiver: bool,
        kind: ApplicationKind<'_>,
        span: Span,
    ) -> Result<(Self, TypeApplication)> {
        let preview = match kind {
            ApplicationKind::Call(preview) => Some(preview),
            ApplicationKind::Value => None,
        };
        let is_call = preview.is_some();
        let signature = &program.signatures[function];
        if signature.params.len() != arguments + usize::from(receiver) {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!(
                    "{} expects {} argument(s), found {}",
                    signature.name,
                    signature.params.len() - usize::from(receiver),
                    arguments,
                ),
            ));
        }
        let mut scope = Scope::checked_body(program, caller);
        let resolved = names.type_arguments(
            program,
            module,
            Owner::Function(function),
            explicit,
            &mut scope,
            Position::Local,
            span,
        )?;
        let mut origins = (0..signature.parameters.origins.len())
            .map(|index| {
                let parameter = Origin::Parameter {
                    owner: Owner::Function(function),
                    index,
                };
                if is_call && signature.bounds.outlives(parameter, Origin::Static) {
                    Origin::Static
                } else {
                    Origin::inferred(caller, span, index)
                }
            })
            .collect::<Vec<_>>();
        let mut types = (0..signature.parameters.types.len())
            .map(|index| Ty::TypeVariable(TypeVariable::Call(span, index)))
            .collect::<Vec<_>>();
        for (parameter, argument) in signature.parameters.order.iter().zip(resolved.values) {
            match (parameter, argument) {
                (Parameter::Type(index), Argument::Type(ty)) => {
                    types[*index] = ty;
                }
                (Parameter::Origin(index), Argument::Origin(origin)) => {
                    // A static requirement also fixes omitted/placeholder slots.
                    if !matches!(origin, Origin::Inferred { .. }) {
                        origins[*index] = origin;
                    }
                }
                _ => unreachable!("checked function argument kind"),
            }
        }
        super::traits::instantiate_associated(
            program, signature, &mut types, &scope, preview, span,
        )?;
        let header = Self::new(program, function, types, origins);
        header.check_contract_size(resolved.retained.iter().chain(&scope.type_arguments), span)?;
        let mut obligations = Obligations::default();
        for (longer, shorter) in scope.requirements.iter() {
            obligations.requirements.require(longer, shorter);
        }
        if is_call {
            for (longer, shorter) in header.requirements() {
                obligations.requirements.require(longer, shorter);
            }
        }
        obligations.applications.extend(scope.alias_arguments);
        obligations.pointer_wf = scope.pointer_wf;
        // Phantom written origins need an application witness. Ordinary input
        // origins are constrained by operand types even in inactive payload
        // paths; lifetime inference must not demand fabricated loan DATA.
        let incoming = signature
            .params
            .iter()
            .flat_map(|p| super::types::embedded_origins(&p.ty))
            .chain(super::types::embedded_origins(&signature.result))
            .collect::<std::collections::BTreeSet<_>>();
        for parameter in &signature.parameters.order {
            if let Parameter::Origin(index) = parameter {
                let rigid = Origin::Parameter {
                    owner: Owner::Function(function),
                    index: *index,
                };
                if is_call
                    && !incoming.contains(&rigid)
                    && matches!(header.origins[*index], Origin::Inferred { .. })
                {
                    obligations.applications.insert(header.origins[*index]);
                }
            }
        }
        let mut arguments = header.types.clone();
        arguments.extend(resolved.retained);
        arguments.extend(scope.type_arguments);
        let visible = signature
            .params
            .iter()
            .flat_map(|p| super::types::embedded_origins(&header.ty(&p.ty)))
            .chain(super::types::embedded_origins(
                &header.ty(&signature.result),
            ))
            .collect::<std::collections::BTreeSet<_>>();
        obligations.applications.extend(
            arguments
                .iter()
                .flat_map(super::types::embedded_origins)
                .filter(|origin| {
                    matches!(origin, Origin::Inferred { .. }) && !visible.contains(origin)
                }),
        );
        let mut type_requirements = scope.type_requirements;
        if is_call {
            type_requirements.extend(header.type_requirements());
        }
        let application = TypeApplication {
            ty: header.ty(&signature.result),
            arguments,
            type_requirements,
            obligations,
        };
        Ok((header, application))
    }

    pub fn new(
        program: &'a CheckedProgram,
        function: usize,
        types: Vec<Ty>,
        origins: Vec<Origin>,
    ) -> Self {
        let signature = &program.signatures[function];
        assert_eq!(
            types.len(),
            signature.parameters.types.len(),
            "instantiated call types"
        );
        assert_eq!(
            origins.len(),
            signature.parameters.origins.len(),
            "instantiated call origins"
        );
        Self {
            declaration: Some(function),
            signature,
            types,
            origins,
            writable_receiver: program.traits.writable_receivers.get(&function).copied(),
            activation_types: vec![],
            effects: Effects::Ordinary,
        }
    }

    // Only the whole-outcome checker can defer the transition to the caller.
    pub fn defer_relay_effects(mut self) -> Self {
        assert!(matches!(self.effects, Effects::Ordinary));
        self.effects = Effects::DeferredRelay;
        self
    }

    pub fn defers_relay_effects(&self) -> bool {
        matches!(self.effects, Effects::DeferredRelay)
    }

    pub fn check_contract_size<'b>(
        &'b self,
        retained: impl IntoIterator<Item = &'b Ty>,
        span: Span,
    ) -> Result<()> {
        let substitution = self.substitution();
        // Bound expansion and every retained erased term before substitution.
        let mut nodes = 0usize;
        let mut charge = |count: Option<usize>| -> Result<()> {
            nodes = count
                .and_then(|count| nodes.checked_add(count))
                .filter(|count| *count <= super::aliases::MAX_EXPANDED_NODES)
                .ok_or_else(|| super::aliases::size_limit(span))?;
            Ok(())
        };
        for ty in self
            .signature
            .params
            .iter()
            .map(|p| &p.ty)
            .chain(std::iter::once(&self.signature.result))
            .chain(
                self.signature
                    .type_requirements
                    .iter()
                    .flat_map(crate::ir::parameters::TypeRequirement::terms),
            )
        {
            charge(substitution.node_count(ty, super::aliases::MAX_EXPANDED_NODES))?;
        }
        // Already in the caller's namespace, even for a recursive application
        // whose function owner compares equal to the callee's.
        for ty in self.types.iter().chain(retained) {
            charge(crate::ir::parameters::substitution_node_count(
                ty,
                super::aliases::MAX_EXPANDED_NODES,
                |_| None,
            ))?;
        }
        Ok(())
    }

    pub fn destructor(
        program: &'a CheckedProgram,
        function: usize,
        ty: &Ty,
        receiver: Origin,
    ) -> Self {
        let target = program
            .implementation_target(function)
            .expect("checked Drop target");
        let arguments = match ty {
            Ty::Record(_, args) | Ty::Enum(_, args) => args,
            _ => unreachable!("nominal destructor"),
        };
        let parameters = match &target {
            Ty::Record(_, args) | Ty::Enum(_, args) => args,
            _ => unreachable!("nominal Drop target"),
        };
        assert_eq!(
            parameters.len(),
            arguments.len(),
            "Drop target origin arity"
        );
        let mut types = vec![Ty::Unit; program.signatures[function].parameters.types.len()];
        let mut origins = vec![None; program.signatures[function].parameters.origins.len()];
        // Cover phantom implementation binders and nominal-vector permutations.
        for (parameter, argument) in parameters.iter().zip(arguments) {
            match (parameter, argument) {
                (Argument::Type(Ty::Parameter(parameter)), Argument::Type(actual)) if matches!(parameter.owner, Owner::Function(id) if id == function) =>
                {
                    types[parameter.index] = actual.clone();
                }
                (Argument::Origin(parameter), Argument::Origin(argument)) => {
                    let Origin::Parameter {
                        owner: Owner::Function(id),
                        index,
                    } = *parameter
                    else {
                        unreachable!("universal Drop origin binder");
                    };
                    assert_eq!(id, function, "Drop function origin namespace");
                    assert!(
                        origins[index].replace(*argument).is_none(),
                        "unique Drop origin binder"
                    );
                }
                _ => unreachable!("Drop target argument kind"),
            }
        }
        let Ty::Reference {
            origin:
                Origin::Parameter {
                    owner: Owner::Function(id),
                    index,
                },
            ..
        } = program.signatures[function].params[0].ty
        else {
            unreachable!("checked Drop descriptor origin");
        };
        assert_eq!(id, function, "Drop receiver origin namespace");
        assert!(
            origins[index].replace(receiver).is_none(),
            "distinct receiver origin"
        );
        let origins = origins
            .into_iter()
            .map(|o| o.expect("complete Drop origin vector"))
            .collect();
        let mut header = Self::new(program, function, types, origins);
        assert_eq!(header.ty(&target), *ty, "exact cleanup target type");
        header.effects = Effects::Destruction;
        header
    }

    // This limits outgoing descriptor transport, not the receiver's input uses
    // or shape effects. The original self referent is dying; following any
    // descriptor stored in it reaches a different storage route.
    pub fn permits_slot_transport(&self, source: &crate::ir::incoming::Incoming) -> bool {
        use crate::ir::incoming::Step;
        !matches!(self.effects, Effects::Destruction)
            || (source.parameter == 0
                && matches!(source.route.as_slice(), [Step::Dereference, fields @ ..]
                    if fields.iter().all(|step| matches!(step, Step::Component(_)))))
    }

    // A hidden destination is reached through a reference inside an opaque
    // actual, not directly through the original dying receiver.
    pub fn permits_hidden_slot_transport(&self) -> bool {
        !matches!(self.effects, Effects::Destruction)
    }

    pub fn pointer(signature: &'a Signature, origins: Vec<Origin>) -> Self {
        assert_eq!(
            origins.len(),
            signature.parameters.origins.len(),
            "instantiated pointer origins"
        );
        Self {
            declaration: None,
            signature,
            types: vec![],
            origins,
            writable_receiver: None,
            activation_types: vec![],
            effects: Effects::Ordinary,
        }
    }

    pub fn interface(&self) -> crate::ir::loans::Interface {
        match self.declaration {
            Some(function) => crate::ir::loans::Interface::Function(function),
            None => crate::ir::loans::Interface::Pointer(Box::new(crate::ir::PointerContract {
                origin_count: self.signature.parameters.origins.len(),
                bounds: self.signature.bounds.clone(),
                type_requirements: self.signature.type_requirements.clone(),
                params: self
                    .signature
                    .params
                    .iter()
                    .map(|param| param.ty.clone())
                    .collect(),
                result: self.signature.result.clone(),
            })),
        }
    }

    pub fn data(&self, port: &crate::ir::capabilities::Port) -> super::authority::proof::Proof {
        use super::authority::proof::{Fact, Proof};
        self.declaration.map_or_else(Proof::no, |function| {
            Proof::fact(Fact::Data(function, port.clone()))
        })
    }

    // Named and structural contracts have the same finite conditional
    // postconditions. Every producer body checks these on normal exits;
    // recursive assumptions prove neither termination nor physical presence.
    pub fn conditional_data(
        &self,
        port: &crate::ir::capabilities::Port,
    ) -> super::authority::proof::Proof {
        use super::authority::proof::{Fact, Proof};
        match self.declaration {
            _ if port.finite() => Proof::yes(),
            Some(function) => Proof::fact(Fact::DataWhenPresent(function, port.clone())),
            None => {
                unreachable!("admitted finite pointer output")
            }
        }
    }

    // Extra inductive evidence is not an axiom of a pointer type. With no
    // actual incoming supplier, only an established named fact can provide it.
    pub fn established_data(
        &self,
        port: &crate::ir::capabilities::Port,
    ) -> super::authority::proof::Proof {
        use super::authority::proof::{Fact, Proof};
        self.declaration.map_or_else(Proof::no, |function| {
            Proof::fact(Fact::DataWhenPresent(function, port.clone()))
        })
    }

    pub fn lineage(
        &self,
        port: &crate::ir::capabilities::Port,
        access: crate::ir::loans::Access,
    ) -> super::authority::proof::Proof {
        use super::authority::proof::{Fact, Proof};
        match self.declaration {
            _ if access == crate::ir::loans::Access::Exclusive && port.finite() => Proof::yes(),
            Some(function) => Proof::fact(Fact::Derived(function, port.clone())),
            None => Proof::no(),
        }
    }

    pub fn function(&self) -> usize {
        self.declaration.expect("named declaration contract")
    }

    fn substitution(&self) -> Substitution<'_> {
        Substitution::function(self.function(), &self.types, &self.origins)
    }

    pub fn origin(&self, origin: Origin) -> Origin {
        match origin {
            Origin::Parameter {
                owner: Owner::Function(function),
                index,
            } if Some(function) == self.declaration => self.origins[index],
            Origin::Bound { depth: 0, index } if self.declaration.is_none() => self.origins[index],
            Origin::Bound { depth, index } if self.declaration.is_none() => Origin::Bound {
                depth: depth - 1,
                index,
            },
            other => other,
        }
    }
    pub fn ty(&self, ty: &Ty) -> Ty {
        if self.declaration.is_some() {
            self.substitution().ty(ty)
        } else {
            ty.open_bound_origins(&self.origins)
        }
    }
    pub fn type_requirements(&self) -> Vec<crate::ir::parameters::TypeRequirement> {
        self.signature
            .type_requirements
            .iter()
            .map(|required| required.map(|ty| self.ty(ty), |origin| self.origin(origin)))
            .collect()
    }

    pub fn requirements(&self) -> impl Iterator<Item = (Origin, Origin)> + '_ {
        self.signature
            .bounds
            .iter()
            .map(|(a, b)| (self.origin(a), self.origin(b)))
    }
}

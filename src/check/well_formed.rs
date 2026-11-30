use super::types::embedded_origins;
use crate::ir::{
    CheckedProgram, Ty,
    origins::{Bounds, Owner},
};
use crate::source::{Diagnostic, Result, Span};

// Derive every declaration's application requirements, including nested
// applications and all enum alternatives. Only declaration parameters/static
// can occur here, so the monotone closure has a finite set of possible edges.
pub(super) fn nominal_bounds<'a>(
    program: &mut CheckedProgram,
    arguments: impl Fn(Owner) -> &'a [Ty],
) {
    loop {
        let mut changed = false;
        let owners = (0..program.records.len())
            .map(Owner::Record)
            .chain((0..program.enums.len()).map(Owner::Enum));
        for owner in owners {
            let mut derived = Bounds::default();
            let mut typed = vec![];
            let terms = match owner {
                Owner::Record(id) => program.records[id]
                    .fields
                    .iter()
                    .map(|field| &field.ty)
                    .collect::<Vec<_>>(),
                Owner::Enum(id) => program.enums[id]
                    .variants
                    .iter()
                    .filter_map(|(_, payload)| payload.as_ref())
                    .collect(),
                _ => unreachable!("nominal owner"),
            };
            for ty in terms {
                typed.extend(program.value_requirements(ty));
            }
            for ty in arguments(owner) {
                typed.extend(program.type_requirements(ty));
            }
            let retained = match owner {
                Owner::Record(id) => &mut program.records[id].type_requirements,
                Owner::Enum(id) => &mut program.enums[id].type_requirements,
                _ => unreachable!(),
            };
            for required in typed {
                if !retained.contains(&required) {
                    retained.push(required);
                    changed = true;
                }
            }
            match owner {
                Owner::Record(id) => {
                    for field in &program.records[id].fields {
                        requirements(program, &field.ty, &mut derived);
                    }
                }
                Owner::Enum(id) => {
                    for (_, payload) in &program.enums[id].variants {
                        if let Some(ty) = payload {
                            requirements(program, ty, &mut derived);
                        }
                    }
                }
                Owner::Alias(_)
                | Owner::Implementation(_)
                | Owner::Function(_)
                | Owner::TraitMethod(_)
                | Owner::Invocation(_) => {
                    unreachable!("nominal declaration owner")
                }
            }
            for ty in arguments(owner) {
                requirements(program, ty, &mut derived);
            }
            let bounds = match owner {
                Owner::Record(id) => &mut program.records[id].bounds,
                Owner::Enum(id) => &mut program.enums[id].bounds,
                Owner::Alias(_)
                | Owner::Implementation(_)
                | Owner::Function(_)
                | Owner::TraitMethod(_)
                | Owner::Invocation(_) => {
                    unreachable!("nominal declaration owner")
                }
            };
            for (longer, shorter) in derived.iter() {
                if !bounds.outlives(longer, shorter) {
                    bounds.require(longer, shorter);
                    changed = true;
                }
            }
        }
        if !changed {
            return;
        }
    }
}

// The same requirements drive declaration closure, header assumptions, and
// output proof. Nominal argument constraints include phantom positions; they
// are not reconstructed from active borrowed components.
pub(super) fn requirements(program: &CheckedProgram, ty: &Ty, bounds: &mut Bounds) {
    for (longer, shorter) in program.application_bounds(ty) {
        bounds.require(longer, shorter);
    }
    for required in program.application_type_requirements(ty) {
        if let crate::ir::parameters::TypeRequirement::Outlives { ty, origin } = required {
            for nested in embedded_origins(&ty) {
                bounds.require(nested, origin);
            }
        }
    }
    match ty {
        Ty::Record(_, arguments) | Ty::Enum(_, arguments) => {
            for argument in arguments {
                if let crate::ir::parameters::Argument::Type(ty) = argument {
                    requirements(program, ty, bounds);
                }
            }
        }
        // Invocation WF belongs to its pending frame, not surrounding storage.
        Ty::FunctionPointer(_) => {}
        Ty::Tuple(items) => {
            for item in items {
                requirements(program, item, bounds);
            }
        }
        Ty::List(item) | Ty::Slice(item) => requirements(program, item, bounds),
        Ty::Result(ok, error) => {
            requirements(program, ok, bounds);
            requirements(program, error, bounds);
        }
        Ty::Reference {
            origin, referent, ..
        } => {
            for nested in embedded_origins(referent) {
                bounds.require(nested, *origin);
            }
            requirements(program, referent, bounds);
        }
        _ => {}
    }
}

// Input well-formedness supplies assumptions. Outputs must prove the same
// relationships using those assumptions and the explicit header, not the body.
pub(super) fn check(
    program: &CheckedProgram,
    ty: &Ty,
    bounds: &mut Bounds,
    assume: bool,
    span: Span,
) -> Result<()> {
    let mut required = Bounds::default();
    requirements(program, ty, &mut required);
    check_bounds(&required, bounds, assume, span)
}

pub(super) fn check_bounds(
    required: &Bounds,
    bounds: &mut Bounds,
    assume: bool,
    span: Span,
) -> Result<()> {
    for (longer, shorter) in required.iter() {
        if assume {
            bounds.require(longer, shorter);
        } else if !bounds.outlives(longer, shorter) {
            return Err(Diagnostic::new(
                span,
                "B003",
                "output well-formedness requires an origin outlives bound",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::result;
    use super::*;
    use crate::ir::{Enum, Record, loans::Access, origins::Origin};

    #[test]
    fn nominal_requirements_close_over_inactive_phantom_applications() {
        let parameter = |owner, index| Origin::Parameter { owner, index };
        let (p, q, r) = (
            parameter(Owner::Record(0), 0),
            parameter(Owner::Record(0), 1),
            parameter(Owner::Record(0), 2),
        );
        let (a, b) = (
            parameter(Owner::Record(1), 0),
            parameter(Owner::Record(1), 1),
        );
        let (x, y) = (parameter(Owner::Enum(0), 0), parameter(Owner::Enum(0), 1));
        let mut token_bounds = Bounds::default();
        token_bounds.require(a, b);
        let mut program = CheckedProgram {
            implementations: vec![],
            alias_parameters: vec![],
            records: vec![
                Record {
                    module: 0,
                    name: "Wrapper".into(),
                    parameters: crate::ir::parameters::Parameters {
                        types: vec![],
                        origins: vec!["p".into(), "q".into(), "r".into()],
                        order: (0..3)
                            .map(crate::ir::parameters::Parameter::Origin)
                            .collect(),
                        ..Default::default()
                    },
                    type_requirements: vec![],
                    marker: false,
                    copy_marker: true,
                    bounds: Bounds::default(),
                    fields: vec![
                        crate::ir::Field {
                            name: "choice".into(),
                            ty: Ty::Enum(
                                0,
                                vec![
                                    crate::ir::parameters::Argument::Origin(p),
                                    crate::ir::parameters::Argument::Origin(q),
                                ],
                            ),
                            public: false,
                        },
                        crate::ir::Field {
                            name: "through".into(),
                            ty: Ty::Reference {
                                origin: r,
                                access: Access::Shared,
                                referent: Box::new(Ty::Record(
                                    1,
                                    vec![
                                        crate::ir::parameters::Argument::Origin(q),
                                        crate::ir::parameters::Argument::Origin(q),
                                    ],
                                )),
                            },
                            public: false,
                        },
                    ],
                    destructor: None,
                    inhabited: true,
                    copyable: false,
                    needs_drop: true,
                    has_drop_hook: false,
                    contains_borrow: true,
                    must_use: false,
                },
                Record {
                    module: 0,
                    name: "Token".into(),
                    parameters: crate::ir::parameters::Parameters {
                        types: vec![],
                        origins: vec!["a".into(), "b".into()],
                        order: (0..2)
                            .map(crate::ir::parameters::Parameter::Origin)
                            .collect(),
                        ..Default::default()
                    },
                    type_requirements: vec![],
                    marker: false,
                    copy_marker: true,
                    bounds: token_bounds,
                    fields: vec![],
                    destructor: None,
                    inhabited: true,
                    copyable: true,
                    needs_drop: false,
                    has_drop_hook: false,
                    contains_borrow: false,
                    must_use: false,
                },
            ],
            enums: vec![Enum {
                module: 0,
                name: "Choice".into(),
                parameters: crate::ir::parameters::Parameters {
                    types: vec![],
                    origins: vec!["x".into(), "y".into()],
                    order: (0..2)
                        .map(crate::ir::parameters::Parameter::Origin)
                        .collect(),
                    ..Default::default()
                },
                type_requirements: vec![],
                marker: false,
                copy_marker: true,
                bounds: Bounds::default(),
                named_fields: Default::default(),
                variants: vec![
                    ("Empty".into(), None),
                    (
                        "Payload".into(),
                        Some(result(
                            Ty::Integer(crate::ir::IntegerType::I64),
                            Ty::List(Box::new(Ty::Record(
                                1,
                                vec![
                                    crate::ir::parameters::Argument::Origin(x),
                                    crate::ir::parameters::Argument::Origin(y),
                                ],
                            ))),
                        )),
                    ),
                ],
                destructor: None,
                inhabited: true,
                copyable: false,
                needs_drop: true,
                has_drop_hook: false,
                contains_borrow: false,
                must_use: false,
            }],
            signatures: vec![],
            trait_signatures: vec![],
            traits: Default::default(),
            functions: vec![],
            entry: None,
            warnings: vec![],
        };
        nominal_bounds(&mut program, |_| &[]);
        assert!(program.enums[0].bounds.outlives(x, y));
        assert!(program.records[0].bounds.outlives(p, q));
        assert!(program.records[0].bounds.outlives(q, r));
        assert!(program.records[0].bounds.outlives(p, r));
        assert!(!program.records[0].bounds.outlives(r, p));
        let before = program.records[0].bounds.iter().collect::<Vec<_>>();
        nominal_bounds(&mut program, |_| &[]);
        assert_eq!(before, program.records[0].bounds.iter().collect::<Vec<_>>());

        let (f, g, h) = (
            parameter(Owner::Function(0), 0),
            parameter(Owner::Function(0), 1),
            parameter(Owner::Function(0), 2),
        );
        let application = Ty::Record(
            0,
            vec![
                crate::ir::parameters::Argument::Origin(f),
                crate::ir::parameters::Argument::Origin(g),
                crate::ir::parameters::Argument::Origin(h),
            ],
        );
        let span = Span {
            source: 0,
            start: 0,
            end: 1,
        };
        let mut header = Bounds::default();
        assert!(check(&program, &application, &mut header, false, span).is_err());
        assert_eq!(
            header.iter().count(),
            0,
            "outputs cannot add caller requirements"
        );
        check(&program, &application, &mut header, true, span).unwrap();
        assert!(header.outlives(f, h));
        check(
            &program,
            &Ty::Record(
                1,
                vec![
                    crate::ir::parameters::Argument::Origin(f),
                    crate::ir::parameters::Argument::Origin(h),
                ],
            ),
            &mut header,
            false,
            span,
        )
        .unwrap();
        assert!(
            check(
                &program,
                &Ty::Record(
                    1,
                    vec![
                        crate::ir::parameters::Argument::Origin(h),
                        crate::ir::parameters::Argument::Origin(f)
                    ]
                ),
                &mut header,
                false,
                span
            )
            .is_err()
        );
        assert!(
            program
                .borrow_components(&Ty::Record(
                    1,
                    vec![
                        crate::ir::parameters::Argument::Origin(f),
                        crate::ir::parameters::Argument::Origin(h)
                    ]
                ))
                .is_empty(),
            "phantom well-formedness must not manufacture holders"
        );
    }
}

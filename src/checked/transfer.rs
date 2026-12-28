//! Representation proofs for the sealed space-crossing markers. Marker bounds
//! publish the proof, not the layout or the right to construct a nominal value.

use super::representation::{self, Bytes};
use super::types::collect_bound_traits;
use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Default)]
pub(super) struct Facts {
    pub transfer: bool,
    pub zeroable: bool,
}

pub(super) fn facts(program: &CheckedProgram, env: &GenericParams, ty: &Type) -> Facts {
    let Some(proof) = Proofs::new(program, env).of(ty, true) else {
        return Facts::default();
    };
    let transfer = !matches!(proof.shape, Shape::Conditional);
    Facts {
        transfer,
        zeroable: transfer && proof.zeroable,
    }
}

/// Derive may add a conditional field bound, but not a new guarantee in a
/// generic body. A layout depending on type arguments must still be proved
/// at every use of the derived marker under that use's declared bounds.
pub(super) fn valid_zeroable_derive(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
) -> bool {
    let mut assumed = generics.clone();
    let zeroable = TraitRef {
        trait_id: program.builtins.zeroable_trait,
        args: vec![],
    };
    for param in assumed
        .params
        .iter_mut()
        .filter(|param| param.const_ty.is_none())
    {
        param.bounds.push(zeroable.clone());
    }
    Proofs::new(program, &assumed)
        .of(ty, false)
        .is_some_and(|proof| proof.zeroable)
}

#[derive(Clone)]
struct Proof {
    shape: Shape,
    zeroable: bool,
}

#[derive(Clone)]
enum Shape {
    Fixed(Bytes),
    // A marker bound promises a complete, padding-free layout without
    // exposing its size or alignment. Repeating it adds no padding.
    Repeat(Type, u64),
    // Depends on concrete sizes/alignments; never a check-once proof.
    Conditional,
}

impl Shape {
    fn repeat(self, count: u64) -> Option<Self> {
        Some(match self {
            Self::Fixed(bytes) => Self::Fixed(Bytes::new(
                object_size(bytes.size.checked_mul(count)?)?,
                bytes.align,
            )),
            Self::Repeat(ty, n) => Self::Repeat(ty, object_size(n.checked_mul(count)?)?),
            Self::Conditional => Self::Conditional,
        })
    }

    fn packed_fields(fields: impl IntoIterator<Item = Self>) -> Option<Self> {
        let mut result = Self::Fixed(Bytes::EMPTY);
        for field in fields {
            result = match (result, field) {
                (Self::Fixed(a), Self::Fixed(b)) => {
                    if a.field_offset(b)? != a.size {
                        return None; // Implicit padding before the field.
                    }
                    Self::Fixed(a.append(b)?)
                }
                (Self::Fixed(Bytes { size: 0, align: 1 }), field) => field,
                (result, Self::Fixed(Bytes { size: 0, align: 1 })) => result,
                (Self::Repeat(a, n), Self::Repeat(b, m)) if a == b => {
                    Self::Repeat(a, object_size(n.checked_add(m)?)?)
                }
                _ => Self::Conditional,
            };
        }
        if let Self::Fixed(bytes) = result {
            if bytes.finish()?.size != bytes.size {
                return None; // Implicit trailing padding.
            }
            object_size(bytes.size)?;
        }
        Some(result)
    }
}

fn object_size(size: u64) -> Option<u64> {
    (size <= i64::MAX as u64).then_some(size)
}

struct Proofs<'a> {
    program: &'a CheckedProgram,
    env: &'a GenericParams,
    cache: BTreeMap<Type, Option<Proof>>,
    active: BTreeSet<Type>,
}

impl<'a> Proofs<'a> {
    fn new(program: &'a CheckedProgram, env: &'a GenericParams) -> Self {
        Self {
            program,
            env,
            cache: BTreeMap::new(),
            active: BTreeSet::new(),
        }
    }

    fn of(&mut self, ty: &Type, allow_bound: bool) -> Option<Proof> {
        let ty = ty.normalize(self.program, self.env);
        if let Some(cached) = self.cache.get(&ty) {
            return cached.clone();
        }
        if self.active.len() >= 128 || !self.active.insert(ty.clone()) {
            return None;
        }
        let structural = self.structural(&ty);
        let proof = if allow_bound {
            let b = self.program.builtins;
            let bounds = collect_bound_traits(self.program, self.env, &ty);
            let has = |marker| {
                bounds
                    .iter()
                    .any(|tr| tr.trait_id == marker && tr.args.is_empty())
            };
            let zeroable = has(b.zeroable_trait);
            if zeroable || has(b.transfer_trait) || has(b.real_trait) {
                Some(match structural {
                    Some(mut proof) if !matches!(proof.shape, Shape::Conditional) => {
                        proof.zeroable |= zeroable;
                        proof
                    }
                    _ => Proof {
                        shape: Shape::Repeat(ty.clone(), 1),
                        zeroable,
                    },
                })
            } else {
                structural
            }
        } else {
            structural
        };
        self.active.remove(&ty);
        self.cache.insert(ty, proof.clone());
        proof
    }

    fn structural(&mut self, ty: &Type) -> Option<Proof> {
        if let Some((_, bytes)) = representation::scalar(ty) {
            return Some(Proof {
                shape: Shape::Fixed(bytes),
                zeroable: true,
            });
        }
        let program = self.program;
        match ty {
            Type::Void => self.product([]),
            Type::Array { elem, len } => {
                let proof = self.of(elem, true)?;
                let shape = if matches!(proof.shape, Shape::Conditional) {
                    Shape::Conditional
                } else if let Some(n) = len.as_const_integer() {
                    proof.shape.repeat(u64::try_from(n).ok()?)?
                } else if len.has_generic() {
                    Shape::Repeat(ty.clone(), 1)
                } else {
                    return None;
                };
                Some(Proof {
                    shape,
                    zeroable: proof.zeroable,
                })
            }
            Type::Index(bound) => Some(Proof {
                shape: Shape::Fixed(representation::scalar(&Type::Int)?.1),
                zeroable: bound.as_const_integer().is_some_and(|n| n > 0)
                    || collect_bound_traits(self.program, self.env, bound)
                        .iter()
                        .any(|tr| tr.trait_id == self.program.builtins.simd_width_trait),
            }),
            Type::Simd(elem, width) => {
                let shape = match (representation::scalar(elem), width.as_const_integer()) {
                    (Some((_, lane)), Some(n @ 1..=64)) => Shape::Fixed(lane).repeat(n as u64)?,
                    _ if elem.has_generic() || width.has_generic() => Shape::Repeat(ty.clone(), 1),
                    _ => return None,
                };
                Some(Proof {
                    shape,
                    zeroable: true,
                })
            }
            Type::Tuple(items) => self.product(items.iter().cloned()),
            Type::Struct(id, args) => {
                let s = &program.structs[id.0];
                if s.is_view || self.has_possible_drop(ty) {
                    return None;
                }
                let mut proof = self.product(s.fields.iter().map(|f| f.ty.substitute(args)))?;
                proof.zeroable &= program.zeroable_structs.contains(id)
                    || (s.is_pub && s.fields.iter().all(|f| f.is_pub));
                Some(proof)
            }
            Type::Enum(id, args) => {
                let e = &program.enums[id.0];
                if e.is_view || self.has_possible_drop(ty) {
                    return None;
                }
                // Native discriminants are variant indices in declaration order.
                let zero = e.variants.first()?;
                let zero_is_public = e.is_pub
                    && match &zero.payload {
                        VariantPayload::Record(fields) => fields.iter().all(|f| f.is_pub),
                        _ => true,
                    };
                let mut payloads = Vec::with_capacity(e.variants.len());
                for v in &e.variants {
                    payloads.push(match &v.payload {
                        VariantPayload::Unit => self.product([])?,
                        VariantPayload::Tuple(items) => {
                            self.product(items.iter().map(|t| t.substitute(args)))?
                        }
                        VariantPayload::Record(fields) => {
                            self.product(fields.iter().map(|f| f.ty.substitute(args)))?
                        }
                    });
                }
                let mut proof = Self::sum(payloads)?;
                proof.zeroable &= program.zeroable_enums.contains(id) || zero_is_public;
                Some(proof)
            }
            Type::Option(elem) => Self::sum([self.product([])?, self.of(elem, true)?]),
            Type::Result { ok, err } => Self::sum([self.of(ok, true)?, self.of(err, true)?]),
            Type::NumericError | Type::SliceError => Self::sum([self.product([])?]),
            _ => None,
        }
    }

    fn product(&mut self, fields: impl IntoIterator<Item = Type>) -> Option<Proof> {
        let mut zeroable = true;
        let mut shapes = Vec::new();
        for field in fields {
            let proof = self.of(&field, true)?;
            zeroable &= proof.zeroable;
            shapes.push(proof.shape);
        }
        Some(Proof {
            shape: Shape::packed_fields(shapes)?,
            zeroable,
        })
    }

    fn sum(payloads: impl IntoIterator<Item = Proof>) -> Option<Proof> {
        let mut payloads = payloads.into_iter().peekable();
        let zeroable = payloads.peek()?.zeroable;
        let mut storage = Bytes::EMPTY;
        let mut fixed = true;
        for payload in payloads {
            match payload.shape {
                Shape::Fixed(bytes) => storage = storage.union(bytes),
                _ => fixed = false,
            }
        }
        // Inactive payload bytes are explicit storage, initialized by the
        // constructor. Only the native tag/storage product can add padding
        // beyond each active payload's independently checked fields.
        let shape = if fixed {
            Shape::packed_fields([Shape::Fixed(Bytes::TAG), Shape::Fixed(storage.finish()?)])?
        } else if storage.align > Bytes::TAG.align {
            return None; // An unknown alternative cannot eliminate the tag/payload gap.
        } else {
            Shape::Conditional
        };
        Some(Proof { shape, zeroable })
    }

    fn has_possible_drop(&self, ty: &Type) -> bool {
        // A conditional Drop cannot establish its own disjointness through
        // marker bounds. Only rule out a different, wholly concrete instance.
        self.program
            .impls_for_trait(self.program.builtins.drop_trait)
            .iter()
            .any(|&impl_id| {
                let imp = &self.program.impls[impl_id.0];
                let same_nominal = match (ty, &imp.target_ty) {
                    (Type::Struct(a, _), Type::Struct(b, _)) => a == b,
                    (Type::Enum(a, _), Type::Enum(b, _)) => a == b,
                    _ => false,
                };
                same_nominal
                    && (ty == &imp.target_ty
                        || has_unknown_layout(ty)
                        || has_unknown_layout(&imp.target_ty))
            })
    }
}

fn has_unknown_layout(ty: &Type) -> bool {
    if ty.has_generic() || matches!(ty, Type::Opaque(..)) {
        return true;
    }
    let mut any = false;
    ty.map_children(|child| {
        any |= has_unknown_layout(child);
        Type::Void
    });
    any
}

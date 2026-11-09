use super::literals::{Literal, Value};
use crate::{
    ast::NumberKind,
    ir::{FloatType, IntegerType, Ty},
    source::{Diagnostic, Result, Span},
};
use std::collections::{BTreeMap, BTreeSet};

const INTEGERS: u16 = (1 << IntegerType::ALL.len()) - 1;
const F32: u16 = 1 << IntegerType::ALL.len();
const F64: u16 = F32 << 1;
const FLOATS: u16 = F32 | F64;
const _: () = assert!(IntegerType::ALL.len() + 2 <= u16::BITS as usize);
const NUMBERS: u16 = INTEGERS | FLOATS;

struct Node {
    parent: Span,
    domain: u16,
}

enum LiteralState {
    Source(Literal),
    Checked(Value),
}

#[derive(Default)]
pub(in crate::check) struct Numbers {
    nodes: BTreeMap<Span, Node>,
    literals: BTreeMap<Span, LiteralState>,
    pub revision: usize,
    pub finalized: bool,
}

impl Numbers {
    fn bit(ty: &Ty) -> u16 {
        match ty {
            Ty::Integer(kind) => {
                1 << IntegerType::ALL
                    .into_iter()
                    .position(|k| k == *kind)
                    .expect("integer kind")
            }
            Ty::Float(FloatType::F32) => F32,
            Ty::Float(FloatType::F64) => F64,
            _ => 0,
        }
    }

    pub fn variable(&mut self, site: Span) -> Ty {
        assert!(
            !self.finalized,
            "numeric variables belong to lexical elaboration"
        );
        if let std::collections::btree_map::Entry::Vacant(entry) = self.nodes.entry(site) {
            entry.insert(Node {
                parent: site,
                domain: NUMBERS,
            });
            self.revision += 1;
        }
        Ty::NumericVariable(site)
    }

    pub fn integer_variable(&mut self, site: Span) -> Ty {
        let ty = self.variable(site);
        assert!(self.integer(&ty), "integer operand domain");
        ty
    }

    pub fn literal_source(
        &mut self,
        site: Span,
        source: &crate::ast::NumberLiteral,
        negative: bool,
    ) -> Result<Ty> {
        self.literal(site, Literal::new(source, negative))
    }

    fn literal(&mut self, site: Span, value: Literal) -> Result<Ty> {
        let kind = value.kind;
        match self.literals.entry(site) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(LiteralState::Source(value));
            }
            std::collections::btree_map::Entry::Occupied(entry) => {
                let LiteralState::Source(previous) = entry.get() else {
                    unreachable!("literal replay after defaulting")
                };
                assert_eq!(previous, &value, "replayed mathematical literal");
            }
        }
        let ty = self.variable(site);
        if kind == NumberKind::Float && !self.floating(&ty) {
            return Err(Diagnostic::new(
                site,
                "T001",
                "floating literal requires a floating type",
            ));
        }
        if kind == NumberKind::Byte {
            let byte = Ty::Integer(IntegerType::U8);
            if !self.equate(&ty, &byte) {
                return Err(Diagnostic::new(
                    site,
                    "T001",
                    "scalar byte literal has type U8",
                ));
            }
            Ok(byte)
        } else {
            Ok(ty)
        }
    }

    pub fn integer_pattern(&mut self, bound: &crate::ast::IntegerBound) -> Result<(Ty, i128)> {
        let literal = Literal::new(&bound.literal, bound.negative);
        let value = literal.mathematical_integer().ok_or_else(|| {
            Diagnostic::new(
                bound.span,
                "T001",
                "integer pattern literal exceeds the supported integer range",
            )
        })?;
        let ty = self.literal(bound.span, literal)?;
        assert!(self.integer(&ty), "integer literal pattern domain");
        if bound.negative {
            assert!(self.negatable(&ty), "signed literal pattern domain");
        }
        Ok((ty, value))
    }

    fn root(&self, mut site: Span) -> Span {
        loop {
            let parent = self.nodes[&site].parent;
            if parent == site {
                return site;
            }
            site = parent;
        }
    }

    fn domain(&self, ty: &Ty) -> u16 {
        match ty {
            Ty::NumericVariable(site) => self.nodes[&self.root(*site)].domain,
            _ => Self::bit(ty),
        }
    }

    // Query current candidates without selecting a width or using literal
    // magnitudes as fitting hints.
    pub fn integer_kinds(&self, ty: &Ty) -> impl Iterator<Item = IntegerType> {
        let domain = self.domain(ty);
        IntegerType::ALL
            .into_iter()
            .enumerate()
            .filter(move |(index, _)| domain & (1 << index) != 0)
            .map(|(_, kind)| kind)
    }

    pub fn equate(&mut self, left: &Ty, right: &Ty) -> bool {
        assert!(!self.finalized, "numeric equations precede selection");
        let domain = self.domain(left) & self.domain(right);
        if domain == 0 {
            return false;
        }
        let roots = [left, right].map(|ty| match ty {
            Ty::NumericVariable(site) => Some(self.root(*site)),
            _ => None,
        });
        if let Some(root) = roots.into_iter().flatten().min() {
            for site in roots.into_iter().flatten() {
                let node = self.nodes.get_mut(&site).expect("registered number");
                if node.parent != root || node.domain != domain {
                    node.parent = root;
                    node.domain = domain;
                    self.revision += 1;
                }
            }
        }
        true
    }

    fn restrict(&mut self, ty: &Ty, allowed: u16) -> bool {
        assert!(!self.finalized, "numeric domains precede selection");
        let domain = self.domain(ty) & allowed;
        if domain == 0 {
            return false;
        }
        if let Ty::NumericVariable(site) = ty {
            let root = self.root(*site);
            let node = self.nodes.get_mut(&root).expect("registered number");
            self.revision += usize::from(domain != node.domain);
            node.domain = domain;
        }
        true
    }

    pub fn integer(&mut self, ty: &Ty) -> bool {
        self.restrict(ty, INTEGERS)
    }
    pub fn floating(&mut self, ty: &Ty) -> bool {
        self.restrict(ty, FLOATS)
    }
    pub fn negatable(&mut self, ty: &Ty) -> bool {
        let signed = IntegerType::ALL
            .iter()
            .enumerate()
            .fold(FLOATS, |mask, (index, kind)| {
                if kind.signed() {
                    mask | (1 << index)
                } else {
                    mask
                }
            });
        self.restrict(ty, signed)
    }

    pub fn ty(&self, ty: &Ty) -> Ty {
        match ty {
            Ty::NumericVariable(site) => {
                let site = self.root(*site);
                let domain = self.nodes[&site].domain;
                match domain {
                    F32 => Ty::Float(FloatType::F32),
                    F64 => Ty::Float(FloatType::F64),
                    _ if domain.count_ones() == 1 => {
                        Ty::Integer(IntegerType::ALL[domain.trailing_zeros() as usize])
                    }
                    _ => Ty::NumericVariable(site),
                }
            }
            Ty::Reference {
                origin,
                access,
                referent,
            } => Ty::Reference {
                origin: *origin,
                access: *access,
                referent: Box::new(self.ty(referent)),
            },
            Ty::List(item) => Ty::List(Box::new(self.ty(item))),
            Ty::FunctionPointer(params, result) => Ty::FunctionPointer(
                params.iter().map(|ty| self.ty(ty)).collect(),
                Box::new(self.ty(result)),
            ),
            Ty::Result(ok, error) => Ty::Result(Box::new(self.ty(ok)), Box::new(self.ty(error))),
            Ty::Record(id, arguments) => Ty::Record(
                *id,
                arguments
                    .iter()
                    .map(|argument| match argument {
                        crate::ir::parameters::Argument::Type(ty) => {
                            crate::ir::parameters::Argument::Type(self.ty(ty))
                        }
                        crate::ir::parameters::Argument::Origin(origin) => {
                            crate::ir::parameters::Argument::Origin(*origin)
                        }
                    })
                    .collect(),
            ),
            Ty::Enum(id, arguments) => Ty::Enum(
                *id,
                arguments
                    .iter()
                    .map(|argument| match argument {
                        crate::ir::parameters::Argument::Type(ty) => {
                            crate::ir::parameters::Argument::Type(self.ty(ty))
                        }
                        crate::ir::parameters::Argument::Origin(origin) => {
                            crate::ir::parameters::Argument::Origin(*origin)
                        }
                    })
                    .collect(),
            ),
            _ => ty.clone(),
        }
    }

    // Run only after lexical equations and contextual constraints have stalled.
    // A numeric match can then resolve width-dependent catchall reachability;
    // literal validation still waits for the final checked numeric selection.
    fn default_node(node: &mut Node) -> bool {
        if node.domain.count_ones() != 1 {
            // Numeric equality never chooses a fitting width from a literal
            // magnitude. Float-only domains default to F64, others to int.
            let default = if node.domain & INTEGERS != 0 {
                Self::bit(&Ty::Integer(IntegerType::Int))
            } else {
                Self::bit(&Ty::Float(FloatType::F64))
            };
            assert_ne!(node.domain & default, 0);
            node.domain = default;
            true
        } else {
            false
        }
    }

    pub fn select_defaults(&mut self, sites: &BTreeSet<Span>) -> bool {
        let mut changed = false;
        for site in sites {
            let root = self.root(*site);
            changed |= Self::default_node(self.nodes.get_mut(&root).expect("numeric root"));
        }
        self.revision += usize::from(changed);
        changed
    }

    pub fn finalize(&mut self) -> Result<()> {
        assert!(!self.finalized, "numeric literals are selected once");
        for (&site, node) in &mut self.nodes {
            if node.parent == site {
                Self::default_node(node);
            }
        }
        for (&site, state) in &mut self.literals {
            let LiteralState::Source(literal) = state else {
                unreachable!("single numeric defaulting")
            };
            let node = self.nodes[&site].parent;
            // Resolve the representative without borrowing the mutable literal table.
            let mut root = node;
            while self.nodes[&root].parent != root {
                root = self.nodes[&root].parent;
            }
            let domain = self.nodes[&root].domain;
            let (value, selected) = match domain {
                F32 => (literal.float(FloatType::F32), Ty::Float(FloatType::F32)),
                F64 => (literal.float(FloatType::F64), Ty::Float(FloatType::F64)),
                _ => {
                    let kind = IntegerType::ALL[domain.trailing_zeros() as usize];
                    (literal.integer(kind), Ty::Integer(kind))
                }
            };
            let Some(value) = value else {
                let message = match selected {
                    Ty::Float(kind) => {
                        format!("numeric literal rounds to infinity in {}", kind.name())
                    }
                    Ty::Integer(kind) => {
                        format!("integer literal is outside the {} range", kind.name())
                    }
                    _ => unreachable!("selected numeric type"),
                };
                return Err(Diagnostic::new(site, "T001", message));
            };
            *state = LiteralState::Checked(value);
        }
        self.finalized = true;
        Ok(())
    }

    pub(super) fn value(&self, site: Span) -> Value {
        let LiteralState::Checked(value) = self.literals[&site] else {
            unreachable!("literal before defaulting")
        };
        value
    }
}

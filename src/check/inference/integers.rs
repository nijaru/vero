use crate::{
    ir::{IntegerLiteral, IntegerType, Ty},
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeMap;

#[derive(Clone)]
struct Node {
    parent: Span,
    domain: u8,
}

#[derive(Clone, Default)]
pub(super) struct Integers {
    nodes: BTreeMap<Span, Node>,
    literals: BTreeMap<Span, IntegerLiteral>,
    pub revision: usize,
    pub finalized: bool,
}

impl Integers {
    fn bit(kind: IntegerType) -> u8 {
        1 << IntegerType::ALL
            .into_iter()
            .position(|k| k == kind)
            .expect("integer kind")
    }

    pub fn variable(&mut self, site: Span) -> Ty {
        if let std::collections::btree_map::Entry::Vacant(entry) = self.nodes.entry(site) {
            entry.insert(Node {
                parent: site,
                domain: u8::MAX,
            });
            self.revision += 1;
        }
        Ty::IntegerVariable(site)
    }

    pub fn literal(&mut self, site: Span, value: IntegerLiteral) -> Ty {
        if let Some(previous) = self.literals.insert(site, value) {
            assert_eq!(previous, value, "replayed mathematical literal");
        }
        self.variable(site)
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

    fn domain(&self, ty: &Ty) -> u8 {
        match ty {
            Ty::Integer(kind) => Self::bit(*kind),
            Ty::IntegerVariable(site) => self.nodes[&self.root(*site)].domain,
            _ => 0,
        }
    }

    pub fn compatible(&self, left: &Ty, right: &Ty) -> bool {
        self.domain(left) & self.domain(right) != 0
    }

    pub fn equate(&mut self, left: &Ty, right: &Ty) -> bool {
        let domain = self.domain(left) & self.domain(right);
        if domain == 0 {
            return false;
        }
        let roots = [left, right].map(|ty| match ty {
            Ty::IntegerVariable(site) => Some(self.root(*site)),
            _ => None,
        });
        if let Some(root) = roots.into_iter().flatten().min() {
            for site in roots.into_iter().flatten() {
                let node = self.nodes.get_mut(&site).expect("registered integer");
                if node.parent != root || node.domain != domain {
                    node.parent = root;
                    node.domain = domain;
                    self.revision += 1;
                }
            }
        }
        true
    }

    pub fn signed(&mut self, ty: &Ty) -> bool {
        match ty {
            Ty::Integer(kind) => kind.signed(),
            Ty::IntegerVariable(site) => {
                let node = self
                    .nodes
                    .get_mut(&self.root(*site))
                    .expect("registered integer");
                let domain = node.domain & 0x0f;
                if domain == 0 {
                    return false;
                }
                self.revision += usize::from(domain != node.domain);
                node.domain = domain;
                true
            }
            _ => false,
        }
    }

    pub fn ty(&self, ty: &Ty) -> Ty {
        match ty {
            Ty::IntegerVariable(site) => {
                let site = self.root(*site);
                let domain = self.nodes[&site].domain;
                if domain.count_ones() == 1 {
                    Ty::Integer(IntegerType::ALL[domain.trailing_zeros() as usize])
                } else {
                    Ty::IntegerVariable(site)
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
            Ty::Result(ok, error) => Ty::Result(Box::new(self.ty(ok)), Box::new(self.ty(error))),
            _ => ty.clone(),
        }
    }

    pub fn finalize(&mut self) -> Result<()> {
        for (&site, node) in &mut self.nodes {
            if node.parent == site && node.domain.count_ones() != 1 {
                // The only open domains are all integers or signed integers;
                // literal values never bias defaulting toward a fitting width.
                assert_ne!(node.domain & Self::bit(IntegerType::I64), 0);
                node.domain = Self::bit(IntegerType::I64);
            }
        }
        for (&site, &literal) in &self.literals {
            let Ty::Integer(kind) = self.ty(&Ty::IntegerVariable(site)) else {
                unreachable!("defaulted integer");
            };
            if literal.bits(kind).is_none() {
                return Err(Diagnostic::new(
                    site,
                    "T001",
                    format!("integer literal is outside the {} range", kind.name()),
                ));
            }
        }
        self.finalized = true;
        Ok(())
    }
}

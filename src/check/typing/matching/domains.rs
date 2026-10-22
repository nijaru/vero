//! Frozen public pattern worlds used to keep retry effects correlated.
use super::products::{Exclusion, ProductCoverage};
use crate::{
    check::typing::PatternBudget,
    ir::{CheckedProgram, MatchTest, PatternProjection, PatternTest, Ty},
    source::{Result, Span},
};

pub(in crate::check) struct Domain(ProductCoverage);

impl Domain {
    pub fn new(
        program: &CheckedProgram,
        head: &Ty,
        rows: &[Vec<PatternTest>],
        budget: &mut PatternBudget,
        span: Span,
    ) -> Result<Self> {
        let mut product = ProductCoverage::default();
        if !program.inhabited(head) {
            return Ok(Self(product));
        }
        for test in rows.iter().flatten() {
            budget.charge(test.projection.len() + 1, span)?;
            if matches!(test.kind, MatchTest::Variant(_)) {
                product.tag_axis(test, &test.ty, program.variant_tags(&test.ty).len());
            } else {
                product.axis(test, &test.ty);
            }
        }
        product.initialize();
        let mut exclusions = Vec::new();
        for (projection, ty) in product.axes() {
            if !matches!(ty, Ty::Result(..) | Ty::Enum(..) | Ty::BuiltinEnum(..)) {
                continue;
            }
            let guards = projection
                .iter()
                .enumerate()
                .filter_map(|(index, step)| {
                    if let PatternProjection::Variant(tag) = step {
                        Some((projection[..index].to_vec(), MatchTest::Variant(*tag)))
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>();
            for tag in program.variant_tags(ty) {
                budget.charge(guards.len() + 1, span)?;
                if program
                    .payload_type(ty, tag)
                    .as_ref()
                    .is_some_and(|ty| !program.inhabited(ty))
                {
                    let mut tests = guards.clone();
                    tests.push((projection.clone(), MatchTest::Variant(tag)));
                    exclusions.push(Exclusion {
                        tests,
                        unknown: false,
                    });
                }
            }
        }
        product.refresh(&exclusions, budget, span)?;
        Ok(Self(product))
    }

    pub fn empty(&self) -> bool {
        self.0.empty()
    }

    pub fn partition(
        &self,
        tests: &[PatternTest],
        budget: &mut PatternBudget,
        span: Span,
    ) -> Result<(Self, Self)> {
        let (matched, unmatched) = self.0.partition(tests, budget, span)?;
        Ok((Self(matched), Self(unmatched)))
    }
}

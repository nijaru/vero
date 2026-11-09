use super::super::patterns::Budget;
use crate::{
    check::inference::Numbers,
    ir::{IntegerType, MatchTest, PatternProjection, PatternTest, Ty},
    source::{Result, Span},
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Interval {
    low: i128,
    high: i128,
}

impl Interval {
    fn domain(ty: &Ty) -> Self {
        match ty {
            Ty::Bool => Self { low: 0, high: 1 },
            Ty::Integer(kind) => Self {
                low: (*kind).min(),
                high: (*kind).max(),
            },
            // Do not select a width to make a pattern exhaustive. Numeric
            // selection will revisit coverage with the actual fixed domain.
            Ty::NumericVariable(_) => Self {
                low: IntegerType::I64.min(),
                high: IntegerType::U64.max(),
            },
            _ => unreachable!("checked scalar pattern type"),
        }
    }

    fn current(ty: &Ty, numbers: &Numbers) -> Self {
        let ty = numbers.ty(ty);
        if matches!(ty, Ty::NumericVariable(_)) {
            let mut kinds = numbers.integer_kinds(&ty);
            let first = kinds.next().expect("checked integer pattern domain");
            let (low, high) = kinds.fold((first.min(), first.max()), |(low, high), kind| {
                (low.min(kind.min()), high.max(kind.max()))
            });
            Self { low, high }
        } else {
            Self::domain(&ty)
        }
    }

    fn test(test: MatchTest) -> Self {
        match test {
            MatchTest::Bool(value) => Self {
                low: value as i128,
                high: value as i128,
            },
            MatchTest::Integer { low, high } => Self { low, high },
            MatchTest::Variant(tag) => Self {
                low: tag.number() as i128,
                high: tag.number() as i128,
            },
            _ => unreachable!("checked pattern predicate"),
        }
    }

    fn intersect(self, other: Self) -> Self {
        Self {
            low: self.low.max(other.low),
            high: self.high.min(other.high),
        }
    }

    fn empty(self) -> bool {
        self.low > self.high
    }
}

// Tested scalar/tag projections form a finite product carrier. Ancestor-guarded
// exclusions remove impossible tag combinations; inactive payload coordinates
// are padding, not values. Arms constrain their tested axes. Remaining rectangles
// are disjoint, including across arms.
#[derive(Clone, Default)]
pub(super) struct ProductCoverage {
    axes: BTreeMap<Vec<PatternProjection>, usize>,
    types: Vec<Ty>,
    tag_counts: BTreeMap<usize, usize>,
    remaining: Vec<Vec<Interval>>,
    // Derived from the current residual, not accumulated: an inference hole
    // can become inhabited as well as empty between arm bodies.
    known: Option<Vec<Vec<Interval>>>,
}

pub(super) struct Exclusion {
    pub tests: Vec<(Vec<PatternProjection>, MatchTest)>,
    pub unknown: bool,
}

impl ProductCoverage {
    pub fn charge_clone(&self, budget: &mut Budget, span: Span) -> Result<()> {
        budget.charge(1, span)?;
        for projection in self.axes.keys() {
            budget.charge(projection.len() + 1, span)?;
        }
        for row in self.remaining.iter().chain(self.known.iter().flatten()) {
            budget.charge(row.len().max(1), span)?;
        }
        Ok(())
    }

    // Frozen execution domains have no unresolved widths or unknown-world
    // admission question. Keep both sides for guard-false/pattern-false states.
    pub fn partition(
        &self,
        tests: &[PatternTest],
        budget: &mut Budget,
        span: Span,
    ) -> Result<(Self, Self)> {
        self.charge_clone(budget, span)?;
        self.charge_clone(budget, span)?;
        let mut matched = self.clone();
        let mut unmatched = self.clone();
        let mut selected = (0..self.types.len())
            .map(|axis| self.domain(axis, None))
            .collect::<Vec<_>>();
        for test in tests {
            budget.charge(test.projection.len() + 1, span)?;
            let axis = self.axes[&test.projection];
            selected[axis] = selected[axis].intersect(Interval::test(test.kind));
        }
        matched.remaining.clear();
        for row in &self.remaining {
            budget.charge(row.len().max(1), span)?;
            let intersection = row
                .iter()
                .zip(&selected)
                .map(|(&a, &b)| a.intersect(b))
                .collect::<Vec<_>>();
            if !intersection.iter().any(|axis| axis.empty()) {
                matched.remaining.push(intersection);
            }
        }
        Self::subtract(&mut unmatched.remaining, &selected, budget, span)?;
        matched.known = None;
        unmatched.known = None;
        Ok((matched, unmatched))
    }

    pub fn axis(&mut self, test: &PatternTest, ty: &Ty) {
        if !self.axes.contains_key(&test.projection) {
            self.axes.insert(test.projection.clone(), self.types.len());
            self.types.push(ty.clone());
        }
    }

    pub fn tag_axis(&mut self, test: &PatternTest, ty: &Ty, count: usize) {
        assert!(count > 0, "a checked constructor names a declared variant");
        self.axis(test, ty);
        self.tag_counts.insert(self.axes[&test.projection], count);
    }

    pub fn axes(&self) -> impl Iterator<Item = (&Vec<PatternProjection>, &Ty)> {
        self.axes
            .iter()
            .map(|(projection, &index)| (projection, &self.types[index]))
    }

    fn domain(&self, axis: usize, numbers: Option<&Numbers>) -> Interval {
        if let Some(&count) = self.tag_counts.get(&axis) {
            Interval {
                low: 0,
                high: count as i128 - 1,
            }
        } else if let Some(numbers) = numbers {
            Interval::current(&self.types[axis], numbers)
        } else {
            Interval::domain(&self.types[axis])
        }
    }

    pub fn initialize(&mut self) {
        self.remaining.push(
            (0..self.types.len())
                .map(|axis| self.domain(axis, None))
                .collect(),
        );
    }

    pub fn refresh(
        &mut self,
        exclusions: &[Exclusion],
        budget: &mut Budget,
        span: Span,
    ) -> Result<()> {
        let mut unknown = Vec::new();
        for exclusion in exclusions {
            let mut selected = (0..self.types.len())
                .map(|axis| self.domain(axis, None))
                .collect::<Vec<_>>();
            budget.charge(selected.len(), span)?;
            for (projection, test) in &exclusion.tests {
                let axis = self.axes[projection];
                selected[axis] = selected[axis].intersect(Interval::test(*test));
            }
            if exclusion.unknown {
                unknown.push(selected);
            } else {
                Self::subtract(&mut self.remaining, &selected, budget, span)?;
            }
        }
        self.known = if unknown.is_empty() {
            None
        } else {
            budget.charge(self.remaining.iter().map(Vec::len).sum(), span)?;
            let mut known = self.remaining.clone();
            for selected in unknown {
                Self::subtract(&mut known, &selected, budget, span)?;
            }
            Some(known)
        };
        Ok(())
    }

    pub fn empty(&self) -> bool {
        self.remaining.is_empty()
    }

    pub fn definitely_remaining(
        &self,
        numbers: &Numbers,
        budget: &mut Budget,
        span: Span,
    ) -> Result<bool> {
        // For EVERY possible width assignment, SOME remaining rectangle must
        // still have a value. Different widths may use different rectangles.
        // Equal numeric variables share a dimension, not independent choices.
        enum Width {
            Fixed(Interval),
            Inferred(usize),
        }
        let mut variables = BTreeMap::new();
        let mut kinds = Vec::<Vec<IntegerType>>::new();
        let mut axes = Vec::new();
        for (axis, ty) in self.types.iter().enumerate() {
            let ty = numbers.ty(ty);
            axes.push(if let Ty::NumericVariable(site) = ty {
                let index = *variables.entry(site).or_insert_with(|| {
                    let index = kinds.len();
                    kinds.push(numbers.integer_kinds(&ty).collect());
                    index
                });
                Width::Inferred(index)
            } else {
                Width::Fixed(self.domain(axis, Some(numbers)))
            });
        }
        let mut choices = kinds
            .iter()
            .map(|kinds| (1u16 << kinds.len()) - 1)
            .collect::<Vec<_>>();
        let mut rows = Vec::new();
        for rectangle in self.known.as_ref().unwrap_or(&self.remaining) {
            budget.charge(axes.len() + choices.len(), span)?;
            let mut row = choices.clone();
            let mut possible = true;
            for (&range, width) in rectangle.iter().zip(&axes) {
                match width {
                    Width::Fixed(domain) => possible &= !range.intersect(*domain).empty(),
                    Width::Inferred(index) => {
                        let mask =
                            kinds[*index]
                                .iter()
                                .enumerate()
                                .fold(0u16, |mask, (bit, kind)| {
                                    let domain = Interval {
                                        low: (*kind).min(),
                                        high: (*kind).max(),
                                    };
                                    mask | if range.intersect(domain).empty() {
                                        0
                                    } else {
                                        1 << bit
                                    }
                                });
                        row[*index] &= mask;
                        possible &= row[*index] != 0;
                    }
                }
                if !possible {
                    break;
                }
            }
            if possible {
                rows.push(row);
            }
        }
        let rows = rows.iter().map(Vec::as_slice).collect::<Vec<_>>();
        widths_covered(&mut choices, &rows, budget, span)
    }

    pub fn clear(&mut self) {
        self.remaining.clear();
        self.known = None;
    }

    pub fn take(
        &mut self,
        tests: &[PatternTest],
        numbers: &Numbers,
        budget: &mut Budget,
        span: Span,
    ) -> Result<(bool, bool)> {
        budget.charge(self.types.len(), span)?;
        // Earlier arm bodies can refine widths during this lexical walk.
        // Never admit a later filtered candidate from stale outer domains.
        let mut selected = (0..self.types.len())
            .map(|axis| self.domain(axis, Some(numbers)))
            .collect::<Vec<_>>();
        for test in tests {
            let axis = self.axes[&test.projection];
            selected[axis] = selected[axis].intersect(Interval::test(test.kind));
        }
        if selected.iter().any(|interval| interval.empty()) {
            return Ok((false, false));
        }
        let possible = Self::subtract(&mut self.remaining, &selected, budget, span)?;
        let known = if let Some(known) = &mut self.known {
            Self::subtract(known, &selected, budget, span)?
        } else {
            possible
        };
        Ok((possible, known))
    }

    fn subtract(
        residual: &mut Vec<Vec<Interval>>,
        selected: &[Interval],
        budget: &mut Budget,
        span: Span,
    ) -> Result<bool> {
        let mut reached = false;
        let mut remaining = Vec::new();
        for mut rectangle in residual.drain(..) {
            budget.charge(rectangle.len(), span)?;
            if rectangle
                .iter()
                .zip(selected)
                .any(|(&a, &b)| a.intersect(b).empty())
            {
                remaining.push(rectangle);
                continue;
            }
            reached = true;
            // Emit the two outside slabs of each axis, then narrow that axis
            // to the intersection. Later slabs have an intersected prefix, so
            // none overlap. The final intersection is selected and discarded.
            for (axis, &test) in selected.iter().enumerate() {
                let intersection = rectangle[axis].intersect(test);
                if rectangle[axis].low < intersection.low {
                    budget.charge(rectangle.len(), span)?;
                    let mut slab = rectangle.clone();
                    slab[axis].high = intersection.low - 1;
                    remaining.push(slab);
                }
                if intersection.high < rectangle[axis].high {
                    budget.charge(rectangle.len(), span)?;
                    let mut slab = rectangle.clone();
                    slab[axis].low = intersection.high + 1;
                    remaining.push(slab);
                }
                rectangle[axis] = intersection;
            }
        }
        *residual = remaining;
        Ok(reached)
    }
}

// Rectangles induce products of discrete candidate-width masks. Prove their
// union covers all choices, splitting only when no single row covers a region.
// The same work budget bounds this search; no width is selected by the proof.
fn widths_covered(
    choices: &mut [u16],
    rows: &[&[u16]],
    budget: &mut Budget,
    span: Span,
) -> Result<bool> {
    if rows.is_empty() {
        return Ok(false);
    }
    budget.charge(rows.len().saturating_mul(choices.len()), span)?;
    if rows.iter().any(|row| {
        row.iter()
            .zip(choices.iter())
            .all(|(&mask, &choice)| mask & choice == choice)
    }) {
        return Ok(true);
    }
    let axis = rows[0]
        .iter()
        .zip(choices.iter())
        .position(|(&mask, &choice)| mask & choice != choice)
        .expect("non-covering feasible width row");
    let original = choices[axis];
    for bit in 0..u16::BITS {
        let choice = 1 << bit;
        if original & choice == 0 {
            continue;
        }
        choices[axis] = choice;
        let selected = rows
            .iter()
            .copied()
            .filter(|row| row[axis] & choice != 0)
            .collect::<Vec<_>>();
        if !widths_covered(choices, &selected, budget, span)? {
            choices[axis] = original;
            return Ok(false);
        }
    }
    choices[axis] = original;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPAN: Span = Span {
        source: 0,
        start: 0,
        end: 0,
    };

    #[test]
    fn width_proofs_include_native_integer_candidates_above_bit_seven() {
        let choices = (1 << 8) | (1 << 9);
        assert!(!widths_covered(&mut [choices], &[&[1 << 8]], &mut Budget::new(), SPAN).unwrap());
        assert!(
            widths_covered(
                &mut [choices],
                &[&[1 << 8], &[1 << 9]],
                &mut Budget::new(),
                SPAN
            )
            .unwrap()
        );
    }

    #[test]
    fn conditional_tags_keep_inactive_padding_and_refresh_known_worlds() {
        use crate::ir::Tag;
        let inner = Ty::Enum(0, Vec::new());
        let root = Ty::Result(Box::new(inner.clone()), Box::new(Ty::Bool));
        let predicate = |projection, ty, tag| PatternTest {
            projection,
            ty,
            borrow: None,
            kind: MatchTest::Variant(tag),
            span: SPAN,
        };
        let ok = predicate(Vec::new(), root.clone(), Tag::Ok);
        let err = predicate(Vec::new(), root, Tag::Err);
        let nested = predicate(
            vec![PatternProjection::Variant(Tag::Ok)],
            inner,
            Tag::Variant { id: 0, variant: 0 },
        );
        let numbers = Numbers::default();
        let mut coverage = ProductCoverage::default();
        coverage.tag_axis(&ok, &ok.ty, 2);
        coverage.tag_axis(&nested, &nested.ty, 1);
        coverage.initialize();
        // Only (Ok, Only) is invalid. The inactive Only coordinate must not
        // erase the real Err world, nor make the empty Ok payload inhabited.
        let invalid = Exclusion {
            tests: vec![
                (ok.projection.clone(), ok.kind),
                (nested.projection.clone(), nested.kind),
            ],
            unknown: false,
        };
        coverage
            .refresh(&[invalid], &mut Budget::new(), SPAN)
            .unwrap();
        assert_eq!(
            coverage
                .take(
                    std::slice::from_ref(&ok),
                    &numbers,
                    &mut Budget::new(),
                    SPAN
                )
                .unwrap(),
            (false, false)
        );
        assert_eq!(
            coverage
                .take(
                    std::slice::from_ref(&err),
                    &numbers,
                    &mut Budget::new(),
                    SPAN
                )
                .unwrap(),
            (true, true)
        );
        assert!(coverage.empty());

        for inhabited in [true, false] {
            let mut coverage = ProductCoverage::default();
            coverage.tag_axis(&ok, &ok.ty, 2);
            coverage.initialize();
            let unknown = Exclusion {
                tests: vec![(Vec::new(), err.kind)],
                unknown: true,
            };
            coverage
                .refresh(&[unknown], &mut Budget::new(), SPAN)
                .unwrap();
            assert_eq!(
                coverage
                    .take(
                        std::slice::from_ref(&ok),
                        &numbers,
                        &mut Budget::new(),
                        SPAN
                    )
                    .unwrap(),
                (true, true)
            );
            assert!(!coverage.empty());
            assert!(
                !coverage
                    .definitely_remaining(&numbers, &mut Budget::new(), SPAN)
                    .unwrap()
            );
            let exclusions = if inhabited {
                Vec::new()
            } else {
                vec![Exclusion {
                    tests: vec![(Vec::new(), err.kind)],
                    unknown: false,
                }]
            };
            coverage
                .refresh(&exclusions, &mut Budget::new(), SPAN)
                .unwrap();
            assert_eq!(
                coverage
                    .definitely_remaining(&numbers, &mut Budget::new(), SPAN)
                    .unwrap(),
                inhabited
            );
            assert_eq!(
                coverage
                    .take(
                        std::slice::from_ref(&err),
                        &numbers,
                        &mut Budget::new(),
                        SPAN
                    )
                    .unwrap(),
                (inhabited, inhabited)
            );
            assert!(coverage.empty());
        }
    }

    #[test]
    fn frozen_partition_preserves_both_edges_against_a_point_set_oracle() {
        for mask in 0u8..16 {
            for left in [None, Some(false), Some(true)] {
                for right in [None, Some(false), Some(true)] {
                    let points = [[0, 0], [0, 1], [1, 0], [1, 1]];
                    let mut product = ProductCoverage::default();
                    let tests = [left, right]
                        .into_iter()
                        .enumerate()
                        .filter_map(|(axis, value)| {
                            let test = PatternTest {
                                projection: vec![PatternProjection::Field(axis)],
                                ty: Ty::Bool,
                                borrow: None,
                                kind: MatchTest::Bool(value.unwrap_or(false)),
                                span: SPAN,
                            };
                            product.axis(&test, &Ty::Bool);
                            value.map(|_| test)
                        })
                        .collect::<Vec<_>>();
                    product.remaining = points
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| mask & (1 << i) != 0)
                        .map(|(_, point)| {
                            point
                                .iter()
                                .map(|&value| Interval {
                                    low: value,
                                    high: value,
                                })
                                .collect()
                        })
                        .collect();
                    let (yes, no) = product.partition(&tests, &mut Budget::new(), SPAN).unwrap();
                    for (index, point) in points.iter().enumerate() {
                        let present = mask & (1 << index) != 0;
                        let selected = [left, right].iter().zip(point).all(|(filter, &value)| {
                            filter.is_none_or(|filter| filter as i128 == value)
                        });
                        let contains = |edge: &ProductCoverage| {
                            edge.remaining.iter().any(|row| {
                                row.iter().zip(point).all(|(range, &value)| {
                                    range.low <= value && value <= range.high
                                })
                            })
                        };
                        assert_eq!(contains(&yes), present && selected);
                        assert_eq!(contains(&no), present && !selected);
                    }
                }
            }
        }
    }

    #[test]
    fn product_subtraction_matches_a_point_set_oracle() {
        let intervals = [
            Interval { low: 0, high: 0 },
            Interval { low: 1, high: 1 },
            Interval { low: 0, high: 1 },
        ];
        let boxes = intervals
            .into_iter()
            .flat_map(|a| intervals.map(|b| vec![a, b]))
            .collect::<Vec<_>>();
        // Every ordered triple includes overlap, disjoint slabs, diagonals,
        // partial axes and complete coverage. The oracle does no splitting.
        for first in &boxes {
            for second in &boxes {
                for third in &boxes {
                    let mut coverage = ProductCoverage {
                        remaining: vec![vec![intervals[2]; 2]],
                        ..ProductCoverage::default()
                    };
                    let mut points = vec![[0, 0], [0, 1], [1, 0], [1, 1]];
                    for selected in [first, second, third] {
                        let old = points.len();
                        points.retain(|point| {
                            !point
                                .iter()
                                .zip(selected)
                                .all(|(&p, i)| i.low <= p && p <= i.high)
                        });
                        let reached = ProductCoverage::subtract(
                            &mut coverage.remaining,
                            selected,
                            &mut Budget::new(),
                            SPAN,
                        )
                        .unwrap();
                        assert_eq!(reached, old != points.len());
                        for point in [[0, 0], [0, 1], [1, 0], [1, 1]] {
                            let copies = coverage
                                .remaining
                                .iter()
                                .filter(|r| {
                                    point
                                        .iter()
                                        .zip(*r)
                                        .all(|(&p, i)| i.low <= p && p <= i.high)
                                })
                                .count();
                            assert_eq!(copies, usize::from(points.contains(&point)));
                        }
                        assert_eq!(coverage.empty(), points.is_empty());
                    }
                    let masks = [first, second, third].map(|rectangle| {
                        rectangle
                            .iter()
                            .map(|range| {
                                (0..2).fold(0u16, |mask, point| {
                                    mask | if range.low <= point && point <= range.high {
                                        1 << point
                                    } else {
                                        0
                                    }
                                })
                            })
                            .collect::<Vec<_>>()
                    });
                    let rows = masks.iter().map(Vec::as_slice).collect::<Vec<_>>();
                    assert_eq!(
                        widths_covered(&mut [3, 3], &rows, &mut Budget::new(), SPAN).unwrap(),
                        points.is_empty(),
                    );
                }
            }
        }
    }
}

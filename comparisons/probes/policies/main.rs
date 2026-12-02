// Stored-policy comparison; standalone Rust 2024, standard library only.
use std::collections::BTreeSet;

type Rule<'env> = Box<dyn FnMut(u64) -> bool + 'env>;

#[derive(Debug, PartialEq, Eq)]
struct Summary {
    count: usize,
    sum: u64,
}
#[derive(Debug, PartialEq, Eq)]
enum Cause {
    Count,
    Sum,
}
#[derive(Debug, PartialEq, Eq)]
struct Failure {
    partial: Summary,
    row: usize,
    cause: Cause,
}

fn summarize<F: FnMut(u64) -> bool>(values: &[u64], mut keep: F) -> Result<Summary, Failure> {
    let mut partial = Summary { count: 0, sum: 0 };
    for (index, &value) in values.iter().enumerate() {
        if !keep(value) {
            continue;
        }
        let Some(count) = partial.count.checked_add(1) else {
            return Err(Failure {
                partial,
                row: index + 1,
                cause: Cause::Count,
            });
        };
        let Some(sum) = partial.sum.checked_add(value) else {
            return Err(Failure {
                partial,
                row: index + 1,
                cause: Cause::Sum,
            });
        };
        partial = Summary { count, sum };
    }
    Ok(partial)
}
fn through<F: FnMut(u64) -> bool>(values: &[u64], keep: F) -> Result<Summary, Failure> {
    summarize(values, keep)
}
struct Reports<F> {
    keep: F,
}
impl<F: FnMut(u64) -> bool> Reports<F> {
    fn report(&mut self, values: &[u64]) -> Result<Summary, Failure> {
        through(values, &mut self.keep)
    }
}

#[derive(Clone, Copy)]
enum Step {
    Minimum(u64),
    Budget(u64),
}
fn closed(mut steps: Vec<Step>) -> impl FnMut(u64) -> bool {
    move |value| {
        steps.iter_mut().all(|step| match step {
            Step::Minimum(minimum) => value >= *minimum,
            Step::Budget(remaining) => {
                if *remaining == 0 {
                    false
                } else {
                    *remaining -= 1;
                    true
                }
            }
        })
    }
}
fn open<'env>(mut entries: Vec<Rule<'env>>) -> impl FnMut(u64) -> bool + 'env {
    move |value| entries.iter_mut().all(|entry| entry(value))
}

#[derive(Debug, PartialEq, Eq)]
enum ConfigError {
    UnknownProvider,
    ZeroStride,
}
mod minimum {
    use super::{ConfigError, Rule};
    pub fn make(threshold: u64) -> Result<Rule<'static>, ConfigError> {
        Ok(Box::new(move |value| value >= threshold))
    }
}
mod budget {
    use super::{ConfigError, Rule};
    pub fn make(mut remaining: u64) -> Result<Rule<'static>, ConfigError> {
        Ok(Box::new(move |_| {
            if remaining == 0 {
                false
            } else {
                remaining -= 1;
                true
            }
        }))
    }
}
mod every_nth {
    use super::{ConfigError, Rule};
    pub fn make(stride: u64) -> Result<Rule<'static>, ConfigError> {
        if stride == 0 {
            return Err(ConfigError::ZeroStride);
        }
        let mut cursor = 0;
        Ok(Box::new(move |_| {
            cursor += 1;
            if cursor == stride {
                cursor = 0;
                true
            } else {
                false
            }
        }))
    }
}
mod membership {
    use super::{BTreeSet, Rule};
    struct State<'env> {
        allowed: BTreeSet<u64>,
        remaining: u64,
        drops: &'env mut usize,
    }
    impl State<'_> {
        fn accept(&mut self, value: u64) -> bool {
            if self.remaining == 0 {
                return false;
            }
            self.remaining -= 1;
            self.allowed.contains(&value)
        }
    }
    impl Drop for State<'_> {
        fn drop(&mut self) {
            *self.drops += 1;
        }
    }
    pub fn make(allowed: BTreeSet<u64>, remaining: u64, drops: &mut usize) -> Rule<'_> {
        let mut state = State {
            allowed,
            remaining,
            drops,
        };
        Box::new(move |value| state.accept(value))
    }
}

type Maker = fn(u64) -> Result<Rule<'static>, ConfigError>;
fn build(config: &[(&str, u64)]) -> Result<Vec<Rule<'static>>, ConfigError> {
    let providers: [(&str, Maker); 3] = [
        ("minimum", minimum::make),
        ("budget", budget::make),
        ("nth", every_nth::make),
    ];
    config
        .iter()
        .map(|&(name, argument)| {
            let (_, make) = providers
                .iter()
                .find(|(key, _)| *key == name)
                .ok_or(ConfigError::UnknownProvider)?;
            make(argument)
        })
        .collect()
}
fn check<F: FnMut(u64) -> bool>(keep: F, expected: [(usize, u64); 3]) {
    let mut reports = Reports { keep };
    for (batch, (count, sum)) in [&[10, 25][..], &[30, 40], &[50]].into_iter().zip(expected) {
        assert_eq!(
            reports
                .report(batch)
                .expect("small fixture cannot overflow"),
            Summary { count, sum }
        );
    }
}
fn main() {
    check(
        closed(vec![Step::Minimum(20), Step::Budget(2)]),
        [(1, 25), (1, 30), (0, 0)],
    );
    check(
        closed(vec![Step::Budget(2), Step::Minimum(20)]),
        [(1, 25), (0, 0), (0, 0)],
    );
    check(
        closed(vec![Step::Budget(2), Step::Budget(2)]),
        [(2, 35), (0, 0), (0, 0)],
    );
    check(closed(vec![]), [(2, 35), (2, 70), (1, 50)]);
    for (config, expected) in [
        (
            vec![("minimum", 20), ("nth", 2), ("budget", 2)],
            [(0, 0), (1, 30), (1, 50)],
        ),
        (
            vec![("nth", 2), ("minimum", 20), ("budget", 2)],
            [(1, 25), (1, 40), (0, 0)],
        ),
        (vec![("nth", 2), ("nth", 2)], [(0, 0), (1, 40), (0, 0)]),
        (
            vec![("budget", 2), ("budget", 2)],
            [(2, 35), (0, 0), (0, 0)],
        ),
    ] {
        check(
            open(build(&config).expect("valid fixture configuration")),
            expected,
        );
    }
    assert!(matches!(build(&[("nth", 0)]), Err(ConfigError::ZeroStride)));
    assert!(matches!(
        build(&[("missing", 1)]),
        Err(ConfigError::UnknownProvider)
    ));
    let mut drops = 0;
    check(
        open(vec![
            minimum::make(20).unwrap(),
            membership::make([25, 40].into(), 2, &mut drops),
        ]),
        [(1, 25), (0, 0), (0, 0)],
    );
    assert_eq!(drops, 1);
    let mut skipped = 0;
    check(
        open(vec![
            minimum::make(100).unwrap(),
            membership::make([25].into(), 1, &mut skipped),
        ]),
        [(0, 0), (0, 0), (0, 0)],
    );
    assert_eq!(skipped, 1);
    let mut calls = 0;
    let failure = {
        let keep = |_| {
            calls += 1;
            true
        };
        through(&[u64::MAX, 1], keep).expect_err("second accepted value must overflow")
    };
    assert_eq!(
        failure,
        Failure {
            partial: Summary {
                count: 1,
                sum: u64::MAX
            },
            row: 2,
            cause: Cause::Sum
        }
    );
    assert_eq!(calls, 2); // Predicate effects survive a later numeric refusal.

    let mut primary = Reports {
        keep: closed(vec![Step::Minimum(1), Step::Budget(2)]),
    };
    let mut audit = Reports {
        keep: closed(vec![Step::Budget(2), Step::Minimum(2)]),
    };
    let empty = || Summary { count: 0, sum: 0 };
    assert_eq!(audit.report(&[1]), Ok(empty()));
    assert_eq!(primary.report(&[u64::MAX, 1, 9]), Err(failure));
    assert_eq!(primary.report(&[7]), Ok(empty()));
    assert_eq!(audit.report(&[7]), Ok(Summary { count: 1, sum: 7 }));
    println!("PASS: closed/open plans, independent state, private owned cleanup, partial error");
}

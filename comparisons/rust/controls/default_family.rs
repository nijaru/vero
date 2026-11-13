#![forbid(unsafe_code)]

// Rust RPITIT control only: not Vero defaults or a callable-interface checker.
use std::cell::RefCell;

trait Rank {
    fn rank(&self) -> u64;
}
impl Rank for u64 {
    fn rank(&self) -> u64 {
        *self
    }
}
struct Entry<'a> {
    score: u64,
    label: String,
    log: &'a RefCell<Vec<String>>,
}
impl Rank for Entry<'_> {
    fn rank(&self) -> u64 {
        self.score
    }
}
impl Drop for Entry<'_> {
    fn drop(&mut self) {
        // Move the actual label into the observation log, not a payload clone.
        self.log.borrow_mut().push(std::mem::take(&mut self.label));
    }
}
trait Factory {
    fn make<T: Rank>(minimum: T) -> impl Fn(&T) -> bool;
}
struct AtLeast;
impl Factory for AtLeast {
    fn make<T: Rank>(minimum: T) -> impl Fn(&T) -> bool {
        move |value| value.rank() >= minimum.rank()
    }
}
fn same_type<T>(_: &T, _: &T) {}
fn exercise<C: Factory>() {
    let scalar = C::make(20_u64);
    assert!(!scalar(&4) && scalar(&20) && scalar(&30));
    let log = RefCell::new(Vec::new());
    let entry = |score, label: &str| Entry {
        score,
        label: label.to_owned(),
        log: &log,
    };
    let rows = [entry(10, "row10"), entry(30, "row30")];
    let first = C::make(entry(20, "min20"));
    let second = C::make(entry(30, "min30"));
    same_type(&first, &second);
    assert_eq!(rows.iter().filter(|row| first(row)).count(), 1);
    assert_eq!(rows.iter().filter(|row| second(row)).count(), 1);
    assert!(log.borrow().is_empty());
    drop(first);
    assert_eq!(&*log.borrow(), &["min20"]);
    drop(second);
    assert_eq!(&*log.borrow(), &["min20", "min30"]);
    drop(rows);
    assert_eq!(&*log.borrow(), &["min20", "min30", "row10", "row30"]);
}
fn main() {
    exercise::<AtLeast>();
    println!("PASS: anonymous family, same applied identity, borrowed affine capture and cleanup");
}

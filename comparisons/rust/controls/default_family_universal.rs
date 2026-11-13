#![forbid(unsafe_code)]

// Negative control: caller-chosen universal F is not a producer-chosen family.
trait Rank {
    fn rank(&self) -> u64;
}
impl Rank for u64 {
    fn rank(&self) -> u64 {
        *self
    }
}
fn wrong<T: Rank, F: Fn(&T) -> bool>(minimum: T) -> F {
    move |value: &T| value.rank() >= minimum.rank()
}
fn main() {
    let _ = wrong::<u64, fn(&u64) -> bool>(20);
}

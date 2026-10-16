#![forbid(unsafe_code)]

use rust_comparison::source::{Framed, Message, Pool, Source};

fn main() {
    let input = [2, 1, 10, 2, 1, 20];
    let mut backing = [0; 4];
    let mut pool = Pool::new(backing.as_mut_slice());
    let mut source = Framed::new(&input, &mut pool);
    let first = source.next().unwrap().unwrap();
    let second = source.next().unwrap();
    // The backing array is alive. The rejection is the actual retained source loan,
    // not a dangling pointer, invalid syntax or a missing trait implementation.
    assert_eq!(first.decode().unwrap().payload, &[1, 10]);
    drop(second);
}

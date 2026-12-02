use std::cell::Cell;

#[derive(Debug)]
enum Refusal<'input> {
    Rejected(&'input [u8]),
    VisitLimit,
}

type Failure<'input> = (usize, Refusal<'input>);

trait Handler {
    // The result borrows the event, not &mut self or the registration's environment.
    fn handle<'input>(&mut self, event: &'input [u8]) -> Result<(), Refusal<'input>>;
}

struct Counter<'env> {
    visits: usize,
    bytes: usize,
    audit: &'env Cell<Option<(usize, usize)>>,
}

impl Handler for Counter<'_> {
    fn handle<'input>(&mut self, event: &'input [u8]) -> Result<(), Refusal<'input>> {
        if self.visits == 3 {
            return Err(Refusal::VisitLimit);
        }
        self.visits += 1;
        self.bytes += event.len();
        Ok(())
    }
}

impl Drop for Counter<'_> {
    fn drop(&mut self) {
        assert_eq!(self.audit.replace(Some((self.visits, self.bytes))), None);
    }
}

struct Gate;
impl Handler for Gate {
    fn handle<'input>(&mut self, event: &'input [u8]) -> Result<(), Refusal<'input>> {
        if event.first().is_none_or(|&first| first == b'!') {
            return Err(Refusal::Rejected(event));
        }
        Ok(())
    }
}

enum Closed<'env> {
    Count(Counter<'env>),
    Gate(Gate),
}
impl Handler for Closed<'_> {
    fn handle<'input>(&mut self, event: &'input [u8]) -> Result<(), Refusal<'input>> {
        match self {
            Self::Count(counter) => counter.handle(event),
            Self::Gate(gate) => gate.handle(event),
        }
    }
}

impl<H: Handler + ?Sized> Handler for Box<H> {
    fn handle<'input>(&mut self, event: &'input [u8]) -> Result<(), Refusal<'input>> {
        (**self).handle(event)
    }
}

fn dispatch<'input>(
    handlers: &mut [Option<impl Handler>],
    event: &'input [u8],
) -> Result<(), Failure<'input>> {
    for (slot, handler) in handlers.iter_mut().enumerate() {
        if let Some(handler) = handler {
            handler.handle(event).map_err(|error| (slot, error))?;
        }
    }
    Ok(())
}

fn record(failure: Failure<'_>) -> (usize, Option<u8>, usize) {
    let (slot, Refusal::Rejected(bytes)) = failure else {
        panic!("expected rejected input");
    };
    (slot, bytes.first().copied(), bytes.len())
}

fn check<H: Handler>(count: H, gate: H, audit: &Cell<Option<(usize, usize)>>) {
    let mut first = *b"!x";
    let mut scratch = *b"!y";
    let mut handlers = [Some(count), Some(gate)];
    let (1, Refusal::Rejected(raw)) = dispatch(&mut handlers, &first).unwrap_err() else {
        panic!("wrong first refusal");
    };
    let saved = record(dispatch(&mut handlers, &scratch).unwrap_err());
    scratch[0] = b'a';
    dispatch(&mut handlers, &scratch).unwrap();
    assert!(matches!(
        dispatch(&mut handlers, &scratch),
        Err((0, Refusal::VisitLimit))
    ));
    assert_eq!(audit.get(), None);
    drop(handlers[0].take().unwrap());
    drop(handlers);
    assert_eq!(audit.get(), Some((3, 6)));
    assert_eq!(raw, b"!x");
    assert_eq!(saved, (1, Some(b'!'), 2));
    first[1] = b'z';
    assert_eq!(&first, b"!z");
}

fn counter(audit: &Cell<Option<(usize, usize)>>) -> Counter<'_> {
    Counter {
        visits: 0,
        bytes: 0,
        audit,
    }
}

fn main() {
    let plain = Cell::new(None);
    check(Closed::Count(counter(&plain)), Closed::Gate(Gate), &plain);
    let erased = Cell::new(None);
    let open: Box<dyn Handler + '_> = Box::new(counter(&erased));
    check(open, Box::new(Gate), &erased);
    println!("PASS: fresh refusals, scratch refill, and cleanup in closed and erased dispatch");
}

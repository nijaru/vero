// Independent synchronous Rust reference, not a Vero implementation.
// Closed provider sets need no erasure: the application enum is sufficient.
// Neither route permits reentrancy, concurrency, or removal during dispatch.
use std::cell::RefCell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resource {
    Capture(u8),
    Error { owner: u8, visit: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Record {
    Acquire(Resource),
    Visit { id: u8, visit: u8, byte: u8 },
    Release(Resource),
}

struct Trace {
    records: RefCell<([Option<Record>; 32], usize)>,
}

impl Trace {
    fn new() -> Self {
        Self {
            records: RefCell::new(([None; 32], 0)),
        }
    }

    // Drop observation uses bounded inline storage, not allocation/formatting.
    fn record(&self, record: Record) {
        let mut storage = self.records.borrow_mut();
        let (records, len) = &mut *storage;
        assert!(*len < records.len(), "reference trace capacity exceeded");
        records[*len] = Some(record);
        *len += 1;
    }

    fn check(&self, expected: &[Record]) {
        let storage = self.records.borrow();
        assert_eq!(storage.1, expected.len());
        for (actual, expected) in storage.0[..storage.1].iter().zip(expected) {
            assert_eq!(*actual, Some(*expected));
        }
    }

    fn print(&self, label: &str) {
        println!("{label}:");
        let storage = self.records.borrow();
        for record in storage.0[..storage.1].iter().flatten() {
            println!("  {record:?}");
        }
    }
}

// Intentionally neither Copy nor Clone. Moving transfers the cleanup obligation;
// as usual for Rust Drop, deliberate leaks/abort are outside this promise.
struct Ticket<'env> {
    trace: &'env Trace,
    resource: Resource,
}

impl<'env> Ticket<'env> {
    fn new(trace: &'env Trace, resource: Resource) -> Self {
        trace.record(Record::Acquire(resource));
        Self { trace, resource }
    }

    fn visit(&self, id: u8, visit: u8, event: &[u8]) {
        assert_eq!(event.len(), 1);
        self.trace.record(Record::Visit {
            id,
            visit,
            byte: event[0],
        });
    }
}

impl Drop for Ticket<'_> {
    fn drop(&mut self) {
        self.trace.record(Record::Release(self.resource));
    }
}

struct Failure<'env> {
    ticket: Ticket<'env>,
}

trait Handler<'env> {
    // Each call borrows fresh event bytes; neither handler nor error can retain
    // this loan. The owned error may retain its independent environment loan.
    fn handle(&mut self, event: &[u8]) -> Result<(), Failure<'env>>;
}

mod alpha {
    use super::{Failure, Handler, Resource, Ticket, Trace};

    pub struct Provider<'env> {
        id: u8,
        visits: u8,
        capture: Ticket<'env>,
    }

    impl<'env> Provider<'env> {
        pub fn new(id: u8, trace: &'env Trace) -> Self {
            Self {
                id,
                visits: 0,
                capture: Ticket::new(trace, Resource::Capture(id)),
            }
        }
    }

    impl<'env> Handler<'env> for Provider<'env> {
        fn handle(&mut self, event: &[u8]) -> Result<(), Failure<'env>> {
            self.visits += 1;
            self.capture.visit(self.id, self.visits, event);
            Ok(())
        }
    }
}

mod beta {
    use super::{Failure, Handler, Resource, Ticket, Trace};

    pub struct Provider<'env> {
        id: u8,
        visits: u8,
        capture: Ticket<'env>,
    }

    impl<'env> Provider<'env> {
        pub fn new(id: u8, trace: &'env Trace) -> Self {
            Self {
                id,
                visits: 0,
                capture: Ticket::new(trace, Resource::Capture(id)),
            }
        }
    }

    impl<'env> Handler<'env> for Provider<'env> {
        fn handle(&mut self, event: &[u8]) -> Result<(), Failure<'env>> {
            self.visits += 1;
            self.capture.visit(self.id, self.visits, event);
            if self.visits == 1 {
                return Err(Failure {
                    ticket: Ticket::new(
                        self.capture.trace,
                        Resource::Error {
                            owner: self.id,
                            visit: self.visits,
                        },
                    ),
                });
            }
            Ok(())
        }
    }
}

// A separately named third provider changes application wiring, not Host.
mod delta {
    use super::{Failure, Handler, Resource, Ticket, Trace};

    pub struct Provider<'env> {
        id: u8,
        visits: u8,
        capture: Ticket<'env>,
    }

    impl<'env> Provider<'env> {
        pub fn new(id: u8, trace: &'env Trace) -> Self {
            Self {
                id,
                visits: 0,
                capture: Ticket::new(trace, Resource::Capture(id)),
            }
        }
    }

    impl<'env> Handler<'env> for Provider<'env> {
        fn handle(&mut self, event: &[u8]) -> Result<(), Failure<'env>> {
            self.visits += 1;
            self.capture.visit(self.id, self.visits, event);
            Ok(())
        }
    }
}

struct Host<H> {
    handlers: [Option<H>; 3],
    len: usize,
}

impl<H> Host<H> {
    fn new() -> Self {
        Self {
            handlers: [const { None }; 3],
            len: 0,
        }
    }

    // Logical admission bound, NOT allocator refusal. Inline host storage does
    // not allocate, but an owned box is already allocated before this call.
    fn admit(&mut self, handler: H) -> Result<(), H> {
        if self.len == self.handlers.len() {
            return Err(handler);
        }
        self.handlers[self.len] = Some(handler);
        self.len += 1;
        Ok(())
    }

    fn dispatch<'env>(&mut self, event: &[u8]) -> Result<(), Failure<'env>>
    where
        H: Handler<'env>,
    {
        for slot in &mut self.handlers[..self.len] {
            slot.as_mut()
                .expect("occupied registration prefix")
                .handle(event)?;
        }
        Ok(())
    }

    fn unregister(&mut self, index: usize) -> Option<H> {
        if index >= self.len {
            return None;
        }
        let handler = self.handlers[index].take();
        for next in index + 1..self.len {
            self.handlers[next - 1] = self.handlers[next].take();
        }
        self.len -= 1;
        handler
    }

    fn release_in_order(&mut self) {
        // Explicit sequencing, independent of array/Vec element drop order.
        while self.len != 0 {
            drop(self.unregister(0));
        }
    }

    fn shutdown(mut self) {
        self.release_in_order();
    }
}

impl<H> Drop for Host<H> {
    fn drop(&mut self) {
        self.release_in_order();
    }
}

enum Application<'env> {
    A(alpha::Provider<'env>),
    B(beta::Provider<'env>),
    D(delta::Provider<'env>),
}

impl<'env> Handler<'env> for Application<'env> {
    fn handle(&mut self, event: &[u8]) -> Result<(), Failure<'env>> {
        match self {
            Self::A(provider) => provider.handle(event),
            Self::B(provider) => provider.handle(event),
            Self::D(provider) => provider.handle(event),
        }
    }
}

impl<'env, H: Handler<'env> + ?Sized> Handler<'env> for Box<H> {
    fn handle(&mut self, event: &[u8]) -> Result<(), Failure<'env>> {
        (**self).handle(event)
    }
}

type Owned<'env> = Box<dyn Handler<'env> + 'env>;

const EXPECTED: &[Record] = &[
    Record::Acquire(Resource::Capture(1)),
    Record::Acquire(Resource::Capture(2)),
    Record::Acquire(Resource::Capture(3)),
    Record::Acquire(Resource::Capture(4)),
    Record::Visit {
        id: 1,
        visit: 1,
        byte: 7,
    },
    Record::Visit {
        id: 2,
        visit: 1,
        byte: 7,
    },
    Record::Acquire(Resource::Error { owner: 2, visit: 1 }),
    Record::Release(Resource::Error { owner: 2, visit: 1 }),
    Record::Visit {
        id: 4,
        visit: 1,
        byte: 7,
    },
    Record::Release(Resource::Capture(4)),
    Record::Release(Resource::Capture(2)),
    Record::Visit {
        id: 1,
        visit: 2,
        byte: 9,
    },
    Record::Visit {
        id: 3,
        visit: 1,
        byte: 9,
    },
    Record::Release(Resource::Capture(1)),
    Record::Release(Resource::Capture(3)),
];

fn exercise<'env, H: Handler<'env>>(
    trace: &'env Trace,
    make_a: impl Fn(u8) -> H,
    make_b: impl Fn(u8) -> H,
    make_d: impl Fn(u8) -> H,
) {
    let mut host = Host::new();
    // Runtime registration order includes two independent instances of A.
    for id in 1..=3 {
        let handler = if id == 2 { make_b(id) } else { make_a(id) };
        assert!(host.admit(handler).is_ok());
    }
    let mut refused = match host.admit(make_d(4)) {
        Err(actual) => actual,
        Ok(()) => panic!("capacity-three host admitted a fourth handler"),
    };
    trace.check(&EXPECTED[..4]);

    let mut event = [7];
    let error = match host.dispatch(&event) {
        Err(actual) => actual,
        Ok(()) => panic!("B's first call must fail"),
    };
    assert_eq!(
        error.ticket.resource,
        Resource::Error { owner: 2, visit: 1 }
    );
    trace.check(&EXPECTED[..7]);
    drop(error);
    trace.check(&EXPECTED[..8]);

    // The refused value is the live provider, not a reconstructed descriptor.
    assert!(refused.handle(&event).is_ok());
    trace.check(&EXPECTED[..9]);
    drop(refused);
    trace.check(&EXPECTED[..10]);

    let removed = host.unregister(1).expect("B is at index one");
    trace.check(&EXPECTED[..10]);
    drop(removed);
    trace.check(&EXPECTED[..11]);
    assert!(host.unregister(2).is_none());

    event[0] = 9;
    assert!(host.dispatch(&event).is_ok());
    trace.check(&EXPECTED[..13]);
    host.shutdown();
    trace.check(EXPECTED);
}

fn main() {
    let enum_trace = Trace::new();
    exercise(
        &enum_trace,
        |id| Application::A(alpha::Provider::new(id, &enum_trace)),
        |id| Application::B(beta::Provider::new(id, &enum_trace)),
        |id| Application::D(delta::Provider::new(id, &enum_trace)),
    );
    enum_trace.print("application enum");

    let owned_trace = Trace::new();
    // Box::new precedes admission, including refused D. Allocation failure is
    // native fatal behavior, not a returned admission error or OOM evidence.
    // Borrowing the local trace demonstrates erasure need not require 'static.
    exercise(
        &owned_trace,
        |id| -> Owned<'_> { Box::new(alpha::Provider::new(id, &owned_trace)) },
        |id| -> Owned<'_> { Box::new(beta::Provider::new(id, &owned_trace)) },
        |id| -> Owned<'_> { Box::new(delta::Provider::new(id, &owned_trace)) },
    );
    owned_trace.print("owned dyn");
    println!("identical owning traces asserted; no performance or OOM claim");
}

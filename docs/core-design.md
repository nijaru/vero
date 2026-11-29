# Core Language Design (Hub)

The accepted language specification now lives as modular chapters under
[`docs/spec/`](spec/README.md). This page is a compatibility index;
[language.md](language.md) owns currently implemented compiler behavior,
[constitution.md](constitution.md) owns priorities, [roadmap.md](roadmap.md)
owns delivery order, and [conformance.md](conformance.md) owns verification evidence.

## Specification chapters

- [Overview, invariants, and core policies](spec/README.md)
- [1. Syntax and modules](spec/01-syntax-and-modules.md)
- [2. Ownership, borrowing, and disjoint regions](spec/02-ownership-and-borrowing.md)
- [3. Data, containers, and allocation policy](spec/03-data-and-containers.md)
- [4. Control flow, errors, and non-publishing cleanup](spec/04-control-and-errors.md)
- [5. Generics, traits, and closed derives](spec/05-generics-and-traits.md)
- [6. Callables, opacity, and dynamic dispatch (`dyn`)](spec/06-callables-and-erasure.md)
- [7. Numerics, text, and I/O](spec/07-numerics-and-text.md)
- [8. Concurrency and unified CPU/GPU/TPU compute](spec/08-concurrency-and-compute.md)
- [9. Checked representation, optimization, and tooling](spec/09-representation-and-tooling.md)

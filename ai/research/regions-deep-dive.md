# Regions and Allocation Visibility

Status: research complete

## Current State

Kero has:
- `region` blocks with lexical lifetime
- `in region` allocation syntax
- Non-escaping rule in v0
- Region-aware borrow checking

## SOTA Research

### Spegion (2025) — Effect-based regions

Uses an effect-based approach to manage implicit, non-lexical, splittable regions without substructural types. Regions are tracked as effects, not as part of the type system.

Implications for Kero:
- Could simplify region inference
- Non-lexical regions (not tied to block scope)
- Splittable regions (partition a region into sub-regions)

### Typestate via Revocable Capabilities (PLDI 2026)

Decouples capability lifetimes from lexical scopes. Resources can be revoked independently of scope exit.

Implications for Kero:
- More flexible resource management
- Could model database connections, file handles
- Not tied to region blocks

### Toka — Handle-Soul duality

Pointer identity vs value disambiguation. Handles track identity, souls track values. No complex lifetime annotations.

### Reachability Types (PLDI 2026)

New algorithmic bidirectional typing for managing mutable state and aliasing. Supports cyclic references, shallow qualifier tracking, escaping referents.

Implications for Kero:
- Alternative to borrow checker for aliasing
- Could handle cyclic data structures
- More expressive than "multiple readers OR one writer"

## Allocation Visibility

### The Question

How visible should heap allocation be in Kero?

### Options

**Option A: Invisible (Go, Python, Java)**
```kero
let x = Vec.new()  # allocation is implicit
```
- Simple, familiar
- Hides performance costs
- Can't reason about allocation patterns

**Option B: Explicit (Zig, Rust with custom allocators)**
```kero
let x = Vec.new(alloc)  # allocator is explicit
```
- Performance-aware
- Can swap allocators
- More verbose

**Option C: Hybrid (Kero's current model)**
```kero
# Default: invisible (standard allocator)
let x = Vec.new()

# Explicit: when needed
let x = Vec.new(in scratch)  # region allocation
let x = Vec.new(alloc)       # custom allocator
```
- Simple by default
- Explicit when performance matters
- Matches region model

### Recommendation

**Option C: Hybrid.** Standard allocation is invisible. Region and custom allocation is explicit.

```kero
# Standard allocation (invisible)
let x = String.new("hello")

# Region allocation (explicit)
region scratch:
    let x = String.new("hello", in scratch)

# Custom allocator (explicit)
let arena = Arena.new(1024)
let x = String.new("hello", in arena)
```

### Lint rules

The semantic checker can warn about unexpected allocations:

```bash
kero check --deny=alloc # treat allocation warnings as errors
```

This lets performance-critical code opt into strict allocation tracking without burdening all code.

## Sources

- Spegion: https://arxiv.org/pdf/2506.02182
- Typestate via Revocable Capabilities: https://arxiv.org/html/2510.08889
- Toka: https://arxiv.org/pdf/2606.01974
- Reachability types: https://pldi26.sigplan.org/details/pldi-2026-papers/92/
- Pure Borrow (PLDI 2026): https://pldi26.sigplan.org/details/pldi-2026-papers/16/
- Morphic borrow inference: https://theory.stanford.edu/~aiken/publications/papers/oopsla26.pdf

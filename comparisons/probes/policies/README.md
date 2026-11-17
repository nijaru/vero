# Stored reporting policies

This kernel compares a closed data plan with open, stateful providers stored across
report calls. It isolates the already-parsed reporting stage, not the full records
CLI or a second parser. The [Vero application guide](../../../docs/specimens/numeric-report/application/README.md#stored-policy-composition)
owns the task and exact batch outcomes; the [contract comparison](../../contracts.md#stored-runtime-policy-composition)
owns the design judgment and primary references.

- [Rust](main.rs) uses a generic report/helper pair and an owning Reports wrapper.
  The closed plan captures `Vec<Step>`; the open executor owns a vector of
  `Box<dyn FnMut(u64) -> bool + 'env>` targets with explicit environment validity. Each provider
  constructor supplies independent state. Membership owns a private BTreeSet and
  borrows a cleanup counter; normal and skipped cleanup each increment it once.
- [Go](main.go) uses ordinary function values and a Reports receiver. Both plan
  constructors snapshot the entry slice, but copying function values still shares
  their captured variables. Factory calls create independent cursors/budgets;
  deliberately repeating one already-built budget demonstrates shared state instead.
  Membership snapshots its input slice into private data. A stronger managedPlan
  control supplies an explicit Close protocol scoped with defer, checking normal
  and skipped cleanup as well. GC alone does not supply that resource close;
  aliases remain possible and invocation after close is checked dynamically.

Both programs check closed-plan order, repeated budgets, the empty plan, open-plan
order, repeated independent cursors, private provider state, invalid zero stride,
unknown providers and numeric refusal after predicate effects. Count and sum commit
together; the overflow case preserves count 1/sum u64-max at row 2 and two predicate
calls. Go returns partial Summary alongside error rather than hiding it in the
error payload. That carrier choice is ordinary Go, not an implementation of Vero's
exact error type.

The open executor and report helpers do not change when a provider is added;
application wiring does. Scalar rules could also use a common-state function-pointer
protocol. The open executor deliberately assumes independently typed providers
behind an unchanged runtime slot. Private fields/resources alone do not require
that choice: an application enum could own nominal providers with private fields.
The Vero application uses typed alternatives; this open kernel is comparative
evidence, not justification for an accepted Vero erasure API.
Go's explicit close protocol is a credible resource alternative, not an inability
to scope resources; it does not provide affine ownership or static capture loans.
Neither program implements typed allocator refusal returning the actual target.
Configuration errors are not allocator errors. Rust's cleanup-counter assertions
also do not establish element destruction order or target admission under OOM.

## Run

From the repository root, in Bash, with Rust supporting Edition 2024 and Go with
standard slices support:

```bash
mkdir -p .tmp
build=$(mktemp -d .tmp/policy-comparison.XXXXXX)
trap 'rm -rf "$build"' EXIT
rustc --edition=2024 -D warnings comparisons/probes/policies/main.rs -o "$build/rust-policies"
"$build/rust-policies"
go build -o "$build/go-policies" comparisons/probes/policies/main.go
"$build/go-policies"
```

Native validation on 2026-11-17, macOS ARM64: Rust 1.100.0
(`0ef1bc386`, 2026-11-09), Go 1.27.4. Both assertion drivers passed. The source was
also checked with rustfmt (Edition 2024) and gofmt. This kernel is excluded from the
45-case CLI runner and uses no third-party dependencies. C++23 and OCaml contracts
are supporting comparisons, not newly executed ports of this kernel.

These runs validate the reference programs' bounded observations, not Vero execution,
whole-language soundness, allocator refusal, dispatch cost or comparative performance.

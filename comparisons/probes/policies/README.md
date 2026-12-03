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

## Interleaved batches after sum refusal

This fixture uses two distinct plans. The primary plan first checks minimum 1,
then spends a slot from budget 2. The audit plan spends first, then checks
minimum 2. The checks cover the result and continuing policy, not an independent
trace of every row visit. They don't cover parsing, I/O, allocation refusal or
count overflow.

| Call | Outcome |
|---|---|
| Audit on `[1]` | Count 0, sum 0; the later minimum rejects, but one slot has been spent |
| Primary on `[u64.max, 1, 9]` | Sum overflow on row 2; partial count 1, sum `u64.max`; both slots were spent |
| Primary on `[7]` | Count 0, sum 0: overflow did not refund the slot |
| Audit on `[7]` | Count 1, sum 7: the independent plan still had a slot |

The [Rust](main.rs), [Go](main.go), [Gleam](batch.gleam) and [Elixir](batch.exs)
programs assert these outcomes. Rust and Go keep the existing mutable policy
adapters. The Gleam tour's [paired `use` and callback functions](https://github.com/gleam-lang/language-tour/blob/234cb0284d91c458fa26e1b66e4b0276597d722f/src/content/chapter5_advanced_features/lesson01_use/code.gleam)
show the same sequencing with and without the syntax. Here `result.try` follows error
construction, so it propagates the *new* plan. Elixir's
[`with`](https://hexdocs.pm/elixir/1.20.5/Kernel.SpecialForms.html#with/1)
short-circuits rule evaluation and
[`Enum.reduce_while/3`](https://hexdocs.pm/elixir/1.20.5/Enum.html#reduce_while/3)
halts the batch with that plan in the failure tuple. These are local ports using
upstream idioms, not copies of an upstream report. BEAM integers are bounded
explicitly to the task's u64 sum domain. The BEAM ports thread immutable plans;
retained older values remain usable. They do not promise affine state,
allocation behavior or destruction order.

[The intended Vero batch](../../../docs/specimens/numeric-report/application/batches.vro)
passes each plan by `mut P` through a wrapper, not by value in an error record.
The full design application is not qualified. At `f954362` it first
rejected a range loop in the imported document module. The
[runnable batch test](../../../examples/text-records/README.md#reuse-a-policy-across-batches)
at `f3992bb` checks the interleaved results above over validated documents. It
also checks that overflow leaves the slot spent and skips later rows, and
that failed reconfiguration leaves the active plan unchanged.

[The Mojo caller](report.mojo) forwards both a copied threshold
(`{var min}`) and caller-owned counters (`{mut left}`, `{mut audit}`)
through the same generic helper. Changing the outer threshold to 30 still
selects 25 using the captured 20. Its checked addition leaves the partial
`(1, u64.max)` and the spent budget; a later call with 7 distinguishes the
exhausted policy from the independent audit policy. The probe uses an
explicit status in a tuple; it is not a comparison of Vero `Result` with Mojo
typed errors.

```sh
mojo run comparisons/probes/policies/report.mojo
```

This passed on macOS arm64 with Mojo 1.2.0 (`2016d0cd`). The runtime helper
accepts capturing callables. The tagged [`std.iter.map` definition](https://github.com/modular/modular/blob/mojo/v1.2.0/Mojo/stdlib/std/iter/__init__.mojo#L683)
takes a thin compile-time callable, so the probe does not establish that
the same captures can be passed to that adapter.

## Exact delivery and flush retry

[`delivery.go`](delivery.go) takes the precomputed result `(1,25)` and encodes
the same 17 report bytes as the intended Vero [delivery caller](../../../docs/specimens/numeric-report/application/README.md#resume-the-same-encoded-report).
A wrapper accepts 11 bytes into a real file's buffered writer and reports its
actual injected error in that call. Retry offers only the last six. A separate
case accepts all 17 and returns an error; it makes no second write offer.
A flush fault injected **before** invoking the underlying flush lets the
caller retry completion on the actual open writer. A successful retry
produces exact file bytes; no fsync or durability check is performed.

The program also injects a same-call partial error **during** a real
`bufio.Writer` drain. Go's buffered writer keeps that error and won't retry
the underlying write on another Flush. This is a substantive policy choice:
a reusable handle is not a promise that the same failed completion can
ever succeed. See Go 1.27.4's
[`io.Writer`](https://pkg.go.dev/io@go1.27.4#Writer) and
[`bufio.Writer.Flush`](https://pkg.go.dev/bufio@go1.27.4#Writer.Flush).
Unlike the intended Vero primitive, Go's ordinary Writer forbids short
success without an error. The Vero helper treats zero success separately
and permits positive short writes.

`go run comparisons/probes/policies/delivery.go` passed on macOS arm64 with
Go 1.27.4. It writes and removes temporary files. It does not simulate OS
allocation failure or prove that genuine file flush errors are retryable.
Current Vero's [delivery test](../../../examples/text-records/README.md#retry-only-the-unsent-suffix)
qualifies exact retry after acceptance and completion refusal, including stalled
and sticky drains. Its sink is in memory; it does not establish the same
host-file failure behavior as this Go probe.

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

For the BEAM batch controls, from the repository root:

```bash
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/src"
cp comparisons/gleam/{gleam.toml,manifest.toml} "$work/"
cp comparisons/probes/policies/batch.gleam "$work/src/"
(
  cd "$work"
  gleam build --warnings-as-errors
  erl +S 2:2 -noshell -pa build/dev/erlang/{comparison,gleam_stdlib}/ebin \
    -eval 'nil = batch:main(), halt().'
)
elixir comparisons/probes/policies/batch.exs
```

The interleaved cases passed on macOS arm64 with Rust 1.100.1, Go 1.27.4,
Gleam 1.19.2 with gleam_stdlib 1.0.3, and Elixir 1.20.5 on OTP 29.1.3.
The Gleam and Elixir checks run on BEAM, not as native Vero code.

These runs validate the reference programs' bounded observations, not Vero execution,
whole-language soundness, allocator refusal, dispatch cost or comparative performance.

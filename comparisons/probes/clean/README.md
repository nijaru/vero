# Clean uniqueness model note

Clean is recorded here as a source-level model note, not an executed project. There
is no native macOS ARM distribution; its documented route is a devcontainer, and
Docker was not run. The snippet below uses documented Clean declaration syntax but
was not compiled.

```clean
module kernel

:: Msg = Msg Int Int
:: Slot = Slot Msg
:: Tally = Tally Int Int Int Int

account :: Tally -> Tally
account (Tally c s k n) = Tally c s k (n + 1)

addFields :: Tally -> Msg -> Tally
addFields (Tally c s k n) (Msg kind value) = Tally (c + 1) (s + value) (k + kind) n
```

Clean's distinctive mechanism is uniqueness typing: a `*` attribute on a type (for
example `*World` or `*Slot`) requires unique access when the object is inspected,
permitting destructive update while preserving functional semantics. Earlier aliases
can be harmless when sharing analysis proves they no longer compete at that access.
This is a whole-model alternative to borrowing, not Vero's shared/exclusive loan
protocol or lexical destruction contract. Uniqueness is not confined to arrays and
world tokens; it also applies to records and user-defined structures.

Uniqueness types are inferred. Attribute propagation and standard constructor
attribution add required attributes and constraints automatically; an unannotated
data declaration does not restrict its instances to non-unique values. Explicit
attributes can constrain the API, but manually marking every data type is not
required. A unique list and a linearly consumed list still express different use
contracts. These rules are described in [Clean 2.2, chapter 9](https://clean.cs.ru.nl/download/html_report/CleanRep.2.2_11.htm),
especially sections 9.1–9.4 (source rechecked 2026-11-02).

The refusal/list route is deliberately not written here: it needs a compiler to
validate the uniqueness annotations, and treating a source sketch as an executed
kernel would overstate the evidence. Clean's uniqueness boundary is recorded as a
model note for comparison with Vero's `mut T`/loan model, not as a port.

No build, type-check, execution, allocation or performance claim follows.

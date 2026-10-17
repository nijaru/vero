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
example `*World` or `*Slot`) lets a function destructively update a uniquely held
value and return a new unique value. That is a whole-model alternative to borrowing,
not a loan: uniqueness permits in-place update when no alias exists, but it does not
express shared/exclusive references, invalidate a retained view, or order
destruction. Data-type uniqueness must be marked manually. A list of unique slots is
not the same contract as a linear list of affine slots; destructive update belongs
to unique arrays/worlds.

The refusal/list route is deliberately not written here: it needs a compiler to
validate the uniqueness annotations, and treating a source sketch as an executed
kernel would overstate the evidence. Clean's uniqueness boundary is recorded as a
model note for comparison with Vero's `&mut`/loan model, not as a port.

No build, type-check, execution, allocation or performance claim follows.

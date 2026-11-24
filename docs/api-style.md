# Naming and API conventions

Let context carry what it can; put the rest in the name. As [Rob Pike puts it](https://www.cs.princeton.edu/courses/archive/fall2000/cs217/pike.html), aim for “minimum-length but maximum-information names.” Wider scope usually means less immediate context, not a minimum length. `i` is fine in a small indexed loop and `T` in a generic signature. Use `byte_offset` where `offset` could be mistaken for a line or character position. Read a public name at an ordinary call site, without the implementation beside it.

Use `snake_case` for modules, functions, methods, fields, and value bindings. Use `UpperCamelCase` for named types, traits, and variants. These are style conventions, not parser rules.

## Make related APIs predictable

- **Use the caller's vocabulary.** Read the module or receiver as part of the name: `map.get(key)` needs no `get_value_for_key`. Name operations by what they do, not by the data structure or helper they happen to use.
- **Use the same word for the same operation.** Compare analogous APIs before introducing a new spelling. If `get` means optional shared lookup in one collection, prefer that meaning in another; `get_mut` distinguishes exclusive access. A different name should point to a difference the caller needs to account for.
- **Check more than the spelling.** Related APIs should agree where practical on argument order, ownership and borrowing, the meaning of absence or refusal, and what state survives an error. For I/O, `write_all` describes complete acceptance on success; it says nothing about flushing or durability. Put those guarantees in the contract.
- **Expose consequential work.** An eager value and a factory called only on a miss have different cost and effect behavior. Compare them at real call sites before standardizing either shape. Likewise, do not add `try_` mechanically to every `Result` return; where it distinguishes a recoverable alternative, make that contrast clear. Existing `try_` names do not settle a universal standard-library rule.

Review a proposed API beside its closest sibling, an ordinary call, and a failure or refactor case. Prefer one clear convention over synonymous entry points. These guidelines do not standardize the example map or rename existing APIs by themselves.

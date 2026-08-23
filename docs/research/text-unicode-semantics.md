# Text and Unicode semantics — UTF-8, runes, graphemes, indexing, and paths

Status: **active vNext design direction**. This document refines the text portions of `syntax-reset.md` and `design-decision-audit.md`. Where they conflict, this document is newer.

Kero should provide a text abstraction that is Unicode-correct without pretending variable-width Unicode text is a random-access array. It must also remain suitable for parsers, protocols, kernels, filesystems, and FFI where byte-level representation matters.

## Decision summary

1. `String` is owning **validated UTF-8 text**.
2. `Str` is a dependent, non-owning **validated UTF-8 text view**.
3. `Rune` is one Unicode scalar value (a Unicode code point excluding surrogate code points).
4. Ordinary iteration over `String`/`Str` yields `Rune` values.
5. Numeric `text[i]` indexing is rejected.
6. Byte access is explicit through a zero-copy `.bytes()` view.
7. Grapheme-cluster iteration is explicit through `.graphemes()` and yields dependent text slices rather than allocating strings.
8. `byte_len` is O(1); rune/grapheme counts are explicitly named potentially linear operations.
9. Text equality is exact Unicode-scalar-sequence equality, which for validated UTF-8 is equivalent to byte equality. Canonical-equivalence/normalization-aware comparison is explicit.
10. Kero does not silently normalize text on construction, concatenation, comparison, or indexing.
11. Safe mutation cannot expose arbitrary mutable bytes of a `String` because doing so could violate the UTF-8 invariant.
12. OS/native paths are **not** aliases for `Str`/`String`. `Path`/`OsStr`-like APIs preserve platform-native path representation and make Unicode conversion explicit.
13. Unicode algorithm/version dependencies used by grapheme segmentation, normalization, case mapping, and properties are versioned standard-library/toolchain data, not invisible host behavior.
14. Source-level spelling and exact library names remain adjustable, but these semantic distinctions are intended to be stable.

## Why default iteration should be runes

There are three plausible units:

- bytes / UTF-8 code units;
- Unicode scalar values (`Rune`);
- extended grapheme clusters.

No one unit is correct for every operation, but a general text abstraction still benefits from one ordinary sequential interpretation.

### Why not bytes

Go demonstrates the cost of treating a string as a byte sequence for indexing while making `range` iterate Unicode code points. The behavior is efficient, but the same source value has two different apparent element units depending on syntax.

For Kero, `.bytes()` already gives systems programmers the exact zero-cost representation view. Making bare text iteration operate on bytes would therefore optimize the text abstraction for the representation case that already has an explicit spelling.

### Why not grapheme clusters

Swift demonstrates the strongest argument for grapheme clusters: a `Character` corresponds to an extended grapheme cluster and therefore more closely models many user-perceived characters.

But grapheme segmentation has important properties for Kero:

- determining boundaries requires Unicode segmentation logic;
- counting/index traversal can be O(n);
- the exact segmentation algorithm is Unicode-version dependent;
- parsers, protocols, compilers, identifiers, escaping, tokenizers, and many systems algorithms usually need Unicode scalars rather than display clusters;
- a grapheme cluster is naturally a span/slice of UTF-8, not always a compact scalar value.

Graphemes are essential, but they are a presentation/text-processing view rather than the most general primitive iteration unit.

### Why runes

Unicode scalar iteration has the best general-purpose balance:

- every yielded value has a fixed semantic identity;
- UTF-8 decoding is streaming and allocation-free;
- it is the useful unit for parsers, lexical analysis, escaping, Unicode properties, case mappings, and protocol validation;
- users who need byte representation can say `.bytes()`;
- users who need user-perceived clusters can say `.graphemes()`.

Therefore:

```text
for rune in text:
    process(rune)
```

means Unicode scalar iteration.

This is a semantic default for **iteration**, not a claim that a string is physically an array of runes.

## 1. Core text types

Conceptual standard-library surface:

```text
String      # owning validated UTF-8
Str         # dependent validated UTF-8 view
Rune        # one Unicode scalar value
```

`Rune` should be distinct from `I32`/`U32`; it is not merely an integer alias. Safe construction validates the Unicode scalar range. Explicit conversion to/from a numeric code point is available with checked semantics.

A `Str` structurally carries dependency on its backing storage through the ordinary dependent-value model. It is not a compiler-special lifetime exception.

String literals produce static/immortal `Str` values unless an owning `String` is explicitly requested/constructed. Expected type should not silently allocate a heap string merely because a literal appears in an owning context.

## 2. No numeric text indexing

Reject:

```text
text[i]
```

when `text` is `String` or `Str` and `i` is an integer.

The syntax falsely suggests a stable O(1) element operation but does not say whether the result is:

- a UTF-8 byte;
- a Unicode scalar;
- an extended grapheme cluster.

Kero should not choose one hidden interpretation at an operation where the cost and element type materially differ.

Explicit forms:

```text
text.bytes()[i]
text.runes().nth(i)          # potentially linear
text.graphemes().nth(i)      # potentially linear
```

Exact iterator method names remain library design.

## 3. Byte view

`text.bytes()` returns a zero-copy shared `Span[Byte]` (or equivalent dependent contiguous view) over the UTF-8 code units.

```text
let bytes = text.bytes()
let first = bytes[0]
```

The dependency of the byte view is the dependency of the text storage.

An owning `String` does **not** expose an ordinary safe `MutSpan[Byte]` because arbitrary mutation could create invalid UTF-8.

Low-level code that needs to fill string storage efficiently should use one of:

- a UTF-8 validating builder;
- an uninitialized/string-buffer construction API that validates before producing `String`;
- an unsafe constructor whose obligation states that the resulting initialized bytes are valid UTF-8.

This keeps valid UTF-8 as a true safe-type invariant rather than a convention.

## 4. Rune view and iteration

`text.runes()` is an allocation-free iterator over `Rune`.

Ordinary iteration desugars conceptually to the same view:

```text
for r in text:
    ...

# semantically equivalent iteration unit to:
for r in text.runes():
    ...
```

Iteration over valid UTF-8 never yields a replacement character because of malformed storage: safe `Str`/`String` cannot contain malformed UTF-8.

Decoding malformed foreign/network bytes into text is a separate fallible or explicitly replacing operation, for example conceptually:

```text
Str.from_utf8(bytes) -> Result[Str, Utf8Error]
String.from_utf8(owned bytes) -> Result[String, Utf8Error]
String.from_utf8_lossy(bytes) -> String
```

The lossy operation is named because it changes data.

## 5. Grapheme view

`text.graphemes()` segments according to a specified version of Unicode extended grapheme-cluster rules.

The natural element type is a dependent `Str` slice into the original text:

```text
for cluster in text.graphemes():
    display(cluster)
```

No allocation is implied merely by iterating clusters.

The standard library records which Unicode data/version implements segmentation. Builds should not silently depend on whatever Unicode database happens to be installed on the host.

Locale- or application-tailored segmentation is a separate library layer; the default `.graphemes()` operation means Unicode default extended grapheme clusters.

## 6. Length and counting

Text should not inherit a generic `len` contract whose unit is unclear.

Provide an O(1) representation measure:

```text
text.byte_len
text.is_empty
```

Provide explicit potentially linear semantic counts:

```text
text.rune_count()
text.grapheme_count()
```

This avoids two bad choices:

- making `.len` mean bytes even though ordinary text iteration yields runes;
- making `.len` unexpectedly perform a full Unicode traversal.

If later collection protocols require a general count operation, text should satisfy only protocols whose complexity/unit contract is honest rather than being forced into a random-access collection abstraction.

## 7. Slicing and offsets

Raw byte ranges can only become `Str` when both endpoints are valid UTF-8 scalar boundaries.

Conceptual API:

```text
text.slice_bytes(range) -> Str?
```

or an equivalent checked result.

The exact return type should depend on whether an invalid boundary is considered ordinary absence or a domain error in the final collection API.

Iterators may expose an opaque/text offset token that is known to be a valid boundary. Such an offset can support O(1) slicing from already-discovered positions without exposing integer indexing as character indexing.

Do **not** require Swift-style heavyweight source syntax for string indices merely to walk text. Iterators/cursors should be the ordinary API; reusable offsets exist for algorithms that actually need them.

## 8. Equality, hashing, and normalization

Default equality is exact scalar-sequence equality.

Because valid UTF-8 has one canonical byte encoding for each scalar sequence, implementations may compare/hash bytes directly while preserving this semantic rule.

Kero does not silently treat canonically equivalent but differently normalized sequences as equal. For example, a precomposed scalar and a decomposed base-plus-combining-mark sequence are different under ordinary `==` even if they render identically.

Normalization-aware operations are explicit:

```text
text.normalized(NFC)
unicode_equal(a, b, normalization: NFC)
```

Exact names are library design.

Reasons:

- normalization has real runtime cost;
- normalization changes byte representation;
- protocols/files/network data often require exact code-unit identity;
- not every textual comparison means linguistic or canonical-equivalence comparison.

Case-insensitive and locale-sensitive comparison are likewise explicit library operations, not properties of `==`.

## 9. Mutation

`String` mutation APIs must preserve valid UTF-8.

Safe operations work in semantic/text units or validated text slices:

- append `Str`/`Rune`;
- insert/replace at validated boundaries;
- remove a validated range;
- reserve byte capacity explicitly where useful.

A `Rune` append can UTF-8 encode directly without allocation beyond ordinary capacity growth.

Grapheme-aware editing remains a library operation because cluster boundaries depend on surrounding text: appending or inserting a scalar can change the grapheme clustering around the edit point.

## 10. Normalization is not an invariant

Do not require all `String` values to be NFC/NFD/etc.

Mandating normalized storage would create hidden work at every ingress/mutation boundary and would be wrong for protocols or tools that need exact source/data preservation.

Instead:

- UTF-8 validity is the core invariant;
- normalization is explicit data transformation;
- APIs that require normalized input may state/check that contract or use a validated wrapper type in the library.

## 11. Paths and native strings

A filesystem path is not universally UTF-8 text.

Kero should provide platform/native path abstractions conceptually similar to:

```text
Path
PathBuf
OsStr
OsString
```

Exact names remain open.

Required semantics:

- Unix-family targets can preserve arbitrary non-NUL path bytes without pretending they are UTF-8;
- Windows targets preserve the platform-native filename/path representation without lossy conversion;
- converting native path data to `Str` is explicit and may fail;
- lossy display conversion is explicitly named;
- path equality follows platform/path representation semantics, not Unicode canonical-equivalence text semantics;
- APIs accepting true text and APIs accepting filesystem paths use different types.

This avoids a common source of accidental data loss in languages/frameworks that assume paths are Unicode strings everywhere.

## 12. FFI and protocol text

Foreign APIs declare their encoding contract rather than treating every character pointer as `Str`.

Examples include:

- UTF-8 + explicit length;
- NUL-terminated C bytes;
- UTF-16 code units;
- platform-native wide strings;
- arbitrary byte buffers.

Binding generators should surface an appropriate low-level representation and generate explicit validated adapters to `Str`/`String` where safe.

A raw `char*` does not automatically become `Str` because neither lifetime, length, termination, nor UTF-8 validity follows from that ABI type.

## 13. Unicode versioning and reproducibility

Unicode algorithms and tables evolve.

Kero's standard library/toolchain should therefore expose/record the Unicode version used for:

- grapheme segmentation;
- normalization;
- character properties;
- case conversion/folding;
- identifier classification if Kero source identifiers use Unicode properties.

A toolchain release may update this database as an intentional semantic/library-version change. Hermetic builds must not read host ICU/Unicode tables implicitly.

Applications requiring a frozen protocol-specific Unicode version should be able to select/use a versioned library package or generated table rather than depending on host behavior.

## 14. Source identifiers remain a separate decision

Text value semantics do not automatically decide identifier normalization, confusable warnings, bidi restrictions, or allowed identifier categories.

Those are source-language security/tooling questions and should be reviewed with Unicode identifier-security guidance before syntax stabilization.

Do not infer from this document that identifiers are byte-identical simply because ordinary string equality is exact.

## 15. Open items

The following do not need premature decisions:

1. exact naming: `Rune` versus `Scalar`/`UnicodeScalar`;
2. whether a dedicated reusable `TextOffset`/`StrIndex` type earns a place;
3. exact checked slicing return shape (`T?` vs `Result`);
4. collection/iterator protocol names;
5. Unicode normalization wrapper APIs;
6. identifier normalization/security policy;
7. whether `String` uses small-string optimization or another storage strategy — this is representation, not source semantics.

## Acceptance tests

Before normatively freezing the text API, require:

1. ASCII parser and tokenizer performance competitive with byte-oriented Rust/Go code;
2. UTF-8 source lexer using default rune iteration without allocation;
3. protocol parser using explicit byte view and zero-copy validated slices;
4. emoji/combining-mark grapheme iteration with no per-cluster allocation;
5. exact equality distinguishing canonically equivalent sequences;
6. explicit normalization-aware equality succeeding on the same pair;
7. checked byte slicing rejecting a mid-code-point boundary;
8. Unix path containing invalid UTF-8 surviving round trip;
9. Windows-native path round trip without lossy UTF-8 conversion;
10. FFI adapters for UTF-8, UTF-16, and arbitrary bytes;
11. no hidden allocation for string literals or `Str.bytes()`/`Str.runes()` iteration;
12. toolchain metadata reporting the Unicode data version used.

## Current recommendation

The ordinary experience should be simple:

```text
for rune in text:
    ...

for byte in text.bytes():
    ...

for cluster in text.graphemes():
    ...
```

The default is therefore **runes for sequential text iteration**, while operations whose meaning materially differs remain explicit.

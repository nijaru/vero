# Source Unicode and identifier security

Status: **active vNext design direction**.

Kero should support programmers writing identifiers in the world's scripts without allowing visually invisible or normalization-dependent source text to undermine review, name resolution, package reproducibility, or agent tooling. This is a source-language security problem distinct from `String`/`Str` runtime semantics.

## Decision summary

1. Kero source files are UTF-8.
2. Language keywords, operators, delimiters, and syntactic whitespace are ASCII.
3. Indentation uses **ASCII space U+0020 only**. Horizontal tabs and non-ASCII whitespace are not indentation syntax.
4. Identifiers are case-sensitive and use Unicode `XID_Start` / `XID_Continue` plus ASCII underscore.
5. Identifier source spelling must already be **NFC normalized**. Non-NFC identifiers are rejected with a deterministic fix-it/formatter normalization.
6. Kero does not use NFKC compatibility normalization for identifier identity.
7. Zero-width joiner/non-joiner and default-ignorable/invisible formatting characters are not admitted to ordinary identifiers unless a future explicitly specified language profile proves a script requirement that cannot be represented safely otherwise.
8. Identifier comparison is exact code-point equality after the required NFC canonical source form; case folding and UTS #39 confusable skeletons do **not** define name identity.
9. The compiler/tooling computes UTS #39/UTS #55-style confusable and mixed-script diagnostics, especially for names simultaneously visible in one namespace/scope. These are diagnostics/policy, not identifier equivalence.
10. Raw bidirectional embedding/override/isolate formatting controls are rejected in executable source and comments. If a program intentionally needs such a code point in a string/character literal, it must be written through an explicit Unicode escape so the source visibly acknowledges it.
11. Natural right-to-left identifier/comment/string text remains supported; editors/LSP/review renderers should follow UTS #55 lexical-atom bidi display guidance.
12. Unicode identifier/security data is versioned by the Kero language/toolchain profile; a compiler upgrade does not silently reinterpret an older package's identifier repertoire.
13. The formatter emits NFC identifiers, canonical ASCII indentation, and canonical lexical whitespace.
14. Package publication/CI can opt into stronger identifier-security policies, but the core language does not forbid all non-ASCII or all mixed-script identifiers.
15. Kero initially has no general raw-identifier escape for using reserved keywords as ordinary source names; FFI/generated adapters rename foreign identifiers deterministically. Editions/migration tooling handle future keyword additions.

## Why this belongs in the language design now

Identifier rules become effectively immutable after an ecosystem contains public APIs, generated bindings, package names, symbol indexes, documentation links, and serialized compiler metadata.

Unicode provides multiple code-point sequences that can render identically and many unrelated characters that can look confusingly similar. Bidirectional formatting can also make lexical token order appear different from logical source order in tools that render plain text naively.

UAX #31 provides the language-design foundation for Unicode identifiers and normalization. UTS #39 provides confusable/security mechanisms. UTS #55 specifically addresses source code handling, including lexical-aware bidi display and diagnostics.

Kero should choose its identity rules once and make higher-level spoof detection a versioned tooling layer rather than conflating visual similarity with symbol equality.

## 1. Source encoding

Kero source is Unicode encoded as UTF-8.

The compiler diagnoses malformed UTF-8 before lexical analysis.

A byte-order mark is not required. The formatter should omit BOMs. The parser may accept one initial UTF-8 BOM only as an input-compatibility concession if toolchain measurements show that rejecting it causes unnecessary friction; it never becomes part of a token. This BOM acceptance detail remains low-priority/open.

NUL and other control characters not explicitly admitted by lexical rules are rejected outside literals/comments where applicable.

## 2. ASCII syntax skeleton

Keywords and operators use ASCII spellings:

```text
fn if else match let var mut owned consume
+ - * / == != -> : , . () [] {}
```

Do not create Unicode operator aliases that normalize/render like ASCII punctuation.

Benefits:

- source remains searchable/typeable across standard keyboards;
- lexer/token boundaries are visually stable;
- generated code is canonical;
- Unicode confusable issues are concentrated in identifiers/text rather than syntax itself;
- compiler diagnostics can quote operators without font-dependent ambiguity.

This does not imply identifiers must be ASCII.

## 3. Whitespace and indentation

Because indentation is semantic, its source representation must be unusually strict.

### Indentation

Only ASCII space U+0020 contributes to indentation depth.

Reject tabs in leading indentation.

Reject non-ASCII whitespace such as nonbreaking space, em space, ideographic space, zero-width space, and bidi marks as indentation/token separators.

A formatter can replace leading tabs with configured spaces only when the conversion is unambiguous; otherwise it reports the issue.

### Newlines

The logical newline is LF. The lexer may accept CRLF as one newline for cross-platform files; formatter output uses LF by default.

Bare CR is rejected or normalized by an explicit formatter/import conversion rather than becoming a third newline semantics.

### Interior lexical whitespace

Outside literals/comments, ordinary token separation uses ASCII space/newline under the grammar. Avoid treating Unicode `White_Space` as generic source whitespace.

This prevents visually invisible characters from changing tokenization.

## 4. Identifier repertoire

Identifier syntax conceptually:

```text
identifier_start    := XID_Start | _
identifier_continue := XID_Continue | _
identifier          := identifier_start identifier_continue*
```

Use the Unicode XID properties from the language profile's pinned Unicode version.

`_` may additionally have grammar-specific meaning as a discard/wildcard when it appears alone in a binding/pattern position; that does not make other `_name` identifiers special semantically.

Do not allow emoji/punctuation merely because they are printable; identifiers follow XID rather than an ad-hoc “anything Unicode” rule.

## 5. Required NFC canonical form

Kero uses NFC for case-sensitive identifier normalization policy.

Unlike Rust's “normalize then compare” model, Kero's preferred canonical-source rule is:

> an identifier token must already be NFC.

If source contains a canonically equivalent decomposed spelling, compilation reports a fixable lexical error and supplies the NFC spelling.

Example conceptually:

```text
# decomposed e + combining accent
café
```

would be normalized by the formatter/fix to its NFC spelling where a composed form exists.

Reasons to **require** rather than silently normalize:

- one byte/code-point spelling in canonical source;
- source search/grep and compiler identity agree;
- generated code does not emit aliases that only normalize equal;
- diffs reveal actual identifier changes rather than hidden canonical-equivalent variants;
- agent tooling receives a canonical token stream;
- source maps do not need to pretend two spellings are exactly the same lexical token.

This is an ergonomic error, not a security accusation; IDE/LSP can fix it automatically while typing/pasting.

## 6. Why NFC, not NFKC

UAX #31 recommends NFC as the natural normalization for case-sensitive programming languages and NFKC as more appropriate when compatibility folding is desired.

Python uses NFKC and therefore treats many typographic/compatibility characters as the same identifier.

Kero should avoid compatibility folding for identity because it can merge code points that authors may legitimately view as distinct script/technical symbols and makes the source-to-identifier transformation less conservative.

NFC resolves canonically equivalent spellings without collapsing compatibility distinctions.

UTS #39 confusable analysis remains the right layer for visually suspicious but genuinely distinct names.

## 7. Case sensitivity

Identifiers are case-sensitive:

```text
value
Value
```

are different identifiers (though Kero naming conventions reserve PascalCase/snake_case roles stylistically/diagnostically).

Do not case-fold identifiers for semantic equality.

Naming-style diagnostics can point out declarations violating the canonical style without changing identity.

## 8. Join controls/default ignorables

UAX #31 can support language profiles that permit contextual join controls for certain writing systems. Rust explicitly excludes ZWNJ/ZWJ from identifiers.

Kero's initial profile should similarly keep identifiers visually direct:

- exclude ZWNJ U+200C;
- exclude ZWJ U+200D;
- exclude default-ignorable formatting controls not expressly part of the selected conservative XID profile.

If a language community later demonstrates that a particular script requires contextual join controls for idiomatic identifiers, review that as an edition/profile change with UAX #31 contextual validation rather than admitting arbitrary invisible characters now.

This open door is preferable to either permanently excluding world scripts without evidence or allowing invisible formatting globally.

## 9. Confusables do not become aliases

UTS #39 defines confusable skeletons useful for identifying possible spoofing, such as visually similar Latin/Cyrillic/Greek names.

Kero does **not** use that skeleton as name identity.

If two identifiers have different NFC code-point sequences, they are different symbols even if a font makes them nearly identical.

Turning confusability into equality would be unstable as Unicode security data evolves and would falsely merge legitimate identifiers.

Instead use diagnostics.

## 10. Confusable diagnostics

The compiler/LSP should compute a versioned UTS #39 skeleton/restriction analysis for identifiers.

High-signal diagnostics include:

- two distinct declarations simultaneously visible in one namespace whose skeletons collide;
- a local/imported name visually confusable with another referenced name;
- a public API identifier confusable with an existing public API symbol;
- ASCII-looking non-ASCII identifiers in security-sensitive scopes;
- dangerous mixed-script chunks described by UTS #55.

Default severity should generally be warning for confusability because legitimate mathematical/multilingual code exists.

A project/package policy can elevate warnings to errors.

Exact lint taxonomy and suppression syntax remain tooling design.

## 11. Mixed-script analysis

Do not simply reject every identifier containing more than one Unicode script.

UTS #55 notes that technical identifiers can legitimately mix scripts, for example a non-Latin natural-language term containing an ASCII acronym.

Use visually recognizable identifier **chunks** (snake-case separators, casing boundaries where meaningful, digits, etc.) and UTS #39 script information to identify suspicious mixing without making English/ASCII terminology unusable in multilingual code.

A strict package policy can adopt a Highly Restrictive-style profile for security-critical code if desired.

Core Kero should remain globally usable.

## 12. Bidirectional controls and Trojan Source

Unicode bidi scripts themselves are supported. Invisible directional formatting controls are the security-sensitive part.

Initial Kero rule:

- raw bidi embedding/override/isolate/pop formatting controls are rejected in executable token whitespace and identifiers;
- raw occurrences are also rejected in comments;
- inside string/rune literals, a program that intentionally needs one must write an explicit Unicode escape such as `\u{202E}` rather than embedding an invisible raw control in source.

Thus the runtime value remains expressible while code review visibly shows that directionality control was intentional.

This is stricter than UTS #55's minimum guidance and comparable in motivation to Rust's deny-by-default Trojan Source lints, but Kero can make the canonical source rule from the beginning rather than relying only on lint configuration.

The exact set of bidi formatting code points is versioned/spec-defined, not “whatever the host Unicode library considers directional.”

## 13. RTL text without controls

Arabic, Hebrew, and other RTL characters are valid in identifiers when they satisfy the identifier profile, and valid in comments/string contents.

The official formatter/LSP/review renderer should implement UTS #55's lexical-atom-aware bidi display:

- token boundaries remain visually recognizable;
- executable token sequence displays in logical syntactic order;
- strings/comments render their contents in an appropriate directional context;
- numeric/operator atoms are not visually reordered across syntax boundaries.

Compiler diagnostics include code-point names/escapes when reporting visually ambiguous source.

The language cannot force every external plain-text viewer to render safely, which is why canonical-source restrictions and diagnostics remain necessary.

## 14. Invisible/format characters in literals

String contents are runtime data and may need arbitrary Unicode scalar values.

The source syntax should distinguish:

- ordinary printable text written directly;
- security-sensitive/invisible controls written through escapes.

The formatter does not replace ordinary non-ASCII natural-language characters with escapes.

It may canonicalize or require escapes for a small specified set of control/default-ignorable/bidi-format characters whose invisibility affects source review.

Exact escaped-character policy can align with UTS #55 and should be documented/versioned.

## 15. Comments

Comments accept normal Unicode text but not raw source-direction control characters under the rule above.

No comment text participates in name resolution.

Documentation comments are parsed as comments + a versioned documentation markup layer; embedded code fences/snippets are lexed using Kero's source rules rather than inheriting comment directionality.

Tooling displays suspicious/invisible code points explicitly in diagnostics.

## 16. No general raw identifiers initially

Rust needs `r#keyword` raw identifiers partly for edition/API interoperability. Kero can avoid this complexity while greenfield.

Initial rule:

- reserved keywords cannot be ordinary identifiers;
- foreign/generated names that collide with Kero keywords are deterministically renamed/aliased by binding generators;
- public Kero APIs use normal Kero identifiers;
- when a future edition adds a keyword, syntax-aware migration tooling renames/conflict-resolves old identifiers before adopting the edition.

Do not reserve a raw-identifier escape syntax until a real ecosystem migration demonstrates that automatic edition migration cannot handle the problem cleanly.

## 17. Module/package path interaction

Source module path segments are identifiers and obey the same logical normalization/identity rules.

The filesystem mapping introduces additional portability hazards because filesystems differ in Unicode normalization and case sensitivity.

The package tool should therefore diagnose path sets that collide under common filesystem normalization/case-folding behavior before publication/check-out.

Do **not** make those filesystem folds the Kero semantic module identity; the source/package graph has its own NFC/case-sensitive logical identity.

Exact restrictions for registry package names/URLs can be more conservative (for example ASCII-safe) without limiting source identifiers and should be decided by package-service/tooling design.

## 18. External symbols

FFI/linker symbol spellings are ABI strings/metadata, not implicitly derived from arbitrary Unicode Kero identifier bytes.

An export may explicitly name its external symbol:

```text
@export("kero_entry")
```

Binding generators map foreign names into legal canonical Kero identifiers and preserve the original symbol separately.

This avoids forcing platform linkers/object formats to implement Kero's Unicode identifier semantics.

## 19. Unicode versioning

The language profile/edition records a Unicode data version for lexical identifiers/security-critical properties.

A newer compiler compiling an older edition uses that edition's identifier repertoire/normalization data for source meaning.

New editions may adopt newer Unicode versions through an explicit migration/compatibility boundary.

The standard library may independently publish newer Unicode text-property tables for runtime operations when versioned APIs permit it, but identifier lexical semantics must remain reproducible.

Tooling records both relevant versions in metadata when they differ.

## 20. Formatter behavior

Canonical formatter output:

- NFC identifiers;
- ASCII spaces for indentation;
- LF newlines (subject to repository output configuration only if byte-exact formatting mode is explicitly chosen);
- no tabs as indentation;
- no non-ASCII syntactic whitespace;
- explicit escapes for forbidden invisible/directional literal characters;
- stable token spacing.

Formatter source maps preserve diagnostic/refactoring positions through normalization edits.

## 21. Agent/compiler APIs

Structured token/identifier APIs should expose:

- canonical NFC spelling;
- original source range;
- Unicode script/property metadata on request;
- confusable skeleton/restriction diagnostics;
- explicit code-point representation for suspicious characters;
- fix-its for normalization/whitespace/control issues.

Agents should not need to infer visually whether two identifier strings are the same logical token.

## Open items

Do not prematurely freeze:

1. initial exact Unicode version paired with the first normative Kero edition;
2. whether the lexer accepts an initial UTF-8 BOM before formatter removal;
3. exact UTS #39 lint severity taxonomy and strict-package profile;
4. whether any contextual join-control support is needed for specific scripts in a future profile;
5. package registry name restrictions distinct from source identifiers;
6. comment/doc support for rare intentional bidi controls if communities demonstrate a need beyond lexical-aware rendering;
7. raw identifier syntax if future edition migration evidence eventually requires it.

## Acceptance tests

Before normative freeze require:

1. multilingual identifiers across Latin, Greek, Cyrillic, Arabic, Hebrew, Han, Japanese, Korean, and Indic scripts within XID rules;
2. decomposed non-NFC identifier rejected with exact NFC fix-it;
3. NFC-equivalent duplicate declarations diagnosed canonically;
4. NFKC-only compatibility characters remain distinct/rejected according to XID rather than silently folded;
5. ZWJ/ZWNJ/default-ignorable identifier tests;
6. tab-indented and nonbreaking-space-indented code rejected with precise visual diagnostics;
7. CRLF input parses identically to LF and formatter emits canonical output;
8. confusable Latin/Cyrillic names in one scope generate high-signal warning;
9. legitimate multilingual mixed-script technical name avoids a simplistic blanket error;
10. raw bidi control in comment rejected;
11. raw bidi control in literal rejected while explicit `\u{...}` value succeeds;
12. RTL identifiers/comments/string literals render correctly in official LSP/formatter test fixtures;
13. older edition compiled by newer compiler retains pinned identifier repertoire;
14. filesystem module names that collide under common case/normalization behavior produce package portability diagnostics;
15. generated C/C++ binding whose foreign symbol collides with a Kero keyword receives deterministic legal source alias.

# Conformance corpus

The corpus indexes the legacy prototype parser dialects, not the redesigned
language. Each manifest case names the earliest phase it exercises, grammar
productions, and expected artifacts. Its profile/product-gate labels are
historical fixture metadata, not current language or release commitments.
Manifest source paths are relative to `tests/conformance/`; paths that reach
the checked-in examples use `../../examples/...`.

The initial corpus is intentionally source-first: `.kero` files are reviewed
now, while `.tokens`, `.tree`, and other generated artifacts are added only
when their producing pass is implemented. Hand-authored `.diag.json` files
define the first stable diagnostic codes and byte spans for rejected syntax.

Diagnostic artifacts use this shape:

```json
{
  "diagnostics": [
    {
      "code": "P1001",
      "severity": "error",
      "primary_span": {"start": 0, "end": 1},
      "message": "...",
      "recovery": {"kind": "insert", "text": ":"}
    }
  ]
}
```

Offsets are UTF-8 byte offsets, the end is exclusive, and diagnostic ordering
follows `docs/conformance.md`. Messages are reviewable guidance; codes,
primary spans, related-span roles, and recovery kinds are preview expectations,
not a frozen compatibility contract. A passing case may include a `.diag.json` artifact when it proves a
stable warning, such as the NFC-normalization collision warning.

The malformed-UTF-8 boundary is represented by a `.hex` fixture containing
the exact input bytes. The runner decodes that file to bytes before invoking
the lexer; all ordinary source fixtures remain UTF-8 `.kero` files.

Workload cases use a compact adjacent `.run.txt` result contract. It records
the expected exit status and normalized stdout/stderr without claiming that
the source is executable before the corresponding semantic and runtime passes
exist.

Before invoking a compiler runner, validate the source corpus with:

```text
pixi run python tests/conformance/validate_manifest.py
```

The validator also runs directly with Python 3.11 or newer.

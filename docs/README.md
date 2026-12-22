# Vero documentation

Start with [Install and run](../README.md#install-and-run), then follow the
[language guide](guide/README.md) or explore [examples](../examples/README.md)
and [specimens](specimens/README.md).

## Reference

| Document | Owns |
| --- | --- |
| [Constitution](constitution.md) | Language thesis, product goals, and how design trade-offs are judged. |
| [Specification](spec/README.md) | Authoritative language semantics (chapters 1–9). |
| [Standard library](stdlib.md) | Module APIs, ownership, runtime costs, and failure contracts. |
| [Qualification](qualification.md#implementation-and-qualification) | Verified targets, test coverage, and known gaps. |
| [Roadmap](roadmap.md#active-sprint--days) | Active priorities, milestones, review gates, and release criteria. |

## Design and comparisons

| Document | Owns |
| --- | --- |
| [Active design proposals](design/README.md) | Open proposals not yet promoted to `spec/` or `stdlib/`. |
| [Cross-language comparisons](comparisons.md#find-a-decision) | How Vero's choices compare against Rust, Zig, Swift, Go, Hylo, Mojo, Odin, Blood, and Gleam. |
| [Design witnesses](design-witnesses.md) | Executable acceptance and rejection examples for core language rules. |
| [Test guide](../tests/README.md#verify-a-checkout) | How to run frontend, native, sanitizer, GPU, and doctest suites. |
| [Editor setup](../editors/README.md) | `vero lsp`, Zed, VS Code, and grammar assets. |

Keep unsettled alternatives in `docs/design/`. When a rule changes, update the
owning `spec/` or `stdlib/` page and run `python3 tests/check_docs.py` and
`python3 scripts/verify.py --doctests`.

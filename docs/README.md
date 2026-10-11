# Documentation

Choose the document for the question. Public contracts stand alone; private
research is supporting evidence, not another specification.

| Task | Start here | Owner |
|---|---|---|
| Write or check a Vero program | [Language reference](language.md) | Implemented syntax, access, APIs, and unsupported core work |
| Run the CPU workload | [Record parser](../examples/README.md) | Input format, output, error statuses, and CLI examples |
| Build, install, or debug native tooling | [Native backend](backend.md) | Tool discovery, scalar ABI, pipeline, and runtime limits |
| Change language meaning | [Constitution](constitution.md), then affected [core-design](core-design.md) sections | Purpose/constraints, then accepted combined contracts and explicit proposals |
| Change priorities | [Roadmap](roadmap.md) | Dependencies, milestone boundaries, and deferred investigations |
| Change the checker or lowering | [Compiler architecture](compiler-semantics.md), then current source | Implementation boundaries and non-obvious ownership/authority rationale |
| Verify or claim support | [Verification](conformance.md) | Required commands, evidence navigation, source checkpoints, and unqualified routes |

The language reference describes delivered behavior. The core design includes
accepted behavior not yet implemented; its proposal sections are not accepted
contracts. Compiler helpers, drafts, or isolated tests do not change that status.
Platform evidence is source-checkpoint-specific, not a promise that every route
supports the latest working tree. README summaries and other guides link to
these owners rather than maintaining separate capability or qualification lists.

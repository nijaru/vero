# Kero prototype-superset grammar catalog

Status: **legacy prototype corpus reference, not a future feature plan**.
The parser retains these productions for rejection/recovery tests. The
`general-v0` dialect rejects catalog syntax with `P1012`; this does not validate
or reject every API-shaped expression. The standalone concurrency and FFI
scanners have been removed. The status table and migration advice
below describe the superseded experiment, not commitments of the redesign.

[grammar.md](grammar.md) supplies the other production names used by the
manifest validator. The revised direction lives in
[constitution.md](constitution.md); no catalog form gains semantics from this
reference.

The deferred spellings recognized by the catalog are:

```text
async await blocking catch comptime dyn errdefer export extern nobreak
nosuspend region try using with
```

A later language profile may reserve them or return them to identifier use.

## Catalog status table

| Catalog form | Status |
|---|---|
| `async_let_stmt`, `await_expression`, async callable/test modifiers, `async_with_stmt` | later concurrency profile |
| callable/test `blocking`, `nosuspend_stmt` | later concurrency profile |
| `capability_clause`, call overrides, `with_stmt`, reserved source `alloc` provider | deferred; dependencies are ordinary parameters in v0 |
| `region_stmt` | deferred allocation domain; compiler-internal borrow scopes remain |
| `errdefer` branch of `defer_stmt` | removed from v0; use `defer`, `Drop`, or explicit control flow |
| `nobreak` loop clauses | removed from v0; use ordinary control flow |
| `comptime_stmt` | deferred; const expressions and const generics remain |
| associated `type` branches of `protocol_member` and `extension_member` | deferred static-abstraction extension; use protocol type parameters in v0 |
| `dyn_type` | later dynamic-dispatch profile |
| `foreign_decl`, `export_decl` | provider/FFI profile, not portable v0 source |
| `try_expression` | provider implementation concern; never portable Kero source |
| colon + indentation `suite` productions | removed from v0 by the brace-block adoption; old indented sources are not valid v0 and must be formatter-migrated |

## Bindings, headers, and members

The catalog extends the normative `function_decl`, `closure`, `test_decl`,
`protocol_member`, and `extension_member` productions with `async`,
`blocking`, and `capability` suffixes, and adds the associated-`type` member
branches. The catalog-exclusive productions are:

```ebnf
async_let_stmt = "async", "let", irrefutable_pattern, [ ":", type ],
                 "=", expression ;

capability_clause
              = "using", capability, { ",", capability } ;
capability    = identifier, ":", type ;
```

Header elements have exactly the order shown in the historical prototype
catalog; the normative header order drops the effect and capability suffixes.

## Deferred foreign declarations and exports

```ebnf
foreign_decl  = "extern", STRING_LITERAL, "fn", identifier,
                [ generic_params ], parameter_clause, [ "async" ], [ "blocking" ],
                [ "->", type ], [ capability_clause ] ;

export_decl   = "export", STRING_LITERAL, "fn", identifier,
                parameter_clause, [ "->", type ], ":", suite ;
```

These are prototype-superset productions for a later provider/FFI profile.
General-program-v0 source rejects both declarations. Provider shims may use
Mojo, C, or generated adapter input, but their syntax is not portable Kero.

## Types

The catalog adds `dyn_type` to the normative `atomic_type` alternatives and
extends the normative `function_type` with an `extern` ABI literal and
`async`/`blocking`/capability suffixes:

```ebnf
dyn_type      = "dyn", type_path ;
```

## Statements

The catalog adds `region_stmt`, `with_stmt`, `async_with_stmt`,
`nosuspend_stmt`, and `comptime_stmt` to the normative `statement`
alternatives, an `errdefer` branch to `defer_stmt`, and `nobreak` clauses to
`for_stmt`/`while_stmt`. The catalog-exclusive productions are:

```ebnf
region_stmt   = "region", identifier, ":", suite ;
with_stmt     = "with", provider_binding, { ",", provider_binding },
                ":", suite ;
provider_binding = identifier, "=", expression ;
async_with_stmt = "async", "with", async_with_operand, "as", identifier,
                  ":", suite ;
async_with_operand = postfix_expression ;
nosuspend_stmt = "nosuspend", ":", suite ;
comptime_stmt = "comptime", ( if_expression | for_stmt | assert_stmt ) ;
```

`nobreak` aligns with its loop and is consumed by the loop production rather
than parsed as an independent statement. `async_let_stmt` requires an async
task expression and starts a structured child. `async_with_stmt` is reserved
for `TaskGroup` scopes; its `as` binding and async epilogue are not a general
context-manager protocol. Its operand is a postfix construction so the `as`
binder cannot be confused with the `as` cast operator. `nosuspend_stmt`
rejects suspension in its suite, including calls whose declared effect may
suspend.

Capability overrides are value bindings and therefore use `=`. They must be
the final argument group in a call; ordinary positional and named arguments
come first. A call may use either ordinary arguments or an override group, and
the formatter keeps the override group visually separate:

The catalog adds an override-group alternative to the normative
`call_arguments` production:

```ebnf
call_override_clause
              = "using", capability_override,
                { ",", capability_override }, [ "," ] ;
capability_override = identifier, "=", expression ;
```

`async with ... as` uses a distinct context-enter binding for a structured
nursery; it is not a capability provider and is not generalized to arbitrary
context managers.

## Expressions

The catalog adds `await_expression` to the normative `unary_expression`
alternatives and `try_expression` to the normative `primary_expression`
alternatives:

```ebnf
await_expression
              = "await", await_operand, { "?" } ;
await_operand = primary_expression,
                { call_suffix | bracket_suffix | member_suffix
                | optional_member_suffix }, [ trailing_closure ] ;

try_expression
              = "try", ":", suite, NEWLINE, "catch", identifier,
                ":", suite ;
```

`await` has its own catalog production so a later concurrency profile can
preserve propagation order: `await task?` would mean `(await task)?`. It is
not a general-program-v0 expression.

`try_expression` is retained only as a prototype migration production. It is
not portable Kero syntax, including at foreign boundaries; a provider shim
must translate host exceptions before entering KIR.

## Catalog fixture coverage

Catalog productions count only toward `prototype-superset` conformance
coverage; they never satisfy general-v0 coverage requirements. The historical
fixture suites that exercised catalog forms (`G-FOREIGN-001` for
`foreign_decl`/`export_decl`, plus the catalog branches of `G-BIND-001`,
`G-FN-001`, `G-TYPE-002`, `G-STMT-001`, `G-LOOP-001`, `G-EXPR-002`,
`G-POSTFIX-001`, and `G-BRANCH-001`) remain in the corpus as
prototype-superset cases with their productions recorded in
`tests/conformance/manifest.toml`.
